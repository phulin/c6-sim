use crate::{
    model::{Era, Key, Terrain},
    yields::Yields,
};
use serde::{Deserialize, Serialize};

mod conditional;
pub use conditional::{
    Adjustments, BuildingModifier, Operation, PolicyModifier, Recipient, RecipientCondition,
    RecipientKind, Rule, Value, Values, WonderModifier, city_building_modifiers,
    city_policy_modifiers, wonder_modifiers,
};
pub(crate) use conditional::{
    CityPolicyEffect, RecipientLocation, city_modifiers, city_policy_effects, plot_modifiers,
};

/// A definition-owned production rate modifier on wonder orders within an inclusive era range.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WonderProductionModifier {
    pub from: Era,
    pub through: Era,
    pub operation: Operation,
}

impl WonderProductionModifier {
    pub(crate) fn is_valid(&self) -> bool {
        self.from <= self.through && self.percent().is_some()
    }

    pub(crate) fn percent(&self) -> Option<i32> {
        match self.operation {
            Operation::AddPercent(Value::Production(percent)) => Some(percent),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Player,
    City,
    Plot,
    Unit,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Condition {
    Always,
    Terrain(Terrain),
    HasTechnology(Key),
    HasCivic(Key),
    AtWar,
    Capital,
    District(Key),
    UnitClass(Key),
    PopulationAtLeast(u32),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    FlatYields(Yields),
    YieldPercent(Yields),
    CombatStrength(i32),
    Movement(i32),
    Housing(i32),
    Amenities(i32),
    ProductionPercent(i32),
    /// Applies only to the named district family, after its ordinary adjacency.
    DistrictAdjacencyPercent {
        district: Key,
        percent: i32,
    },
    TradeCapacity(i32),
    ReligiousStrength(i32),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Modifier {
    pub target: Target,
    pub condition: Condition,
    pub effect: Effect,
}
/// Explicit context makes modifier evaluation pure and independent of entity mutation.
#[derive(Clone, Debug, Default)]
pub struct Context<'a> {
    pub terrain: Option<Terrain>,
    pub technologies: Option<&'a std::collections::BTreeSet<Key>>,
    pub civics: Option<&'a std::collections::BTreeSet<Key>>,
    pub at_war: bool,
    pub capital: bool,
    pub district: Option<&'a str>,
    pub unit_class: Option<&'a str>,
    pub population: u32,
}
impl Condition {
    pub fn matches(&self, c: &Context<'_>) -> bool {
        match self {
            Self::Always => true,
            Self::Terrain(t) => c.terrain == Some(*t),
            Self::HasTechnology(k) => c.technologies.is_some_and(|s| s.contains(k)),
            Self::HasCivic(k) => c.civics.is_some_and(|s| s.contains(k)),
            Self::AtWar => c.at_war,
            Self::Capital => c.capital,
            Self::District(k) => c.district == Some(k.as_str()),
            Self::UnitClass(k) => c.unit_class == Some(k.as_str()),
            Self::PopulationAtLeast(n) => c.population >= *n,
        }
    }
}
pub fn matching<'a>(
    modifiers: &'a [Modifier],
    target: Target,
    context: &'a Context<'_>,
) -> impl Iterator<Item = &'a Effect> {
    modifiers
        .iter()
        .filter(move |m| m.target == target && m.condition.matches(context))
        .map(|m| &m.effect)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_conditions() {
        let m = Modifier {
            target: Target::City,
            condition: Condition::PopulationAtLeast(3),
            effect: Effect::Housing(2),
        };
        let c = Context {
            population: 3,
            ..Context::default()
        };
        assert_eq!(matching(&[m], Target::City, &c).count(), 1);
    }
}
