//! Unit production *rate* rules. Costs, purchases and maintenance are separate domains.
//!
//! The evaluator matches production rules against domain state and explicit facts.
//! The adapter resolves world facts.
use crate::model::{CivilizationKind, GovernmentKind, LeaderKind};
use crate::model::UnitKind;
use crate::{
    diplomacy::CityStateCategory,
    ids::PlotId,
    model::{City, DistrictKind, Era, Key, Player, ResourceKind, WonderKind},
    modifier::{
        Condition, Context, Effect, ItemProductionTarget, Modifier, Operation, Target, Value,
    },
    ordinary_content::{PolicyEffect, ProductionSelector},
    production::{government_factor_q8, mul_q8, percent_q8},
    rules::{Domain, FormationClass, Ruleset, UnitClass, UnitDef},
};
use serde::{Deserialize, Serialize};
use std::ops::RangeBounds;

pub mod adapter;
pub mod catalog;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProductionRuleSource {
    Policy(crate::model::PolicyKind),
    Government(GovernmentKind),
    Civilization(CivilizationKind),
    Leader(LeaderKind),
    CityStateLeader,
    Wonder(WonderKind),
    District(DistrictKind),
    Building(crate::model::BuildingKind),
    Pantheon(crate::religion::BeliefId),
    Industry(ResourceKind),
    Corporation(ResourceKind),
    Product(ResourceKind),
    Mechanic(ProductionFactKind),
    /// Index in the adapter's deterministic list of active, immutable modifiers.
    Modifier(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProductionScope {
    Empire,
    City,
}
/// Only unit selection primitives needed by the current rate domain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitSelector {
    All,
    Key(UnitKind),
    Classes {
        classes: Vec<UnitClass>,
        through: Era,
    },
    ClassesBetween {
        classes: Vec<UnitClass>,
        from: Era,
        through: Era,
    },
    Military {
        through: Era,
    },
    CombatStrength,
    MeleeStrength,
    NonCivilianFormation,
    Naval {
        through: Era,
    },
    AircraftAndCarriers,
    Domain(Domain),
    ExceptKeys(Vec<UnitKind>),
    Any(Vec<UnitSelector>),
}
impl UnitSelector {
    fn is_valid(&self, rules: &Ruleset) -> bool {
        match self {
            Self::Key(key) => rules.units.contains_key(*key),
            Self::Classes { classes, .. } => !classes.is_empty(),
            Self::ClassesBetween {
                classes,
                from,
                through,
            } => !classes.is_empty() && from <= through,
            Self::ExceptKeys(keys) => keys.iter().all(|key| rules.units.contains_key(*key)),
            Self::Any(selectors) => {
                !selectors.is_empty() && selectors.iter().all(|selector| selector.is_valid(rules))
            }
            _ => true,
        }
    }

    pub fn matches(&self, key: UnitKind, unit: &UnitDef) -> bool {
        match self {
            Self::All => true,
            Self::Key(k) => key == *k,
            Self::Classes { classes, through } => Self::classes_match(unit, classes, ..=*through),
            Self::ClassesBetween {
                classes,
                from,
                through,
            } => Self::classes_match(unit, classes, *from..=*through),
            Self::Military { through } => {
                unit.era <= *through
                    && !matches!(
                        unit.class,
                        UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                    )
            }
            Self::CombatStrength => unit.melee > 0 || unit.ranged > 0 || unit.bombard > 0,
            Self::MeleeStrength => unit.melee > 0,
            Self::NonCivilianFormation => unit.formation_class() != FormationClass::Civilian,
            Self::Naval { through } => {
                unit.domain == Domain::Sea
                    && unit.class != UnitClass::NavalCarrier
                    && unit.era <= *through
            }
            Self::AircraftAndCarriers => {
                unit.domain == Domain::Air || unit.class == UnitClass::NavalCarrier
            }
            Self::Domain(d) => unit.domain == *d,
            Self::ExceptKeys(keys) => !keys.iter().any(|k| *k == key),
            Self::Any(selectors) => selectors.iter().any(|s| s.matches(key, unit)),
        }
    }

    fn classes_match(unit: &UnitDef, classes: &[UnitClass], eras: impl RangeBounds<Era>) -> bool {
        classes.contains(&unit.class) && eras.contains(&unit.era)
    }
}
/// Named bindings expose neutral world facts, never per-target eligibility or prices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProductionFactKind {
    TrainingFormation,
    TimedProductionGrantActive,
    CaptureProductionWindow,
    IbrahimEstablished,
    GoldenToArms,
    MercenaryProductionPenaltyEnactments,
    MercenaryProductionBoostEnactments,
    AlliedCommonWar,
    PersistentMilitaryProductionGrant,
    PersistentNavalRangedProductionGrant,
    PersistentNavalRaiderProductionGrant,
    MilitaristicSuzerains,
    MultipleMilitaristicSuzerains,
    LiveSuzerainties(CityStateCategory),
    FewerThanTenCombatUnits,
}
#[derive(Clone, Copy, Debug)]
pub struct ProductionFact {
    pub kind: ProductionFactKind,
    pub value: i32,
}
/// A definition-owned modifier on an eligible unit order's production rate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnitProductionModifier {
    pub selector: UnitSelector,
    pub operation: Operation,
    /// An optional fact that must be positive.
    #[serde(default)]
    pub requires: Option<ProductionFactKind>,
    /// An optional fact that multiplies the declared percentage.
    #[serde(default)]
    pub scale: Option<ProductionFactKind>,
}
impl UnitProductionModifier {
    pub(crate) fn is_valid(&self, rules: &Ruleset) -> bool {
        self.percent().is_some() && self.selector.is_valid(rules)
    }

    fn percent(&self) -> Option<i32> {
        match self.operation {
            Operation::AddPercent(Value::Production(percent)) => Some(percent),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitProductionRule {
    pub id: Key,
    pub source: ProductionRuleSource,
    pub scope: ProductionScope,
    pub selector: UnitSelector,
    pub percent: i32,
    /// Optional positive fact required for this declaration (e.g. a timed window).
    pub requires: Option<ProductionFactKind>,
    /// Multiply the percent by a raw fact, e.g. the recorded Great Person bonus.
    pub scale: Option<ProductionFactKind>,
}
#[derive(Clone, Debug)]
pub struct ActivatedSource {
    pub source: ProductionRuleSource,
    pub city_plot: PlotId,
    pub quantity: i32,
}
/// Facts are about the requesting owner's empire or the actual requesting city.
/// No prevalidated unit gates or target-price caches belong here.
pub struct ProductionContext<'a> {
    pub rules: &'a Ruleset,
    pub player: &'a Player,
    /// Prevalidated active identities; the Game-aware adapter filters retained pending cards.
    pub eligible_policies: &'a std::collections::BTreeSet<crate::model::PolicyKind>,
    pub city: &'a City,
    pub unit_key: UnitKind,
    pub unit: &'a UnitDef,
    pub activated: &'a [ActivatedSource],
    pub facts: &'a [ProductionFact],
    pub modifiers: &'a [&'a Modifier],
    pub modifier_context: Context<'a>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductionContribution {
    pub rule: Key,
    pub source: ProductionRuleSource,
    pub percent: i32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductionRate {
    pub base: i32,
    pub percent: i32,
    pub amount: i32,
    pub contributions: Vec<ProductionContribution>,
}
impl ProductionRate {
    fn from_total(base: i32, total: i64, contributions: Vec<ProductionContribution>) -> Self {
        Self {
            base,
            percent: total.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            amount: production_amount(base, total),
            contributions,
        }
    }
}

#[derive(Default)]
struct RateTotal {
    percent: i64,
    category_q8: i64,
    government: i64,
}

impl RateTotal {
    fn stock_factor(&self) -> i64 {
        mul_q8(
            self.category_q8.saturating_add(256),
            government_factor_q8(self.government),
        )
    }
}

struct ProductionTotal<'a> {
    rates: RateTotal,
    contributions: Option<&'a mut Vec<ProductionContribution>>,
}
impl ProductionTotal<'_> {
    fn add(&mut self, percent: i32, describe: impl FnOnce() -> (Key, ProductionRuleSource)) {
        self.add_instances(percent, percent, 1, describe);
    }

    fn add_instances(
        &mut self,
        percent: i32,
        per_instance: i32,
        instances: i32,
        describe: impl FnOnce() -> (Key, ProductionRuleSource),
    ) {
        let native_delta = percent_q8(i64::from(per_instance)).saturating_mul(i64::from(instances));
        self.rates.category_q8 = self.rates.category_q8.saturating_add(native_delta);
        self.describe(percent, describe);
    }

    fn add_government(
        &mut self,
        percent: i32,
        describe: impl FnOnce() -> (Key, ProductionRuleSource),
    ) {
        self.rates.government += i64::from(percent);
        self.describe(percent, describe);
    }

    fn describe(&mut self, percent: i32, describe: impl FnOnce() -> (Key, ProductionRuleSource)) {
        self.rates.percent += i64::from(percent);
        // Only the breakdown needs owned rule and source names.
        if let Some(contributions) = &mut self.contributions {
            let (rule, source) = describe();
            contributions.push(ProductionContribution {
                rule,
                source,
                percent,
            });
        }
    }
}

impl ProductionContext<'_> {
    fn fact(&self, kind: ProductionFactKind) -> i32 {
        self.facts
            .iter()
            .find(|f| f.kind == kind)
            .map_or(0, |f| f.value)
    }
    fn declared_percent(
        &self,
        selector: &UnitSelector,
        requires: Option<ProductionFactKind>,
        scale: Option<ProductionFactKind>,
        quantity: i32,
        percent: i32,
        fact: &impl Fn(ProductionFactKind) -> i32,
    ) -> i32 {
        if quantity == 0
            || !selector.matches(self.unit_key, self.unit)
            || requires.is_some_and(|kind| fact(kind) <= 0)
        {
            return 0;
        }
        percent
            .saturating_mul(quantity)
            .saturating_mul(scale.map_or(1, fact))
    }

    fn modifier_percent(
        &self,
        modifier: &UnitProductionModifier,
        quantity: i32,
        fact: &impl Fn(ProductionFactKind) -> i32,
    ) -> i32 {
        modifier.percent().map_or(0, |percent| {
            self.declared_percent(
                &modifier.selector,
                modifier.requires,
                modifier.scale,
                quantity,
                percent,
                fact,
            )
        })
    }

    fn quantity(&self, rule: &UnitProductionRule) -> i32 {
        match &rule.source {
            ProductionRuleSource::Policy(_) | ProductionRuleSource::Wonder(_) => 0,
            ProductionRuleSource::Government(k) => {
                i32::from(self.player.active_government() == Some(*k))
            }
            ProductionRuleSource::Civilization(k) => {
                i32::from(self.player.major_civilization() == Some(*k))
            }
            ProductionRuleSource::Leader(k) => i32::from(self.player.leader == Some(*k)),
            ProductionRuleSource::CityStateLeader => i32::from(
                crate::modifier::city_state_production::profile(self.rules, self.player).is_some(),
            ),
            ProductionRuleSource::Pantheon(k) => i32::from(self.player.pantheon == Some(*k)),
            ProductionRuleSource::Mechanic(_) => 1,
            source => self
                .activated
                .iter()
                .filter(|a| {
                    a.source == *source
                        && (rule.scope == ProductionScope::Empire || a.city_plot == self.city.plot)
                })
                .map(|a| a.quantity)
                .sum(),
        }
    }
}
fn policy_selector_matches(selector: &ProductionSelector, key: UnitKind, unit: &UnitDef) -> bool {
    use ProductionSelector::*;
    match selector {
        Unit(kind) => key == *kind,
        Classes(classes, through) => UnitSelector::classes_match(unit, classes, ..=*through),
        ClassesBetween(classes, from, through) => {
            UnitSelector::classes_match(unit, classes, *from..=*through)
        }
        Military => UnitSelector::CombatStrength.matches(key, unit),
        Naval(through) => UnitSelector::Naval { through: *through }.matches(key, unit),
        AircraftAndCarriers => UnitSelector::AircraftAndCarriers.matches(key, unit),
        AllUnitsExceptRockBands => key != UnitKind::RockBand,
        _ => false,
    }
}
/// All eligible percentages stack additively. Multiply once, truncate toward zero
/// once, and clamp only the final output to i32 (the simulator's existing math).
pub fn evaluate(context: &ProductionContext<'_>, base: i32) -> ProductionRate {
    let mut contributions = Vec::new();
    let total = total_percent(context, |kind| context.fact(kind), Some(&mut contributions));
    ProductionRate::from_total(base, total.percent, contributions)
}

pub(crate) fn production_amount(base: i32, total: i64) -> i32 {
    (i128::from(base) * (100 + i128::from(total)) / 100)
        .clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32
}

fn total_percent(
    context: &ProductionContext<'_>,
    fact: impl Fn(ProductionFactKind) -> i32,
    contributions: Option<&mut Vec<ProductionContribution>>,
) -> RateTotal {
    let mut total = ProductionTotal {
        rates: RateTotal::default(),
        contributions,
    };
    if let Some(key) = context.player.active_government()
        && let Some(def) = context.rules.governments.get(key)
        && def.abilities.unit_production_percent != 0
    {
        total.add_government(def.abilities.unit_production_percent, || {
            (
                format!("government:{key}:units"),
                ProductionRuleSource::Government(key),
            )
        });
    }
    for &key in context.eligible_policies {
        if let Some(policy) = context.rules.policies.get(key) {
            for (index, effect) in policy.effects.iter().enumerate() {
                let percent = match effect {
                    PolicyEffect::Production(selector, percent)
                        if policy_selector_matches(selector, context.unit_key, context.unit) =>
                    {
                        *percent
                    }
                    PolicyEffect::UnitProduction(modifier) => {
                        context.modifier_percent(modifier, 1, &fact)
                    }
                    _ => continue,
                };
                if percent != 0 {
                    total.add(percent, || {
                        (
                            format!("policy:{key}:{index}"),
                            ProductionRuleSource::Policy(key),
                        )
                    });
                }
            }
        }
    }
    for activated in context.activated {
        let ProductionRuleSource::Wonder(key) = &activated.source else {
            continue;
        };
        let Some(wonder) = context.rules.wonders.get(*key) else {
            continue;
        };
        for (index, effect) in wonder.effects.iter().enumerate() {
            use crate::ordinary_content::WonderEffect;
            let percent = match effect {
                WonderEffect::UnitProductionModifier(modifier) => {
                    context.modifier_percent(modifier, activated.quantity, &fact)
                }
                WonderEffect::UnitProduction { class, percent }
                    if UnitSelector::classes_match(
                        context.unit,
                        std::slice::from_ref(class),
                        ..,
                    ) =>
                {
                    percent.saturating_mul(activated.quantity)
                }
                WonderEffect::SuzerainYieldPercent(percent) if *percent != 0 => {
                    let local = activated.city_plot == context.city.plot
                        && fact(ProductionFactKind::MilitaristicSuzerains) > 0;
                    let empire = fact(ProductionFactKind::MultipleMilitaristicSuzerains) > 0;
                    percent
                        .saturating_mul(i32::from(local) + i32::from(empire))
                        .saturating_mul(activated.quantity)
                }
                _ => continue,
            };
            if percent != 0 {
                let describe = || (format!("wonder:{key}:{index}"), activated.source.clone());
                if *key == WonderKind::KilwaKisiwani
                    && matches!(effect, WonderEffect::SuzerainYieldPercent(_))
                {
                    total.describe(percent, describe);
                } else {
                    total.add(percent, describe);
                }
            }
        }
        for (index, rule) in wonder.modifier_rules.iter().enumerate() {
            let percent = rule.sum_owner_scoped_percents(
                rule.item_production_percents(ItemProductionTarget::Units),
                activated.city_plot == context.city.plot,
                |category| fact(ProductionFactKind::LiveSuzerainties(category)).max(0) as u32,
            );
            let percent = percent
                .saturating_mul(i64::from(activated.quantity))
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            if percent != 0 {
                let describe = || {
                    (
                        format!("wonder:{key}:modifier:{index}"),
                        activated.source.clone(),
                    )
                };
                if *key == WonderKind::KilwaKisiwani {
                    total.describe(percent, describe);
                } else {
                    total.add(percent, describe);
                }
            }
        }
    }
    let city_state = crate::modifier::city_state_production::profile(context.rules, context.player);
    for rule in context
        .rules
        .unit_production_rules
        .iter()
        .chain(city_state.into_iter().flat_map(|profile| &profile.units))
    {
        let instances = context.quantity(rule);
        let percent = context.declared_percent(
            &rule.selector,
            rule.requires,
            rule.scale,
            instances,
            rule.percent,
            &fact,
        );
        if percent != 0 {
            let source = || (rule.id.clone(), rule.source.clone());
            if matches!(&rule.source, ProductionRuleSource::Civilization(key) if *key == CivilizationKind::Mali)
                && rule.percent == -30
                && matches!(rule.selector, UnitSelector::All)
            {
                total.describe(percent, source);
            } else {
                let per_instance = if instances == 1 {
                    percent
                } else {
                    rule.percent.saturating_mul(rule.scale.map_or(1, &fact))
                };
                total.add_instances(percent, per_instance, instances, source);
            }
        }
    }
    // General city percentages were applied by city_yields already. Only the
    // item-specific bounded Modifier branch belongs at this stage.
    for (index, modifier) in context.modifiers.iter().enumerate() {
        if modifier.target == Target::City
            && matches!(modifier.condition, Condition::UnitClass(_))
            && modifier.condition.matches(&context.modifier_context)
            && let Effect::ProductionPercent(percent) = modifier.effect
        {
            total.add(percent, || {
                (
                    format!("modifier:{index}"),
                    ProductionRuleSource::Modifier(index),
                )
            });
        }
    }
    total.rates
}
