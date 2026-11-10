//! Strategic stock and unit costs for the approximate Gathering Storm ruleset.
//!
//! Pure quotes never reserve or spend stock. The engine must pay only after all
//! command checks pass, and retain a production payment with its investment.
use crate::{
    ids::{CityId, PlayerId, UnitId},
    model::{Game, Key},
    ordinary_content::{self, PolicyEffect},
    rules::{Ruleset, UnitClass},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Quantities are whole resources; gold remains in hundredths.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitResourceCost {
    pub resource: Key,
    pub acquisition: i32,
    pub upkeep: i32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourcePayment {
    pub resource: Key,
    pub amount: i32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeQuote {
    pub gold: i32,
    pub resource: Option<ResourcePayment>,
}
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

/// Install after all unit/civilization catalogs. No runtime key-based cost table.
/// Public Civilopedia costs describe Standard speed, the simulator's fixed scale.
pub fn install(rules: &mut Ruleset) {
    for (kind, unit) in &mut rules.units {
        // Rough Riders explicitly need no strategic resource, unlike their template.
        if kind == "rough_rider" {
            unit.requirements.resource = None;
        }
        unit.resource_cost = unit.requirements.resource.as_ref().map(|resource| {
            let upkeep = match resource.as_str() {
                "oil" | "coal" | "aluminum" => 1,
                "uranium" if kind == "giant_death_robot" => 3,
                _ => 0,
            };
            let unique = rules.unique_content.contains_key(kind);
            UnitResourceCost {
                resource: resource.clone(),
                acquisition: if upkeep > 0 {
                    1
                } else if unique {
                    10
                } else {
                    20
                },
                upkeep,
            }
        });
    }
}

fn percent(value: i32, retained: i32) -> i32 {
    ((i64::from(value.max(0)) * i64::from(retained.max(0)) + 99) / 100).min(i64::from(i32::MAX))
        as i32
}
fn upgrade_discount(game: &Game, actor: PlayerId, resource: bool) -> i32 {
    ordinary_content::active_policy_effects(game, actor)
        .filter_map(|effect| match effect {
            PolicyEffect::UpgradeResourceDiscount(n) if resource => Some(n),
            PolicyEffect::UpgradeGoldDiscount(n) if !resource => Some(n),
            _ => None,
        })
        .sum::<i32>()
        .clamp(0, 100)
}

/// Cost to train or purchase one individual unit. Free grants bypass acquisition
/// payment explicitly; they still incur normal upkeep unless their source exempts it.
pub fn acquisition_cost(
    rules: &Ruleset,
    game: &Game,
    city: Option<CityId>,
    kind: &str,
) -> Option<ResourcePayment> {
    let cost = rules.units.get(kind)?.resource_cost.as_ref()?;
    let retained = city.map_or(100, |city| {
        crate::diplomacy::strategic_resource_requirement_percent(game, city)
    });
    let amount = percent(cost.acquisition, retained);
    (amount > 0).then(|| ResourcePayment {
        resource: cost.resource.clone(),
        amount,
    })
}

/// Upgrade quote for the caller-selected legal target; target-chain validation
/// belongs to command validation. Same-resource upgrades do not charge stock.
pub fn upgrade_quote(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    target: &str,
) -> Result<UpgradeQuote, String> {
    let unit = game.units.get(id).ok_or("unknown upgrading unit")?;
    let old = rules
        .units
        .get(&unit.kind)
        .ok_or("unknown old unit definition")?;
    let next = rules
        .units
        .get(target)
        .ok_or("unknown target unit definition")?;
    let size = i32::from(crate::tactics::formation(game, id));
    // Independent approximation: 10 gold + 1.5 times production difference,
    // rounded upward to a multiple of five gold before policy discounts.
    let difference = i64::from(next.cost.saturating_sub(old.cost).max(0));
    let base = ((1000 + difference * 3 / 2 + 499) / 500 * 500)
        .saturating_mul(i64::from(size))
        .min(i64::from(i32::MAX)) as i32;
    let retained = 100 - upgrade_discount(game, unit.owner, false);
    let gold = percent(
        percent(base, retained),
        100 - crate::diplomacy::levied_upgrade_discount(game, id),
    );
    let resource = if crate::civilization::complete::unit_resource_exempt(game, id) {
        None
    } else {
        next.resource_cost.as_ref().and_then(|cost| {
            if old
                .resource_cost
                .as_ref()
                .is_some_and(|old| old.resource == cost.resource)
            {
                return None;
            }
            let amount = percent(
                percent(
                    cost.acquisition.saturating_mul(size),
                    100 - upgrade_discount(game, unit.owner, true),
                ),
                100 - crate::diplomacy::levied_upgrade_discount(game, id),
            );
            (amount > 0).then(|| ResourcePayment {
                resource: cost.resource.clone(),
                amount,
            })
        })
    };
    Ok(UpgradeQuote { gold, resource })
}

pub fn can_pay(game: &Game, actor: PlayerId, payment: Option<&ResourcePayment>) -> bool {
    let Some(player) = game.players.get(actor) else {
        return false;
    };
    payment.is_none_or(|payment| {
        payment.amount >= 0
            && player
                .resources
                .get(&payment.resource)
                .copied()
                .unwrap_or(0)
                >= payment.amount
    })
}
/// All-or-nothing stock subtraction; failed validation never creates stock keys.
pub fn pay_resource(
    game: &mut Game,
    actor: PlayerId,
    payment: Option<&ResourcePayment>,
) -> Result<(), String> {
    if !can_pay(game, actor, payment) {
        return Err("insufficient strategic resource stock".into());
    }
    if let Some(payment) = payment
        && payment.amount > 0
    {
        *game
            .players
            .get_mut(actor)
            .unwrap()
            .resources
            .get_mut(&payment.resource)
            .unwrap() -= payment.amount;
    }
    Ok(())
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
    for def in rules.units.values() {
        if let Some(cost) = &def.resource_cost
            && (cost.acquisition < 0
                || cost.upkeep < 0
                || !rules.resources.get(&cost.resource).is_some_and(|resource| {
                    resource.class == crate::rules::ResourceClass::Strategic
                }))
        {
            return Err("invalid unit strategic resource definition".into());
        }
    }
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
    for (_, player) in game.players.iter() {
        if player.resources.iter().any(|(key, stock)| {
            *stock < 0
                && rules.resources.get(key).is_some_and(|resource| {
                    resource.class == crate::rules::ResourceClass::Strategic
                })
        }) {
            return Err("negative strategic resource stock".into());
        }
    }
    Ok(())
}
