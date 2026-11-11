//! Quotes and funding for the approximate Gathering Storm unit economy.
//!
//! Calculation uses definitions, owned funds, and explicit facts. The adapter
//! reads world state and performs neither price calculation nor affordability checks.
use crate::{
    model::{Key, Player, Unit},
    ordinary_content::{self, PolicyEffect},
    rules::{ResourceClass, Ruleset, UnitDef},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub mod adapter;
mod observation;
mod resources;
mod upkeep;
pub use observation::observed_upgrades;
pub use resources::resource_income;
pub(crate) use resources::{connected_deposit, resource_revealed};
pub use upkeep::{
    State, UpkeepFact, can_heal, gold_maintenance, settle_resources, shortage_strength,
    total_gold_maintenance, validate,
};

/// Quantities are whole resources. Gold costs elsewhere are in hundredths.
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

/// Percentage discounts declared by a policy definition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeDiscount {
    pub gold: i32,
    pub resource: i32,
}

/// Owned unit facts for which the quote cannot infer a value from a unit definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeFacts {
    pub formation_size: u8,
    pub levied_discount: i32,
    pub resource_exempt: bool,
}
impl Default for UpgradeFacts {
    fn default() -> Self {
        Self {
            formation_size: 1,
            levied_discount: 0,
            resource_exempt: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeQuote {
    pub gold: i32,
    pub resource: Option<ResourcePayment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradePlan<'a> {
    pub target: &'a str,
    pub quote: UpgradeQuote,
}

/// Compile Standard speed metadata after the stock catalog has installed its unit
/// replacements. Policy rules are read at installation only. Unit definitions
/// then hold the sole strategic-resource requirement for each unit kind.
pub fn install(rules: &mut Ruleset) -> Result<(), String> {
    for (kind, unit) in &mut rules.units {
        let legacy = unit.requirements.resource.take();
        // Rough Rider explicitly needs no resource, unlike its template.
        if kind == "rough_rider" {
            unit.resource_cost = None;
            continue;
        }
        if let Some(resource) = legacy {
            let upkeep = match resource.as_str() {
                "oil" | "coal" | "aluminum" => 1,
                "uranium" if kind == "giant_death_robot" => 3,
                _ => 0,
            };
            let unique = rules.unique_content.contains_key(kind);
            let acquisition = if upkeep > 0 {
                1
            } else if unique {
                10
            } else {
                20
            };
            unit.resource_cost = Some(UnitResourceCost {
                resource,
                acquisition,
                upkeep,
            });
        }
    }
    for policy in ordinary_content::policy_rules() {
        if let Some(def) = rules.policies.get_mut(policy.key) {
            for effect in &policy.effects {
                match *effect {
                    PolicyEffect::UpgradeGoldDiscount(percent) => {
                        def.unit_upgrade_discount.gold = percent
                    }
                    PolicyEffect::UpgradeResourceDiscount(percent) => {
                        def.unit_upgrade_discount.resource = percent
                    }
                    _ => {}
                }
            }
        }
    }
    validate_registry(rules)
}

pub fn validate_registry(rules: &Ruleset) -> Result<(), String> {
    for (key, def) in &rules.units {
        if def.requirements.resource.is_some() {
            return Err(format!("unit {key} uses a legacy resource requirement"));
        }
        if let Some(cost) = &def.resource_cost
            && (cost.acquisition < 0
                || cost.upkeep < 0
                || (cost.acquisition == 0 && cost.upkeep == 0)
                || !rules
                    .resources
                    .get(&cost.resource)
                    .is_some_and(|r| r.class == ResourceClass::Strategic))
        {
            return Err(format!("unit {key} has an invalid strategic resource cost"));
        }
    }
    for (key, policy) in &rules.policies {
        let discount = policy.unit_upgrade_discount;
        if !(0..=100).contains(&discount.gold) || !(0..=100).contains(&discount.resource) {
            return Err(format!("policy {key} has an invalid unit upgrade discount"));
        }
    }
    Ok(())
}

fn percent(value: i32, retained: i32) -> i32 {
    ((i64::from(value.max(0)) * i64::from(retained.clamp(0, 100)) + 99) / 100) as i32
}

fn resource_payment(cost: &UnitResourceCost, amount: i32) -> Option<ResourcePayment> {
    (amount > 0).then(|| ResourcePayment {
        resource: cost.resource.clone(),
        amount,
    })
}

/// Quote the stock payment for a new training commitment or purchase.
/// A resumed commitment already has its payment recorded with its investment.
/// A grant bypasses this charge through its acquisition source.
pub fn acquisition_cost(def: &UnitDef, resource_retained_percent: i32) -> Option<ResourcePayment> {
    let cost = def.resource_cost.as_ref()?;
    resource_payment(cost, percent(cost.acquisition, resource_retained_percent))
}

pub fn policy_upgrade_discount(rules: &Ruleset, policies: &BTreeSet<Key>) -> UpgradeDiscount {
    let mut result = UpgradeDiscount::default();
    for policy in policies.iter().filter_map(|key| rules.policies.get(key)) {
        result.gold = (result.gold + policy.unit_upgrade_discount.gold).min(100);
        result.resource = (result.resource + policy.unit_upgrade_discount.resource).min(100);
    }
    result
}

/// Same-resource upgrades retain that resource. Formation size increases both
/// upgrade costs. The levy modifier is applied after the ordinary card discount.
pub fn upgrade_quote(
    old: &UnitDef,
    next: &UnitDef,
    discount: UpgradeDiscount,
    facts: UpgradeFacts,
) -> UpgradeQuote {
    let size = i32::from(facts.formation_size.clamp(1, 3));
    // Standard-speed approximation fitted to public Gathering Storm examples.
    // Formation upgrades multiply the individual's complete price.
    let difference = (i64::from(next.cost) - i64::from(old.cost)).max(0);
    let base = ((1000 + 2 * difference) * i64::from(size)).min(i64::from(i32::MAX)) as i32;
    let levy_retained = 100 - facts.levied_discount.clamp(0, 100);
    let gold = percent(
        percent(base, 100 - discount.gold.clamp(0, 100)),
        levy_retained,
    );
    let resource = next.resource_cost.as_ref().and_then(|cost| {
        if facts.resource_exempt
            || old
                .resource_cost
                .as_ref()
                .is_some_and(|old| old.resource == cost.resource)
        {
            return None;
        }
        let base = cost.acquisition.saturating_mul(size);
        let amount = percent(
            percent(base, 100 - discount.resource.clamp(0, 100)),
            levy_retained,
        );
        resource_payment(cost, amount)
    });
    UpgradeQuote { gold, resource }
}

/// Shared preflight for an owned unit's direct upgrade. The caller supplies
/// territory ownership and authoritative or observed facts about that unit.
pub fn plan_upgrade<'r>(
    rules: &'r Ruleset,
    unit: &Unit,
    player: &Player,
    friendly_territory: bool,
    facts: UpgradeFacts,
) -> Result<UpgradePlan<'r>, String> {
    if unit.movement.is_empty() || !friendly_territory {
        return Err("upgrade requires movement and friendly territory".into());
    }
    let old = rules
        .units
        .get(&unit.kind)
        .ok_or("unknown unit definition")?;
    let base = old.upgrades_to.as_deref().ok_or("unit has no upgrade")?;
    let target = crate::civilization::replacement_for(
        rules,
        player,
        crate::civilization::ContentKind::Unit,
        base,
    );
    let next = rules
        .units
        .get(target)
        .ok_or("unknown upgrade definition")?;
    if next
        .requirements
        .technology
        .as_ref()
        .is_some_and(|key| !player.technologies.contains(key))
        || next
            .requirements
            .civic
            .as_ref()
            .is_some_and(|key| !player.civics.contains(key))
    {
        return Err("upgrade research requirements missing".into());
    }
    let quote = upgrade_quote(
        old,
        next,
        policy_upgrade_discount(rules, &player.policies),
        facts,
    );
    if !can_afford_upgrade(player.gold, &player.resources, &quote) {
        return Err("insufficient gold or strategic stock for upgrade".into());
    }
    Ok(UpgradePlan { target, quote })
}

pub fn can_pay(stock: &BTreeMap<Key, i32>, payment: Option<&ResourcePayment>) -> bool {
    payment.is_none_or(|payment| {
        payment.amount >= 0 && stock.get(&payment.resource).copied().unwrap_or(0) >= payment.amount
    })
}

/// Failed validation leaves the stockpile intact, including absent stock keys.
pub fn pay_resource(
    stock: &mut BTreeMap<Key, i32>,
    payment: Option<&ResourcePayment>,
) -> Result<(), String> {
    if !can_pay(stock, payment) {
        return Err("insufficient strategic resource stock".into());
    }
    if let Some(payment) = payment.filter(|payment| payment.amount > 0) {
        *stock
            .get_mut(&payment.resource)
            .expect("checked resource stock") -= payment.amount;
    }
    Ok(())
}

pub fn can_afford_upgrade(gold: i32, stock: &BTreeMap<Key, i32>, quote: &UpgradeQuote) -> bool {
    quote.gold >= 0
        && (quote.gold == 0 || gold >= quote.gold)
        && can_pay(stock, quote.resource.as_ref())
}

/// Both balances are checked before either balance changes.
pub fn pay_upgrade(
    gold: &mut i32,
    stock: &mut BTreeMap<Key, i32>,
    quote: &UpgradeQuote,
) -> Result<(), String> {
    if !can_afford_upgrade(*gold, stock, quote) {
        return Err("insufficient gold or strategic stock for upgrade".into());
    }
    pay_resource(stock, quote.resource.as_ref())?;
    *gold -= quote.gold;
    Ok(())
}
