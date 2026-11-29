use super::city_state_threat::TargetsUnitSighting;
use crate::{
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, PlayerKind, Unit, UnitKind},
    rules::{Ruleset, StockUnitLocationLayer},
    setup::GameDifficulty,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const SCANS_BEFORE_FORGETTING: u8 = 22;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OpeningCombatKnowledge {
    observers: BTreeMap<PlayerId, UnitSightings>,
    active: Option<Activation>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
struct UnitSightings(BTreeMap<UnitSightingId, Vec<UnitSighting>>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
struct UnitSightingId(u64);

impl UnitSightingId {
    fn read(game: &Game, unit: UnitId) -> Self {
        let id = game.units.stock_owner_unit_id(unit).map_or_else(
            // Some authored fixtures and older unit stores lack registration IDs.
            || u64::from(unit.0) + (1 << 32),
            |stock| u64::from(stock.raw()),
        );
        Self(id)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct UnitSighting {
    owner: PlayerId,
    kind: UnitKind,
    missed_scans: u8,
    // Earlier snapshots retained enough for unit profits without these details.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_seen: Option<LastSeen>,
    #[serde(default, skip_serializing_if = "SightingSource::is_opening_only")]
    source: SightingSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    opening_override: Option<OpeningSighting>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum SightingSource {
    #[default]
    OpeningOnly,
    TargetsOnly,
    Both,
}

impl SightingSource {
    fn is_opening_only(&self) -> bool {
        *self == Self::OpeningOnly
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct OpeningSighting {
    missed_scans: u8,
    last_seen: LastSeen,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct LastSeen {
    plot: PlotId,
    hp: i32,
    formation: u8,
}

impl UnitSighting {
    fn opening_age(&self) -> Option<u8> {
        if let Some(opening) = &self.opening_override {
            return Some(opening.missed_scans);
        }
        (self.source != SightingSource::TargetsOnly && self.missed_scans < SCANS_BEFORE_FORGETTING)
            .then_some(self.missed_scans)
    }

    fn opening_details(&self) -> Option<(&LastSeen, u8)> {
        let age = self.opening_age()?;
        let details = match &self.opening_override {
            Some(opening) => &opening.last_seen,
            None => self.last_seen.as_ref()?,
        };
        Some((details, age))
    }

    fn targets_details(&self) -> Option<(&LastSeen, u8)> {
        if self.source == SightingSource::OpeningOnly {
            return None;
        }
        Some((self.last_seen.as_ref()?, self.missed_scans))
    }

    fn fields<'s>(&'s self, (last_seen, age): (&LastSeen, u8)) -> TargetsUnitSighting<'s> {
        TargetsUnitSighting {
            owner: self.owner,
            kind: &self.kind,
            plot: last_seen.plot,
            hp: last_seen.hp,
            formation: last_seen.formation,
            age,
        }
    }
}

impl UnitSightings {
    fn remember(&mut self, id: UnitSightingId, sighting: UnitSighting) {
        let unit = self.0.entry(id).or_default();
        // Stock registrations are local to each owner, and sightings are also keyed by kind.
        if let Some(seen) = unit
            .iter_mut()
            .find(|seen| seen.owner == sighting.owner && seen.kind == sighting.kind)
        {
            if sighting.source == SightingSource::OpeningOnly
                && seen.source != SightingSource::OpeningOnly
            {
                // Combat notifications feed the opening valuation even when the
                // attacker's final placement cannot be observed by Targets.
                seen.opening_override = sighting.last_seen.map(|last_seen| OpeningSighting {
                    missed_scans: 0,
                    last_seen,
                });
            } else {
                *seen = sighting;
            }
        } else {
            unit.push(sighting);
        }
    }

    fn age(&mut self) {
        self.0.retain(|_, sightings| {
            sightings.retain_mut(|seen| {
                seen.missed_scans = seen.missed_scans.saturating_add(1);
                if let Some(opening) = &mut seen.opening_override {
                    opening.missed_scans = opening.missed_scans.saturating_add(1);
                    if opening.missed_scans >= SCANS_BEFORE_FORGETTING {
                        seen.opening_override = None;
                    }
                }
                seen.missed_scans < SCANS_BEFORE_FORGETTING || seen.opening_override.is_some()
            });
            !sightings.is_empty()
        });
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Activation {
    actor: PlayerId,
    turn: u32,
    warrior_count: Option<u32>,
    scan_pending: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    wait_for_activation_scan: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    late_scan_pending: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    awaiting_city_settlement: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    city_build: Option<CityStateBuildCombat>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CityStateBuildCombat {
    pub(crate) own_warriors: u32,
    pub(crate) warrior_q8: u32,
    pub(crate) slinger_q8: u32,
    pub(crate) scout_q8: u32,
    pub(crate) has_combat: bool,
    pub(crate) has_foreign_combat: bool,
}

fn uses_opening_city_build(game: &Game) -> bool {
    game.world.start_era.is_ancient()
        && game
            .world
            .difficulty
            .is_some_and(|settings| settings.level == GameDifficulty::Prince)
}

pub(crate) fn initialize(_rules: &Ruleset, game: &mut Game) {
    if uses_opening_city_build(game)
        && game
            .players
            .iter()
            .any(|(_, player)| player.kind == PlayerKind::CityState)
    {
        game.systems
            .npc
            .opening_combat
            .get_or_insert_with(Default::default);
    }
}

pub(crate) fn begin_activation(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let tracks_actor = tracks_city_state(game, actor);
    if !tracks_actor {
        if let Some(knowledge) = &mut game.systems.npc.opening_combat {
            knowledge.active = None;
            knowledge.observers.remove(&actor);
        }
        return;
    }
    if active_knowledge(game, actor).is_some() {
        return;
    }
    let unseated = game
        .players
        .get(actor)
        .is_some_and(|player| player.capital.is_none() && player.capital_identity.is_none());
    game.systems
        .npc
        .opening_combat
        .get_or_insert_with(Default::default);
    let opening_city_build = uses_opening_city_build(game);
    let warrior_count = (opening_city_build && unseated)
        .then(|| remembered_warriors(rules, game, actor))
        .flatten()
        .map(|(total, _)| total);
    let knowledge = game.systems.npc.opening_combat.as_mut().unwrap();
    knowledge.observers.entry(actor).or_default();
    knowledge.active = Some(Activation {
        actor,
        turn: game.turn,
        warrior_count,
        scan_pending: true,
        wait_for_activation_scan: !opening_city_build || !unseated,
        late_scan_pending: false,
        awaiting_city_settlement: !unseated,
        city_build: None,
    });
}

fn remembered_warriors(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<(u32, u32)> {
    let player = game.players.get(actor)?;
    game.systems
        .npc
        .opening_combat
        .as_ref()?
        .observers
        .get(&actor)
        .into_iter()
        .flat_map(|records| records.0.values())
        .flatten()
        .filter(|unit| unit.opening_age().is_some())
        .filter(|unit| {
            game.players
                .get(unit.owner)
                .is_some_and(|owner| owner.alive)
        })
        .try_fold((0u32, 0u32), |(total, own), unit| {
            let definition = rules.units.get(unit.kind)?;
            if crate::unit_economy::hard_obsolete(player, definition) {
                return Some((total, own));
            }
            // Warrior is the only target with verified factors for both candidates.
            if unit.kind == UnitKind::Warrior {
                Some((
                    total.checked_add(1)?,
                    own.checked_add(u32::from(unit.owner == actor))?,
                ))
            } else {
                None
            }
        })
}

pub(crate) fn freeze_city_build(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    if !active_knowledge(game, actor).is_some_and(|active| active.awaiting_city_settlement) {
        return;
    }
    let city_build = uses_opening_city_build(game)
        .then(|| {
            game.players
                .get(actor)
                .filter(|player| player.alive)
                .and_then(|player| player.capital)
                .and_then(|city| game.cities.get(city))
                .filter(|city| city.owner == actor && city.founder == actor)
                .and_then(|_| remembered_warriors(rules, game, actor))
                .map(|(total, own_warriors)| CityStateBuildCombat {
                    own_warriors,
                    warrior_q8: WARRIOR_PROFIT_Q8,
                    slinger_q8: slinger_profit_q8(total),
                    scout_q8: 0,
                    has_combat: total > 0,
                    has_foreign_combat: total > own_warriors,
                })
        })
        .flatten();
    let active = game
        .systems
        .npc
        .opening_combat
        .as_mut()
        .unwrap()
        .active
        .as_mut()
        .unwrap();
    active.city_build = city_build;
    active.awaiting_city_settlement = false;
}

pub(crate) fn scan(rules: &Ruleset, game: &mut Game) {
    refresh_targets(rules, game, false);
}

pub(crate) fn scan_for_city_build(rules: &Ruleset, game: &mut Game) {
    refresh_targets(rules, game, true);
}

fn refresh_targets(rules: &Ruleset, game: &mut Game, before_city_build: bool) {
    let Some(active) = game
        .systems
        .npc
        .opening_combat
        .as_ref()
        .and_then(|knowledge| knowledge.active.as_ref())
    else {
        return;
    };
    let age = active.scan_pending;
    // Army evaluation reads the previous Targets sweep before the explicit
    // activation scan. Unseated opening CityBuild also has a semantic scan.
    if age && active.wait_for_activation_scan && !before_city_build {
        return;
    }
    if !(age || !before_city_build && active.late_scan_pending)
        || active.awaiting_city_settlement
        || (active.actor, active.turn) != (game.active_player, game.turn)
    {
        return;
    }
    let actor = active.actor;
    let observations = visible_units(rules, game, actor, !age);
    let late_scan_pending = before_city_build && uses_opening_city_build(game);
    let knowledge = game.systems.npc.opening_combat.as_mut().unwrap();
    let active = knowledge.active.as_mut().unwrap();
    active.scan_pending = false;
    active.late_scan_pending = late_scan_pending;
    let records = knowledge.observers.entry(actor).or_default();
    if age {
        records.age();
    }
    for (id, sighting) in observations {
        records.remember(id, sighting);
    }
}

pub(crate) fn end_activation(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    if !tracks_city_state(game, actor)
        || !game
            .systems
            .npc
            .opening_combat
            .as_ref()
            .is_some_and(|knowledge| knowledge.observers.contains_key(&actor))
    {
        return;
    }
    let observations = visible_units(rules, game, actor, false);
    let records = game
        .systems
        .npc
        .opening_combat
        .as_mut()
        .unwrap()
        .observers
        .entry(actor)
        .or_default();
    for (id, sighting) in observations {
        records.remember(id, sighting);
    }
}

pub(crate) fn observe_trained_unit(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    unit: UnitId,
) {
    observe_own_unit(rules, game, owner, unit, uses_opening_city_build(game));
}

pub(crate) fn observe_created_unit(rules: &Ruleset, game: &mut Game, owner: PlayerId, id: UnitId) {
    observe_own_unit(rules, game, owner, id, false);
}

fn observe_own_unit(rules: &Ruleset, game: &mut Game, owner: PlayerId, id: UnitId, opening: bool) {
    if !tracks_city_state(game, owner) {
        return;
    }
    let Some(unit) = game.units.get(id).filter(|unit| unit.owner == owner) else {
        return;
    };
    let source = sighting_source(rules, unit, opening);
    remember_placed_unit(game, owner, id, source);
}

pub(crate) fn observe_attacker(
    rules: &Ruleset,
    game: &mut Game,
    observer: PlayerId,
    attacker: UnitId,
) {
    // The defending owner is captured before defeat, and the sighting uses the
    // surviving attacker's final placement.
    if !uses_opening_city_build(game) || !tracks_city_state(game, observer) {
        return;
    }
    let source = game
        .units
        .get(attacker)
        .filter(|unit| has_attack(rules, unit))
        .map(|_| SightingSource::OpeningOnly);
    remember_placed_unit(game, observer, attacker, source);
}

fn remember_placed_unit(
    game: &mut Game,
    observer: PlayerId,
    id: UnitId,
    source: Option<SightingSource>,
) {
    let Some(source) = source else {
        return;
    };
    let Some(unit) = game
        .units
        .get(id)
        .filter(|unit| unit.hp > 0 && game.board.get(unit.plot).is_some())
    else {
        return;
    };
    let observation = placed_unit_observation(game, id, unit, source);
    let sighting_id = UnitSightingId::read(game, id);
    let Some(knowledge) = &mut game.systems.npc.opening_combat else {
        return;
    };
    if source == SightingSource::OpeningOnly {
        knowledge
            .observers
            .entry(observer)
            .or_default()
            .remember(sighting_id, observation);
    } else if let Some(records) = knowledge.observers.get_mut(&observer) {
        records.remember(sighting_id, observation);
    }
}

fn tracks_city_state(game: &Game, actor: PlayerId) -> bool {
    game.players
        .get(actor)
        .is_some_and(|player| player.alive && player.kind == PlayerKind::CityState)
}

fn visible_units(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    opening_only: bool,
) -> Vec<(UnitSightingId, UnitSighting)> {
    let player = game.players.get(actor).expect("active observer exists");
    let Some((&first, &last)) = player.visible.first().zip(player.visible.last()) else {
        return Vec::new();
    };
    let mut visible_ids = Vec::new();
    for (plot, ids) in game.units.units_by_plot().range(first..=last) {
        if player.visible.contains(plot) && game.board.get(*plot).is_some() {
            visible_ids.extend_from_slice(ids);
        }
    }
    // Stock sighting IDs are owner-local. Keep global unit order so that
    // sightings sharing a stock ID enter their bucket in the same order.
    visible_ids.sort_unstable();

    let opening = uses_opening_city_build(game);
    visible_ids
        .into_iter()
        .filter_map(|id| {
            let unit = game.units.get(id).expect("plot resident exists");
            if unit.hp <= 0 {
                return None;
            }
            let source = if opening_only {
                has_attack(rules, unit).then_some(SightingSource::OpeningOnly)?
            } else {
                sighting_source(rules, unit, opening)?
            };
            if !crate::visibility::detects_foreign_unit(rules, game, actor, (id, unit), None) {
                return None;
            }
            Some((
                UnitSightingId::read(game, id),
                placed_unit_observation(game, id, unit, source),
            ))
        })
        .collect()
}

fn placed_unit_observation(
    game: &Game,
    id: UnitId,
    unit: &Unit,
    source: SightingSource,
) -> UnitSighting {
    UnitSighting {
        owner: unit.owner,
        kind: unit.kind,
        missed_scans: 0,
        last_seen: Some(LastSeen {
            plot: unit.plot,
            hp: unit.hp,
            formation: crate::tactics::formation(game, id),
        }),
        source,
        opening_override: None,
    }
}

fn has_attack(rules: &Ruleset, unit: &Unit) -> bool {
    rules
        .units
        .get(unit.kind)
        .is_some_and(|definition| !definition.attack_modes.is_empty())
}

fn sighting_source(rules: &Ruleset, unit: &Unit, opening: bool) -> Option<SightingSource> {
    let main = rules.stock_unit_location_layer(unit.kind) == Some(StockUnitLocationLayer::Main);
    match (main, opening && has_attack(rules, unit)) {
        (true, true) => Some(SightingSource::Both),
        (true, false) => Some(SightingSource::TargetsOnly),
        (false, true) => Some(SightingSource::OpeningOnly),
        (false, false) => None,
    }
}

fn active_knowledge(game: &Game, actor: PlayerId) -> Option<&Activation> {
    let active = game.systems.npc.opening_combat.as_ref()?.active.as_ref()?;
    (active.actor == actor && active.turn == game.turn).then_some(active)
}

pub(super) fn targets_sightings(
    game: &Game,
    actor: PlayerId,
) -> Option<impl Iterator<Item = TargetsUnitSighting<'_>>> {
    let activation = active_knowledge(game, actor)?;
    if activation.scan_pending || !uses_opening_city_build(game) {
        return None;
    }
    let records = game
        .systems
        .npc
        .opening_combat
        .as_ref()?
        .observers
        .get(&actor)?;
    Some(
        records
            .0
            .values()
            .flatten()
            .filter_map(|sighting| Some(sighting.fields(sighting.opening_details()?))),
    )
}

pub(super) fn assault_sightings(
    game: &Game,
    actor: PlayerId,
) -> impl Iterator<Item = TargetsUnitSighting<'_>> {
    game.systems
        .npc
        .opening_combat
        .as_ref()
        .and_then(|knowledge| knowledge.observers.get(&actor))
        .into_iter()
        .flat_map(|records| records.0.values())
        .flatten()
        .filter_map(|sighting| Some(sighting.fields(sighting.targets_details()?)))
}

pub(crate) fn opening_warrior_count(game: &Game, actor: PlayerId) -> Option<u32> {
    active_knowledge(game, actor)?.warrior_count
}

pub(crate) fn city_state_build_combat(
    game: &Game,
    actor: PlayerId,
) -> Option<CityStateBuildCombat> {
    active_knowledge(game, actor)?.city_build
}

pub(crate) const WARRIOR_PROFIT_Q8: u32 = 256;

pub(crate) fn slinger_profit_q8(known_warriors: u32) -> u32 {
    if known_warriors == 0 {
        WARRIOR_PROFIT_Q8
    } else {
        WARRIOR_PROFIT_Q8 * WARRIOR_PROFIT_Q8 / 328
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command, Simulator,
        hex::Board,
        ids::CityId,
        model::{MapSize, Plot, Production, UnitStore},
        setup::{GameConfig, MapProfile, new_game},
        tactics::PromotionId,
    };
    use std::sync::Arc;

    fn founded_preslav() -> (Simulator, PlayerId, CityId) {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                map_size: MapSize::Duel,
                map_profile: MapProfile::Pangaea,
                seed: 591_945,
                map_seed: Some(917_431),
                width: 44,
                height: 26,
                major_players: 2,
                city_states: 1,
                city_state_pool: Some(vec!["preslav".into()]),
                barbarians: false,
                difficulty: Some(GameDifficulty::Prince),
                ..GameConfig::default()
            },
        )
        .unwrap();
        let actor = game
            .players
            .iter()
            .find(|(_, player)| player.kind == PlayerKind::CityState)
            .unwrap()
            .0;
        let mut sim = Simulator::new(rules, game).unwrap();
        reach_activation(&mut sim, actor, 1);
        let (settler, name) = sim
            .player_view()
            .unwrap()
            .founding_options()
            .next()
            .map(|option| (option.settler, option.suggested_name))
            .unwrap();
        sim.execute(actor, Command::FoundCity { settler, name })
            .unwrap();
        let city = sim.game.players.get(actor).unwrap().capital.unwrap();
        assert!(crate::capital::has_operational_palace(&sim.game, city));
        (sim, actor, city)
    }

    fn reach_activation(sim: &mut Simulator, actor: PlayerId, turn: u32) {
        while (sim.game.turn, sim.game.active_player) != (turn, actor) {
            assert!(sim.game.turn <= turn);
            sim.execute(sim.game.active_player, Command::EndTurn)
                .unwrap();
        }
    }

    #[test]
    fn production_completion_reaches_a_cold_city_build_cache_before_the_bulk_scan() {
        for (kind, own_warriors, slinger_q8) in
            [(UnitKind::Warrior, 1, 199), (UnitKind::Builder, 0, 256)]
        {
            let (mut sim, actor, city) = founded_preslav();
            let previous = sim.game.players.get(actor).unwrap().units.clone();
            let item = Production::Unit(kind.into());
            let cost =
                crate::query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
            sim.execute(
                actor,
                Command::SetProduction {
                    city,
                    production: item,
                },
            )
            .unwrap();
            crate::production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
            sim.execute(actor, Command::EndTurn).unwrap();
            // The late scan at deactivation ran. Start the next activation cold
            // while leaving its existing units visible to the upcoming bulk scan.
            sim.game
                .systems
                .npc
                .opening_combat
                .as_mut()
                .unwrap()
                .observers
                .remove(&actor);
            reach_activation(&mut sim, actor, 2);

            assert_eq!(
                city_state_build_combat(&sim.game, actor),
                Some(CityStateBuildCombat {
                    own_warriors,
                    warrior_q8: 256,
                    slinger_q8,
                    scout_q8: 0,
                    has_combat: own_warriors > 0,
                    has_foreign_combat: false,
                }),
                "{kind}",
            );
            let trained = sim
                .game
                .players
                .get(actor)
                .unwrap()
                .units
                .iter()
                .copied()
                .find(|id| {
                    !previous.contains(id)
                        && sim
                            .game
                            .units
                            .get(*id)
                            .is_some_and(|unit| unit.kind == kind)
                })
                .expect("Production placed a trained unit");
            let records = &sim
                .game
                .systems
                .npc
                .opening_combat
                .as_ref()
                .unwrap()
                .observers[&actor]
                .0;
            let observation = records
                .get(&UnitSightingId::read(&sim.game, trained))
                .and_then(|sightings| sightings.iter().find(|sighting| sighting.owner == actor));
            let observation = observation.expect("Targets remembers the trained Main-layer unit");
            assert_eq!(
                observation.opening_details().is_some(),
                kind == UnitKind::Warrior
            );
            let (seen, _) = observation.targets_details().unwrap();
            assert_eq!(
                (seen.plot, seen.hp, seen.formation),
                (sim.game.units.get(trained).unwrap().plot, 100, 1)
            );
        }
    }

    #[test]
    fn indexed_sightings_follow_current_occupancy_and_global_unit_order() {
        let (sim, actor, _) = founded_preslav();
        let mut game = sim.game;
        let rival = game.players.ids().find(|&id| id != actor).unwrap();
        game.board = Board::new(8, 3, false, Plot::default());
        game.units = UnitStore::new_stock();
        let mut place = |owner, kind, plot, hp| {
            game.units.insert(Unit {
                owner,
                kind,
                plot: PlotId(plot),
                hp,
                ..Unit::default()
            })
        };
        let first = place(rival, UnitKind::Warrior, 6, 75);
        let second = place(actor, UnitKind::Warrior, 0, 100);
        let moved = place(rival, UnitKind::Builder, 4, 100);
        let concealed = place(rival, UnitKind::WarriorMonk, 3, 100);
        place(rival, UnitKind::Warrior, 4, 100);
        place(rival, UnitKind::Warrior, 6, 0);
        place(rival, UnitKind::Warrior, 24, 100);

        game.units.get_mut(moved).unwrap().plot = PlotId(1);
        game.units
            .get_mut(concealed)
            .unwrap()
            .promotions
            .insert_id(PromotionId::TwilightVeil);
        game.players.get_mut(actor).unwrap().visible = [0, 1, 3, 6, 24].map(PlotId).into();

        let shared_id = UnitSightingId::read(&game, first);
        assert_eq!(shared_id, UnitSightingId::read(&game, second));
        let summarize = |opening_only| {
            visible_units(&sim.rules, &game, actor, opening_only)
                .into_iter()
                .map(|(id, sighting)| {
                    let seen = sighting.last_seen.unwrap();
                    (id, sighting.owner, seen.plot, seen.hp, sighting.source)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            summarize(false),
            [
                (shared_id, rival, PlotId(6), 75, SightingSource::Both),
                (shared_id, actor, PlotId(0), 100, SightingSource::Both),
                (
                    UnitSightingId::read(&game, moved),
                    rival,
                    PlotId(1),
                    100,
                    SightingSource::TargetsOnly,
                ),
            ]
        );
        assert_eq!(
            summarize(true),
            [
                (shared_id, rival, PlotId(6), 75, SightingSource::OpeningOnly),
                (
                    shared_id,
                    actor,
                    PlotId(0),
                    100,
                    SightingSource::OpeningOnly
                ),
            ]
        );
    }

    #[test]
    fn late_scan_records_visible_units_and_only_the_full_scan_ages_them() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                map_size: MapSize::Duel,
                map_profile: MapProfile::Pangaea,
                seed: 591_945,
                map_seed: Some(917_431),
                width: 44,
                height: 26,
                major_players: 2,
                city_states: 1,
                barbarians: false,
                difficulty: Some(GameDifficulty::Prince),
                ..GameConfig::default()
            },
        )
        .unwrap();
        let (actor, player) = game
            .players
            .iter()
            .find(|(_, player)| player.kind == PlayerKind::CityState)
            .unwrap();
        let (warrior, plot) = player
            .units
            .iter()
            .find_map(|&id| {
                let unit = game.units.get(id)?;
                (unit.kind == UnitKind::Warrior).then_some((id, unit.plot))
            })
            .unwrap();
        let warrior = UnitSightingId::read(&game, warrior);
        let missed_scans = |game: &Game| {
            game.systems.npc.opening_combat.as_ref().unwrap().observers[&actor]
                .0
                .get(&warrior)
                .and_then(|records| records.iter().find(|sighting| sighting.owner == actor))
                .map(|sighting| sighting.missed_scans)
        };

        game.active_player = actor;
        game.players.get_mut(actor).unwrap().visible.clear();
        begin_activation(&rules, &mut game, actor);
        scan(&rules, &mut game);
        assert_eq!(missed_scans(&game), None);
        assert_eq!(opening_warrior_count(&game, actor), Some(0));

        game.players.get_mut(actor).unwrap().visible.insert(plot);
        end_activation(&rules, &mut game, actor);
        assert_eq!(missed_scans(&game), Some(0));
        assert_eq!(opening_warrior_count(&game, actor), Some(0));

        game.players.get_mut(actor).unwrap().visible.clear();
        for expected in 1..SCANS_BEFORE_FORGETTING {
            game.turn += 1;
            begin_activation(&rules, &mut game, actor);
            scan(&rules, &mut game);
            assert_eq!(missed_scans(&game), Some(expected));
            scan(&rules, &mut game);
            end_activation(&rules, &mut game, actor);
            assert_eq!(missed_scans(&game), Some(expected));
        }
        game.turn += 1;
        begin_activation(&rules, &mut game, actor);
        scan(&rules, &mut game);
        assert_eq!(missed_scans(&game), None);
    }
}
