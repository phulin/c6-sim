use crate::{
    ids::{PlayerId, UnitId},
    model::{Game, PlayerKind, UnitKind},
    rules::Ruleset,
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
}

impl UnitSightings {
    fn remember(&mut self, id: UnitSightingId, sighting: UnitSighting) {
        let unit = self.0.entry(id).or_default();
        // Stock registrations are local to each owner, and sightings are also keyed by kind.
        if let Some(seen) = unit
            .iter_mut()
            .find(|seen| seen.owner == sighting.owner && seen.kind == sighting.kind)
        {
            *seen = sighting;
        } else {
            unit.push(sighting);
        }
    }

    fn age(&mut self) {
        self.0.retain(|_, sightings| {
            sightings.retain_mut(|seen| {
                seen.missed_scans = seen.missed_scans.saturating_add(1);
                seen.missed_scans < SCANS_BEFORE_FORGETTING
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
}

pub(crate) fn initialize(rules: &Ruleset, game: &mut Game) {
    if rules.id == crate::content::STOCK_RULESET_ID
        && game.world.start_era.is_ancient()
        && game
            .world
            .difficulty
            .is_some_and(|settings| settings.level == GameDifficulty::Prince)
        && game
            .players
            .iter()
            .any(|(_, player)| player.kind == PlayerKind::CityState)
    {
        game.systems.npc.opening_combat = Some(OpeningCombatKnowledge::default());
    }
}

pub(crate) fn begin_activation(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let tracks_actor = unseated_city_state(game, actor);
    let Some(knowledge) = &mut game.systems.npc.opening_combat else {
        return;
    };
    knowledge.active = None;
    if !tracks_actor {
        knowledge.observers.remove(&actor);
        return;
    }

    let player = game.players.get(actor).expect("active player exists");
    let records = knowledge.observers.entry(actor).or_default();
    let supported_warrior_count = records
        .0
        .values()
        .flatten()
        .filter(|unit| {
            game.players
                .get(unit.owner)
                .is_some_and(|owner| owner.alive)
        })
        .try_fold(0u32, |count, unit| {
            let definition = rules.units.get(unit.kind.as_str())?;
            if crate::unit_economy::hard_obsolete(player, definition) {
                return Some(count);
            }
            // Warrior is the only target with verified factors for both candidates.
            if unit.kind == "warrior" {
                count.checked_add(1)
            } else {
                None
            }
        });
    knowledge.active = Some(Activation {
        actor,
        turn: game.turn,
        warrior_count: supported_warrior_count,
        scan_pending: true,
    });
}

pub(crate) fn scan(rules: &Ruleset, game: &mut Game) {
    let Some(active) = game
        .systems
        .npc
        .opening_combat
        .as_ref()
        .and_then(|knowledge| knowledge.active.as_ref())
    else {
        return;
    };
    if !active.scan_pending || (active.actor, active.turn) != (game.active_player, game.turn) {
        return;
    }
    let actor = active.actor;
    let observations = visible_units(rules, game, actor);
    let knowledge = game.systems.npc.opening_combat.as_mut().unwrap();
    knowledge.active.as_mut().unwrap().scan_pending = false;
    let records = knowledge.observers.entry(actor).or_default();
    records.age();
    for (id, sighting) in observations {
        records.remember(id, sighting);
    }
}

pub(crate) fn end_activation(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    if game.systems.npc.opening_combat.is_none() || !unseated_city_state(game, actor) {
        return;
    }
    let observations = visible_units(rules, game, actor);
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

pub(crate) fn observe_attacker(
    rules: &Ruleset,
    game: &mut Game,
    observer: PlayerId,
    attacker: UnitId,
) {
    if game.systems.npc.opening_combat.is_none() || !unseated_city_state(game, observer) {
        return;
    }
    // The defending owner is captured before defeat. Only the attacker's final placement
    // is required here, so a surviving attacker can still be observed by a defeated unit.
    let Some(unit) = game
        .units
        .get(attacker)
        .filter(|unit| game.board.get(unit.plot).is_some())
    else {
        return;
    };
    if let Some(observation) = combat_observation(rules, unit.owner, &unit.kind) {
        let sighting_id = UnitSightingId::read(game, attacker);
        game.systems
            .npc
            .opening_combat
            .as_mut()
            .unwrap()
            .observers
            .entry(observer)
            .or_default()
            .remember(sighting_id, observation);
    }
}

fn unseated_city_state(game: &Game, actor: PlayerId) -> bool {
    game.players.get(actor).is_some_and(|player| {
        player.alive
            && player.kind == PlayerKind::CityState
            && player.capital.is_none()
            && player.capital_identity.is_none()
    })
}

fn visible_units(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> Vec<(UnitSightingId, UnitSighting)> {
    let player = game.players.get(actor).expect("active observer exists");
    let foreign = game
        .systems
        .entity_knowledge
        .for_player(actor)
        .into_iter()
        .flat_map(|sight| sight.units.current_entries())
        .filter(|(_, unit)| unit.hp > 0)
        .filter_map(|(id, unit)| {
            combat_observation(rules, unit.owner, &unit.kind)
                .map(|seen| (UnitSightingId::read(game, id), seen))
        });
    let owned = player.units.iter().filter_map(|&id| {
        let unit = game
            .units
            .get(id)
            .filter(|unit| unit.hp > 0 && player.visible.contains(&unit.plot))
            .filter(|unit| {
                crate::visibility::detects_foreign_unit(rules, game, actor, (id, unit), None)
            })?;
        combat_observation(rules, actor, &unit.kind)
            .map(|seen| (UnitSightingId::read(game, id), seen))
    });
    foreign.chain(owned).collect()
}

fn combat_observation(rules: &Ruleset, owner: PlayerId, kind: &UnitKind) -> Option<UnitSighting> {
    let definition = rules.units.get(kind.as_str())?;
    (!definition.attack_modes.is_empty()).then(|| UnitSighting {
        owner,
        kind: kind.clone(),
        missed_scans: 0,
    })
}

pub(crate) fn opening_warrior_count(game: &Game, actor: PlayerId) -> Option<u32> {
    let active = game.systems.npc.opening_combat.as_ref()?.active.as_ref()?;
    (active.actor == actor && active.turn == game.turn).then_some(active.warrior_count)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::MapSize,
        setup::{GameConfig, MapProfile, new_game},
    };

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
                (unit.kind == "warrior").then_some((id, unit.plot))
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
