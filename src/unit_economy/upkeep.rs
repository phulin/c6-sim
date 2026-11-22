//! Gold costs and paid strategic upkeep for the current owner roster.
use crate::{
    ids::{PlayerId, UnitId},
    model::{Game, Key},
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value},
    ordinary_content::{self, PolicyEffect},
    rules::{ResourceClass, Ruleset, UnitClass, UnitDef},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Facts from the last settlement of an owner and resource. Stock is recorded
/// separately on the player. Consumer IDs preserve membership across the
/// turn, including units that were removed after they paid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpkeepFact {
    pub demand: i64,
    pub paid: i32,
    pub unfunded_units: u32,
    pub consumers: BTreeSet<UnitId>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub upkeep: BTreeMap<PlayerId, BTreeMap<Key, UpkeepFact>>,
}

impl Rule {
    pub(crate) fn is_unit_gold_maintenance_rule(&self, rules: &Ruleset) -> bool {
        use RecipientCondition::{MilitaryCombatUnit, SameOwner, UnitClass, UnitDomain, UnitKind};
        self.recipient == RecipientKind::Unit
            && self.conditions.contains(&SameOwner)
            && self.conditions.iter().all(|condition| match condition {
                SameOwner | MilitaryCombatUnit | UnitDomain(_) | UnitClass(_) => true,
                UnitKind(kind) => rules.units.contains_key(kind),
                _ => false,
            })
            && !self.operations.is_empty()
            && self.operations.iter().all(|operation| {
                matches!(
                    operation,
                    Operation::Add(
                        Value::UnitGoldMaintenanceReduction(0..)
                            | Value::UnitGoldMaintenanceSurcharge(0..)
                    )
                )
            })
    }

    fn applies_to_owned_unit(&self, unit: Option<(&str, &UnitDef)>) -> bool {
        use RecipientCondition::{MilitaryCombatUnit, SameOwner, UnitClass, UnitDomain, UnitKind};
        self.recipient == RecipientKind::Unit
            && self.conditions.iter().all(|condition| {
                // The owner roster and active policies have the same owner.
                *condition == SameOwner
                    || unit.is_some_and(|(kind, def)| match condition {
                        MilitaryCombatUnit => is_military_combat_unit(def),
                        UnitDomain(domain) => def.domain == *domain,
                        UnitClass(class) => def.class == *class,
                        UnitKind(unit_kind) => kind == unit_kind,
                        _ => false,
                    })
            })
    }
}

impl PolicyEffect {
    /// Without a recipient, returns only adjustments shared by every owned unit.
    pub(crate) fn unit_gold_maintenance_operations(
        &self,
        unit: Option<(&str, &UnitDef)>,
    ) -> impl Iterator<Item = Operation> + '_ {
        let (legacy, operations) = match self {
            Self::UnitGoldMaintenanceModifier(rule) if rule.applies_to_owned_unit(unit) => {
                (None, rule.operations.as_slice())
            }
            Self::UnitMaintenanceReduction(amount) => {
                (Some(Value::UnitGoldMaintenanceReduction(*amount)), &[][..])
            }
            Self::CombatMaintenance(amount)
                if unit.is_some_and(|(_, def)| is_military_combat_unit(def)) =>
            {
                (Some(Value::UnitGoldMaintenanceSurcharge(*amount)), &[][..])
            }
            _ => (None, &[][..]),
        };
        legacy
            .into_iter()
            .map(Operation::Add)
            .chain(operations.iter().copied())
    }
}

fn is_military_combat_unit(def: &UnitDef) -> bool {
    !matches!(
        def.class,
        UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
    ) && (def.melee > 0 || def.ranged > 0 || def.bombard > 0)
}

pub fn gold_maintenance(
    def: &UnitDef,
    formation_percent: i32,
    per_unit_discount: i32,
    combat_surcharge: i32,
) -> i32 {
    let surcharge = if is_military_combat_unit(def) {
        combat_surcharge
    } else {
        0
    };
    adjusted_gold_maintenance(def, formation_percent, per_unit_discount, surcharge)
}

fn adjusted_gold_maintenance(
    def: &UnitDef,
    formation_percent: i32,
    discount: i32,
    surcharge: i32,
) -> i32 {
    // Formation rates can exceed 100%, unlike retained acquisition prices.
    let base = ((i64::from(def.maintenance.max(0)) * i64::from(formation_percent.max(0)) + 99)
        / 100)
        .min(i64::from(i32::MAX)) as i32;
    base.saturating_add(surcharge)
        .saturating_sub(discount)
        .max(0)
}

pub fn total_gold_maintenance(rules: &Ruleset, game: &Game, actor: PlayerId) -> i32 {
    owner_unit_maintenance(rules, game, actor)
        .map(|(id, def, discount, surcharge)| {
            adjusted_gold_maintenance(
                def,
                crate::tactics::maintenance_percent(game, id),
                discount,
                surcharge,
            )
        })
        .fold(0, i32::saturating_add)
}

pub(crate) fn bankruptcy_candidates<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = UnitId> + 'a {
    owner_unit_maintenance(rules, game, actor)
        .filter_map(|(id, def, discount, _)| (def.maintenance > discount).then_some(id))
}

fn owner_unit_maintenance<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = (UnitId, &'a UnitDef, i32, i32)> + 'a {
    let player = game
        .players
        .get(actor)
        .filter(|p| p.kind.uses_gold_budget());
    let trait_discount = player.map_or(0, |player| {
        crate::civilization::complete::maintenance_discount(rules, player)
    });
    let policy_effects: Vec<_> = ordinary_content::active_policy_effects(rules, game, actor)
        .filter(|effect| {
            matches!(
                effect,
                PolicyEffect::UnitGoldMaintenanceModifier(_)
                    | PolicyEffect::UnitMaintenanceReduction(_)
                    | PolicyEffect::CombatMaintenance(_)
            )
        })
        .collect();
    player
        .into_iter()
        .flat_map(|player| &player.units)
        .filter_map(move |&id| {
            let unit = game.units.get(id).filter(|unit| unit.owner == actor)?;
            let def = rules.units.get(&unit.kind)?;
            let mut discount = trait_discount;
            let mut surcharge: i32 = 0;
            for operation in policy_effects
                .iter()
                .flat_map(|effect| effect.unit_gold_maintenance_operations(Some((&unit.kind, def))))
            {
                match operation {
                    Operation::Add(Value::UnitGoldMaintenanceReduction(amount)) => {
                        discount = discount.saturating_add(amount);
                    }
                    Operation::Add(Value::UnitGoldMaintenanceSurcharge(amount)) => {
                        surcharge = surcharge.saturating_add(amount);
                    }
                    _ => {}
                }
            }
            Some((id, def, discount, surcharge))
        })
}

fn pay_upkeep(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let Some(player) = game.players.get(actor) else {
        return;
    };
    let mut demand = BTreeMap::<&str, Vec<(i32, UnitId)>>::new();
    for &id in &player.units {
        if crate::civilization::complete::unit_resource_exempt(game, id) {
            continue;
        }
        let Some(unit) = game.units.get(id).filter(|unit| unit.owner == actor) else {
            continue;
        };
        if let Some(cost) = rules
            .units
            .get(&unit.kind)
            .and_then(|def| def.resource_cost.as_ref())
            && cost.upkeep > 0
        {
            demand
                .entry(&cost.resource)
                .or_default()
                .push((cost.upkeep, id));
        }
    }
    let mut facts = BTreeMap::new();
    for (resource, mut roster) in demand {
        // A custom roster can have several upkeep rates for one resource.
        // Cheapest units are funded first, with stable IDs breaking ties.
        roster.sort_unstable();
        let stock = game
            .players
            .get_mut(actor)
            .unwrap()
            .resources
            .entry(resource.into())
            .or_default();
        let needed: i64 = roster.iter().map(|&(amount, _)| i64::from(amount)).sum();
        let paid = i64::from((*stock).max(0)).min(needed) as i32;
        let mut remainder = paid;
        let mut unfunded_units = 0u32;
        let mut consumers = BTreeSet::new();
        for (amount, id) in roster {
            if remainder < amount {
                unfunded_units += 1;
            }
            remainder = remainder.saturating_sub(amount).max(0);
            consumers.insert(id);
        }
        *stock = stock.saturating_sub(paid).max(0);
        crate::environment::record_unit_resource_burn(game, actor, resource, paid);
        facts.insert(
            resource.into(),
            UpkeepFact {
                demand: needed,
                paid,
                unfunded_units,
                consumers,
            },
        );
    }
    if facts.is_empty() {
        game.systems.unit_economy.upkeep.remove(&actor);
    } else {
        game.systems.unit_economy.upkeep.insert(actor, facts);
    }
}

/// Runs once during the owner's economy settlement, before purchasing power.
pub fn settle_resources(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    super::resources::collect_resources(rules, game, actor);
    pay_upkeep(rules, game, actor);
}

fn paid_fact<'g>(
    game: &'g Game,
    actor: PlayerId,
    resource: &str,
    id: UnitId,
) -> Option<&'g UpkeepFact> {
    game.systems
        .unit_economy
        .upkeep
        .get(&actor)?
        .get(resource)
        .filter(|fact| fact.consumers.contains(&id))
}

/// Every member of the paid roster shares one penalty per unfunded unit,
/// capped at 20. Newly acquired or changed-fuel units have no settlement yet.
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
        .and_then(|def| def.resource_cost.as_ref())
    else {
        return 0;
    };
    if cost.upkeep <= 0 {
        return 0;
    }
    paid_fact(game, unit.owner, &cost.resource, id)
        .map_or(0, |fact| -(fact.unfunded_units.min(20) as i32))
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
        .and_then(|def| def.resource_cost.as_ref())
    else {
        return true;
    };
    // Recovery requires a remaining resource even when maintenance was paid.
    let stock = game
        .players
        .get(unit.owner)
        .and_then(|player| player.resources.get(&cost.resource))
        .copied()
        .unwrap_or(0);
    stock > 0
        && (cost.upkeep == 0
            || paid_fact(game, unit.owner, &cost.resource, id)
                .is_none_or(|fact| fact.unfunded_units == 0))
}

pub fn validate(rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (actor, facts) in &game.systems.unit_economy.upkeep {
        if !game.players.contains(*actor) || facts.is_empty() {
            return Err("unit upkeep references missing player or has no facts".into());
        }
        let mut seen = BTreeSet::new();
        for (resource, fact) in facts {
            let count = fact.consumers.len();
            if count == 0
                || count > fact.demand.max(0) as usize
                || fact.paid < 0
                || i64::from(fact.paid) > fact.demand
                || fact.unfunded_units as usize > count
                || i64::from(fact.unfunded_units) > fact.demand - i64::from(fact.paid)
                || (i64::from(fact.paid) == fact.demand) != (fact.unfunded_units == 0)
                || fact.consumers.iter().any(|id| !seen.insert(*id))
                || !rules
                    .resources
                    .get(resource)
                    .is_some_and(|def| def.class == ResourceClass::Strategic)
            {
                return Err("invalid unit resource upkeep fact".into());
            }
        }
    }
    Ok(())
}
