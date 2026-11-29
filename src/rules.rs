use crate::{
    model::{Era, Feature, Plot, Terrain},
    modifier::{
        DistrictAdjacencyYieldModifier, FounderYieldModifier, Modifier, Rule,
        recipient::ProductionOrderModifier,
    },
    research::{
        ResearchKey,
        membership::{CivicId, TechnologyId},
    },
    yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) mod compiled_buildings;
pub(crate) mod compiled_civilizations;
pub(crate) mod compiled_construction;
pub(crate) mod compiled_districts;
pub(crate) mod compiled_governments;
pub(crate) mod compiled_improvements;
mod compiled_policies;
pub(crate) mod compiled_projects;
pub(crate) mod compiled_resources;
pub(crate) mod compiled_units;
pub(crate) mod compiled_wonders;
pub(crate) mod stock_kinds;
pub(crate) mod unit_class_key;
pub use compiled_buildings::BuildingKind;
pub use compiled_civilizations::{
    CivilizationCatalog, CivilizationKind, LeaderCatalog, LeaderKind,
};
pub use compiled_districts::{DistrictFamily, DistrictKind};
pub use compiled_governments::GovernmentKind;
pub use compiled_improvements::ImprovementKind;
pub(crate) use compiled_policies::PolicyPrerequisites;
pub use compiled_policies::{InstalledPolicies, PolicyCatalog, PolicyKind};
pub use compiled_projects::ProjectKind;
pub use compiled_resources::ResourceKind;
pub use compiled_units::{UnitCatalog, UnitKind};
pub use compiled_wonders::WonderKind;

/// Immutable installed definitions compiled for decision sessions.
pub(crate) struct DecisionRules<'r> {
    pub(crate) units: compiled_units::CompiledUnits<'r>,
    pub(crate) improvements: &'r compiled_improvements::CompiledImprovements,
    projects: compiled_projects::CompiledProjects<'r>,
    districts: compiled_districts::CompiledDistricts<'r>,
    wonders: compiled_wonders::CompiledWonders<'r>,
    infrastructure: crate::civilization::infrastructure::CompiledInfrastructure,
    policies: compiled_policies::CompiledPolicies<'r>,
    construction: compiled_construction::CompiledConstruction<'r>,
}

impl<'r> DecisionRules<'r> {
    pub(crate) fn new(rules: &'r Ruleset) -> Self {
        let construction = compiled_construction::CompiledConstruction::new(rules);
        let districts = compiled_districts::CompiledDistricts::new(rules, &construction);
        let infrastructure =
            crate::civilization::infrastructure::CompiledInfrastructure::new(rules);
        Self {
            units: compiled_units::CompiledUnits::new(rules, &construction),
            projects: compiled_projects::CompiledProjects::new(rules, &construction),
            districts,
            improvements: &rules.improvements,
            wonders: compiled_wonders::CompiledWonders::new(rules, &construction),
            policies: compiled_policies::CompiledPolicies::new(&rules.policies, &construction),
            construction,
            infrastructure,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Ruleset {
    #[serde(default)]
    pub future_layout: crate::research::layout::Config,
    #[serde(default)]
    pub unit_production_rules: Vec<crate::production_rules::UnitProductionRule>,
    /// Ordered names eligible for discovery on registered Rivers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub river_names: Option<Vec<crate::geography::river_names::RiverNameDefinition>>,
    pub civilizations: CivilizationCatalog,
    pub leaders: LeaderCatalog,
    pub unique_content: crate::civilization::UniqueContentCatalog,
    #[serde(default)]
    pub unique_districts: stock_kinds::KindMap<DistrictKind, crate::civilization::UniqueDistrict>,
    pub name: String,
    pub units: UnitCatalog,
    pub technologies: BTreeMap<ResearchKey, ResearchDef>,
    pub civics: BTreeMap<ResearchKey, ResearchDef>,
    #[serde(default)]
    pub research_completion_rewards: ResearchCompletionRewards,
    pub districts: stock_kinds::KindMap<DistrictKind, DistrictDef>,
    pub buildings: stock_kinds::KindMap<BuildingKind, BuildingDef>,
    pub improvements: stock_kinds::KindMap<ImprovementKind, ImprovementDef>,
    pub resources: stock_kinds::KindMap<ResourceKind, ResourceDef>,
    pub governments: stock_kinds::KindMap<GovernmentKind, GovernmentDef>,
    pub policies: PolicyCatalog,
    pub wonders: stock_kinds::KindMap<WonderKind, WonderDef>,
    pub projects: stock_kinds::KindMap<ProjectKind, ProjectDef>,
    pub beliefs: stock_kinds::KindMap<crate::religion::BeliefId, BeliefDef>,
}

impl Ruleset {
    /// The improvement a unique improvement directly replaces, or the improvement itself.
    pub fn improvement_base(&self, kind: ImprovementKind) -> ImprovementKind {
        self.unique_content
            .improvements
            .get(kind)
            .and_then(|unique| unique.replaces)
            .unwrap_or(kind)
    }

    /// The district a unique district directly replaces, or the district itself.
    pub fn district_base(&self, kind: DistrictKind) -> DistrictKind {
        self.unique_districts
            .get(kind)
            .and_then(|unique| unique.replaces)
            .unwrap_or(kind)
    }

    /// The stock family of the district after resolving its installed replacement parent.
    pub fn district_family(&self, kind: DistrictKind) -> DistrictFamily {
        self.district_base(kind).stock_family()
    }

    pub(crate) fn stock_unit_location_layer(
        &self,
        kind: UnitKind,
    ) -> Option<StockUnitLocationLayer> {
        let definition = self.units.get(kind)?;
        Some(match kind {
            UnitKind::Trader => StockUnitLocationLayer::Trader,
            UnitKind::Spy => StockUnitLocationLayer::Spy,
            UnitKind::GreatProphet => StockUnitLocationLayer::Main,
            _ if definition.class == UnitClass::Religious => StockUnitLocationLayer::Religious,
            _ => StockUnitLocationLayer::Main,
        })
    }

    pub(crate) fn stock_unit_can_retreat_when_captured(&self, kind: UnitKind) -> bool {
        matches!(
            kind,
            UnitKind::GreatProphet
                | UnitKind::Archaeologist
                | UnitKind::Naturalist
                | UnitKind::RockBand
        ) && self.units.contains_key(kind)
    }

    /// Definition-level stock capture permission. Formation and movement checks are separate.
    pub fn stock_unit_can_capture(&self, kind: UnitKind) -> Option<bool> {
        let definition = self.units.get(kind)?;
        Some(match kind {
            UnitKind::AntiAirGun
            | UnitKind::BatteringRam
            | UnitKind::Drone
            | UnitKind::Medic
            | UnitKind::MilitaryEngineer
            | UnitKind::MobileSam
            | UnitKind::ObservationBalloon
            | UnitKind::RockBand
            | UnitKind::SiegeTower
            | UnitKind::SupplyConvoy => true,
            UnitKind::Biplane
            | UnitKind::Fighter
            | UnitKind::JetBomber
            | UnitKind::JetFighter
            | UnitKind::P51Mustang
            | UnitKind::GreatProphet => false,
            // The Religious class uses the melee field for Religious Strength.
            _ => {
                definition.class != UnitClass::Religious
                    && (definition.melee > 0 || definition.ranged > 0 || definition.bombard > 0)
            }
        })
    }

    /// The latest era among the wonder's technology and civic prerequisites.
    pub(crate) fn wonder_unlock_era(&self, kind: WonderKind) -> Option<Era> {
        let requirements = &self.wonders.get(kind)?.requirements;
        let technology = requirements
            .technology
            .as_ref()
            .and_then(|key| self.technologies.get(&(*key).into()))
            .map(|definition| definition.era);
        let civic = requirements
            .civic
            .as_ref()
            .and_then(|key| self.civics.get(&(*key).into()))
            .map(|definition| definition.era);
        technology.max(civic)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Requirements {
    pub technology: Option<TechnologyId>,
    pub civic: Option<CivicId>,
    pub resource: Option<ResourceKind>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Domain {
    #[default]
    Land,
    Sea,
    Air,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum UnitClass {
    #[default]
    Melee,
    Ranged,
    AntiCavalry,
    LightCavalry,
    HeavyCavalry,
    Siege,
    Recon,
    NavalMelee,
    NavalRanged,
    NavalRaider,
    NavalCarrier,
    GiantDeathRobot,
    AirFighter,
    AirBomber,
    Civilian,
    Religious,
    Support,
}

/// Stock plot locations, independent of domain and formation stacking.
/// Standalone Great People also occupy the main layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StockUnitLocationLayer {
    Main,
    Trader,
    Spy,
    Religious,
}

/// Unit definition class used for friendly same-type stacking checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FormationClass {
    LandCombat,
    Civilian,
    Support,
    Naval,
    Air,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitAcquisition {
    #[default]
    Trainable,
    PurchaseOnly,
    GrantedOnly,
    /// Creation requires its domain action rather than generic production/purchase.
    Specialized,
}
/// Explicit ordinary attack choices; defensive melee strength grants no attack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttackMode {
    Melee,
    Ranged,
    Bombard,
}
/// Legacy bounded same-owner support definition, evaluated as a unit modifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitSupportAura {
    pub range: u32,
    pub recipient_domain: Domain,
    pub combat_strength: i32,
    pub religious_strength: i32,
}
/// A local condition evaluated when an allowance is assigned, never on movement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartMovementCondition {
    OpenTerrain,
    EnemyTerritory,
    /// Sea units starting on Coast terrain (not Ocean or land passages).
    CoastalWaters,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartMovementBonus {
    pub condition: StartMovementCondition,
    /// Positive whole movement points; checked with base movement at admission.
    pub amount: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReligiousSupportStrength {
    pub range: u32,
    pub strength: i32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct UnitDef {
    /// Explicit permission to use ordinary defensive fortification.
    #[serde(default)]
    pub can_fortify: bool,
    /// Ordinary Alert permission, independent of fortification and defense strength.
    #[serde(default)]
    pub can_alert: bool,
    #[serde(default)]
    pub worker: WorkerCapabilities,
    /// Installed ordinary attack capabilities, independent of defensive strengths.
    pub attack_modes: Vec<AttackMode>,
    /// Contextual support for units, including the source if its conditions allow it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support_modifier: Option<Rule>,
    /// Backward-compatible input for contextual unit support.
    #[serde(default)]
    pub support_aura: Option<UnitSupportAura>,
    /// Non-stacking combat bonus for a living same-owner Religious-class unit nearby.
    #[serde(default)]
    pub religious_support_strength: Option<ReligiousSupportStrength>,
    /// Adjacent city transfers can add pressure for the receiving civilization's majority faith.
    #[serde(default)]
    pub converts_captured_city: bool,
    /// Water-to-land steps have zero movement price; embarkation is unaffected.
    #[serde(default)]
    pub free_disembark: bool,
    /// Keeps normal Combat Strength, retaliation, ranged attacks and anti-air while embarked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_fight_while_embarked: bool,
    /// Chance to claim an adjacent naval unit defeated by an initiated attack.
    #[serde(default)]
    pub naval_prize_capture: bool,
    /// Melee victories in damage force surviving land defenders to retreat.
    #[serde(default)]
    pub knockback: bool,
    /// Can use the ordinary land-unit Paradrop command.
    #[serde(default)]
    pub can_paradrop: bool,
    /// Allows siege bombardment after spending movement, without Expert Crew.
    #[serde(default)]
    pub move_and_fire: bool,
    /// Projects zone of control even when the promotion class ordinarily does not.
    #[serde(default)]
    pub exerts_zone_of_control: bool,
    /// Linked companions inherit this unit's movement allowance.
    #[serde(default)]
    pub escort_mobility: bool,
    /// Strength while reciprocally linked in an escort formation (not corps).
    #[serde(default)]
    pub escort_strength: i32,
    /// Cavalry training eligibility for units outside cavalry promotion classes.
    #[serde(default)]
    pub cavalry_training: bool,
    #[serde(default)]
    pub resource_cost: Option<crate::unit_economy::UnitResourceCost>,
    #[serde(default)]
    pub can_create_national_park: bool,
    #[serde(default)]
    pub acquisition: UnitAcquisition,
    pub name: String,
    pub era: Era,
    pub class: UnitClass,
    pub domain: Domain,
    /// Override the stock class mapping for an authored definition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formation_class: Option<FormationClass>,
    pub cost: i32,
    pub gold_cost: i32,
    pub faith_cost: i32,
    pub maintenance: i32,
    pub movement: i32,
    /// Additional conditional readiness; independent of the unit's name and civilization.
    #[serde(default)]
    pub start_movement_bonus: Option<StartMovementBonus>,
    /// Legacy whole Movement bonus for same-owner surface units on this hex and
    /// adjacent hexes at activation. The largest legacy or installed bonus applies.
    #[serde(default)]
    pub adjacent_start_movement_bonus: u8,
    pub sight: u32,
    pub melee: i32,
    pub ranged: i32,
    pub range: u32,
    pub bombard: i32,
    pub charges: u32,
    pub can_found: bool,
    pub can_improve: bool,
    /// Current-definition bonus-resource harvesting permission, independent of construction.
    #[serde(default)]
    pub can_harvest_resources: bool,
    #[serde(default)]
    pub can_remove_improvements: bool,
    pub can_trade: bool,
    pub can_spread_religion: bool,
    pub upgrades_to: Option<UnitKind>,
    /// Explicit permanent acquisition cutoff; independent of upgrade lineage.
    #[serde(default)]
    pub obsolete_technology: Option<TechnologyId>,
    /// Either researched cutoff blocks new production and purchases.
    #[serde(default)]
    pub obsolete_civic: Option<CivicId>,
    /// Operating building required in the recruiting city for training and purchase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_local_building: Option<BuildingKind>,
    pub requirements: Requirements,
}

impl UnitDef {
    pub fn formation_class(&self) -> FormationClass {
        self.formation_class
            .unwrap_or(match (self.domain, self.class) {
                (Domain::Air, _) => FormationClass::Air,
                (_, UnitClass::Civilian | UnitClass::Religious) => FormationClass::Civilian,
                (_, UnitClass::Support) => FormationClass::Support,
                (Domain::Sea, _) => FormationClass::Naval,
                (Domain::Land, _) => FormationClass::LandCombat,
            })
    }
}

/// Charged work is separate from ordinary improvement construction.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerCapabilities {
    pub remove_improvements: bool,
    pub repair: bool,
    pub clear_features: Vec<Feature>,
    pub clean_fallout: bool,
    pub survives_last_charge: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkTarget {
    #[default]
    UnderUnit,
    AdjacentOrUnderUnit,
}
fn default_true() -> bool {
    true
}
/// Install the conventional single attack of a stock unit. Hybrid declarations
/// append their additional mode explicitly; combat never infers capabilities.
pub(crate) fn ordinary_attack_modes(
    class: UnitClass,
    melee: i32,
    ranged: i32,
    bombard: i32,
) -> Vec<AttackMode> {
    if matches!(
        class,
        UnitClass::Support
            | UnitClass::Civilian
            | UnitClass::Religious
            | UnitClass::AirFighter
            | UnitClass::AirBomber
    ) {
        vec![]
    } else if bombard > 0 {
        vec![AttackMode::Bombard]
    } else if ranged > 0 {
        vec![AttackMode::Ranged]
    } else if melee > 0 {
        vec![AttackMode::Melee]
    } else {
        vec![]
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ResearchDef {
    pub name: String,
    pub era: Era,
    pub cost: i32,
    pub prerequisites: Vec<ResearchKey>,
    pub boost_description: String,
}
/// Rewards awarded on the first completion of an individual research item.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ResearchCompletionRewards {
    pub technologies: BTreeMap<ResearchKey, ResearchCompletionReward>,
    pub civics: BTreeMap<ResearchKey, ResearchCompletionReward>,
}

impl ResearchCompletionRewards {
    pub fn get(
        &self,
        kind: crate::research::ResearchKind,
        key: &ResearchKey,
    ) -> Option<&ResearchCompletionReward> {
        match kind {
            crate::research::ResearchKind::Technology => self.technologies.get(key),
            crate::research::ResearchKind::Civic => self.civics.get(key),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResearchCompletionReward {
    pub envoys: u32,
    pub governor_titles: u32,
    pub diplomatic_victory_points: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DistrictDef {
    #[serde(default)]
    pub defensible: bool,
    /// Combat Strength this completed, unpillaged district supplies to its City Center.
    /// Omission uses the stock value for the district family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city_strength_modifier: Option<i32>,
    /// Research-progress price multiplier, independent of specialty population capacity.
    #[serde(default)]
    pub research_scaling: bool,
    /// Contributes an unlocked family and physical completed/placed copies.
    #[serde(default)]
    pub discount_count: bool,
    /// Installed receipt reduction; count membership alone grants no reduction.
    #[serde(default)]
    pub discount: crate::district_pricing::Discount,
    /// Baseline local yield per assigned citizen; None disables specialists.
    #[serde(default)]
    pub specialist_yields: Option<Yields>,
    /// Completed, unpillaged flat-land canal passage for naval units.
    #[serde(default)]
    pub naval_passage: bool,
    /// Allows direct land formations without a Military Academy.
    #[serde(default)]
    pub land_formation_training: bool,
    /// Additional yields for each operating building installed in this district.
    #[serde(default)]
    pub building_bonus_yields: Yields,
    /// Permanent movement instruction for naval units produced or purchased here.
    #[serde(default)]
    pub naval_training_movement: i32,
    /// Loyalty in this city on a different continent from its current capital.
    #[serde(default)]
    pub foreign_continent_loyalty: i32,
    /// Tiles granted for each Great Person activation in this city.
    #[serde(default)]
    pub great_person_expenditure_tiles: u32,
    /// Resting naval units in the current owning city's territory recover fully.
    #[serde(default)]
    pub naval_full_heal: bool,
    /// Convert this district's current Culture adjacency to Tourism after Flight.
    #[serde(default)]
    pub flight_culture_adjacency_tourism: bool,
    #[serde(default)]
    pub great_people_points: Vec<(crate::culture::Class, i32)>,
    pub name: String,
    pub cost: i32,
    /// Hundredths of Gold per turn for each city with an operational district of this type.
    #[serde(default)]
    pub maintenance: i32,
    pub specialty: bool,
    pub population_required: u32,
    pub coastal: bool,
    pub base_yields: Yields,
    /// Yield unit used by the district's adjacency rules and incoming contributions.
    pub adjacency: Yields,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adjacency_rules: Vec<DistrictAdjacencyRule>,
    /// While operational, contributes this percentage of each neighboring district's adjacency unit.
    #[serde(default)]
    pub adjacency_contribution_percent: i32,
    pub housing: i32,
    pub amenities: i32,
    pub requirements: Requirements,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistrictAdjacencySource {
    River,
    Mountain,
    Feature(Feature),
    NaturalWonder,
    NaturalWonderKind(crate::geography::NaturalWonder),
    WorldWonder,
    District,
    DistrictFamily(DistrictKind),
    Improvement(ImprovementKind),
    StrategicResource,
    CoastalResource,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DistrictAdjacencyRule {
    pub source: DistrictAdjacencySource,
    /// Number of matches per full award. Each rule rounds down independently.
    pub per: std::num::NonZeroU8,
    pub percent: i32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BuildingDef {
    /// Slots supplied while this building and its district operate.
    #[serde(default)]
    pub specialist_slots: u32,
    /// Local addition for every citizen assigned to this district.
    #[serde(default)]
    pub specialist_yield_bonus: Yields,
    #[serde(default)]
    pub effects: Vec<crate::ordinary_content::BuildingEffect>,
    /// Whole Power required while operating. An explicit load, including zero,
    /// makes powered yields come solely from the definition's modifier rules.
    /// Omitted loads retain historical defaults for older building definitions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_load: Option<u32>,
    /// Local yields, regional Amenities and permanent training Experience from this building.
    /// A definition without a training rule grants no training Experience.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifier_rules: Vec<crate::modifier::Rule>,
    /// Permanent movement instruction for eligible cavalry created by this city.
    #[serde(default)]
    pub cavalry_training_movement: i32,
    #[serde(default)]
    pub great_people_points: Vec<(crate::culture::Class, i32)>,
    pub name: String,
    pub district: DistrictKind,
    pub cost: i32,
    pub gold_cost: i32,
    pub maintenance: i32,
    pub yields: Yields,
    pub housing: i32,
    pub amenities: i32,
    pub defense: i32,
    /// Combat Strength this building supplies while the city has Outer Defenses HP.
    /// Omission uses the stock value for the building family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outer_defense_strength: Option<i32>,
    pub prerequisite_building: Option<BuildingKind>,
    #[serde(default)]
    pub prerequisite_building_any: Vec<BuildingKind>,
    #[serde(default)]
    pub mutually_exclusive_buildings: Vec<BuildingKind>,
    pub requirements: Requirements,
    pub modifiers: Vec<Modifier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub district_adjacency_modifiers: Vec<crate::modifier::recipient::DistrictAdjacencyAdjustment>,
}
/// Definition-owned effects per distinct adjacent plot. Improvement sources must
/// be operational; feature sources describe terrain regardless of its owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImprovementAdjacencySource {
    Improvement(ImprovementKind),
    Feature(Feature),
    /// Completed, unpillaged district, including replacements of this family.
    District(DistrictKind),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImprovementAdjacencyEffect {
    pub source: ImprovementAdjacencySource,
    pub yields: Yields,
    /// Tourism in hundredths, independent of Flight and worked-tile selection.
    pub tourism: i32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DestinationRouteYield {
    pub origin_trait: Option<crate::civilization::traits::Trait>,
    pub foreign_only: bool,
    pub yields: Yields,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImprovementOwnerChangeRule {
    pub remove_for_trait: Option<crate::civilization::traits::Trait>,
    pub remove_for_free_cities: bool,
}
/// Which improvement yield Flight converts to secular Tourism.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlightTourismSource {
    Culture,
    Faith,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Plunder {
    Gold(i32),
    Faith(i32),
    Science(i32),
    Culture(i32),
    Healing(i32),
    None,
}

/// Context evaluated from the current plot owner and installed definition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImprovementEffect {
    ForeignCapitalContinentYields(Yields),
    CivicYields {
        civic: CivicId,
        yields: Yields,
    },
    /// One bonus per city, using the strongest adjacent operating source.
    ForeignOriginalCapitalContinentCityLoyalty(i32),
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImprovementDef {
    /// Occupants immediately receive two turns (+6) of fortification while operating.
    #[serde(default)]
    pub automatic_fortification: bool,
    /// Converts supported tile bonuses after Flight, within the owning city's workable radius.
    #[serde(default)]
    pub flight_tourism_source: Option<FlightTourismSource>,
    /// City-transfer consequences; plot-only border changes do not invoke this rule.
    #[serde(default)]
    pub owner_change: Option<ImprovementOwnerChangeRule>,
    /// Additive origin yields per operating destination tile, before route multipliers.
    #[serde(default)]
    pub destination_route_yields: Option<DestinationRouteYield>,
    /// Base Tourism in hundredths for an operating improvement.
    #[serde(default)]
    pub tourism: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adjacency_effects: Vec<ImprovementAdjacencyEffect>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<ImprovementEffect>,
    /// Installed plunder overrides the legacy ordinary-kind table.
    #[serde(default)]
    pub pillage_reward: Option<Plunder>,
    #[serde(default)]
    pub forbidden_features: Vec<Feature>,
    /// Checked against actor-revealed resources, so unrevealed deposits do not leak.
    #[serde(default)]
    pub requires_resource_free: bool,
    #[serde(default)]
    pub work_target: WorkTarget,
    #[serde(default)]
    pub disallow_adjacent_same_kind: bool,
    /// A stock city swap keeps this improvement with its owning city.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub one_per_city: bool,
    #[serde(default = "default_true")]
    pub can_pillage: bool,
    #[serde(default = "default_true")]
    pub can_remove: bool,
    #[serde(default = "default_true")]
    pub workable: bool,
    pub name: String,
    pub yields: Yields,
    pub housing_hundredths: i32,
    pub amenities: i32,
    pub valid_terrains: Vec<Terrain>,
    pub valid_resources: Vec<ResourceKind>,
    pub requires_hills: bool,
    pub requirements: Requirements,
}
impl Default for ImprovementDef {
    fn default() -> Self {
        Self {
            automatic_fortification: false,
            flight_tourism_source: None,
            owner_change: None,
            destination_route_yields: None,
            tourism: 0,
            adjacency_effects: Vec::new(),
            effects: Vec::new(),
            pillage_reward: None,
            forbidden_features: Vec::new(),
            requires_resource_free: false,
            work_target: WorkTarget::UnderUnit,
            disallow_adjacent_same_kind: false,
            one_per_city: false,
            can_pillage: true,
            can_remove: true,
            workable: true,
            name: String::new(),
            yields: Yields::ZERO,
            housing_hundredths: 0,
            amenities: 0,
            valid_terrains: Vec::new(),
            valid_resources: Vec::new(),
            requires_hills: false,
            requirements: Requirements::default(),
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResourceClass {
    #[default]
    Bonus,
    Luxury,
    Strategic,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResourceAcquisition {
    #[default]
    Map,
    Granted,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HarvestYield {
    Food,
    Production,
    Gold,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceHarvest {
    pub technology: TechnologyId,
    pub yield_kind: HarvestYield,
    /// Base one-time yield in hundredths.
    pub base_yield: i32,
}

fn default_amenity_cities() -> u32 {
    4
}
impl Default for ResourceDef {
    fn default() -> Self {
        Self {
            acquisition: ResourceAcquisition::Map,
            amenity_cities: 4,
            amenity_order: None,
            name: String::new(),
            class: ResourceClass::default(),
            yields: Yields::ZERO,
            valid_terrains: Vec::new(),
            improvement: None,
            reveal_technology: None,
            harvest: None,
            placement: Vec::new(),
        }
    }
}
/// One alternative for resource generation. Empty feature lists accept any feature;
/// `[None]` explicitly requires clear terrain. Alternatives are combined with OR.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ResourcePlacement {
    pub terrains: Vec<Terrain>,
    #[serde(default)]
    pub features: Vec<Option<Feature>>,
    #[serde(default)]
    pub hills: Option<bool>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResourceDef {
    #[serde(default)]
    pub acquisition: ResourceAcquisition,
    #[serde(default = "default_amenity_cities")]
    pub amenity_cities: u32,
    /// Tie order for empire-wide Amenity allocation when two awards have equal capacity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amenity_order: Option<u32>,
    pub name: String,
    pub class: ResourceClass,
    pub yields: Yields,
    pub valid_terrains: Vec<Terrain>,
    #[serde(with = "optional_improvement_key")]
    pub improvement: Option<ImprovementKind>,
    pub reveal_technology: Option<TechnologyId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harvest: Option<ResourceHarvest>,
    /// Empty preserves legacy terrain-only generation for custom definitions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placement: Vec<ResourcePlacement>,
}
mod optional_improvement_key {
    use super::ImprovementKind;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::borrow::Cow;

    pub(super) fn serialize<S: Serializer>(
        kind: &Option<ImprovementKind>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(kind.map_or("", ImprovementKind::as_str))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<ImprovementKind>, D::Error> {
        let key = Cow::<'de, str>::deserialize(deserializer)?;
        if key.is_empty() {
            Ok(None)
        } else {
            key.parse().map(Some).map_err(serde::de::Error::custom)
        }
    }
}

impl ResourceDef {
    /// Generation eligibility comes entirely from the installed resource definition.
    pub fn can_generate_on(&self, plot: &Plot) -> bool {
        self.acquisition == ResourceAcquisition::Map
            && self.valid_terrains.contains(&plot.terrain)
            && (self.placement.is_empty()
                || self.placement.iter().any(|branch| {
                    branch.terrains.contains(&plot.terrain)
                        && branch.hills.is_none_or(|hills| hills == plot.hills)
                        && (branch.features.is_empty() || branch.features.contains(&plot.feature))
                }))
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GovernmentDef {
    /// Installed government tier, bounded to 0–4.
    pub tier: u8,
    #[serde(default)]
    pub abilities: GovernmentAbilities,
    pub name: String,
    pub military_slots: u32,
    pub economic_slots: u32,
    pub diplomatic_slots: u32,
    pub wildcard_slots: u32,
    pub requirements: Requirements,
    pub modifiers: Vec<Modifier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub district_adjacency_modifiers: Vec<crate::modifier::recipient::DistrictAdjacencyAdjustment>,
}
/// Bounded active clauses supplied by the installed government to domain owners.
/// Percentages add to their existing yield category before its integer rounding.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GovernmentAbilities {
    pub unit_combat: Option<GovernmentUnitCombat>,
    /// Local clauses are independent of policy-card membership.
    /// Hundredths per operating local government building (including the Palace).
    pub government_building_yields: Yields,
    /// Hundredths per citizen with an assigned Governor, before establishment.
    pub governor_citizen_yields: Yields,
    pub established_governor_gold_percent: i32,
    pub district_housing: i32,
    pub district_amenities: i32,
    pub wall_housing: i32,
    /// Whole Favor per owner settlement, replacing the old global flat grant.
    pub favor_per_turn: i32,
    pub renaissance_walls_favor: i32,
    pub experience_percent: i32,
    pub great_people_percent: i32,
    pub influence_percent: i32,
    pub friendly_trade_yields: Yields,
    pub alliance_points: i32,
    pub war_weariness_percent: i32,
    pub gold_purchase_discount: i32,
    pub faith_purchase_discount: i32,
    pub wonder_production_percent: i32,
    pub district_production_percent: i32,
    pub unit_production_percent: i32,
    pub power_per_city: u32,
    pub project_production_percent: i32,
    pub tourism_percent: i32,
    /// Hundredths of Culture, per operational specialty district.
    pub culture_per_specialty_district: i32,
    pub production_districts: Vec<DistrictKind>,
    pub production_percent_per_district: i32,
    /// Additional stock per revealed, connected, correctly improved deposit.
    pub strategic_accumulation_per_improved_deposit: i32,
}
/// Installed unit eligibility for an inherent government combat adjustment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GovernmentUnitCombat {
    pub strength: i32,
    pub classes: Vec<UnitClass>,
    pub excluded_units: Vec<UnitKind>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolicySlot {
    Military,
    #[default]
    Economic,
    Diplomatic,
    Wildcard,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PolicyDef {
    pub name: String,
    pub slot: PolicySlot,
    pub requirements: Requirements,
    pub eligibility: PolicyEligibility,
    pub effects: Vec<crate::ordinary_content::PolicyEffect>,
    pub modifiers: Vec<crate::modifier::recipient::Modifier>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PolicyEligibility {
    pub government: Option<GovernmentKind>,
    pub min_era: Era,
    pub max_era: Era,
    pub dark_age: bool,
    pub golden_age: bool,
    pub dramatic_age_only: bool,
    pub unsupported_reason: Option<String>,
    pub obsolete_by: Vec<PolicyKind>,
    /// Requires an open world race. Great Prophets also require personal recruitment eligibility.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_open_great_person_race: Option<crate::culture::Class>,
    pub legacy_government: Option<GovernmentKind>,
}
impl Default for PolicyEligibility {
    fn default() -> Self {
        Self {
            government: None,
            min_era: Era::Ancient,
            max_era: Era::Future,
            dark_age: false,
            golden_age: false,
            dramatic_age_only: false,
            unsupported_reason: None,
            obsolete_by: Vec::new(),
            requires_open_great_person_race: None,
            legacy_government: None,
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WonderDef {
    pub name: String,
    pub cost: i32,
    pub requirements: Requirements,
    #[serde(default)]
    pub placement: Vec<crate::ordinary_content::WonderPlacement>,
    #[serde(default)]
    pub effects: Vec<crate::ordinary_content::WonderEffect>,
    #[serde(default)]
    pub grants: Vec<crate::ordinary_content::WonderGrant>,
    #[serde(default)]
    pub modifier_rules: Vec<crate::modifier::Rule>,
    /// Production rates granted by this installed wonder to cities of its current owner.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub production_modifiers: Vec<ProductionOrderModifier>,
    /// Legacy flat yields for a custom wonder's own city.
    pub yields: Yields,
    pub housing: i32,
    pub amenities: i32,
    pub modifiers: Vec<Modifier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub district_adjacency_modifiers: Vec<crate::modifier::recipient::DistrictAdjacencyAdjustment>,
}
impl WonderDef {
    pub(crate) fn has_canal_layout(&self) -> bool {
        self.effects
            .contains(&crate::ordinary_content::WonderEffect::Canals)
    }

    pub(crate) fn has_bridge_layout(&self) -> bool {
        self.placement
            .contains(&crate::ordinary_content::WonderPlacement::Bridge)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectProcess {
    Food,
    Faith,
    Gold,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistrictProjectYield {
    Gold,
    Science,
    Culture,
    Faith,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct DistrictProjectConversion {
    pub yield_kind: DistrictProjectYield,
    pub percent: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DistrictProjectEconomy {
    pub conversion: Option<DistrictProjectConversion>,
    /// Base awards in whole Great Person points before research progression.
    pub base_points: BTreeMap<crate::culture::Class, u32>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ProjectLoyalty {
    /// Additional half-units of citizen pressure per citizen while active.
    pub half_pressure_per_citizen: u8,
    /// Whole Loyalty points granted to the city on completion.
    pub completion: u8,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ProjectDef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub district_economy: Option<DistrictProjectEconomy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loyalty: Option<ProjectLoyalty>,
    #[serde(default)]
    pub recovery: Option<crate::fortifications::RecoveryProcess>,
    #[serde(default)]
    pub process: Option<ProjectProcess>,
    pub name: String,
    pub cost: i32,
    pub district: Option<DistrictKind>,
    pub requirements: Requirements,
    pub completion_yields: Yields,
    #[serde(default, with = "crate::culture::class_key::optional")]
    pub great_person_class: Option<crate::culture::Class>,
    pub great_person_points: i32,
    /// Strategic payment for a new production investment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_resource: Option<crate::unit_economy::ResourcePayment>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BeliefDef {
    pub name: String,
    pub modifiers: Vec<Modifier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub district_adjacency_modifiers: Vec<crate::modifier::recipient::DistrictAdjacencyAdjustment>,
    /// Catalog Pantheons may grant owned-plot yields, local Housing and Amenities,
    /// or local Great Person points. Catalog Follower Beliefs may grant flat yields
    /// and Housing from operating buildings, copies of intrinsic building yields or operating
    /// district adjacency, flat yields per completed World Wonder, Amenities from placed
    /// specialty districts, or international Trade Route Gold from operating infrastructure
    /// in the origin city. Older definitions may use stock effects for omitted channels or
    /// an empty plot rule list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifier_rules: Vec<Rule>,
    /// Order-scoped Production percentages for a catalog Pantheon.
    /// An empty list retains the stock order rules for older definitions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub item_production_modifiers: Vec<ProductionOrderModifier>,
    /// Catalog Pantheon yields from adjacent plots, before adjacency multipliers.
    /// An empty list uses any stock adjacency effect for this Pantheon.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adjacency_modifiers: Vec<DistrictAdjacencyYieldModifier>,
    /// Recurring national yield effects for catalog Founder Beliefs.
    /// Older definitions without these effects use the stock Founder Belief rates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub founder_yield_modifiers: Vec<FounderYieldModifier>,
}
