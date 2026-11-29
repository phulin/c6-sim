use crate::civilization::is_district;
use crate::model::DistrictKind;
use crate::{
    model::{Era, Terrain},
    research::membership::{CivicId, Completions, TechnologyId},
    rules::{UnitClass, unit_class_key},
    yields::Yields,
};
use serde::{Deserialize, Serialize};

mod builder_charges;
mod building_yield;
pub(crate) mod city_state_production;
mod combat;
mod conditional;
mod district_adjacency;
mod district_yield;
mod espionage;
mod founder_yield;
mod great_person_points;
mod movement;
mod national_yield;
mod pillage_reward;
mod strategic_resource_income;
mod tile_purchase_cost;
mod tourism;
mod upgrade_cost;
pub use builder_charges::UnitAcquisitionSource;
pub(crate) use building_yield::building_yield_percents;
pub use building_yield::{BuildingYieldCondition, BuildingYieldModifier};
pub use combat::{
    CombatModifier, CombatPolicyModifier, CombatRecipientCondition, combat_policy_modifiers,
};
pub(crate) use conditional::PoweredBuildingAmenities;
pub(crate) use conditional::pantheon_plot_yields;
pub use conditional::{
    Adjustments, BuildingModifier, ItemProductionTarget, LandTraining, Operation, PolicyModifier,
    Recipient, RecipientCondition, RecipientKind, Rule, TradeRouteCondition, TradeRouteEndpoint,
    TradeRouteResourceClass, TradeRouteResourceConnection, TradeRouteResourceSelector, Value,
    Values, WonderModifier, YieldChannel, city_building_modifiers, city_policy_modifiers,
    plot_policy_modifiers, wonder_modifiers,
};
pub(crate) use conditional::{
    CityPolicyEffect, CityPolicyLoyaltyFacts, LiveSuzerainties, PlotBuildingEffect, RecipientFacts,
    RecipientLocation, RegionalBuildingAmenities, TradeRouteContext, WonderChannel,
    building_training_experience_sources, city_building_modifiers_without_power,
    city_item_production_percent, city_modifiers, city_policy_defense_strength,
    city_policy_effects, city_policy_effects_with_loyalty_facts,
    city_policy_ranged_strike_strength, installed_wonder_plot_appeal, plot_building_effects,
    plot_modifiers, plot_policy_modifiers_with_sources, powered_building_amenities,
    regional_building_amenities, stock_wonder_plot_appeal, wonder_great_person_points,
    wonder_modifiers_in_channel, wonder_plot_amenities,
};
pub(crate) use district_adjacency::policy_district_adjacency_percent;
pub use district_adjacency::{
    AdjacentPlotCondition, DistrictAdjacencyModifier, DistrictAdjacencyRecipient,
    DistrictAdjacencyYieldModifier,
};
pub use district_yield::DistrictAdjacencyYieldCopy;
pub(crate) use district_yield::{
    COAL_PLANT_ADJACENCY, DistrictYieldModifier, DistrictYieldOperation, DistrictYieldRecipient,
    city_district_yields, operating_building_adjacency_yields,
};
pub(crate) use espionage::spy_policy_adjustment;
pub use espionage::{SpyOperationModifier, SpyOperationRecipient};
pub(crate) use founder_yield::{
    FounderIncome, recurring_income as founder_recurring_income,
    recurring_yields as founder_recurring_yields, stock_modifiers as stock_founder_yield_modifiers,
};
pub use founder_yield::{FounderYieldModifier, FounderYieldScope};
pub(crate) use great_person_points::apply_great_person_point_policies;
pub use great_person_points::{GreatPersonPointModifier, GreatPersonPointRecipient};
pub(crate) use movement::{
    territory_activation_movement_modifier, unit_activation_movement_modifier,
    unit_movement_modifier, unit_movement_modifier_for,
};
pub use national_yield::{CityStateCount, NationalYieldModifier};
pub(crate) use national_yield::{
    NationalYieldPercent, live_suzerain_count, national_policy_yield_percent,
    national_policy_yields,
};
pub use pillage_reward::PillageRewardChannel;
pub(crate) use pillage_reward::pillage_reward_percent;
pub(crate) use strategic_resource_income::strategic_resource_policy_income;
pub use strategic_resource_income::{StrategicResourceIncomeModifier, StrategicResourceSource};
pub use tile_purchase_cost::{TilePurchaseCostModifier, TilePurchaseCostRecipient};
pub(crate) use tourism::policy_tourism_percents;
pub use tourism::{TourismPolicyModifier, TourismPolicyScope};
pub use upgrade_cost::{UpgradeCostChannel, UpgradeCostModifier, UpgradeCostRecipient};

/// Selects a non-unit production order independently of its rate operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemProductionSelector {
    Buildings(Vec<crate::model::BuildingKind>),
    ExactBuildings(Vec<crate::model::BuildingKind>),
    DefensiveBuildings,
    AllDistricts,
    Districts(Vec<DistrictKind>),
    ExactDistricts(Vec<DistrictKind>),
    DistrictsAndBuildings(Vec<DistrictKind>),
    NonSpecialtyDistricts,
    Wonders { from: Era, through: Era },
    Projects,
    NuclearProjects,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemProductionModifier {
    pub selector: ItemProductionSelector,
    pub operation: Operation,
}

/// City conditions and an item adjustment evaluated only at the order production stage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CityItemProductionModifier {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<RecipientCondition>,
    pub item: ItemProductionModifier,
}

impl ItemProductionModifier {
    pub(crate) fn is_valid(&self, rules: &crate::rules::Ruleset) -> bool {
        self.selector.is_valid(rules) && self.percent().is_some()
    }

    pub(crate) fn percent(&self) -> Option<i32> {
        match self.operation {
            Operation::AddPercent(Value::Production(percent)) => Some(percent),
            _ => None,
        }
    }
}

impl ItemProductionSelector {
    pub(crate) fn is_valid(&self, rules: &crate::rules::Ruleset) -> bool {
        match self {
            Self::Buildings(keys) | Self::ExactBuildings(keys) => {
                !keys.is_empty() && keys.iter().all(|k| rules.buildings.contains_key(*k))
            }
            Self::Districts(keys)
            | Self::ExactDistricts(keys)
            | Self::DistrictsAndBuildings(keys) => {
                !keys.is_empty() && keys.iter().all(|k| rules.districts.contains_key(*k))
            }
            Self::Wonders { from, through } => from <= through,
            Self::DefensiveBuildings
            | Self::AllDistricts
            | Self::NonSpecialtyDistricts
            | Self::Projects
            | Self::NuclearProjects => true,
        }
    }

    pub(crate) fn matches(
        &self,
        rules: &crate::rules::Ruleset,
        item: &crate::model::Production,
    ) -> bool {
        self.matches_with_wonder_era_default(rules, item, None)
    }

    pub(crate) fn matches_with_wonder_era_default(
        &self,
        rules: &crate::rules::Ruleset,
        item: &crate::model::Production,
        prerequisite_free_wonder_era: Option<Era>,
    ) -> bool {
        use crate::{civilization::is_building, model::Production};
        match (self, item) {
            (Self::Buildings(keys), Production::Building(kind)) => {
                keys.iter().any(|base| is_building(rules, *kind, *base))
            }
            (Self::ExactBuildings(keys), Production::Building(kind)) => {
                keys.iter().any(|key| kind == key)
            }
            (Self::DefensiveBuildings, Production::Building(kind)) => rules
                .buildings
                .get(*kind)
                .is_some_and(|building| building.defense > 0),
            (Self::AllDistricts, Production::District { .. }) => true,
            (Self::Districts(keys), _) => Self::districts_match(rules, item, keys, false),
            (Self::ExactDistricts(keys), Production::District { kind, .. }) => {
                keys.iter().any(|key| kind == key)
            }
            (Self::DistrictsAndBuildings(keys), _) => {
                Self::districts_match(rules, item, keys, true)
            }
            (Self::NonSpecialtyDistricts, Production::District { kind, .. }) => rules
                .districts
                .get(*kind)
                .is_some_and(|district| !district.specialty),
            (Self::Wonders { from, through }, Production::Wonder { kind, .. }) => rules
                .wonder_unlock_era(*kind)
                .or_else(|| {
                    prerequisite_free_wonder_era.filter(|_| rules.wonders.contains_key(*kind))
                })
                .is_some_and(|era| (*from..=*through).contains(&era)),
            (Self::Projects, Production::Project(_)) => true,
            (Self::NuclearProjects, Production::Project(key)) => key.is_nuclear(),
            _ => false,
        }
    }

    pub(crate) fn districts_match(
        rules: &crate::rules::Ruleset,
        item: &crate::model::Production,
        keys: &[DistrictKind],
        include_buildings: bool,
    ) -> bool {
        use crate::model::Production;
        let district = match item {
            Production::District { kind, .. } => Some(*kind),
            Production::Building(kind) if include_buildings => {
                rules.buildings.get(*kind).map(|building| building.district)
            }
            _ => None,
        };
        district.is_some_and(|kind| keys.iter().any(|&base| is_district(rules, kind, base)))
    }
}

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
    HasTechnology(TechnologyId),
    HasCivic(CivicId),
    AtWar,
    Capital,
    District(DistrictKind),
    UnitClass(UnitClassCondition),
    PopulationAtLeast(u32),
}

/// A typed unit class. Unrecognized keys from older saves are stored verbatim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitClassCondition(UnitClassConditionValue);

#[derive(Clone, Debug, PartialEq, Eq)]
enum UnitClassConditionValue {
    Known(UnitClass),
    Unrecognized(String),
}

impl UnitClassCondition {
    pub fn class(&self) -> Option<UnitClass> {
        match self.0 {
            UnitClassConditionValue::Known(class) => Some(class),
            UnitClassConditionValue::Unrecognized(_) => None,
        }
    }
}

impl From<UnitClass> for UnitClassCondition {
    fn from(class: UnitClass) -> Self {
        Self(UnitClassConditionValue::Known(class))
    }
}

impl Serialize for UnitClassCondition {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let key = match &self.0 {
            UnitClassConditionValue::Known(class) => unit_class_key::key(*class),
            UnitClassConditionValue::Unrecognized(key) => key,
        };
        serializer.serialize_str(key)
    }
}

impl<'de> Deserialize<'de> for UnitClassCondition {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = String::deserialize(deserializer)?;
        Ok(match unit_class_key::parse(&key) {
            Some(class) => class.into(),
            None => Self(UnitClassConditionValue::Unrecognized(key)),
        })
    }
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
        district: DistrictKind,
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
    pub technologies: Option<&'a Completions<TechnologyId>>,
    pub civics: Option<&'a Completions<CivicId>>,
    pub at_war: bool,
    pub capital: bool,
    pub district: Option<DistrictKind>,
    pub unit_class: Option<UnitClass>,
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
            Self::District(k) => c.district == Some(*k),
            Self::UnitClass(class) => class
                .class()
                .is_some_and(|class| c.unit_class == Some(class)),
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
    fn unit_class_conditions_preserve_legacy_keys_and_match_only_known_classes() {
        let known = Condition::UnitClass(UnitClass::LightCavalry.into());
        let context = Context {
            unit_class: Some(UnitClass::LightCavalry),
            ..Context::default()
        };
        assert!(known.matches(&context));
        assert!(!known.matches(&Context::default()));
        assert!(!known.matches(&Context {
            unit_class: Some(UnitClass::HeavyCavalry),
            ..Context::default()
        }));

        for key in ["light_cavalry", "LightCavalry", "custom", ""] {
            let saved = serde_json::json!({ "UnitClass": key });
            let read: Condition = serde_json::from_value(saved.clone()).unwrap();
            assert_eq!(serde_json::to_value(&read).unwrap(), saved);
            assert_eq!(read.matches(&context), key == "light_cavalry");
            assert!(!read.matches(&Context::default()));
        }
    }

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
