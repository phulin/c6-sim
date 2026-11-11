//! Unit production *rate* rules. Costs, purchases and maintenance are separate domains.
//!
//! The evaluator borrows domain state and explicit facts; it does not inspect a world,
//! execute policies, or consult stock content tables. The adapter resolves world facts.
use crate::{
    ids::PlotId,
    model::{City, Era, Key, Player},
    modifier::{Condition, Context, Effect, Modifier, Target},
    ordinary_content::{PolicyEffect, ProductionSelector},
    rules::{Domain, Ruleset, UnitClass, UnitDef},
};
use serde::{Deserialize, Serialize};

pub mod adapter;
pub mod catalog;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProductionRuleSource {
    Policy(Key),
    Government(Key),
    Civilization(Key),
    Leader(Key),
    Wonder(Key),
    District(Key),
    Building(Key),
    Pantheon(Key),
    Industry(Key),
    Corporation(Key),
    Product(Key),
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
    Key(Key),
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
    Naval {
        through: Era,
    },
    AircraftAndCarriers,
    Domain(Domain),
    ExceptKeys(Vec<Key>),
    Any(Vec<UnitSelector>),
}
impl UnitSelector {
    pub fn matches(&self, key: &str, unit: &UnitDef) -> bool {
        match self {
            Self::All => true,
            Self::Key(k) => key == k,
            Self::Classes { classes, through } => {
                classes.contains(&unit.class) && unit.era <= *through
            }
            Self::ClassesBetween {
                classes,
                from,
                through,
            } => classes.contains(&unit.class) && (*from..=*through).contains(&unit.era),
            Self::Military { through } => {
                unit.era <= *through
                    && !matches!(
                        unit.class,
                        UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                    )
            }
            Self::CombatStrength => unit.melee > 0 || unit.ranged > 0 || unit.bombard > 0,
            Self::MeleeStrength => unit.melee > 0,
            Self::Naval { through } => {
                unit.domain == Domain::Sea
                    && unit.class != UnitClass::NavalCarrier
                    && unit.era <= *through
            }
            Self::AircraftAndCarriers => {
                unit.domain == Domain::Air || unit.class == UnitClass::NavalCarrier
            }
            Self::Domain(d) => unit.domain == *d,
            Self::ExceptKeys(keys) => !keys.iter().any(|k| k == key),
            Self::Any(selectors) => selectors.iter().any(|s| s.matches(key, unit)),
        }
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
}
#[derive(Clone, Copy, Debug)]
pub struct ProductionFact {
    pub kind: ProductionFactKind,
    pub value: i32,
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
    pub eligible_policies: &'a std::collections::BTreeSet<Key>,
    pub city: &'a City,
    pub unit_key: &'a str,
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
impl ProductionContext<'_> {
    fn fact(&self, kind: ProductionFactKind) -> i32 {
        self.facts
            .iter()
            .find(|f| f.kind == kind)
            .map_or(0, |f| f.value)
    }
    fn quantity(&self, rule: &UnitProductionRule) -> i32 {
        match &rule.source {
            ProductionRuleSource::Policy(_) | ProductionRuleSource::Wonder(_) => 0,
            ProductionRuleSource::Government(k) => {
                i32::from(self.player.active_government() == Some(k.as_str()))
            }
            ProductionRuleSource::Civilization(k) => i32::from(self.player.civilization == *k),
            ProductionRuleSource::Leader(k) => i32::from(self.player.leader == *k),
            ProductionRuleSource::Pantheon(k) => {
                i32::from(self.player.pantheon.as_ref() == Some(k))
            }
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
fn policy_selector_matches(selector: &ProductionSelector, key: &str, unit: &UnitDef) -> bool {
    use ProductionSelector::*;
    match selector {
        Unit(kind) => key == kind,
        Classes(classes, through) => classes.contains(&unit.class) && unit.era <= *through,
        ClassesBetween(classes, from, through) => {
            classes.contains(&unit.class) && (*from..=*through).contains(&unit.era)
        }
        Military => UnitSelector::CombatStrength.matches(key, unit),
        Naval(through) => UnitSelector::Naval { through: *through }.matches(key, unit),
        AircraftAndCarriers => UnitSelector::AircraftAndCarriers.matches(key, unit),
        AllUnitsExceptRockBands => key != "rock_band",
        _ => false,
    }
}
/// All eligible percentages stack additively. Multiply once, truncate toward zero
/// once, and clamp only the final output to i32 (the simulator's existing math).
pub fn evaluate(context: &ProductionContext<'_>, base: i32) -> ProductionRate {
    let mut contributions = Vec::new();
    if let Some(key) = context.player.active_government()
        && let Some(def) = context.rules.governments.get(key)
        && def.abilities.unit_production_percent != 0
    {
        contributions.push(ProductionContribution {
            rule: format!("government:{key}:units"),
            source: ProductionRuleSource::Government(key.into()),
            percent: def.abilities.unit_production_percent,
        });
    }
    for key in context.eligible_policies {
        if let Some(policy) = context.rules.policies.get(key) {
            for (index, effect) in policy.effects.iter().enumerate() {
                if let PolicyEffect::Production(selector, percent) = effect
                    && *percent != 0
                    && policy_selector_matches(selector, context.unit_key, context.unit)
                {
                    contributions.push(ProductionContribution {
                        rule: format!("policy:{key}:{index}"),
                        source: ProductionRuleSource::Policy(key.clone()),
                        percent: *percent,
                    });
                }
            }
        }
    }
    for activated in context.activated {
        let ProductionRuleSource::Wonder(key) = &activated.source else {
            continue;
        };
        let Some(wonder) = context.rules.wonders.get(key) else {
            continue;
        };
        for (index, effect) in wonder.effects.iter().enumerate() {
            use crate::ordinary_content::WonderEffect;
            let percent = match *effect {
                WonderEffect::UnitProduction { class, percent } if context.unit.class == class => {
                    percent
                }
                WonderEffect::SuzerainYieldPercent(percent)
                    if UnitSelector::CombatStrength.matches(context.unit_key, context.unit) =>
                {
                    let local = activated.city_plot == context.city.plot
                        && context.fact(ProductionFactKind::MilitaristicSuzerains) > 0;
                    let empire =
                        context.fact(ProductionFactKind::MultipleMilitaristicSuzerains) > 0;
                    percent.saturating_mul(i32::from(local) + i32::from(empire))
                }
                _ => continue,
            }
            .saturating_mul(activated.quantity);
            if percent != 0 {
                contributions.push(ProductionContribution {
                    rule: format!("wonder:{key}:{index}"),
                    source: activated.source.clone(),
                    percent,
                });
            }
        }
    }
    for rule in &context.rules.unit_production_rules {
        let quantity = context.quantity(rule);
        if quantity != 0
            && rule.selector.matches(context.unit_key, context.unit)
            && rule.requires.is_none_or(|f| context.fact(f) > 0)
        {
            let percent = rule
                .percent
                .saturating_mul(quantity)
                .saturating_mul(rule.scale.map_or(1, |f| context.fact(f)));
            if percent != 0 {
                contributions.push(ProductionContribution {
                    rule: rule.id.clone(),
                    source: rule.source.clone(),
                    percent,
                });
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
            contributions.push(ProductionContribution {
                rule: format!("modifier:{index}"),
                source: ProductionRuleSource::Modifier(index),
                percent,
            });
        }
    }
    let total: i64 = contributions.iter().map(|c| i64::from(c.percent)).sum();
    let percent = total.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let amount = (i128::from(base) * (100 + i128::from(total)) / 100)
        .clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32;
    ProductionRate {
        base,
        percent,
        amount,
        contributions,
    }
}
