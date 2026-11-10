//! Preparation for the separate upkeep integration.
use super::percent;
use crate::{
    ids::{PlayerId, UnitId},
    model::{Game, Key},
    ordinary_content::{self, PolicyEffect},
    rules::{Ruleset, UnitClass},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A paid-turn fact, never an alternative stockpile. `Player.resources` is stock.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpkeepFact {
    pub demand: i32,
    pub paid: i32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub upkeep: BTreeMap<PlayerId, BTreeMap<Key, UpkeepFact>>,
}

pub fn gold_maintenance(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let Some(unit) = game.units.get(id) else {
        return 0;
    };
    let Some(def) = rules.units.get(&unit.kind) else {
        return 0;
    };
    let Some(player) = game.players.get(unit.owner) else {
        return 0;
    };
    let military = def.melee > 0
        && !matches!(
            def.class,
            UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
        );
    let additional = if military {
        ordinary_content::active_policy_effects(game, unit.owner)
            .filter_map(|effect| {
                if let PolicyEffect::CombatMaintenance(n) = effect {
                    Some(n)
                } else {
                    None
                }
            })
            .sum::<i32>()
    } else {
        0
    };
    let base = percent(
        def.maintenance,
        crate::tactics::maintenance_percent(game, id),
    );
    base.saturating_add(additional)
        .saturating_sub(ordinary_content::unit_maintenance_reduction(
            game, unit.owner,
        ))
        .saturating_sub(crate::civilization::complete::maintenance_discount(
            rules, player,
        ))
        .max(0)
}

/// Full demand is charged once per unit, independent of corps/army size.
pub fn upkeep_demand(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<Key, i32> {
    let mut demand = BTreeMap::<Key, i32>::new();
    for (id, unit) in game.units.iter().filter(|(_, unit)| unit.owner == actor) {
        if crate::civilization::complete::unit_resource_exempt(game, id) {
            continue;
        }
        if let Some(cost) = rules
            .units
            .get(&unit.kind)
            .and_then(|d| d.resource_cost.as_ref())
            && cost.upkeep > 0
        {
            let n = demand.entry(cost.resource.clone()).or_default();
            *n = n.saturating_add(cost.upkeep);
        }
    }
    demand
}

/// Drain stocks after collection and before power generation. All consumers of a
/// resource share the same shortage ratio, avoiding an arbitrary unit-ID priority.
pub fn pay_upkeep(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let demand = upkeep_demand(rules, game, actor);
    let mut facts = BTreeMap::new();
    if let Some(player) = game.players.get_mut(actor) {
        for (resource, demand) in demand {
            let stock = player.resources.entry(resource.clone()).or_default();
            let paid = (*stock).max(0).min(demand);
            *stock = stock.saturating_sub(paid).max(0);
            facts.insert(resource, UpkeepFact { demand, paid });
        }
    }
    game.systems.unit_economy.upkeep.insert(actor, facts);
}

/// Approximation: full fuel shortage costs 10 strength, partial shortages scale
/// linearly, rounding penalties upward. Public docs establish the effect, not its formula.
pub fn shortage_strength(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    if crate::civilization::complete::unit_resource_exempt(game, id) {
        return 0;
    }
    let Some(unit) = game.units.get(id) else {
        return 0;
    };
    let Some(cost) = rules
        .units
        .get(&unit.kind)
        .and_then(|d| d.resource_cost.as_ref())
    else {
        return 0;
    };
    if cost.upkeep <= 0 {
        return 0;
    }
    let fact = game
        .systems
        .unit_economy
        .upkeep
        .get(&unit.owner)
        .and_then(|facts| facts.get(&cost.resource));
    fact.map_or(0, |fact| {
        if fact.demand <= 0 {
            0
        } else {
            -((10_i64 * i64::from((fact.demand - fact.paid).max(0)) + i64::from(fact.demand) - 1)
                / i64::from(fact.demand)) as i32
        }
    })
}

pub fn can_heal(rules: &Ruleset, game: &Game, id: UnitId) -> bool {
    if crate::civilization::complete::unit_resource_exempt(game, id) {
        return true;
    }
    let Some(unit) = game.units.get(id) else {
        return false;
    };
    let Some(cost) = rules
        .units
        .get(&unit.kind)
        .and_then(|d| d.resource_cost.as_ref())
    else {
        return true;
    };
    if cost.upkeep > 0 {
        return game
            .systems
            .unit_economy
            .upkeep
            .get(&unit.owner)
            .and_then(|facts| facts.get(&cost.resource))
            .is_some_and(|fact| fact.paid == fact.demand);
    }
    game.players
        .get(unit.owner)
        .is_some_and(|player| player.resources.get(&cost.resource).copied().unwrap_or(0) > 0)
}

/// Derive extraction and flat resource grants from current map/rules. Occupied
/// city/district/wonder tiles connect a revealed deposit without a matching mine.
pub fn resource_income(rules: &Ruleset, game: &Game, actor: PlayerId) -> BTreeMap<Key, i32> {
    let mut income = BTreeMap::<Key, i32>::new();
    let Some(player) = game.players.get(actor) else {
        return income;
    };
    for plot in game.board.ids() {
        let tile = game.board.get(plot).unwrap();
        if tile.owner != Some(actor) || tile.pillaged {
            continue;
        }
        let Some(key) = &tile.resource else {
            continue;
        };
        let Some(def) = rules.resources.get(key) else {
            continue;
        };
        if def.class != crate::rules::ResourceClass::Strategic
            || def
                .reveal_technology
                .as_ref()
                .is_some_and(|tech| !player.technologies.contains(tech))
        {
            continue;
        }
        let covered = tile.city.is_some() || tile.district.is_some() || tile.wonder.is_some();
        let improved = tile.improvement.as_ref().is_some_and(|improvement| {
            !improvement.pillaged && improvement.kind == def.improvement
        });
        if !covered && !improved {
            continue;
        }
        // Fuel deposits extract three per turn; material deposits two.
        let base = if matches!(key.as_str(), "coal" | "oil" | "uranium") {
            3
        } else {
            2
        };
        let governor = game
            .cities
            .iter()
            .find(|(_, city)| city.owner == actor && city.territory.contains(&plot))
            .map_or(0, |(city, _)| {
                crate::diplomacy::strategic_extraction_bonus(game, city)
            });
        let amount = base
            + governor
            + ordinary_content::resource_accumulation_bonus(game, actor, key)
            + crate::civilization::complete::resource_accumulation_bonus(
                rules, game, actor, key, plot, base,
            )
            + crate::environment::resource_extraction_bonus(game, actor, key);
        *income.entry(key.clone()).or_default() += amount.max(0);
    }
    for (_, effect) in ordinary_content::wonder_effects(game, actor) {
        if let ordinary_content::WonderEffect::Resource(key, amount) = effect {
            *income.entry(key.into()).or_default() += amount;
        }
    }
    for (city, _) in game.cities.iter().filter(|(_, city)| city.owner == actor) {
        let amount = ordinary_content::spaceport_resource_and_power(game, city) as i32;
        if amount > 0 {
            *income.entry("aluminum".into()).or_default() += amount;
        }
    }
    income
}

/// Apply this once per owner upkeep, replacing both the old engine extraction
/// loop and ordinary-content TurnStarted resource grants.
pub fn collect_resources(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let income = resource_income(rules, game, actor);
    let cap = ordinary_content::resource_stockpile_capacity(rules, game, actor);
    if let Some(player) = game.players.get_mut(actor) {
        for (key, amount) in income {
            let stock = player.resources.entry(key).or_default();
            // Existing stock over a newly reduced cap is preserved; no new gains
            // until stock falls below the cap. Capturing a barracks cannot destroy fuel.
            if *stock < cap {
                *stock = stock.saturating_add(amount).min(cap);
            }
        }
    }
}

/// Source-specific permanent exemption, e.g. the Meteor Site reward or units
/// granted by Lincoln's ability. Ordinary grants must not call this by default.
/// The existing typed civilization unit fact is canonical across upgrades/merges.
pub fn grant_resource_exemption(game: &mut Game, id: UnitId) -> Result<(), String> {
    if !game.units.contains(id) {
        return Err("unknown resource-exempt unit".into());
    }
    game.systems
        .civilization
        .units
        .entry(id)
        .or_default()
        .resource_exempt = true;
    Ok(())
}

/// Validate serialized facts without requiring them to match a later unit roster:
/// units may be created, killed, captured or upgraded after upkeep was paid.
pub fn validate(rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (actor, facts) in &game.systems.unit_economy.upkeep {
        if !game.players.contains(*actor) {
            return Err("unit upkeep references missing player".into());
        }
        for (resource, fact) in facts {
            if fact.demand <= 0
                || fact.paid < 0
                || fact.paid > fact.demand
                || !rules.resources.get(resource).is_some_and(|resource| {
                    resource.class == crate::rules::ResourceClass::Strategic
                })
            {
                return Err("invalid unit resource upkeep fact".into());
            }
        }
    }
    Ok(())
}
