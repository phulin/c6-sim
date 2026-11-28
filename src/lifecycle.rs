//! Structural entity changes and their immediate gameplay references.
use crate::{ids::*, model::*, rules::Ruleset};
use std::collections::BTreeSet;

/// Initialize owner membership, including the stock research callback.
pub(crate) fn create_unit(rules: &Ruleset, game: &mut Game, unit: Unit) -> UnitId {
    let owner = unit.owner;
    let kind = unit.kind.clone();
    let id = insert_unit(game, unit);
    crate::tactics::award_stock_unit_creation_experience(rules, game, id);
    crate::research_boosts::unit_registered(rules, game, owner, &kind);
    crate::npc::opening_combat::observe_created_unit(rules, game, owner, id);
    id
}

/// Insert a unit in an opening roster or fixture.
pub(crate) fn insert_unit(game: &mut Game, mut unit: Unit) -> UnitId {
    let owner = unit.owner;
    let kind = unit.kind.clone();
    unit.recovery_eligible = Some(false);
    let id = game.units.insert(unit);
    game.players.get_mut(owner).unwrap().units.push(id);
    unit_created(game, owner, kind);
    id
}

/// Preserve the owner-local allocation when a newly recruited unit has no valid plot.
pub(crate) fn create_unplaced_unit(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    order: &UnitOrder,
) -> UnitId {
    let id = insert_unplaced_unit(game, owner, order);
    crate::tactics::award_stock_unit_creation_experience(rules, game, id);
    if rules.id == crate::content::STOCK_RULESET_ID && order.as_str() == "spy" {
        let movement = crate::query::unplaced_movement_allowance(
            rules,
            game,
            id,
            game.units.unplaced(id).unwrap(),
        );
        game.units
            .unplaced_mut(id)
            .unwrap()
            .reset_readiness(UnplacedUnitReadiness {
                movement,
                attacks_remaining: 1,
            });
    }
    id
}

pub(crate) fn insert_unplaced_unit(game: &mut Game, owner: PlayerId, order: &UnitOrder) -> UnitId {
    insert_unplaced(game, owner, order, None)
}

pub(crate) fn create_trained_unplaced_unit(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    order: &UnitOrder,
    city: CityId,
) -> UnitId {
    let id = create_unplaced_unit(rules, game, owner, &order.as_str().into());
    crate::research_boosts::unit_registered(rules, game, owner, order.as_str());
    // The factory initializes movement before the city's training bonuses apply.
    let readiness = UnplacedUnitReadiness {
        movement: crate::query::unplaced_movement_allowance(
            rules,
            game,
            id,
            game.units.unplaced(id).unwrap(),
        ),
        attacks_remaining: 1,
    };
    game.units
        .unplaced_mut(id)
        .unwrap()
        .reset_readiness(readiness);
    crate::formation_production::restore_trained_rank(rules, game, id, order.formation);
    let mut training = crate::tactics::completed_unit_training(rules, game, city, order.as_str());
    let unit = game.units.unplaced_mut(id).unwrap();
    training.promotion_progress = unit.training.promotion_progress.take();
    unit.training = training;
    id
}

pub(crate) fn create_unplaced_religious_unit(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    key: &str,
    religion: ReligionId,
) -> UnitId {
    let id = insert_unplaced(game, owner, &key.into(), Some(religion));
    crate::tactics::award_stock_unit_creation_experience(rules, game, id);
    id
}

fn insert_unplaced(
    game: &mut Game,
    owner: PlayerId,
    order: &UnitOrder,
    religion: Option<ReligionId>,
) -> UnitId {
    let kind = game.units.kind_for_key(order.as_str());
    let id = game.units.insert_unplaced(UnplacedUnit {
        owner,
        kind: kind.clone(),
        formation: order.formation,
        religion,
        ..Default::default()
    });
    unit_created(game, owner, kind);
    id
}

fn unit_created(game: &mut Game, owner: PlayerId, kind: UnitKind) {
    crate::research_boosts::mark(game, owner, crate::research_boosts::Source::Units);
    crate::engine::emit_game_event(
        game,
        crate::engine::GameEvent::UnitCreated { actor: owner, kind },
    );
}

/// Economic/voluntary deletion has no combat callbacks; carrier cargo is lost too.
pub(crate) fn remove_unit_with_cargo(rules: &Ruleset, game: &mut Game, unit: UnitId) -> bool {
    if rules.id != crate::content::STOCK_RULESET_ID {
        let cargo: Vec<_> = game
            .systems
            .air
            .aircraft
            .iter()
            .filter_map(|(id, state)| {
                (state.base == crate::air::Base::Carrier(unit)).then_some(*id)
            })
            .collect();
        for aircraft in cargo {
            remove_unit(rules, game, aircraft);
        }
    }
    destroy_unit(rules, game, unit)
}

pub(crate) fn remove_unit(rules: &Ruleset, game: &mut Game, unit: UnitId) {
    remove_unit_core(rules, game, unit, None);
}

pub(crate) fn remove_unit_with_delayed_owner_slot(rules: &Ruleset, game: &mut Game, unit: UnitId) {
    let held = stock_held_unit_facts(rules, game, unit);
    remove_unit_core(rules, game, unit, held);
}

/// Retire a stock worker while preserving the remaining escort's queued orders.
pub(crate) fn retire_stock_worker(rules: &Ruleset, game: &mut Game, unit: UnitId) {
    crate::tactics::unlink_escort(rules, game, unit);
    remove_unit_with_delayed_owner_slot(rules, game, unit);
}

/// Destroy a unit immediately and report any stock defeat triggered by the loss.
pub(crate) fn destroy_unit(rules: &Ruleset, game: &mut Game, unit: UnitId) -> bool {
    destroy_unit_core(rules, game, unit, None)
}

/// Destroy a unit while retaining its slot until the next eligible round-close pass.
pub(crate) fn destroy_unit_with_delayed_owner_slot(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
) -> bool {
    let held = stock_held_unit_facts(rules, game, unit);
    destroy_unit_core(rules, game, unit, held)
}

/// A stock levy return with no placement anchor still registers a recipient unit.
pub(crate) fn recall_stock_unplaced_levy(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    city_state: PlayerId,
) {
    let kind = game.units.unplaced(id).unwrap().kind.clone();
    destroy_unit_with_delayed_owner_slot(rules, game, id);
    let successor = game.units.insert_unplaced(UnplacedUnit {
        owner: city_state,
        kind,
        original_owner: Some(city_state),
        ..Default::default()
    });
    // Failed placement retires the registration before combat progress and rank are copied.
    remove_unit_with_delayed_owner_slot(rules, game, successor);
}

fn destroy_unit_core(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
    held: Option<HeldUnitFacts>,
) -> bool {
    let owner = remove_unit_core(rules, game, unit, held);
    rules.id == crate::content::STOCK_RULESET_ID
        && owner.is_some_and(|owner| {
            crate::engine::defeat::settle_stock_after_unit_loss(rules, game, owner)
        })
}

/// Stock environmental casualties hold their owner slot until round close.
pub(crate) fn mark_environmental_casualty(rules: &Ruleset, game: &mut Game, unit: UnitId) {
    destroy_unit_with_delayed_owner_slot(rules, game, unit);
}

pub(crate) fn stock_held_unit_facts(
    rules: &Ruleset,
    game: &Game,
    unit: UnitId,
) -> Option<HeldUnitFacts> {
    (rules.id == crate::content::STOCK_RULESET_ID).then(|| HeldUnitFacts {
        formation: Some(match crate::tactics::formation(game, unit) {
            2 => UnitFormation::CorpsOrFleet,
            3 => UnitFormation::ArmyOrArmada,
            _ => UnitFormation::Single,
        }),
        ..held_unit_facts(game, unit)
    })
}

pub(crate) fn held_unit_facts(game: &Game, unit: UnitId) -> HeldUnitFacts {
    HeldUnitFacts {
        formation: None,
        resource_exempt: crate::civilization::complete::unit_resource_exempt(game, unit),
        spy_acquired_promotions: crate::espionage::acquired_promotion_count(game, unit),
    }
}

fn remove_unit_core(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
    held: Option<HeldUnitFacts>,
) -> Option<PlayerId> {
    game.systems.npc.free_city_defenders.remove(&unit);
    if rules.id == crate::content::STOCK_RULESET_ID && !game.systems.air.aircraft.is_empty() {
        // The carrier's own removal may be immediate, but its children are delayed.
        for child in crate::air::stock_carrier_children(rules, game, unit) {
            remove_unit_with_delayed_owner_slot(rules, game, child);
        }
    }
    let Some(owner) = game.units.get(unit).map(|u| u.owner) else {
        let removed = game.units.remove_unplaced(unit, held.is_some())?;
        let owner = removed.owner;
        if removed.kind == "spy" {
            crate::espionage::unit_removed(game, unit);
        }
        game.systems.air.unpair_aircraft(unit);
        unlink_unit_levies(game, unit);
        crate::research_boosts::mark(game, owner, crate::research_boosts::Source::Units);
        return Some(owner);
    };
    unlink_unit_levies(game, unit);
    crate::trade::unit_removed(game, unit);
    crate::tactics::detach_unit(rules, game, unit);
    if let Some(facts) = held {
        let lost = game
            .units
            .remove_with_delayed_owner_slot(unit, facts)
            .unwrap();
        crate::query::movement::recheck_zone_of_control_after_unit_loss(rules, game, &lost);
    } else {
        let lost = game.units.remove(unit).unwrap();
        crate::query::movement::recheck_zone_of_control_after_unit_loss(rules, game, &lost);
    }
    if let Some(player) = game.players.get_mut(owner) {
        player.units.retain(|id| *id != unit);
    }

    let tactics = &mut game.systems.tactics;
    tactics.units.remove(&unit);
    tactics.civilian_origins.remove(&unit);
    tactics.free_promotions.remove(&unit);
    tactics.promotion_levels.remove(&unit);

    crate::religion::unit_removed(game, unit);
    crate::culture::unit_removed(game, unit);

    game.systems.civilization.generals.remove(&unit);
    game.systems.civilization.units.remove(&unit);
    game.systems.geography.unit_gifts.remove(&unit);
    game.systems.geography.fjord_visits.remove(&unit);
    game.systems.npc.units.remove(&unit);
    game.systems.npc.captives.remove(&unit);
    game.systems
        .ordinary_content
        .builder_charged_units
        .retain(|_, units| {
            units.remove(&unit);
            !units.is_empty()
        });
    // Authored cargo outside voluntary deletion is handled by the air checkpoint.
    game.systems.air.unpair_aircraft(unit);
    crate::espionage::unit_removed(game, unit);
    Some(owner)
}

fn unlink_unit_levies(game: &mut Game, unit: UnitId) {
    for levy in &mut game.systems.diplomacy.levies {
        levy.units.retain(|id| *id != unit);
    }
}

/// Apply one major's defeat during the stock end-of-match callback.
pub(crate) fn defeat_major_at_turn_limit(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    let player = game.players.get_mut(owner).unwrap();
    player.alive = false;
    for unit in player.units.clone() {
        remove_unit(rules, game, unit);
    }
    remove_unplaced_owner_units(game, owner, false);
    cede_defeated_major_occupations(game, owner);

    use crate::espionage::MissionState;
    let prisoners: Vec<_> = game
        .systems
        .espionage
        .spies
        .iter()
        .filter_map(|(&id, spy)| {
            matches!(spy.status, MissionState::Captured { captor } if captor == owner)
                .then_some((id, spy.owner))
        })
        .collect();
    for (spy, original_owner) in prisoners {
        let capital = game
            .players
            .get(original_owner)
            .filter(|player| player.alive)
            .and_then(|player| player.capital)
            .and_then(|id| game.cities.get(id));
        if let Some(capital) = capital {
            let plot = capital.plot;
            // The simulator retains the unit and its experience while the Spy is captive.
            crate::espionage::return_home(game, spy);
            game.units.get_mut(spy).unwrap().plot = plot;
        } else {
            remove_unit(rules, game, spy);
        }
    }
    clear_stock_wars(game, owner);
    game.systems
        .diplomacy
        .promises
        .retain(|promise| promise.by != owner && promise.to != owner);
}

fn cede_defeated_major_occupations(game: &mut Game, owner: PlayerId) {
    let occupations: Vec<_> = game
        .players
        .iter()
        .filter(|(_, player)| player.alive && player.kind == PlayerKind::Major)
        .flat_map(|(_, player)| player.cities.iter().copied())
        .filter(|&id| {
            let city = game.cities.get(id).unwrap();
            city.occupied
                && crate::diplomacy::owner_before_occupation(game, id, city.founder) == owner
        })
        .collect();
    for city in occupations {
        crate::diplomacy::cede_stock_city(game, city);
    }
}

fn clear_stock_wars(game: &mut Game, owner: PlayerId) {
    for other in game.players.ids().filter(|&id| id != owner) {
        if let Some(relation) = game
            .diplomacy
            .relations
            .get_mut(&Diplomacy::key(owner, other))
        {
            relation.at_war = false;
        }
    }
}

/// Complete military defeat after the caller establishes that the player has lost.
pub(crate) fn eliminate_player(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let player = game.players.get_mut(owner).unwrap();
    let was_alive = player.alive;
    let units = player.units.clone();
    if stock {
        player.alive = false;
    }
    for unit in units {
        if !stock {
            remove_unit(rules, game, unit);
        } else if !game
            .units
            .detached_owner_units()
            .is_some_and(|ids| ids.contains(&unit))
        {
            remove_unit_with_delayed_owner_slot(rules, game, unit);
        }
    }
    remove_unplaced_owner_units(game, owner, stock);
    if stock {
        crate::culture::retire_defeated_stock_people(game, owner);
        crate::espionage::stock_player_defeated(rules, game, owner);
    }
    let player = game.players.get_mut(owner).unwrap();
    player.alive = false;
    if player.kind == crate::model::PlayerKind::Major {
        if was_alive && stock {
            crate::diplomacy::discard_quests_for_defeated_major(game, owner);
            cede_defeated_major_occupations(game, owner);
        }
        crate::congress::remove_emergency_sponsor(game, owner);
        crate::congress::remove_scored_discussion_member(game, owner);
        crate::culture::settle_authored_dominance(game);
    } else if player.kind == crate::model::PlayerKind::CityState {
        if was_alive && stock {
            crate::diplomacy::clear_defeated_stock_city_state(game, owner);
        }
        crate::resources::note_city_state_luxury_change(game, owner);
    }
    if was_alive {
        if stock {
            crate::diplomacy::advance_levies(rules, game);
            clear_stock_wars(game, owner);
        }
        crate::systems::retest_victory_after_player_change(game, owner);
    }
}

fn remove_unplaced_owner_units(game: &mut Game, owner: PlayerId, delayed: bool) {
    let ids: Vec<_> = game
        .units
        .ids_for_owner_in_slot_order(owner)
        .filter(|&id| game.units.unplaced(id).is_some())
        .collect();
    for id in ids {
        if game
            .units
            .remove_unplaced(id, delayed)
            .is_some_and(|unit| unit.kind == "spy")
        {
            crate::espionage::unit_removed(game, id);
        }
        game.systems.air.unpair_aircraft(id);
        unlink_unit_levies(game, id);
        game.systems.npc.free_city_defenders.remove(&id);
    }
}

pub(crate) enum UnitTransfer {
    /// Captures and conversions that consume the unit's current orders.
    Exhaust,
    /// Conversions that preserve the unit's current movement and attacks.
    Preserve,
    /// Temporary control preserves orders and sorts the receiving roster.
    Levy,
}

pub(crate) fn check_unit_transfer(
    game: &Game,
    id: UnitId,
    recipient: PlayerId,
    transfer: &UnitTransfer,
) -> Result<PlayerId, String> {
    let unit = game.units.get(id).ok_or("unknown unit")?;
    if unit.kind == "archaeologist" {
        return Err("exceptional archaeologist ownership transfer unsupported".into());
    }
    // An expiring levy can return units to a defeated city-state.
    if unit.owner == recipient
        || !game
            .players
            .get(recipient)
            .is_some_and(|player| player.alive || matches!(transfer, UnitTransfer::Levy))
    {
        return Err("invalid unit recipient".into());
    }
    if !game.players.contains(unit.owner) {
        return Err("missing previous owner".into());
    }
    Ok(unit.owner)
}

pub(crate) fn transfer_unit(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
    recipient: PlayerId,
    transfer: UnitTransfer,
) -> Result<(), String> {
    let old_owner = check_unit_transfer(game, unit, recipient, &transfer)?;
    let held = stock_held_unit_facts(rules, game, unit);
    crate::tactics::detach_unit(rules, game, unit);
    crate::tactics::set_zone_of_control_stop(game, unit, false);
    game.players
        .get_mut(old_owner)
        .unwrap()
        .units
        .retain(|id| *id != unit);
    let player = game.players.get_mut(recipient).unwrap();
    player.units.push(unit);
    if matches!(transfer, UnitTransfer::Levy) {
        player.units.sort();
    }
    if player.kind != PlayerKind::Barbarian {
        game.systems.npc.units.remove(&unit);
        game.systems.npc.captives.remove(&unit);
    }
    game.systems.npc.free_city_defenders.remove(&unit);
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let stock_registration = stock
        && !game
            .units
            .detached_owner_units()
            .is_some_and(|units| units.contains(&unit));
    // The transferred unit registers at single rank, then restores its formation.
    let restore_rank = if stock_registration {
        game.systems.tactics.units.get_mut(&unit).and_then(|state| {
            (state.formation > 1).then(|| std::mem::replace(&mut state.formation, 1))
        })
    } else {
        None
    };
    let state = game.units.transfer_owner(unit, recipient, held).unwrap();
    state.standing_order = StandingOrder::None;
    if matches!(transfer, UnitTransfer::Exhaust) {
        state.mark_activity();
        state.movement = crate::MovementPoints::ZERO;
        state.attacks_remaining = 0;
        state.fortified = false;
        state.fortified_turns = 0;
    }
    let registered_kind = stock_registration.then(|| state.kind.clone());
    if stock {
        // Resolve the source loss before recipient registration callbacks run.
        crate::engine::defeat::settle_stock_after_unit_loss(rules, game, old_owner);
    }
    if let Some(kind) = registered_kind {
        crate::research_boosts::unit_registered(rules, game, recipient, &kind);
        if let Some(rank) = restore_rank {
            crate::tactics::set_formation(rules, game, unit, rank);
        }
    }
    crate::trade::unit_removed(game, unit);
    crate::research_boosts::mark(game, recipient, crate::research_boosts::Source::Units);
    Ok(())
}

/// Register the city and its initial territory. The founder creates its center
/// and assigns founding effects once the physical site is ready.
pub(crate) fn insert_city(game: &mut Game, city: City) -> CityId {
    let owner = city.owner;
    let id = game.cities.insert(city);
    if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        crate::canals::rebuild_city_access(game, id);
    }
    gain_city(game, owner, id);
    claim_territory(game, id, owner);
    id
}

/// Membership stays with its city when ordinary plots are reassigned nearby.
pub(crate) fn plot_anchors_city(game: &Game, plot: PlotId, tile: &Plot) -> bool {
    tile.city.is_some()
        || tile.district.is_some()
        || tile.wonder.is_some()
        || crate::production::wonder_site_reserved(game, plot)
        || crate::culture::protected_plot(game, plot)
        || tile.improvement.as_ref().is_some_and(|improvement| {
            matches!(
                improvement.kind.as_str(),
                "golf_course" | "ice_hockey_rink" | "open_air_museum" | "industry" | "corporation"
            )
        })
}

/// Move the validated founding plots out of all earlier city memberships
/// before registering the new city's territory. The caller reassigns donors'
/// citizens after placing the City Center.
pub(crate) fn insert_founded_city(game: &mut Game, city: City) -> (CityId, Vec<CityId>) {
    let mut donors = Vec::new();
    for (id, existing) in game.cities.iter_mut() {
        let previous_size = existing.territory.len();
        for plot in &city.territory {
            existing.territory.remove(plot);
        }
        if existing.territory.len() != previous_size {
            donors.push(id);
        }
    }
    (insert_city(game, city), donors)
}

/// Move one founding claim out of every preceding city's territory.
pub(crate) fn take_founding_plot(
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    donors: &mut BTreeSet<CityId>,
) {
    for (id, existing) in game.cities.iter_mut() {
        if id != city && existing.territory.remove(&plot) {
            donors.insert(id);
        }
    }
}

pub(crate) fn transfer_city(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    recipient: PlayerId,
) -> Result<(), String> {
    CityTransfer::prepare(rules, game, city, recipient)?.apply(rules, game);
    Ok(())
}

/// A checked ownership change with its infrastructure normalization ready to apply.
pub(crate) struct CityTransfer {
    city: CityId,
    old_owner: PlayerId,
    recipient: PlayerId,
    revive_recipient: bool,
    normalization: crate::captured_infrastructure::Plan,
}

pub(crate) fn free_cities_player() -> Player {
    Player {
        name: "Free Cities".into(),
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Player::default()
    }
}

/// A checked transfer into the first living Free Cities faction. Matches with
/// no active faction can revive an existing one or create it on the transfer.
pub(crate) struct FreeCityTransfer {
    city: CityId,
    old_owner: PlayerId,
    existing: Option<PlayerId>,
    normalization: crate::captured_infrastructure::Plan,
}

impl FreeCityTransfer {
    pub(crate) fn prepare(rules: &Ruleset, game: &Game, city: CityId) -> Result<Self, String> {
        let old_owner = game.cities.get(city).ok_or("unknown city")?.owner;
        let existing = free_cities_recipient(game);
        let fallback = free_cities_player();
        let normalization = crate::captured_infrastructure::prepare_for_player(
            rules,
            game,
            city,
            existing.map_or(&fallback, |(_, player)| player),
        )?;
        Ok(Self {
            city,
            old_owner,
            existing: existing.map(|(id, _)| id),
            normalization,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) {
        self.apply_with_pre_transfer(rules, game, |_, _| {});
    }

    pub(crate) fn apply_with_pre_transfer(
        self,
        rules: &Ruleset,
        game: &mut Game,
        before_transfer: impl FnOnce(&mut Game, PlayerId),
    ) {
        let recipient = self
            .existing
            .unwrap_or_else(|| game.players.insert(free_cities_player()));
        crate::diplomacy::first_impressions::bind_free_cities(game, recipient);
        before_transfer(game, recipient);
        CityTransfer {
            city: self.city,
            old_owner: self.old_owner,
            recipient,
            revive_recipient: true,
            normalization: self.normalization,
        }
        .apply(rules, game);
    }
}

pub(crate) fn free_cities_recipient(game: &Game) -> Option<(PlayerId, &Player)> {
    game.players
        .iter()
        .filter(|(_, player)| player.kind == PlayerKind::FreeCities)
        .min_by_key(|(id, player)| (!player.alive, *id))
}

impl CityTransfer {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        recipient: PlayerId,
    ) -> Result<Self, String> {
        let old_owner = game.cities.get(city).ok_or("unknown city")?.owner;
        if !game.players.get(recipient).is_some_and(|p| p.alive) {
            return Err("recipient must be alive".into());
        }
        if old_owner == recipient {
            return Err("city already owned".into());
        }
        Self::prepare_change(rules, game, city, old_owner, recipient, false)
    }

    /// Stored Free City pressure can award title to a defeated major.
    pub(crate) fn prepare_loyalty_accession(
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        recipient: PlayerId,
    ) -> Result<Self, String> {
        let old_owner = game.cities.get(city).ok_or("unknown city")?.owner;
        if !game
            .players
            .get(old_owner)
            .is_some_and(|p| p.kind == PlayerKind::FreeCities)
            || !game
                .players
                .get(recipient)
                .is_some_and(|p| p.kind == PlayerKind::Major)
        {
            return Err("Free City accession requires a Free City and a major recipient".into());
        }
        Self::prepare_change(rules, game, city, old_owner, recipient, false)
    }

    /// A historical founder can regain a city after military elimination.
    pub(crate) fn prepare_liberation(
        rules: &Ruleset,
        game: &Game,
        city: CityId,
    ) -> Result<Self, String> {
        let state = game.cities.get(city).ok_or("unknown city")?;
        if state.founder == state.owner || !game.players.contains(state.founder) {
            return Err("city disposition unavailable".into());
        }
        Self::prepare_change(rules, game, city, state.owner, state.founder, true)
    }

    fn prepare_change(
        rules: &Ruleset,
        game: &Game,
        city: CityId,
        old_owner: PlayerId,
        recipient: PlayerId,
        revive_recipient: bool,
    ) -> Result<Self, String> {
        if !game.players.contains(old_owner) {
            return Err("missing previous owner".into());
        }
        let normalization = crate::captured_infrastructure::prepare(rules, game, city, recipient)?;
        Ok(Self {
            city,
            old_owner,
            recipient,
            revive_recipient,
            normalization,
        })
    }

    pub(crate) fn recipient(&self) -> PlayerId {
        self.recipient
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) {
        self.apply_transfer(rules, game, None, &mut Vec::new());
    }

    pub(crate) fn apply_military_capture(
        self,
        rules: &Ruleset,
        game: &mut Game,
        population: u32,
        events: &mut Vec<String>,
    ) {
        self.apply_transfer(rules, game, Some(population), events);
    }

    fn apply_transfer(
        self,
        rules: &Ruleset,
        game: &mut Game,
        conquest_population: Option<u32>,
        events: &mut Vec<String>,
    ) {
        let Self {
            city,
            old_owner,
            recipient,
            revive_recipient,
            normalization,
        } = self;
        let stock = rules.id == crate::content::STOCK_RULESET_ID;
        if stock && old_owner != recipient {
            crate::npc::city_state_assault_knowledge::forget_city(game, city);
        }
        if stock
            && old_owner != recipient
            && game.players.get(old_owner).unwrap().kind == PlayerKind::FreeCities
        {
            crate::npc::free_cities::remove_city(game, city);
            retire_free_city_defenders(rules, game, old_owner, city);
        }
        let luxury_loss = crate::resources::prepare_city_luxury_loss(rules, game, city);
        let mut stock_religion = stock.then(|| {
            crate::religion::prepare_stock_transfer_religion(rules, game, city, recipient)
        });
        // The old City Center still counts for its original holder during a transfer.
        crate::systems::retest_domination_after_city_change(game);
        let revived = if revive_recipient {
            let player = game.players.get_mut(recipient).unwrap();
            let revived = !player.alive;
            player.alive = true;
            if revived {
                let kind = player.kind;
                if stock && matches!(kind, PlayerKind::Major | PlayerKind::CityState) {
                    game.flow.revived_players.insert(recipient);
                }
                if kind == PlayerKind::Major {
                    crate::culture::settle_authored_dominance(game);
                }
            }
            revived
        } else {
            false
        };
        let authored_air_bases =
            (!stock).then(|| crate::air::city_transfer_bases(rules, game, city));
        let transfers_free_power_wonder =
            crate::environment::city_has_free_power_wonder(rules, game, city);
        let previous_slots = [old_owner, recipient].map(|actor| {
            (
                actor,
                crate::ordinary_content::policy_slots(rules, game, actor).ok(),
            )
        });
        let previous_districts = stock.then(|| {
            crate::culture::stock_city_center_replaced(game, city);
            game.release_city_district_slots(city)
        });
        let stock_air_bases = previous_districts
            .as_deref()
            .and_then(|districts| crate::air::StockTransferAirBases::save(game, city, districts));
        let spy_positions = stock.then(|| crate::espionage::stock_stationed_spy_positions(game));
        crate::production::owner_changed(rules, game, city);
        crate::npc::city_state_improvements::remove_city(game, city);
        let building_keys = crate::captured_infrastructure::apply(rules, game, normalization);
        let improvements = if stock {
            remove_stock_city_improvements(rules, game, city, old_owner)
        } else {
            Vec::new()
        };

        // Recall Traders while their former home and the previous owner still exist.
        crate::trade::city_owner_changed(game, city);
        crate::diplomacy::preserve_stock_grievance_occupations(game);
        lose_city(game, old_owner, city);
        if let Some(air_bases) = stock_air_bases {
            air_bases.evacuate(rules, game, &improvements);
        }
        clear_governors(game, city);
        if stock {
            let previous_owner = game.players.get(old_owner).unwrap();
            if previous_owner.alive
                && previous_owner.kind == PlayerKind::CityState
                && previous_owner.cities.is_empty()
                && crate::systems::has_ever_owned_city(previous_owner)
            {
                eliminate_player(rules, game, old_owner);
            }
            // The recipient's City Center refresh precedes restoration of inherited districts.
            crate::district_pricing::refresh(rules, game, recipient);
        }
        if let Some(religion) = &mut stock_religion {
            religion.begin_placement(game, city);
        }
        gain_city(game, recipient, city);
        crate::ordinary_content::move_city_policy_slot_grants(
            rules,
            game,
            city,
            old_owner,
            Some(recipient),
        );

        let state = game.cities.get_mut(city).unwrap();
        state.owner = recipient;
        if stock {
            state.occupied = false;
            state.owner_before_occupation = Some(recipient);
            state.capture_grievance_penalties = Some(Default::default());
        }
        state.food = Default::default();
        state.power = Default::default();
        crate::space_race::clear_captured_project_effects(rules, state);
        state.liberator = None;
        state.governor = None;
        state.worked_plots.clear();
        state.workforce = None;
        crate::diplomacy::refresh_stock_grievance_occupation(game, old_owner, recipient);
        crate::capital::city_gained(game, recipient, city);
        let mut donors = BTreeSet::new();
        if stock {
            let population = stock_transfer_placement_population(game, city, recipient);
            game.cities.get_mut(city).unwrap().population = population;
            crate::religion::on_population_changed(game, city, 0);
            crate::research_boosts::city_population_changed(rules, game, city);
            crate::canals::rebuild_city_access(game, city);
            claim_stock_transfer_territory(rules, game, city, recipient, &mut donors, events);
            if let Some(districts) = previous_districts {
                game.restore_city_district_slots(city, districts);
            }
            crate::canals::restore_transferred_city_canals(rules, game, city);
            for (plot, improvement) in improvements {
                if improvement_ownership::allowed_after_transfer(
                    rules,
                    game,
                    recipient,
                    &improvement.kind,
                ) {
                    improvement_ownership::recreate_transferred(
                        rules,
                        game,
                        plot,
                        recipient,
                        improvement,
                        improvement_ownership::Recreation::CityTransfer,
                    );
                }
            }
            crate::espionage::stock_city_transferred(rules, game, city, spy_positions.unwrap());
        }
        crate::systems::retest_domination_after_city_change(game);
        if let Some(religion) = stock_religion {
            crate::geography::record_city_home_continent(game, city);
            religion.restore(game, city, conquest_population);
            // Restoration dispatches again even when it leaves the placed population unchanged.
            crate::research_boosts::city_population_changed(rules, game, city);
        }
        crate::culture::normalize_captured_works(game, city, recipient, &building_keys);
        if !stock {
            claim_territory(game, city, recipient);
            remove_ineligible_authored_improvements(rules, game, city, recipient);
        }
        if transfers_free_power_wonder {
            crate::environment::refresh_owner_free_power(rules, game, old_owner);
            crate::environment::refresh_owner_free_power(rules, game, recipient);
        } else {
            crate::environment::refresh_city_free_power(rules, game, city);
        }
        if let Some(air_bases) = authored_air_bases {
            crate::air::evacuate_transferred_bases(rules, game, air_bases);
        }
        clear_ownership_decisions(game, city);
        crate::diplomacy::change_loyalty(rules, game, city, 0);
        crate::diplomacy::settle_wonder_loyalty(rules, game, city);
        crate::culture::retire_city_archaeologists(rules, game, city);
        crate::espionage::reconcile(rules, game);
        for (actor, slots) in previous_slots {
            crate::government::slots_changed(rules, game, actor, slots, false);
        }
        if !stock {
            crate::district_pricing::refresh(rules, game, old_owner);
            crate::district_pricing::refresh(rules, game, recipient);
        }
        crate::resources::reconcile_luxuries_after_city_loss(rules, game, luxury_loss);
        for donor in donors {
            crate::environment::refresh_city_free_power(rules, game, donor);
            crate::city_economy::assign_citizens(rules, game, donor);
        }
        if crate::city_economy::uses_stored_workforce(rules) {
            crate::city_economy::assign_citizens(rules, game, city);
        }
        if revived {
            crate::systems::retest_victory_after_player_change(game, recipient);
        }
    }
}

fn retire_free_city_defenders(rules: &Ruleset, game: &mut Game, owner: PlayerId, city: CityId) {
    let associations = &game.systems.npc.free_city_defenders;
    let defenders: Vec<_> = game
        .units
        .ids_for_owner_in_slot_order(owner)
        .filter(|unit| associations.get(unit) == Some(&city))
        .collect();
    for unit in defenders {
        remove_unit_with_delayed_owner_slot(rules, game, unit);
    }
}

fn stock_transfer_placement_population(game: &Game, city: CityId, recipient: PlayerId) -> u32 {
    let player = game.players.get(recipient).unwrap();
    let plot = game.cities.get(city).unwrap().plot;
    let population = game
        .world
        .start_era
        .city(player.cities.len() == 1)
        .population;
    population + crate::founding::hic_sunt_dracones_population_bonus(game, recipient, plot)
}

/// The transfer first saves improvements owned by the former city owner.
/// Destruction of the former city removes the improvements left on its plots.
fn remove_stock_city_improvements(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    owner: PlayerId,
) -> Vec<(PlotId, Improvement)> {
    let plots: Vec<_> = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .rev()
        .copied()
        .collect();
    let mut saved = Vec::new();
    for &plot in &plots {
        if game.improvement_owner(plot) == Some(owner)
            && let Some(improvement) =
                improvement_ownership::remove_with_callbacks(rules, game, plot)
        {
            saved.push((plot, improvement));
        }
    }
    remove_city_plot_improvements(rules, game, &plots);
    saved
}

fn remove_city_plot_improvements(rules: &Ruleset, game: &mut Game, plots: &[PlotId]) {
    for &plot in plots {
        improvement_ownership::remove_with_callbacks(rules, game, plot);
    }
}

fn remove_ineligible_authored_improvements(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    recipient: PlayerId,
) {
    let player = game.players.get(recipient).unwrap();
    let remove: Vec<_> = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .filter(|&plot| {
            game.board
                .get(plot)
                .and_then(|tile| tile.improvement.as_ref())
                .and_then(|improvement| rules.improvements.get(improvement.kind.as_str()))
                .and_then(|definition| definition.owner_change.as_ref())
                .is_some_and(|rule| {
                    rule.remove_for_free_cities && player.kind == PlayerKind::FreeCities
                        || rule.remove_for_trait.is_some_and(|ability| {
                            crate::civilization::traits::has(rules, player, ability)
                        })
                })
        })
        .collect();
    for plot in remove {
        game.remove_improvement(plot);
    }
}

fn claim_stock_transfer_territory(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    recipient: PlayerId,
    donors: &mut BTreeSet<CityId>,
    events: &mut Vec<String>,
) {
    let state = game.cities.get_mut(city).unwrap();
    let center = state.plot;
    let inherited = std::mem::replace(&mut state.territory, BTreeSet::from([center]));
    let districts = std::mem::take(&mut state.districts);
    state
        .districts
        .extend(game.board.get(center).unwrap().district);

    // Placement sees the former city's land without its ownership or district
    // and wonder sites. Keep the infrastructure for restoration afterward.
    let mut sites = Vec::new();
    for &plot in inherited.iter().rev().filter(|&&plot| plot != center) {
        let tile = game.board.get_mut(plot).unwrap();
        let district = tile.district.take();
        let wonder = tile.wonder.take();
        let wonder_site = game.world.wonder_sites.remove(&plot);
        if district.is_some() || wonder.is_some() || wonder_site.is_some() {
            sites.push((plot, district, wonder, wonder_site));
        }
        set_plot_owner(game, plot, None);
    }

    set_plot_owner(game, center, Some(recipient));
    crate::founding::claim_stock_territory(rules, game, city, donors, events);

    for &plot in inherited.iter().rev() {
        if game.cities.get_mut(city).unwrap().territory.insert(plot) {
            set_plot_owner(game, plot, Some(recipient));
        }
    }
    game.cities.get_mut(city).unwrap().districts = districts;
    for (plot, district, wonder, wonder_site) in sites {
        let tile = game.board.get_mut(plot).unwrap();
        tile.district = district;
        tile.wonder = wonder;
        if let Some(site) = wonder_site {
            game.world.wonder_sites.insert(plot, site);
        }
        crate::research_boosts::plot_changed(game, plot);
    }
}

#[cfg(test)]
pub(crate) fn raze_city(rules: &Ruleset, game: &mut Game, city: CityId) -> Result<(), String> {
    let plan = prepare_city_raze(game, city)?;
    apply_city_raze(rules, game, plan);
    Ok(())
}

pub(crate) struct CityRaze {
    city: CityId,
    owner: PlayerId,
}

pub(crate) fn prepare_city_raze(game: &Game, city: CityId) -> Result<CityRaze, String> {
    let plan = prepare_city_removal(game, city)?;
    if crate::capital::is_protected(game, city) {
        return Err("original capital cannot be razed".into());
    }
    Ok(plan)
}

pub(crate) fn city_protected_from_nonmajor(game: &Game, city: CityId, attacker: PlayerId) -> bool {
    let state = game.cities.get(city).expect("validated City Center");
    let major_original_capital = game.players.get(state.founder).is_some_and(|founder| {
        founder.kind == PlayerKind::Major
            && founder
                .capital_identity
                .is_some_and(|capital| capital.domination_city == city)
    });
    let previous_owner = crate::diplomacy::owner_before_occupation(game, city, state.founder);
    major_original_capital
        || [state.founder, previous_owner]
            .into_iter()
            .any(|historical_owner| {
                attacker == historical_owner
                    || (state.owner != historical_owner
                        && crate::diplomacy::alliance(game, state.owner, historical_owner)
                            .is_some())
            })
}

pub(crate) fn prepare_combat_city_destruction(
    game: &Game,
    city: CityId,
    attacker: PlayerId,
) -> Result<Option<CityRaze>, String> {
    let removal = prepare_city_removal(game, city)?;
    Ok((!city_protected_from_nonmajor(game, city, attacker)).then_some(removal))
}

fn prepare_city_removal(game: &Game, city: CityId) -> Result<CityRaze, String> {
    let owner = game.cities.get(city).ok_or("unknown city")?.owner;
    if !game.players.contains(owner) {
        return Err("missing previous owner".into());
    }
    Ok(CityRaze { city, owner })
}

pub(crate) fn destroy_city_in_combat(rules: &Ruleset, game: &mut Game, plan: CityRaze) {
    let owner = plan.owner;
    apply_city_raze(rules, game, plan);
    let defender = game.players.get(owner).unwrap();
    if defender.alive
        && matches!(defender.kind, PlayerKind::Major | PlayerKind::CityState)
        && defender.cities.is_empty()
    {
        eliminate_player(rules, game, owner);
    }
}

/// Remove the city and release its territory. Fog-of-war observations remain
/// historical until the observing player sees those plots.
pub(crate) fn apply_city_raze(rules: &Ruleset, game: &mut Game, plan: CityRaze) {
    let CityRaze { city, owner } = plan;
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    if stock {
        crate::npc::city_state_assault_knowledge::forget_city(game, city);
    }
    let luxury_loss = crate::resources::prepare_city_luxury_loss(rules, game, city);
    if stock {
        let bases = crate::air::city_transfer_bases(rules, game, city);
        crate::air::evacuate_destroyed_stock_bases(rules, game, &bases);
    }
    let previous_slots = crate::ordinary_content::policy_slots(rules, game, owner).ok();
    crate::production::retire_active(rules, game, city);
    crate::npc::city_state_improvements::remove_city(game, city);
    if stock {
        game.release_city_district_slots(city);
    }
    lose_city(game, owner, city);
    crate::trade::city_removed(game, city);
    crate::culture::retire_city_archaeologists(rules, game, city);
    crate::culture::on_city_removed(game, city);

    let sites: Vec<_> = game
        .world
        .wonder_sites
        .iter()
        .filter(|(_, site)| site.city == city)
        .map(|(plot, _)| *plot)
        .collect();
    for plot in sites {
        crate::bridges::before_removal(rules, game, plot);
        crate::production::wonder_site_removed(rules, game, plot);
    }
    // Legacy and authored cities can have completed Wonders without a typed site.
    crate::ordinary_content::move_city_policy_slot_grants(rules, game, city, owner, None);
    let districts = game.cities.get(city).unwrap().districts.clone();
    for district in districts {
        remove_district(rules, game, district);
    }
    // Direct destruction skips the transfer notification and leaves the units alive.
    crate::npc::free_cities::remove_city(game, city);
    let state = game.cities.remove(city).unwrap();
    game.systems
        .npc
        .free_city_defenders
        .retain(|_, home| *home != city);
    crate::systems::retest_domination_after_city_change(game);
    let mut territory: Vec<_> = state.territory.into_iter().collect();
    if stock {
        // Stock removes improvements before releasing land, both in descending plot order.
        territory.reverse();
        remove_city_plot_improvements(rules, game, &territory);
    }
    for plot in territory {
        if game
            .board
            .get(plot)
            .is_some_and(|tile| tile.owner == Some(owner))
        {
            set_plot_owner(game, plot, None);
        }
        if let Some(tile) = game.board.get_mut(plot) {
            if tile.city == Some(city) {
                tile.city = None;
            }
            if tile.district.is_some_and(|d| state.districts.contains(&d)) {
                tile.district = None;
            }
            tile.wonder = None;
        }
    }

    clear_governors(game, city);
    let removes_free_power_wonder =
        crate::environment::city_has_free_power_wonder(rules, game, city);
    game.world.wonders.retain(|_, id| *id != city);
    game.world
        .pillaged_wonders
        .retain(|kind| game.world.wonders.contains_key(kind));
    if removes_free_power_wonder {
        crate::environment::refresh_owner_free_power(rules, game, owner);
    }
    for (_, religion) in game.world.religions.iter_mut() {
        if religion.holy_city == Some(city) {
            religion.holy_city = None;
        }
    }
    clear_ownership_decisions(game, city);
    game.systems
        .diplomacy
        .fez_converted
        .retain(|(_, id)| *id != city);
    game.systems.tactics.city_attacks.remove(&city);
    game.systems.tactics.city_attack_counts.remove(&city);
    game.systems.city_economy.cities.remove(&city);
    game.systems.geography.pamukkale_amenities.remove(&city);
    game.systems.culture.people_effects.cities.remove(&city);
    game.systems
        .culture
        .corporations
        .pending_products
        .remove(&city);

    let religion = &mut game.systems.religion;
    religion.converted.retain(|(_, id)| *id != city);
    religion.dar_e_mehr_since.remove(&city);
    religion.surviving_dar_e_mehr.remove(&city);
    religion.population.remove(&city);
    religion.last_majority.remove(&city);
    religion.secular_pressure.remove(&city);
    religion.fractional_pressure.remove(&city);
    religion.indulgence_cities.retain(|(_, id)| *id != city);

    crate::espionage::reconcile(rules, game);
    let _ = crate::air::reconcile(rules, game);
    crate::government::slots_changed(rules, game, owner, previous_slots, false);
    if !stock {
        crate::district_pricing::refresh(rules, game, owner);
    }
    crate::resources::reconcile_luxuries_after_city_loss(rules, game, luxury_loss);
}

fn gain_city(game: &mut Game, owner: PlayerId, city: CityId) {
    let player = game.players.get_mut(owner).unwrap();
    if let Some(slot) = player.free_city_slots.pop() {
        let earlier_gaps = player
            .free_city_slots
            .iter()
            .filter(|&&gap| gap < slot)
            .count();
        player.cities.insert(slot as usize - earlier_gaps, city);
    } else {
        player.cities.push(city);
    }
    use crate::research_boosts::{Source, mark};
    for source in [
        Source::Population,
        Source::Buildings,
        Source::Districts,
        Source::Parks,
        Source::ThemedBuilding,
    ] {
        mark(game, owner, source);
    }
}

pub(crate) fn occupied_city_slots(player: &Player) -> impl Iterator<Item = (u32, CityId)> {
    (0..)
        .filter(|slot| !player.free_city_slots.contains(slot))
        .zip(player.cities.iter().copied())
}

fn lose_city(game: &mut Game, owner: PlayerId, city: CityId) {
    crate::resources::remove_city_luxury_awards(game, owner, city);
    game.systems.diplomacy.weariness_city_losses.remove(&city);
    let player = game.players.get_mut(owner).unwrap();
    let occupied = occupied_city_slots(player)
        .enumerate()
        .find(|&(_, (_, id))| id == city);
    if let Some((index, (slot, _))) = occupied {
        player.cities.remove(index);
        player.free_city_slots.push(slot);
    }
    crate::diplomacy::on_citystate_city_lost(game, owner);
    crate::capital::city_lost(game, owner, city);
}

/// Set plot ownership without changing city territory membership. All callers
/// retain their own claim/transfer rules; contextual unit grants follow the tile.
pub(crate) fn set_plot_owner(game: &mut Game, plot: PlotId, owner: Option<PlayerId>) {
    let previous = game.board.get(plot).expect("valid ownership plot").owner;
    if previous == owner {
        return;
    }
    if game.world.wonder_sites.get(&plot).is_some_and(|site| {
        game.cities
            .get(site.city)
            .is_none_or(|c| Some(c.owner) != owner)
    }) {
        crate::production::placed_wonder_site_removed(game, plot);
    }
    game.preserve_improvement_owner(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = owner;
    if game.ruleset_id == crate::content::STOCK_RULESET_ID
        && let Some(city) = tile.city
        && game.cities.get(city).is_some_and(|city| city.plot == plot)
    {
        crate::canals::rebuild_city_access(game, city);
    }
    crate::resources::note_luxury_plot_change(game, plot);
    crate::research_boosts::plot_changed(game, plot);
    crate::congress::emergency_plot_owner_changed(game, plot, previous);
}
fn claim_territory(game: &mut Game, city: CityId, owner: PlayerId) {
    let plots: Vec<_> = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .collect();
    for plot in plots {
        set_plot_owner(game, plot, Some(owner));
    }
}

fn clear_governors(game: &mut Game, city: CityId) {
    for (_, player) in game.players.iter_mut() {
        for governor in &mut player.governors {
            governor.established_departures.remove(&city);
            if let Some(establishment) = &mut governor.stock_establishment {
                establishment.tenure.remove(&city);
            }
            if governor.city == Some(city) {
                governor.city = None;
                governor.established_turn = 0;
            }
        }
    }
}

fn clear_ownership_decisions(game: &mut Game, city: CityId) {
    game.systems.pending_captures.remove(&city);
    let diplomacy = &mut game.systems.diplomacy;
    diplomacy.occupations.remove(&city);
    diplomacy.defections.remove(&city);
    diplomacy.defection_rejections.remove(&city);
    diplomacy.free_city_pressure_units.remove(&city);
}

/// Destroy one physical district and its site-owned state. No completion rewards.
pub(crate) fn remove_district(rules: &Ruleset, game: &mut Game, id: DistrictId) {
    let Some(district) = game.remove_district(id) else {
        return;
    };
    crate::ordinary_content::plaza_buildings_destroyed(rules, game, &district);
    crate::culture::on_district_removed(game, &district);
    crate::production::district_removed(rules, game, id, &district);
    if let Some(city) = game.cities.get_mut(district.city) {
        city.districts.retain(|d| *d != id);
    }
    if let Some(plot) = game.board.get_mut(district.plot)
        && plot.district == Some(id)
    {
        plot.district = None;
    }
    crate::resources::note_luxury_plot_change(game, district.plot);
    game.systems.environment.reactor_age.remove(&id);
    game.systems.culture.people_effects.districts.remove(&id);
    if let Some(state) = game.systems.city_economy.cities.get_mut(&district.city) {
        state.specialists.remove(&id);
    }
    crate::environment::refresh_city_free_power(rules, game, district.city);
    crate::fortifications::reconcile_recovery(rules, game, district.city);
    crate::espionage::reconcile(rules, game);
    if crate::city_economy::uses_stored_workforce(rules)
        && game
            .cities
            .get(district.city)
            .is_some_and(|city| city.workforce.is_some())
    {
        crate::city_economy::assign_citizens(rules, game, district.city);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        environment::{Age, Dedication, PlayerEra},
        geography::ContinentId,
        setup::{GameConfig, StartEra, new_game},
    };

    #[test]
    fn stock_defeat_counts_unplaced_units_until_their_destruction() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let owner = PlayerId(0);
        let original_owner = PlayerId(1);
        let source = Unit {
            hp: 67,
            experience: 7,
            ..Default::default()
        };
        let progress =
            UnitUpgradeProgress::from_unit(&source, 0, "man_at_arms", &rules.units["man_at_arms"]);
        let unplaced = insert_unplaced_unit(&mut game, owner, &"man_at_arms".into());
        game.units.unplaced_mut(unplaced).unwrap().upgrade = Some(progress);
        game.units.restore_original_owner(unplaced, original_owner);
        assert_eq!(game.units.original_owner(unplaced), Some(original_owner));
        let saved = serde_json::to_string(&game.units).unwrap();
        game.units = serde_json::from_str(&saved).unwrap();
        assert_eq!(game.units.original_owner(unplaced), Some(original_owner));
        let placed = game.players.get(owner).unwrap().units.clone();
        assert!(!placed.is_empty());
        for unit in placed {
            assert!(!destroy_unit_with_delayed_owner_slot(
                &rules, &mut game, unit
            ));
        }
        assert!(game.players.get(owner).unwrap().alive);

        assert!(destroy_unit_with_delayed_owner_slot(
            &rules, &mut game, unplaced
        ));
        assert!(!game.players.get(owner).unwrap().alive);
        assert!(game.units.unplaced(unplaced).is_none());
        assert_eq!(game.units.original_owner(unplaced), None);
        assert!(game.units.owner_roster(owner).any(|(id, slot)| {
            id == unplaced
                && matches!(slot, OwnerRosterUnit::Unplaced(unit, true) if unit
                    .upgrade.as_ref().is_some_and(|progress| progress.hp == 67)
                    && unit.original_owner == Some(original_owner))
        }));
        let mut close = game.units.begin_owner_unit_close(owner);
        assert_eq!(close.next_live(&game.units), None);
        close.finish(&mut game.units);
        assert_eq!(game.units.owner_roster_count(owner), 0);
        assert!(!destroy_unit_with_delayed_owner_slot(
            &rules, &mut game, unplaced
        ));
    }

    #[test]
    fn stock_military_transfer_holds_unplaced_units_before_dispatching_capture() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 1,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        let recipient = PlayerId(0);
        let owner = PlayerId(2);
        let plot = game
            .board
            .ids()
            .find(|&id| {
                game.board
                    .get(id)
                    .is_some_and(crate::query::is_passable_land)
            })
            .unwrap();
        let city = insert_city(
            &mut game,
            City {
                owner,
                founder: owner,
                plot,
                population: 1,
                territory: [plot].into(),
                ..Default::default()
            },
        );
        game.board.get_mut(plot).unwrap().city = Some(city);
        let unplaced = insert_unplaced_unit(&mut game, owner, &"settler".into());
        crate::diplomacy::grant_envoys(&rules, &mut game, recipient, owner, 3);
        assert_eq!(crate::diplomacy::suzerain(&game, owner), Some(recipient));

        CityTransfer::prepare(&rules, &game, city, recipient)
            .unwrap()
            .apply_military_capture(&rules, &mut game, 1, &mut Vec::new());

        assert!(!game.players.get(owner).unwrap().alive);
        assert!(game.units.unplaced(unplaced).is_none());
        assert!(game.units.owner_roster(owner).any(|(id, unit)| {
            id == unplaced && matches!(unit, OwnerRosterUnit::Unplaced(_, true))
        }));
        assert_eq!(crate::diplomacy::suzerain(&game, owner), None);
    }

    #[test]
    fn stock_free_city_transfer_and_destruction_handle_unplaced_defenders_differently() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let owner = free_cities_recipient(&game).unwrap().0;
        let recipient = PlayerId(0);
        let plot = game
            .board
            .ids()
            .find(|&plot| {
                game.board.get(plot).is_some_and(|tile| {
                    tile.owner.is_none() && crate::query::is_passable_land(tile)
                })
            })
            .unwrap();
        let city = insert_city(
            &mut game,
            City {
                owner,
                founder: recipient,
                plot,
                population: 1,
                territory: [plot].into(),
                ..Default::default()
            },
        );
        game.board.get_mut(plot).unwrap().city = Some(city);
        let defender = insert_unplaced_unit(&mut game, owner, &"warrior".into());
        let unrelated = insert_unplaced_unit(&mut game, owner, &"warrior".into());
        game.systems.npc.free_city_defenders.insert(defender, city);
        crate::npc::validate_state(&game).unwrap();

        let mut razed = game.clone();
        let removal = prepare_city_removal(&razed, city).unwrap();
        destroy_city_in_combat(&rules, &mut razed, removal);
        assert!(razed.units.unplaced(defender).is_some());
        assert!(razed.systems.npc.free_city_defenders.is_empty());

        transfer_city(&rules, &mut game, city, recipient).unwrap();

        assert!(game.units.unplaced(defender).is_none());
        assert!(game.units.owner_roster(owner).any(|(id, unit)| {
            id == defender && matches!(unit, OwnerRosterUnit::Unplaced(_, true))
        }));
        assert!(game.units.unplaced(unrelated).is_some());
        assert!(game.systems.npc.free_city_defenders.is_empty());
        game.systems.npc.free_city_defenders.insert(defender, city);
        assert_eq!(
            crate::npc::validate_state(&game),
            Err("invalid Free City defender association".into())
        );
        crate::npc::reconcile(&mut game);
        assert!(game.systems.npc.free_city_defenders.is_empty());
    }

    #[test]
    fn stock_first_replacement_city_uses_the_prior_city_home_continent_for_placement() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let [former, recipient] = [0, 1].map(PlayerId);
        let (home, overseas) = (ContinentId(50), ContinentId(51));
        let plot = game
            .board
            .ids()
            .find(|&plot| {
                game.board
                    .get(plot)
                    .is_some_and(crate::query::is_passable_land)
                    && crate::geography::natural_wonder_at(&game, plot).is_none()
            })
            .unwrap();
        let target = insert_city(
            &mut game,
            City {
                owner: former,
                founder: former,
                plot,
                population: 4,
                territory: [plot].into(),
                loyalty: 100,
                ..Default::default()
            },
        );
        game.board.get_mut(plot).unwrap().city = Some(target);
        game.world.start_era = StartEra::Renaissance;
        game.systems.geography.continents.insert(plot, overseas);
        game.systems
            .geography
            .continent_names
            .insert(home, "Previous home".into());
        game.systems
            .geography
            .continent_names
            .insert(overseas, "New home".into());
        game.systems
            .geography
            .city_home_continents
            .insert(recipient, Some(home));
        game.systems
            .geography
            .knowledge
            .entry(recipient)
            .or_default()
            .home_continent = Some(home);
        game.systems.environment.eras.insert(
            recipient,
            PlayerEra {
                age: Age::Golden,
                dedications: [Dedication::HicSuntDracones].into(),
                ..Default::default()
            },
        );

        let player = game.players.get_mut(recipient).unwrap();
        player.cities.push(target);
        assert_eq!(
            stock_transfer_placement_population(&game, target, recipient),
            10
        );
        game.systems
            .geography
            .city_home_continents
            .insert(recipient, None);
        assert_eq!(
            stock_transfer_placement_population(&game, target, recipient),
            7
        );
        game.systems
            .geography
            .city_home_continents
            .insert(recipient, Some(home));
        game.players.get_mut(recipient).unwrap().cities.clear();

        transfer_city(&rules, &mut game, target, recipient).unwrap();

        assert_eq!(game.cities.get(target).unwrap().population, 4);
        assert_eq!(
            crate::geography::city_home_continent(&game, recipient),
            Some(overseas)
        );
        assert_eq!(
            stock_transfer_placement_population(&game, target, recipient),
            7
        );
        assert_eq!(
            game.systems.geography.knowledge[&recipient].home_continent,
            Some(home)
        );
    }
}
