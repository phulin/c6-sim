use super::dominance::settle_stock_dominance;
use super::people::stock_submerged_coast;
use super::tourism::{
    TOURISM_REMAINDER_SCALE, accrue_precise_tourism_batch, eligible_rival, living_major,
    tourism_pressure,
};
use super::*;
use crate::content::STOCK_RULESET_ID;
use crate::model::DistrictKind;

/// Run the Culture turn hooks for standalone callers.
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    settle_stock_tourism(rules, game, actor);
    settle_great_people_conversion(rules, game, actor);
    settle_great_people_points(rules, game, actor);
    settle_end_turn(rules, game, actor);
    vec![]
}

pub(crate) fn settle_great_people_conversion(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let faith = unused_great_people_faith(rules, game, actor);
    if let Some(player) = game.players.get_mut(actor) {
        player.add_generated_faith(&rules.id, faith);
    }
}

pub(crate) fn unused_great_people_faith(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    game.systems
        .culture
        .people_effects
        .points_earned_since_activation
        .get(&actor)
        .into_iter()
        .flatten()
        .filter(|&(&class, _)| points_convert_to_faith(rules, game, actor, class))
        .fold(0i32, |faith, (_, &amount)| faith.saturating_add(amount))
}

pub(crate) fn settle_great_people_points(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    if !earns_great_people_points(game, actor) {
        return;
    }
    let mut points = great_people_points_per_turn(rules, game, actor);
    points.retain(|_, amount| *amount > 0);
    for (&class, &amount) in &points {
        credit_person_points(rules, game, actor, class, amount);
    }
    let earned = &mut game
        .systems
        .culture
        .people_effects
        .points_earned_since_activation;
    if points.is_empty() {
        earned.remove(&actor);
    } else {
        earned.insert(actor, points);
    }
}

pub(crate) fn settle_end_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    crate::culture::turn_upkeep(rules, game, actor);
    if rules.id != STOCK_RULESET_ID {
        settle_recurring_tourism(rules, game, actor);
    }
}

pub(crate) fn settle_stock_tourism(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    if rules.id == STOCK_RULESET_ID && living_major(game, actor) {
        settle_recurring_tourism(rules, game, actor);
        settle_stock_dominance(game, actor);
    }
}

fn settle_recurring_tourism(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let Some(p) = game
        .players
        .get(actor)
        .filter(|_| living_major(game, actor))
    else {
        return;
    };
    let stock = rules.id == STOCK_RULESET_ID;
    let sources = std::cell::OnceCell::new();
    let targets: Vec<_> = p
        .met
        .iter()
        .copied()
        .filter(|&target| {
            if stock {
                target != actor && living_major(game, target)
            } else {
                eligible_rival(game, actor, target)
            }
        })
        .map(|target| {
            let pressure = tourism_pressure(rules, game, actor, target, &sources, true);
            (target, pressure)
        })
        .collect();
    accrue_precise_tourism_batch(game, actor, targets);
}
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    site_history::materialize_at_round(rules, game);
    vec![]
}
pub fn validate_state(game: &Game) -> Vec<String> {
    let mut errors = validate_archaeologists(game);
    let culture = &game.systems.culture;
    let live_person = |index: u32| {
        culture
            .people
            .get(index as usize)
            .is_some_and(|person| person.charges > 0 && person.on_map().is_some())
    };
    if culture
        .people_effects
        .person_damage
        .iter()
        .any(|(&index, &damage)| !(1..100).contains(&damage) || !live_person(index))
    {
        errors.push("invalid standalone Great Person damage".into());
    }
    if culture
        .people_effects
        .person_recovery_blocked
        .iter()
        .any(|&index| !live_person(index))
    {
        errors.push("invalid standalone Great Person recovery state".into());
    }
    if culture
        .people_effects
        .person_waiting
        .keys()
        .any(|&index| !live_person(index))
    {
        errors.push("invalid standalone Great Person waiting activity".into());
    }
    let major = |id| {
        game.players
            .get(id)
            .is_some_and(|p| p.kind == PlayerKind::Major)
    };
    if game
        .systems
        .culture
        .people_effects
        .points_earned_since_activation
        .iter()
        .any(|(&actor, points)| {
            !major(actor) || points.is_empty() || points.values().any(|&amount| amount <= 0)
        })
    {
        errors.push("invalid Great Person earnings".into());
    }
    if game
        .systems
        .culture
        .cultural_dominance
        .iter()
        .any(|(&actor, rivals)| {
            !major(actor)
                || rivals.is_empty()
                || rivals.iter().any(|&rival| actor == rival || !major(rival))
        })
    {
        errors.push("invalid Cultural Dominance pair".into());
    }
    if game
        .systems
        .culture
        .visiting_tourists_by_origin
        .iter()
        .flatten()
        .any(|(&actor, origins)| {
            !major(actor)
                || origins.is_empty()
                || origins
                    .iter()
                    .any(|(&origin, &visits)| actor == origin || !major(origin) || visits <= 0)
        })
    {
        errors.push("invalid settled Visiting Tourist pair".into());
    }
    if culture
        .remaining_domestic_tourists
        .keys()
        .any(|&origin| !game.players.contains(origin))
    {
        errors.push("invalid Domestic Tourist origin".into());
    }
    if culture
        .tourism_remainder_by_target
        .iter()
        .any(|(&actor, rivals)| {
            !major(actor)
                || rivals.is_empty()
                || rivals.iter().any(|(&rival, &remainder)| {
                    actor == rival
                        || !major(rival)
                        || !(1..TOURISM_REMAINDER_SCALE).contains(&remainder)
                        || !culture
                            .tourism_by_target
                            .get(&actor)
                            .and_then(|totals| totals.get(&rival))
                            .is_some_and(|&total| (0..i64::MAX).contains(&total))
                })
        })
    {
        errors.push("invalid fractional Tourism pressure".into());
    }
    if !site_history::valid_history(game) {
        errors.push("invalid archaeology history plot, participants or generation state".into());
    }
    if !archaeology::valid_artifact_provenance(game) {
        errors.push("invalid excavated artifact provenance".into());
    }
    if !archaeology::valid_artifact_catalog(game) {
        errors.push("invalid excavated artifact catalog variant".into());
    }
    if !archaeology::valid_pending_artifact_choices(game) {
        errors.push("invalid pending Artifact origin choice or carried Artifact".into());
    }
    for (plot, site) in &game.systems.culture.sites {
        if game.board.get(*plot).and_then(site_kind_for_plot) != Some(site.kind)
            || !crate::geography::passable(game, *plot)
            || game.systems.culture.exhausted_sites.contains(plot)
            || site.civilizations.is_empty()
            || !site.valid_provenance(game)
            || site
                .civilizations
                .iter()
                .any(|id| !game.players.contains(*id))
        {
            errors.push("invalid archaeology site kind, terrain, exhaustion or origins".into());
        }
    }
    if game
        .systems
        .culture
        .exhausted_sites
        .iter()
        .any(|plot| game.board.get(*plot).is_none())
    {
        errors.push("invalid exhausted archaeology site plot".into());
    }
    let mut used = BTreeSet::new();
    for (i, w) in game.systems.culture.works.iter().enumerate() {
        if game.systems.culture.destroyed_works.contains(&(i as u32)) {
            continue;
        }
        match &w.location {
            WorkLocation::Slotted(slot) => {
                if !used.insert(slot.clone()) {
                    errors.push("duplicate great work slot".into());
                }
                if !slots(game, slot.city).contains(slot) || !accepts(slot, w.kind) {
                    errors.push("invalid great work location".into());
                }
            }
            WorkLocation::Reserve { owner } => {
                if !game.players.contains(*owner) {
                    errors.push("invalid great work reserve owner".into());
                }
            }
            WorkLocation::CarriedByArchaeologist { .. } => {}
        }
    }
    let people = &game.systems.culture.people_effects;
    if people
        .last_prophet_pending
        .as_ref()
        .is_some_and(|pending| pending.iter().any(|&actor| !game.players.contains(actor)))
    {
        errors.push("unknown player in The Last Prophet queue".into());
    }
    for (&index, &allowance) in &people.person_movement_start {
        if !game
            .systems
            .culture
            .people
            .get(index as usize)
            .and_then(Person::on_map)
            .is_some_and(|(_, remaining)| remaining <= allowance)
        {
            errors.push("invalid Great Person movement grant".into());
        }
    }
    for person in &game.systems.culture.people {
        let valid = game.players.contains(person.owner)
            && roster()
                .iter()
                .find(|d| d.id == person.definition)
                .is_some_and(|d| {
                    let max = person
                        .charge_grants
                        .values()
                        .filter(|state| **state == ChargeGrantState::Active)
                        .count() as u32
                        + definition_charges(d)
                        + crate::civilization::complete::gp_extra_charges(
                            game,
                            person.owner,
                            d.class,
                        );
                    person.charges <= max
                        && (person.charge_grants.is_empty() || d.class == Class::Engineer)
                        && match person.location {
                            PersonLocation::OnMap { plot, embarked, .. } => {
                                person.charges > 0
                                    && game.board.get(plot).is_some_and(|tile| {
                                        if d.class == Class::Admiral {
                                            !embarked
                                        } else if embarked {
                                            crate::query::is_water(tile)
                                        } else {
                                            // Stock sea rise can leave a land unit in place when
                                            // the terrain changes to Coast.
                                            !crate::query::is_water(tile)
                                                || stock_submerged_coast(game, plot, tile)
                                                || game.world.wonder_sites.get(&plot).is_some_and(|site| {
                                                    site.status == crate::production::ConstructionStatus::Complete
                                                        && matches!(site.layout, WonderLayout::Bridge { .. })
                                                })
                                        }
                                    })
                            }
                            PersonLocation::Unit(unit) => {
                                d.class == Class::Prophet
                                    && person.charges == 0
                                    && game.units.get(unit).is_some_and(|u| {
                                        u.owner == person.owner && u.kind == "great_prophet"
                                    })
                            }
                            PersonLocation::Unplaced => d.class == Class::Prophet && person.charges == 0,
                            PersonLocation::Retired => person.charges == 0,
                        }
                });
        if !valid {
            errors.push("invalid great person identity or charges".into());
        }
    }
    errors
}
pub fn install_rules(rules: &mut Ruleset) {
    crate::rock_bands::install_rules(rules);
    install_corporation_rules(rules);
    install_people_rules(rules);
    for (key, name, district, cost, req, prereq) in [
        (
            "amphitheater",
            "Amphitheater",
            DistrictKind::TheaterSquare,
            15000,
            "drama_and_poetry",
            None,
        ),
        (
            "art_museum",
            "Art Museum",
            DistrictKind::TheaterSquare,
            29000,
            "humanism",
            Some("amphitheater"),
        ),
        (
            "archaeological_museum",
            "Archaeological Museum",
            DistrictKind::TheaterSquare,
            29000,
            "humanism",
            Some("amphitheater"),
        ),
        (
            "broadcast_center",
            "Broadcast Center",
            DistrictKind::TheaterSquare,
            58000,
            "mass_media",
            None,
        ),
    ] {
        rules
            .buildings
            .entry(key.into())
            .or_insert_with(|| BuildingDef {
                name: name.into(),
                district,
                cost,
                gold_cost: cost * 4,
                maintenance: 100,
                requirements: Requirements {
                    civic: Some(req.into()),
                    ..Requirements::default()
                },
                prerequisite_building: prereq.map(str::to_string),
                ..BuildingDef::default()
            });
    }
    for (key, civic, cost, faith, charges) in [
        ("archaeologist", "natural_history", 40000, 0, 3),
        ("naturalist", "conservation", 0, 60000, 1),
    ] {
        rules.units.entry(key.into()).or_insert_with(|| UnitDef {
            worker: Default::default(),
            name: key.into(),
            can_create_national_park: key == "naturalist",
            acquisition: if key == "naturalist" {
                UnitAcquisition::PurchaseOnly
            } else {
                UnitAcquisition::Trainable
            },
            class: UnitClass::Civilian,
            movement: 4,
            sight: 2,
            cost,
            faith_cost: faith,
            gold_cost: if cost > 0 { cost * 4 } else { 0 },
            charges,
            requirements: Requirements {
                civic: Some(civic.into()),
                ..Requirements::default()
            },
            ..UnitDef::default()
        });
    }
}

pub fn trade_capacity_bonus(game: &Game, actor: PlayerId) -> usize {
    game.systems
        .culture
        .trade_capacity
        .get(&actor)
        .copied()
        .unwrap_or(0) as usize
}

pub fn protected_plot(game: &Game, plot: PlotId) -> bool {
    game.systems
        .culture
        .parks
        .iter()
        .any(|park| park.plots.contains(&plot))
}
