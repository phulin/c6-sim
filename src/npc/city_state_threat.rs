use crate::{
    ids::{CityId, PlayerId, PlotId},
    model::{Game, PlayerKind, UnitKind},
    rules::{Ruleset, UnitClass},
    tactics::{CombatStrength, city_defense_for_threat, formation_strength_bonus},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CityStateThreats(BTreeMap<CityId, bool>);

impl CityStateThreats {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn published(&self, city: CityId) -> Option<bool> {
        self.0.get(&city).copied()
    }

    fn publish(&mut self, city: CityId, threatened: bool) {
        self.0.insert(city, threatened);
    }

    pub(super) fn remove(&mut self, city: CityId) {
        self.0.remove(&city);
    }
}

pub(crate) fn publish_city_build(rules: &Ruleset, game: &mut Game, city: CityId) {
    let Some(owner) = game.cities.get(city).map(|city| city.owner) else {
        return;
    };
    let Some(sightings) = super::opening_combat::targets_sightings(game, owner) else {
        return;
    };
    let threatened = evaluate(rules, game, city, sightings);
    game.systems
        .npc
        .city_state_threats
        .publish(city, threatened);
}

#[derive(Clone, Copy)]
pub(crate) struct TargetsUnitSighting<'a> {
    pub(crate) owner: PlayerId,
    pub(crate) kind: &'a UnitKind,
    pub(crate) plot: PlotId,
    pub(crate) hp: i32,
    pub(crate) formation: u8,
    pub(crate) age: u8,
}

#[derive(Default)]
struct ObservedArmy {
    army_strength: i64,
    qualifying_strength: i64,
    close_units: u32,
}

fn evaluate<'a>(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    sightings: impl IntoIterator<Item = TargetsUnitSighting<'a>>,
) -> bool {
    let Some(center) = game.cities.get(city) else {
        return false;
    };
    if rules.id != crate::content::STOCK_RULESET_ID
        || !game
            .players
            .get(center.owner)
            .is_some_and(|player| player.alive && player.kind == PlayerKind::CityState)
    {
        return false;
    }
    let Some(defense) = city_defense_for_threat(rules, game, city) else {
        return false;
    };
    let city_strength = i64::from(defense.without_garrison);
    let mut armies = BTreeMap::<PlayerId, ObservedArmy>::new();
    for sighting in sightings {
        if sighting.owner == center.owner || sighting.age > 2 || sighting.hp <= 0 {
            continue;
        }
        let Some(player) = game
            .players
            .get(sighting.owner)
            .filter(|player| player.alive)
        else {
            continue;
        };
        let radius = if player.kind == PlayerKind::Major {
            5
        } else {
            3
        };
        let Some(distance) = game
            .board
            .distance(center.plot, sighting.plot)
            .filter(|&distance| distance <= radius)
        else {
            continue;
        };
        let Some(unit) = rules.units.get(sighting.kind.as_str()) else {
            continue;
        };
        // The definition stores theological strength in the melee field.
        if unit.class == UnitClass::Religious {
            continue;
        }
        let army = armies.entry(sighting.owner).or_default();
        let combat_strength = unit.melee.max(unit.ranged);
        if combat_strength > 0 {
            let formed = i64::from(formation_strength_bonus(sighting.formation));
            let wounded = i64::from((100 - sighting.hp.clamp(0, 100)) / 10);
            army.army_strength += i64::from(combat_strength) + formed - wounded;
        }

        if player.kind == PlayerKind::Barbarian && unit.class == UnitClass::AntiCavalry {
            continue;
        }
        let strength = i64::from(combat_strength);
        if unit.bombard > 0 {
            army.qualifying_strength += strength.max(i64::from(unit.bombard) + 20);
        } else if strength > 0 && strength > city_strength - if unit.ranged > 0 { 15 } else { 5 } {
            army.qualifying_strength += strength;
        }
        if distance <= 2 && combat_strength >= 5 {
            army.close_units += 1;
        }
    }

    armies.into_iter().any(|(opponent, army)| {
        if army.army_strength <= 0 {
            return false;
        }
        let player = game.players.get(opponent).expect("sighting owner exists");
        let relation = game.diplomacy.relation(center.owner, opponent);
        if relation.is_some_and(|relation| relation.friendship) {
            return false;
        }
        // Free Cities are eligible here only if a recorded war involves the City-State.
        let war = relation.is_some_and(|relation| relation.at_war);
        let barbarian = player.kind == PlayerKind::Barbarian;
        if player.kind != PlayerKind::Major && !barbarian && !war {
            return false;
        }
        let denounced =
            crate::diplomacy::pair_denouncements(&game.systems.diplomacy, center.owner, opponent)
                .any(|denouncement| game.turn < denouncement.until);
        let margin = if war || denounced || barbarian {
            CombatStrength::from(5)
        } else {
            defense
                .modifiers_with_garrison
                .max(CombatStrength::from(20))
        };
        CombatStrength::from(0).with_modifiers(army.qualifying_strength)
            >= margin.with_modifiers(city_strength)
            || (war && !barbarian && army.close_units >= 3)
    })
}

#[cfg(test)]
mod tests;
