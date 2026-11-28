use crate::{
    fortifications::{self, FortifiedSiteId},
    ids::{CityId, PlayerId, PlotId},
    model::{Game, PlayerKind, UnitKind},
    rules::{Ruleset, UnitClass},
    tactics::{CombatStrength, city_defense_for_threat, formation_strength_bonus},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CityStateThreats(BTreeMap<CityId, PublishedThreat>);

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum PublishedThreat {
    Current(ThreatFacts),
    Legacy(bool),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct ThreatFacts {
    threatened: bool,
    extra_close_units: bool,
}

impl PublishedThreat {
    fn facts(self) -> ThreatFacts {
        match self {
            Self::Current(facts) => facts,
            Self::Legacy(threatened) => ThreatFacts {
                threatened,
                extra_close_units: false,
            },
        }
    }
}

impl CityStateThreats {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn published(&self, city: CityId) -> Option<bool> {
        self.0.get(&city).map(|threat| threat.facts().threatened)
    }

    pub(super) fn defensive_builds_only(&self, rules: &Ruleset, game: &Game, city: CityId) -> bool {
        let Some(facts) = self.0.get(&city).map(|threat| threat.facts()) else {
            return false;
        };
        facts.threatened
            && (facts.extra_close_units
                || fortifications::site(rules, game, FortifiedSiteId::City(city))
                    .is_some_and(|site| site.inner_hp < site.inner_max))
    }

    fn publish(&mut self, city: CityId, facts: ThreatFacts) {
        self.0.insert(city, PublishedThreat::Current(facts));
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
    let facts = evaluate(rules, game, city, sightings);
    game.systems.npc.city_state_threats.publish(city, facts);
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
) -> ThreatFacts {
    let Some(center) = game.cities.get(city) else {
        return ThreatFacts::default();
    };
    if rules.id != crate::content::STOCK_RULESET_ID
        || !game
            .players
            .get(center.owner)
            .is_some_and(|player| player.alive && player.kind == PlayerKind::CityState)
    {
        return ThreatFacts::default();
    }
    let Some(defense) = city_defense_for_threat(rules, game, city) else {
        return ThreatFacts::default();
    };
    let city_strength = i64::from(defense.without_garrison);
    let suppressed_opponent = game
        .systems
        .npc
        .city_state_assaults
        .active(center.owner)
        .filter(|assault| {
            game.board
                .distance(center.plot, assault.target.plot)
                .is_some_and(|distance| distance <= 5)
                && fortifications::site(rules, game, FortifiedSiteId::City(city))
                    .is_some_and(|site| site.inner_hp == site.inner_max)
        })
        .map(|assault| assault.enemy);
    let mut armies = BTreeMap::<PlayerId, ObservedArmy>::new();
    for sighting in sightings {
        if sighting.owner == center.owner
            || Some(sighting.owner) == suppressed_opponent
            || sighting.age > 2
            || sighting.hp <= 0
        {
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
        if distance <= 2 && combat_strength >= 5 {
            army.close_units += 1;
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
    }

    // Player storage follows allocation order. The close-unit flag survives the first threat.
    let mut facts = ThreatFacts::default();
    for (opponent, player) in game.players.iter() {
        let Some(army) = armies.get(&opponent) else {
            continue;
        };
        if army.army_strength <= 0 {
            continue;
        }
        let relation = game.diplomacy.relation(center.owner, opponent);
        if relation.is_some_and(|relation| relation.friendship) {
            continue;
        }
        // Free Cities are eligible here only if a recorded war involves the City-State.
        let war = relation.is_some_and(|relation| relation.at_war);
        let barbarian = player.kind == PlayerKind::Barbarian;
        if player.kind != PlayerKind::Major && !barbarian && !war {
            continue;
        }
        facts.extra_close_units |= army.close_units >= 3;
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
        facts.threatened = CombatStrength::from(0).with_modifiers(army.qualifying_strength)
            >= margin.with_modifiers(city_strength)
            || (war && !barbarian && facts.extra_close_units);
        if facts.threatened {
            break;
        }
    }
    facts
}

#[cfg(test)]
mod tests;
