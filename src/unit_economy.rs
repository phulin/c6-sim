//! Quotes and funding for the approximate Gathering Storm unit economy.
//!
//! Calculation uses definitions, owned funds, and explicit facts. The adapter
//! reads world state and performs neither price calculation nor affordability checks.
use crate::{
    civilization::{ContentAccess, ContentKind},
    formation_production::CityResourceTerms,
    ids::PlayerId,
    model::{Key, Player, PlayerKind, Plot, Unit, UnitOrder},
    modifier::UpgradeCostChannel,
    ordinary_content::PolicyEffect,
    rules::{
        ResourceClass, Ruleset, UnitClass, UnitDef,
        compiled_units::{CompiledUnitAccess, UnitType, UnitTypeId},
    },
    territory::Territory,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub mod adapter;
mod resources;
mod upkeep;
pub use resources::resource_income;
pub(crate) use resources::{
    collect_resources, scale_resource_cost, scale_standard_amount, strategic_offer_limit,
    trim_stockpile,
};
pub use upkeep::{
    State, UpkeepFact, can_heal, gold_maintenance, settle_resources, shortage_strength,
    total_gold_maintenance, validate,
};
pub(crate) use upkeep::{bankruptcy_candidates, pay_upkeep, stock_owner_maintenance_discount};

/// Definition/research availability, independent of funds, stock and deployment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitAvailability {
    pub owned_identity: bool,
    pub unlocked: bool,
    pub hard_obsolete: bool,
    pub acquisition: crate::rules::UnitAcquisition,
}
impl UnitAvailability {
    pub fn can_acquire(self) -> bool {
        self.owned_identity && self.unlocked && !self.hard_obsolete
    }
    pub fn can_train(self) -> bool {
        self.can_acquire() && self.acquisition == crate::rules::UnitAcquisition::Trainable
    }
    /// Missing unlocks, funds, stock and deployment space are never permanent.
    pub fn permanently_unavailable(self) -> bool {
        !self.owned_identity || self.hard_obsolete
    }
}

/// Shared immutable lifecycle kernel for every civilization and editable unit.
/// Identity authority remains `civilization::content_available`; replacements
/// are evaluated using their own definitions, never the replaced base's unlock.
pub fn availability(rules: &Ruleset, player: &Player, kind: &str) -> Option<UnitAvailability> {
    availability_with_content(&ContentAccess::new(rules, player), kind)
}

pub(crate) fn availability_with_content(
    content: &ContentAccess<'_>,
    kind: &str,
) -> Option<UnitAvailability> {
    let def = content.rules.units.get(kind)?;
    Some(availability_for_definition(content, kind, def))
}

pub(crate) fn availability_for_definition(
    content: &ContentAccess<'_>,
    kind: &str,
    def: &UnitDef,
) -> UnitAvailability {
    UnitAvailability {
        owned_identity: content.available(ContentKind::Unit, kind),
        unlocked: unlocked(content.player, def),
        hard_obsolete: hard_obsolete(content.player, def),
        acquisition: def.acquisition,
    }
}

pub(crate) fn compiled_availability(
    units: &CompiledUnitAccess<'_, '_, '_>,
    id: UnitTypeId,
    unit: &UnitType<'_>,
) -> UnitAvailability {
    let (unlocked, hard_obsolete) = units.research_status(id, unit);
    UnitAvailability {
        owned_identity: units.available_to_owner(id, unit),
        unlocked,
        hard_obsolete,
        acquisition: unit.definition.acquisition,
    }
}

pub(crate) fn legacy_resource_requirement_met(player: &Player, def: &UnitDef) -> bool {
    def.requirements
        .resource
        .as_deref()
        .is_none_or(|key| crate::query::has_resource(player, key))
}

pub(crate) fn unlocked(player: &Player, def: &UnitDef) -> bool {
    crate::query::research_requirements_met(player, &def.requirements)
}

pub(crate) fn hard_obsolete(player: &Player, def: &UnitDef) -> bool {
    def.obsolete_technology
        .as_ref()
        .is_some_and(|key| player.technologies.contains(key))
        || def
            .obsolete_civic
            .as_ref()
            .is_some_and(|key| player.civics.contains(key))
}

pub(crate) fn can_recruit_definition(
    unlocked: impl FnOnce() -> bool,
    hard_obsolete: impl FnOnce() -> bool,
    resource_requirement_met: impl FnOnce() -> bool,
    owned_identity: impl FnOnce() -> bool,
) -> bool {
    unlocked() && !hard_obsolete() && resource_requirement_met() && owned_identity()
}

/// Strategically fundable successors for fresh training at the same rank.
/// City recruitment gates are checked separately by the acquisition caller.
pub(crate) fn fundable_training_successors(
    content: &ContentAccess<'_>,
    units: Option<&CompiledUnitAccess<'_, '_, '_>>,
    order: &UnitOrder,
    resource_terms: CityResourceTerms,
    speed_percent: u32,
) -> Vec<UnitOrder> {
    if let Some(units) = units {
        return compiled_training_successors(content, units, order, resource_terms, speed_percent);
    }
    let (rules, player) = (content.rules, content.player);
    let Some(source) = rules
        .units
        .get(order.as_str())
        .filter(|def| has_training_progression(def.class))
    else {
        return Vec::new();
    };
    let mut current = source;
    let mut visited = BTreeSet::new();
    let mut candidates = Vec::new();
    while let Some(base) = current.upgrades_to.as_deref() {
        let next = content.replacement_for(ContentKind::Unit, base);
        if next == order.as_str() || !visited.insert(next) {
            return Vec::new();
        }
        let Some(definition) = rules.units.get(next) else {
            break;
        };
        let state = availability_for_definition(content, next, definition);
        if !state.owned_identity || !state.unlocked {
            break;
        }
        current = definition;
        if state.can_train() && same_training_role(source, current) {
            let successor = UnitOrder::new(next, order.formation);
            let payment = resource_terms.cost(rules, current, &successor, speed_percent);
            if can_pay_available(player, payment.as_ref()) {
                candidates.push(successor);
            }
        }
    }
    candidates
}

fn has_training_progression(class: UnitClass) -> bool {
    !matches!(class, UnitClass::Civilian | UnitClass::Religious)
}

fn same_training_role(source: &UnitDef, successor: &UnitDef) -> bool {
    successor.domain == source.domain
        && has_training_progression(successor.class)
        && (successor.class == UnitClass::Support) == (source.class == UnitClass::Support)
}

fn compiled_training_successors(
    content: &ContentAccess<'_>,
    units: &CompiledUnitAccess<'_, '_, '_>,
    order: &UnitOrder,
    resource_terms: CityResourceTerms,
    speed_percent: u32,
) -> Vec<UnitOrder> {
    let Some((source_id, source)) = units.entry_for(&order.kind) else {
        return Vec::new();
    };
    if !has_training_progression(source.definition.class) {
        return Vec::new();
    }
    let mut current = source;
    let mut visited = Vec::new();
    let mut candidates = Vec::new();
    while let Some((id, next)) = units.upgrade(current) {
        if id == source_id || visited.contains(&id) {
            return Vec::new();
        }
        let state = compiled_availability(units, id, next);
        if !state.owned_identity || !state.unlocked {
            break;
        }
        if state.can_train() && same_training_role(source.definition, next.definition) {
            let successor = UnitOrder::new(units.kind(id), order.formation);
            let payment =
                resource_terms.cost(content.rules, next.definition, &successor, speed_percent);
            if can_pay_available(content.player, payment.as_ref()) {
                candidates.push(successor);
            }
        }
        visited.push(id);
        current = next;
    }
    candidates
}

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

/// Aggregated percentage discounts from the owner's eligible upgrade policies.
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

fn known_friendly_upgrade_plot(
    visible: bool,
    known_tile: Option<&Plot>,
    territory: impl FnOnce(Option<PlayerId>) -> Territory,
) -> bool {
    visible && known_tile.is_some_and(|tile| territory(tile.owner).is_friendly())
}

/// Compile Standard speed metadata after the stock catalog has installed its unit
/// replacements. Unit definitions then hold the sole strategic-resource requirement for each unit kind.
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
    Ok(())
}

pub(crate) fn retained_resource_amount(value: i32, retained: i32) -> i32 {
    ((i64::from(value.max(0)) * i64::from(retained.clamp(0, 100)) + 99) / 100) as i32
}

fn resource_payment(cost: &UnitResourceCost, amount: i32) -> Option<ResourcePayment> {
    (amount > 0).then(|| ResourcePayment {
        resource: cost.resource.clone(),
        amount,
    })
}

/// Quote strategic resources for training or purchasing a unit.
/// City production uses the live quote when a commitment starts or is spent.
pub fn acquisition_cost(def: &UnitDef, resource_retained_percent: i32) -> Option<ResourcePayment> {
    acquisition_cost_at_speed(def, resource_retained_percent, 100)
}

pub fn acquisition_cost_at_speed(
    def: &UnitDef,
    resource_retained_percent: i32,
    speed_percent: u32,
) -> Option<ResourcePayment> {
    let cost = def.resource_cost.as_ref()?;
    resource_payment(
        cost,
        retained_resource_amount(
            scale_resource_cost(cost.acquisition, speed_percent),
            resource_retained_percent,
        ),
    )
}

/// Resolve the discount for an eligible owned field upgrade from eligible policy keys.
pub fn policy_upgrade_discount(rules: &Ruleset, policies: &BTreeSet<Key>) -> UpgradeDiscount {
    let mut result = UpgradeDiscount::default();
    for (channel, percent) in policies
        .iter()
        .filter_map(|key| rules.policies.get(key))
        .flat_map(|policy| &policy.effects)
        .filter_map(|effect| match *effect {
            PolicyEffect::UpgradeCostModifier(modifier) => modifier.discount(),
            PolicyEffect::UpgradeGoldDiscount(percent) => Some((UpgradeCostChannel::Gold, percent)),
            PolicyEffect::UpgradeResourceDiscount(percent) => {
                Some((UpgradeCostChannel::StrategicResource, percent))
            }
            _ => None,
        })
    {
        let discount = match channel {
            UpgradeCostChannel::Gold => &mut result.gold,
            UpgradeCostChannel::StrategicResource => &mut result.resource,
        };
        *discount = discount.saturating_add(percent).min(100);
    }
    result
}

/// Standalone upgrade quote using authored rules. Same-resource upgrades retain
/// that resource and formation size increases both upgrade costs.
pub fn upgrade_quote(
    old: &UnitDef,
    next: &UnitDef,
    discount: UpgradeDiscount,
    facts: UpgradeFacts,
) -> UpgradeQuote {
    upgrade_quote_at_speed(old, next, discount, facts, 100)
}

/// Field upgrade quote at Game Speed before owner-specific production changes.
pub fn upgrade_quote_at_speed(
    old: &UnitDef,
    next: &UnitDef,
    discount: UpgradeDiscount,
    facts: UpgradeFacts,
    speed_percent: u32,
) -> UpgradeQuote {
    let production_costs = (
        crate::query::scale_production_cost(old.cost, speed_percent),
        crate::query::scale_production_cost(next.cost, speed_percent),
    );
    upgrade_quote_with_costs(
        old,
        next,
        production_costs,
        discount,
        facts,
        speed_percent,
        false,
    )
}

fn upgrade_quote_with_costs(
    old: &UnitDef,
    next: &UnitDef,
    (old_cost, next_cost): (i32, i32),
    discount: UpgradeDiscount,
    facts: UpgradeFacts,
    speed_percent: u32,
    stock: bool,
) -> UpgradeQuote {
    let size = i32::from(facts.formation_size.clamp(1, 3));
    let difference = (i128::from(next_cost) - i128::from(old_cost)).max(0);
    let base = (10 * i128::from(speed_percent) + 2 * difference) * i128::from(size);
    let levy_retained = 100 - facts.levied_discount.clamp(0, 100);
    let after_policy = base * i128::from(100 - discount.gold.clamp(0, 100));
    let minimum = 15 * i128::from(speed_percent) * 100;
    let after_levy = after_policy.max(minimum) * i128::from(levy_retained);
    let gold = (after_levy / (100 * 100 * 500) * 500).min(i128::from(i32::MAX / 500 * 500)) as i32;
    let resource = upgrade_resource_payment(old, next, discount, facts, speed_percent, stock);
    UpgradeQuote { gold, resource }
}

fn upgrade_resource_payment(
    old: &UnitDef,
    next: &UnitDef,
    discount: UpgradeDiscount,
    facts: UpgradeFacts,
    speed_percent: u32,
    stock: bool,
) -> Option<ResourcePayment> {
    next.resource_cost.as_ref().and_then(|cost| {
        if facts.resource_exempt
            || old
                .resource_cost
                .as_ref()
                .is_some_and(|old| old.resource == cost.resource)
        {
            return None;
        }
        let size = i32::from(facts.formation_size.clamp(1, 3));
        let levy_retained = 100 - facts.levied_discount.clamp(0, 100);
        let base = scale_resource_cost(cost.acquisition, speed_percent).saturating_mul(size);
        let policy_discount = discount.resource.clamp(0, 100);
        let amount = if stock {
            let after_levy = i64::from(base) * i64::from(levy_retained) / 100;
            let saved = after_levy * i64::from(policy_discount) / 100;
            (after_levy - saved).max(i64::from(after_levy > 0)) as i32
        } else {
            retained_resource_amount(
                retained_resource_amount(base, 100 - policy_discount),
                levy_retained,
            )
        };
        resource_payment(cost, amount)
    })
}

/// Follow the owner's consecutively researched upgrade edges. Training cutoffs
/// do not break the chain, and affordability is checked at its endpoint.
fn upgrade_target<'r>(
    rules: &'r Ruleset,
    player: &Player,
    source: &str,
) -> Result<&'r str, String> {
    let (mut current, _) = rules
        .units
        .get_key_value(source)
        .ok_or("unknown unit definition")?;
    let mut visited = BTreeSet::from([current.as_str()]);
    let mut selected = None;
    loop {
        let Some(base) = rules.units[current].upgrades_to.as_deref() else {
            return selected.ok_or_else(|| "unit has no upgrade".into());
        };
        if !rules.units.contains_key(base) {
            return Err("unknown upgrade definition".into());
        }
        let target = crate::civilization::replacement_for(
            rules,
            player,
            crate::civilization::ContentKind::Unit,
            base,
        );
        let state = availability(rules, player, target).ok_or("unknown upgrade definition")?;
        if !visited.insert(target) {
            return Err("cycle in owner-resolved upgrade graph".into());
        }
        if !state.owned_identity {
            return Err("upgrade identity unavailable to owner".into());
        }
        if !state.unlocked {
            return selected.ok_or_else(|| "upgrade research requirements missing".into());
        }
        selected = Some(target);
        current = rules.units.get_key_value(target).unwrap().0;
    }
}

/// Shared preflight for an owned unit's atomic field upgrade. The caller supplies
/// territory ownership, currently eligible policy identities, and authoritative
/// or observed facts about that unit.
pub fn plan_upgrade<'r>(
    rules: &'r Ruleset,
    unit: &Unit,
    player: &Player,
    friendly_territory: bool,
    eligible_policies: &BTreeSet<Key>,
    facts: UpgradeFacts,
) -> Result<UpgradePlan<'r>, String> {
    plan_upgrade_at_speed(
        rules,
        unit,
        player,
        friendly_territory,
        eligible_policies,
        facts,
        100,
    )
}

pub fn plan_upgrade_at_speed<'r>(
    rules: &'r Ruleset,
    unit: &Unit,
    player: &Player,
    friendly_territory: bool,
    eligible_policies: &BTreeSet<Key>,
    mut facts: UpgradeFacts,
    speed_percent: u32,
) -> Result<UpgradePlan<'r>, String> {
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    if stock {
        if !player.alive || unit.hp <= 0 {
            return Err("upgrade requires a living unit and owner".into());
        }
        if player.kind == PlayerKind::Barbarian {
            return Err("Barbarian units cannot use field upgrades".into());
        }
        facts.resource_exempt |= player.kind == PlayerKind::CityState;
    }
    if unit.movement.is_empty() || !friendly_territory {
        return Err("upgrade requires movement and friendly territory".into());
    }
    let old = rules
        .units
        .get(unit.kind.as_str())
        .ok_or("unknown unit definition")?;
    let target = upgrade_target(rules, player, &unit.kind)?;
    let next = &rules.units[target];
    if target == "archaeologist" {
        return Err("field upgrade cannot provide an Archaeologist's source museum".into());
    }
    if facts.formation_size > 1
        && (!crate::tactics::military_kind(rules, target)
            || next.domain == crate::rules::Domain::Air
            || next.class == crate::rules::UnitClass::GiantDeathRobot)
    {
        return Err("upgrade target cannot retain the military formation".into());
    }
    let policy_cost_percent = eligible_policies
        .iter()
        .filter(|key| !crate::ordinary_content::stock_flower_power(rules, key))
        .filter_map(|key| rules.policies.get(key))
        .flat_map(|policy| &policy.effects)
        .filter_map(|effect| match *effect {
            PolicyEffect::UnitProductionCostPercent(percent) => Some(percent),
            _ => None,
        })
        .sum();
    let current_cost = |key: &str, def| {
        let order = UnitOrder::from(key.to_owned());
        let percent = if crate::ordinary_content::land_unit_cost_applies(key, Some(def)) {
            policy_cost_percent
        } else {
            0
        };
        let basis = crate::query::unit_production_cost_basis(def, &order, percent);
        crate::query::scale_production_cost(basis, speed_percent)
    };
    let quote = upgrade_quote_with_costs(
        old,
        next,
        (current_cost(&unit.kind, old), current_cost(target, next)),
        policy_upgrade_discount(rules, eligible_policies),
        facts,
        speed_percent,
        stock,
    );
    // A stock governing city checks its resource pool even for a zero charge.
    let unfunded_stock_resource = stock
        && !facts.resource_exempt
        && quote.resource.is_none()
        && next
            .resource_cost
            .as_ref()
            .is_some_and(|cost| player.available_resource(&cost.resource) < 0);
    if unfunded_stock_resource || !can_afford_upgrade(player, &quote) {
        return Err("insufficient gold or strategic stock for upgrade".into());
    }
    Ok(UpgradePlan { target, quote })
}

pub(crate) fn can_pay_available(player: &Player, payment: Option<&ResourcePayment>) -> bool {
    payment.is_none_or(|payment| can_spend_available(player, &payment.resource, payment.amount))
}

fn can_spend_available(player: &Player, resource: &str, amount: i32) -> bool {
    amount == 0 || amount > 0 && player.available_resource(resource) >= amount
}

/// Failed validation leaves both raw stock and reservations intact.
pub(crate) fn spend_available(
    player: &mut Player,
    resource: &str,
    amount: i32,
) -> Result<(), String> {
    if !can_spend_available(player, resource, amount) {
        return Err("insufficient strategic resource stock".into());
    }
    player.resources.deduct_clamped(resource, amount);
    Ok(())
}

pub fn pay_resource(player: &mut Player, payment: Option<&ResourcePayment>) -> Result<(), String> {
    if let Some(payment) = payment {
        spend_available(player, &payment.resource, payment.amount)?;
    }
    Ok(())
}

pub fn can_afford_upgrade(player: &Player, quote: &UpgradeQuote) -> bool {
    quote.gold >= 0
        && (quote.gold == 0 || player.gold.cents() >= quote.gold)
        && can_pay_available(player, quote.resource.as_ref())
}

/// Both balances are checked before either balance changes.
pub fn pay_upgrade(player: &mut Player, quote: &UpgradeQuote) -> Result<(), String> {
    if !can_afford_upgrade(player, quote) {
        return Err("insufficient gold or strategic stock for upgrade".into());
    }
    pay_resource(player, quote.resource.as_ref())?;
    player.gold.spend_cents(quote.gold);
    Ok(())
}
