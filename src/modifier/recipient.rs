//! Modifier declarations grouped by the entity whose calculation reads the effect.
//!
//! A policy, belief, installed building or other grant source owns the declaration.
//! Source identity and lifetime are resolved by the caller's grant and evaluation logic.

use super::{
    AdjacentPlotCondition, BuildingYieldCondition, CombatRecipientCondition,
    DistrictAdjacencyYieldCopy, FounderYieldScope, ItemProductionSelector, LandTraining,
    StrategicResourceSource, TradeRouteCondition, TradeRouteEndpoint, TradeRouteResourceSelector,
    UnitAcquisitionSource, UpgradeCostChannel, YieldChannel,
};
use crate::{
    culture::Class,
    diplomacy::CityStateCategory,
    engine::Currency,
    ids::PlayerId,
    model::{
        BuildingKind, DistrictKind, Feature, Game, ImprovementKind, Production, ResourceKind,
        Terrain, Unit, UnitKind,
    },
    ordinary_content::{CityCondition as CityFact, TradeScope},
    production_rules::UnitSelector,
    research::membership::{CivicId, TechnologyId},
    rules::{DistrictFamily, Domain, FlightTourismSource, ResourceClass, Ruleset, UnitClass},
    yields::Yields,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Modifier {
    Player(PlayerModifier),
    City(CityModifier),
    District(DistrictModifier),
    Building(BuildingModifier),
    Unit(UnitModifier),
    Plot(PlotModifier),
    TradeRoute(TradeRouteModifier),
}

impl Modifier {
    pub(crate) fn production_order(&self) -> Option<&ProductionOrderModifier> {
        match self {
            Self::City(CityModifier::ProductionOrderPercent(modifier)) => Some(modifier),
            _ => None,
        }
    }
}

/// One typed effect, applied once when every listed condition matches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    deny_unknown_fields,
    bound(deserialize = "C: Deserialize<'de>, V: Deserialize<'de>")
)]
pub struct Adjustment<C, V> {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<C>,
    pub value: V,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayerCondition {
    HasTechnology(TechnologyId),
    HasCivic(CivicId),
    AtWar,
    SuzeraintiesAtLeast {
        category: CityStateCategory,
        minimum: u32,
    },
}

impl PlayerCondition {
    pub(crate) fn matches(self, game: &Game, owner: PlayerId) -> bool {
        let Some(player) = game.players.get(owner) else {
            return false;
        };
        match self {
            Self::HasTechnology(key) => player.technologies.contains(&key),
            Self::HasCivic(key) => player.civics.contains(&key),
            Self::AtWar => game
                .players
                .ids()
                .any(|other| crate::query::at_war(game, owner, other)),
            Self::SuzeraintiesAtLeast { category, minimum } => {
                super::LiveSuzerainties::new(game, owner).count(category) >= minimum
            }
        }
    }

    pub(crate) fn references_valid(self, rules: &Ruleset) -> bool {
        match self {
            Self::HasTechnology(key) => rules.technologies.contains_key(&key.into()),
            Self::HasCivic(key) => rules.civics.contains_key(&key.into()),
            _ => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GreatPersonPoints {
    pub class: Class,
    /// Points in hundredths.
    pub hundredths: i32,
}

/// Recurring national yields, in hundredths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NationalYield {
    Gold(i32),
    Science(i32),
    Culture(i32),
    Faith(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CityStateYield {
    GoldPerAssignedEnvoy(i32),
    YieldPerSuzerainty(NationalYield),
    SciencePercentPerSuzerainty(i32),
    CulturePercentPerSuzerainty(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayerTourismSource {
    All,
    ArtAndArtifacts,
    Music,
    SeasideResorts,
    PeacefulConcerts,
    IncomingFromRivals,
    /// A rival connected by an operating Trade Route in either direction.
    TradePartners,
    /// A rival reached by the owner's operating Trade Route.
    OutboundTradePartners,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum PlayerModifier {
    TradeCapacity(Adjustment<PlayerCondition, i32>),
    RecurringSciencePercent(Adjustment<PlayerCondition, i32>),
    RecurringCulturePercent(Adjustment<PlayerCondition, i32>),
    CityStateYields(CityStateYield),
    /// Influence in hundredths per round.
    InfluencePerTurn(Adjustment<PlayerCondition, i32>),
    DiplomaticFavorPerTurn(Adjustment<PlayerCondition, i32>),
    /// Alliance Points in hundredths per round.
    AlliancePointsPerTurn(Adjustment<PlayerCondition, i32>),
    WarWearinessPercent(Adjustment<PlayerCondition, i32>),
    HomeWarWearinessImmune,
    InfluenceDisabled,
    CityFoundingProhibited,
    SettlerRecruitmentProhibited,
    GovernorsDisabled,
    GrievanceDecayDisabled,
    DoubleFirstEnvoy,
    DoubleEnvoysAgainstDifferentGovernment,
    OpenCityStateBorders,
    ForeignRockBandsProhibited,
    InquisitionLaunchChargeCost(u32),
    FaithCivilianPurchase,
    FaithEntertainmentPurchase,
    DiplomaticVictoryOppositionFavorRefundPercent(i32),
    NuclearMaintenanceDiscountPercent(Adjustment<PlayerCondition, i32>),
    FounderYields {
        scope: FounderYieldScope,
        per_group: NationalYield,
    },
    TourismPercent {
        scope: PlayerTourismSource,
        percent: i32,
    },
    GreatPersonPoints(Adjustment<PlayerCondition, GreatPersonPoints>),
    GreatPersonPointsPercent(Adjustment<PlayerCondition, i32>),
    /// Whole Movement points for standalone Great People of this class.
    GreatPersonMovement {
        class: Class,
        bonus: i32,
    },
    RenewablePowerPercent(Adjustment<PlayerCondition, i32>),
    StrategicResourceIncome {
        resources: Vec<ResourceKind>,
        source: StrategicResourceSource,
        per_deposit: i32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CityCondition {
    Owner(PlayerCondition),
    City(CityFact),
    SameCity,
    SourceCityPowered,
    WithinSourceRadius(u32),
    OperatingDistrictOnRiver(DistrictKind),
    PlacedSpecialtyDistrictsAtLeast(u32),
    LoyaltyAtLeast(i32),
    NoCompletedSpecialtyDistrict,
    Terrain(Terrain),
    ForeignContinentFromOriginalCapital,
    TerritoryTerrain {
        terrain: Terrain,
        radius: u32,
        minimum: u32,
    },
}

impl CityCondition {
    pub(crate) fn is_valid(self, rules: &Ruleset, has_source_city: bool) -> bool {
        match self {
            Self::City(fact) => {
                crate::ordinary_content::city_condition_references_valid(rules, &fact)
            }
            Self::Owner(PlayerCondition::SuzeraintiesAtLeast { minimum, .. })
            | Self::TerritoryTerrain { minimum, .. } => minimum > 0,
            Self::Owner(condition) => condition.references_valid(rules),
            Self::OperatingDistrictOnRiver(kind) => rules.districts.contains_key(kind),
            Self::LoyaltyAtLeast(minimum) => (0..=100).contains(&minimum),
            Self::SameCity | Self::SourceCityPowered | Self::WithinSourceRadius(_) => {
                has_source_city
            }
            _ => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CityAdjacencySource {
    SourceBuildingDistrict,
    OperatingDistrictFamily(DistrictKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CityTourismSource {
    ArtAndArtifacts,
    Music,
    Wonders,
    NationalParks,
    Improvements,
    Religious,
    Relics,
    SeasideResorts,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum CityModifier {
    FlatYields(Adjustment<CityCondition, Yields>),
    FlatYieldsPerCitizen(Adjustment<CityCondition, Yields>),
    FlatYieldsPerCompletedWonder(Adjustment<CityCondition, Yields>),
    FlatYieldsPerSuzerainty(Adjustment<CityCondition, Yields>),
    YieldPercentPerSuzerainty(Adjustment<CityCondition, Yields>),
    /// Applies to the city's yield calculation. Production includes all orders and processes.
    YieldPercent(Adjustment<CityCondition, Yields>),
    Housing(Adjustment<CityCondition, i32>),
    Amenities(Adjustment<CityCondition, i32>),
    DiplomaticFavorPerTurn(Adjustment<CityCondition, i32>),
    RegionalBuildingAmenities {
        building: BuildingKind,
        radius: u32,
        amount: i32,
    },
    Loyalty(Adjustment<CityCondition, i32>),
    LoyaltyPerGovernorPromotion(i32),
    GrowthPercent(Adjustment<CityCondition, i32>),
    DefenseStrength(Adjustment<CityCondition, i32>),
    RangedStrikeStrength(Adjustment<CityCondition, i32>),
    GreatPersonPoints(Adjustment<CityCondition, GreatPersonPoints>),
    /// Credits the city with a district's live adjacency yield.
    CopyDistrictAdjacencyYield {
        adjacency: CityAdjacencySource,
        copy: DistrictAdjacencyYieldCopy,
    },
    /// Credits the city using the base yield of each operating building in the family.
    CopyOperatingBuildingYield {
        family: BuildingKind,
        from: YieldChannel,
        to: YieldChannel,
    },
    TourismPercent {
        scope: CityTourismSource,
        adjustment: Adjustment<CityCondition, i32>,
    },
    /// Positive values lower the price of an eligible border tile purchase.
    BorderTileGoldDiscountPercent(Adjustment<CityCondition, i32>),
    /// Changes the city's Production yield while training any unit.
    ProductionYieldPercentWhileTrainingUnits(i32),
    SpaceportResourcesAndPower,
    /// A price adjustment for an eligible unit purchase in the specified currency.
    UnitPurchaseCostPercent {
        unit: UnitSelector,
        currency: Currency,
        adjustment: Adjustment<CityCondition, i32>,
    },
    /// Positive defense reduces the foreign Spy's effective rank.
    ForeignSpyDefense(Adjustment<CityCondition, i32>),
    /// Applies after city Production is calculated, to the matched order's progress only.
    ProductionOrderPercent(ProductionOrderModifier),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProductionOrderModifier {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<CityCondition>,
    pub selector: ProductionOrderSelector,
    pub rate: OrderProductionRate,
}

impl ProductionOrderModifier {
    pub(crate) fn is_valid(&self, rules: &Ruleset, has_source_city: bool) -> bool {
        self.selector.is_valid(rules)
            && self
                .conditions
                .iter()
                .all(|condition| condition.is_valid(rules, has_source_city))
    }
}

/// Percentage points applied to production work on an order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OrderProductionRate(pub i32);

/// Selects from a city's production orders. The caller resolves any repair or conversion context.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProductionOrderSelector {
    Units(UnitSelector),
    Items(ItemProductionSelector),
    /// All Buildings, Districts, and World Wonders.
    Infrastructure,
}

impl ProductionOrderSelector {
    pub(crate) fn is_valid(&self, rules: &Ruleset) -> bool {
        match self {
            Self::Units(selector) => selector.is_valid(rules),
            Self::Items(selector) => selector.is_valid(rules),
            Self::Infrastructure => true,
        }
    }

    pub fn matches(&self, rules: &Ruleset, order: &Production) -> bool {
        self.matches_with_wonder_era_default(rules, order, None)
    }

    pub(crate) fn matches_unit(&self, key: UnitKind, definition: &crate::rules::UnitDef) -> bool {
        matches!(self, Self::Units(selector) if selector.matches(key, definition))
    }

    pub(crate) fn matches_with_wonder_era_default(
        &self,
        rules: &Ruleset,
        order: &Production,
        prerequisite_free_wonder_era: Option<crate::model::Era>,
    ) -> bool {
        match (self, order) {
            (Self::Units(selector), Production::Unit(order)) => rules
                .units
                .get(order.kind)
                .is_some_and(|definition| selector.matches(order.kind, definition)),
            (Self::Units(_), _) => false,
            (Self::Items(selector), _) => {
                selector.matches_with_wonder_era_default(rules, order, prerequisite_free_wonder_era)
            }
            (Self::Infrastructure, _) => matches!(
                order,
                Production::Building(_) | Production::District { .. } | Production::Wonder { .. }
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistrictCondition {
    Specialty,
    Kind(DistrictKind),
    Family(DistrictFamily),
    City(CityCondition),
    Terrain(Terrain),
    AppealAtLeast(i16),
}

pub type DistrictAdjacencyAdjustment = Adjustment<DistrictCondition, i32>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum DistrictModifier {
    FlatYields(Adjustment<DistrictCondition, Yields>),
    AdjacencyPercent(DistrictAdjacencyAdjustment),
    /// Adds a copy of the named adjacency yield after the district's percentages are applied.
    CopyAdjacencyYield {
        family: DistrictFamily,
        copy: DistrictAdjacencyYieldCopy,
    },
    /// Adds the stated yield for each neighboring plot that meets the condition.
    AdjacencyPerPlot {
        family: DistrictKind,
        adjacent: AdjacentPlotCondition,
        yields: Yields,
    },
    GreatPersonPoints(Adjustment<DistrictCondition, GreatPersonPoints>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildingCondition {
    Family(BuildingKind),
    DistrictFamily(DistrictKind),
    City(CityFact),
}

/// Effects assessed for an installed building.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum BuildingModifier {
    FlatYields(Adjustment<BuildingCondition, Yields>),
    /// Local Palace and operating Government Plaza or Diplomatic Quarter buildings.
    FlatYieldsPerGovernmentBuilding(Yields),
    WallHousing {
        wall: BuildingKind,
        amount: i32,
    },
    YieldPercent {
        district: DistrictFamily,
        condition: BuildingYieldCondition,
        channel: YieldChannel,
        percent: i32,
    },
    GreatPersonPoints(Adjustment<BuildingCondition, GreatPersonPoints>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitDefinitionCondition {
    Domain(Domain),
    Class(UnitClass),
    Kind(UnitKind),
}

impl UnitDefinitionCondition {
    pub(crate) fn matches(self, kind: UnitKind, definition: &crate::rules::UnitDef) -> bool {
        match self {
            Self::Domain(domain) => definition.domain == domain,
            Self::Class(class) => definition.class == class,
            Self::Kind(key) => kind == key,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitCondition {
    Owner(PlayerCondition),
    Definition(UnitDefinitionCondition),
    Terrain(Terrain),
    InOwnedOrAlliedTerritory,
    OtherThanSourceUnit,
    WithinSourceRadius(u32),
}

impl UnitCondition {
    pub(crate) fn matches_unit(
        self,
        game: &Game,
        unit: &Unit,
        definition: &crate::rules::UnitDef,
    ) -> bool {
        match self {
            Self::Owner(condition) => condition.matches(game, unit.owner),
            Self::Definition(condition) => condition.matches(unit.kind, definition),
            Self::Terrain(terrain) => game
                .board
                .get(unit.plot)
                .is_some_and(|plot| plot.terrain == terrain),
            Self::InOwnedOrAlliedTerritory => game
                .board
                .get(unit.plot)
                .and_then(|plot| plot.owner)
                .is_some_and(|owner| {
                    owner == unit.owner
                        || game
                            .diplomacy
                            .relation(unit.owner, owner)
                            .is_some_and(|relation| relation.alliance)
                }),
            Self::OtherThanSourceUnit | Self::WithinSourceRadius(_) => false,
        }
    }

    pub(crate) fn valid_for_owned_unit_policy(self, rules: &Ruleset) -> bool {
        match self {
            Self::Terrain(_) | Self::InOwnedOrAlliedTerritory => true,
            _ => self.valid_for_policy_movement(rules),
        }
    }

    pub(crate) fn valid_for_policy_movement(self, rules: &Ruleset) -> bool {
        match self {
            Self::Owner(condition) => condition.references_valid(rules),
            Self::Definition(UnitDefinitionCondition::Kind(kind)) => rules.units.contains_key(kind),
            Self::Definition(_) => true,
            _ => false,
        }
    }
}

impl<V> Adjustment<PlayerCondition, V> {
    pub(crate) fn matches_player(&self, game: &Game, owner: PlayerId) -> bool {
        self.conditions
            .iter()
            .all(|condition| condition.matches(game, owner))
    }
}

impl<V> Adjustment<UnitCondition, V> {
    pub(crate) fn matches_unit(
        &self,
        game: &Game,
        unit: &Unit,
        definition: &crate::rules::UnitDef,
    ) -> bool {
        self.conditions
            .iter()
            .all(|condition| condition.matches_unit(game, unit, definition))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitCombatCondition {
    Unit(UnitCondition),
    Encounter(CombatRecipientCondition),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivationMovementCondition {
    Unit(UnitCondition),
    /// The owner, an active ally, or a City-State of which the owner is Suzerain.
    FriendlyTerritory,
    /// Foreign territory that is hostile or rival.
    EnemyTerritory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitTrainingCondition {
    Definition(UnitDefinitionCondition),
    TrainedInSourceCity,
    LandTraining(LandTraining),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitAcquisitionCondition {
    Definition(UnitDefinitionCondition),
    CanImprove,
    AcquisitionSource(Vec<UnitAcquisitionSource>),
}

impl UnitAcquisitionCondition {
    pub(crate) fn matches(
        &self,
        kind: UnitKind,
        definition: &crate::rules::UnitDef,
        source: UnitAcquisitionSource,
    ) -> bool {
        match self {
            Self::Definition(condition) => condition.matches(kind, definition),
            Self::CanImprove => definition.can_improve,
            Self::AcquisitionSource(sources) => sources.contains(&source),
        }
    }

    pub(crate) fn is_valid(&self, rules: &Ruleset) -> bool {
        match self {
            Self::Definition(UnitDefinitionCondition::Kind(kind)) => {
                rules.units.contains_key(*kind)
            }
            Self::AcquisitionSource(sources) => !sources.is_empty(),
            _ => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitMaintenanceCondition {
    MilitaryCombatUnit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReconDiscovery {
    NaturalWonder,
    TribalVillage,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum UnitModifier {
    CombatStrength(Adjustment<UnitCombatCondition, i32>),
    ReligiousStrength(Adjustment<UnitCondition, i32>),
    /// Whole Movement points applied to normal movement allowance.
    Movement(Adjustment<UnitCondition, i32>),
    /// Whole Movement points sampled at readiness or deployment.
    ActivationMovement(Adjustment<ActivationMovementCondition, i32>),
    StartMovement(Adjustment<UnitCondition, u8>),
    Healing(Adjustment<UnitCondition, i32>),
    HealingRequiresFriendlyTerritory,
    TraderPlunderImmune,
    /// Percentage applied to infrastructure pillage and Coastal Raid yields.
    TilePillageYieldPercent(i32),
    /// Gold based on the strength of a defeated unit from an earlier era.
    EarlierEraKillGoldPercent(i32),
    /// Positive values lower the Builder's purchase price in either currency.
    BuilderPurchaseDiscountPercent(i32),
    /// Applies at the purchase percentage stage, excluding Rock Bands.
    NonRockBandPurchaseSurchargePercent(i32),
    /// Applies to the land unit's production cost basis, excluding Rock Bands.
    LandProductionCostPercent(i32),
    AllRockBandPromotions,
    CombatRange(Adjustment<UnitCondition, i32>),
    InjuryPenaltyReductionPercent(Adjustment<UnitCondition, i32>),
    CombatExperiencePercent(Adjustment<UnitCondition, i32>),
    ReconDiscoveryExperiencePercent {
        source: ReconDiscovery,
        adjustment: Adjustment<UnitCondition, i32>,
    },
    SiegeRange(Adjustment<UnitCondition, i32>),
    SiegeStrength(Adjustment<UnitCondition, i32>),
    TrainingExperiencePercent(Adjustment<UnitTrainingCondition, i32>),
    AcquiredBuildCharges(Adjustment<UnitAcquisitionCondition, u32>),
    AcquiredReligiousCharges(Adjustment<UnitAcquisitionCondition, u32>),
    OffensiveSpyRank(i32),
    SpyMissionDurationPercent(i32),
    ExtraUndetectedTechBoost,
    AllSpyPromotions,
    GoldMaintenanceReduction(Adjustment<UnitMaintenanceCondition, i32>),
    GoldMaintenanceSurcharge(Adjustment<UnitMaintenanceCondition, i32>),
    UpgradeCostDiscountPercent {
        channel: UpgradeCostChannel,
        percent: i32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlotCondition {
    /// The plot belongs to the selected city and its current owner.
    AssignedToCity,
    Owner(PlayerCondition),
    Terrain(Terrain),
    HasFeature(Feature),
    ExcludesFeature(Feature),
    Lake,
    OperatingImprovement(ImprovementKind),
    NoImprovement,
    Freshwater,
    ResourceClass(ResourceClass),
    ExtractingResourceClass(ResourceClass),
    VolcanicSoil,
    AppealAtLeast(i16),
    WithinSourceRadius(u32),
    AnyOf(Vec<Vec<PlotCondition>>),
}

impl PlotCondition {
    pub(crate) fn is_valid_for_policy(&self, rules: &Ruleset) -> bool {
        match self {
            Self::OperatingImprovement(kind) => rules.improvements.contains_key(*kind),
            Self::Owner(condition) => condition.references_valid(rules),
            Self::AnyOf(alternatives) => {
                !alternatives.is_empty()
                    && alternatives.iter().all(|conditions| {
                        !conditions.is_empty()
                            && conditions
                                .iter()
                                .all(|condition| condition.is_valid_for_policy(rules))
                    })
            }
            Self::WithinSourceRadius(_) | Self::NoImprovement => false,
            _ => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlotModifier {
    FlatYields(Adjustment<PlotCondition, Yields>),
    YieldPercent(Adjustment<PlotCondition, Yields>),
    Appeal(Adjustment<PlotCondition, i32>),
    Amenities(Adjustment<PlotCondition, i32>),
    /// Recurring Tourism in hundredths.
    FlatTourism(Adjustment<PlotCondition, i32>),
    TourismFromYieldAfterFlight {
        improvement: ImprovementKind,
        yield_source: FlightTourismSource,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TradeRouteInfrastructure {
    OriginOperatingDistricts(DistrictKind),
    OriginOperatingBuildingsInDistrict(DistrictKind),
    DestinationOperatingSpecialtyDistricts,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum TradeRouteModifier {
    FlatYields {
        /// Destination payouts apply to international routes.
        endpoint: TradeRouteEndpoint,
        scope: TradeScope,
        adjustment: Adjustment<TradeRouteCondition, Yields>,
    },
    /// Scales the origin's route yields after flat bonuses.
    YieldPercent { scope: TradeScope, percent: i32 },
    /// Applies when the policy owner plunders a Trade Route.
    PlunderYieldPercent(i32),
    OriginGoldPerResource {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        conditions: Vec<TradeRouteCondition>,
        resource: TradeRouteResourceSelector,
        /// Gold in hundredths.
        gold: i32,
    },
    OriginGoldPerInfrastructure {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        conditions: Vec<TradeRouteCondition>,
        infrastructure: TradeRouteInfrastructure,
        /// Gold in hundredths.
        gold: i32,
    },
}

impl TradeRouteModifier {
    pub(crate) fn is_valid_for_policy(&self, rules: &Ruleset) -> bool {
        use TradeRouteCondition::{Domestic, International};

        let valid_conditions = |conditions: &[TradeRouteCondition]| {
            matches!(conditions, [] | [Domestic | International])
        };
        match self {
            Self::FlatYields { adjustment, .. } => valid_conditions(&adjustment.conditions),
            Self::YieldPercent { .. } | Self::PlunderYieldPercent(_) => true,
            Self::OriginGoldPerResource { conditions, .. } => valid_conditions(conditions),
            Self::OriginGoldPerInfrastructure {
                conditions,
                infrastructure,
                ..
            } => {
                valid_conditions(conditions)
                    && match infrastructure {
                        TradeRouteInfrastructure::OriginOperatingDistricts(kind)
                        | TradeRouteInfrastructure::OriginOperatingBuildingsInDistrict(kind) => {
                            rules.districts.contains_key(*kind)
                        }
                        TradeRouteInfrastructure::DestinationOperatingSpecialtyDistricts => true,
                    }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::PlotId;
    use crate::model::{DistrictLayout, UnitFormation, UnitOrder};

    #[test]
    fn production_order_selectors_match_orders_and_their_definitions() {
        let rules = Ruleset::stock();
        let builder = Production::Unit(UnitOrder::from(UnitKind::Builder));
        let swordsman_corps = Production::Unit(UnitOrder::new(
            UnitKind::Swordsman,
            UnitFormation::CorpsOrFleet,
        ));
        let campus = Production::District {
            kind: DistrictKind::Campus,
            plot: PlotId(0),
            layout: DistrictLayout::default(),
        };
        let library = Production::Building(BuildingKind::Library);
        let builders = ProductionOrderSelector::Units(UnitSelector::Key(UnitKind::Builder));
        let district_orders =
            ProductionOrderSelector::Items(ItemProductionSelector::Districts(vec![
                DistrictKind::Campus,
            ]));

        assert!(builders.matches(&rules, &builder));
        assert!(
            ProductionOrderSelector::Units(UnitSelector::All).matches(&rules, &swordsman_corps)
        );
        assert!(!builders.matches(&rules, &swordsman_corps));
        assert!(!builders.matches(&rules, &campus));
        assert!(district_orders.matches(&rules, &campus));
        assert!(!district_orders.matches(&rules, &library));
        assert!(ProductionOrderSelector::Infrastructure.matches(&rules, &library));
        assert!(!ProductionOrderSelector::Infrastructure.matches(&rules, &builder));
    }

    #[test]
    fn representations_keep_order_production_separate_from_city_and_building_yields() {
        let declarations = [
            Modifier::City(CityModifier::ProductionOrderPercent(
                ProductionOrderModifier {
                    conditions: vec![CityCondition::City(CityFact::Capital)],
                    selector: ProductionOrderSelector::Items(ItemProductionSelector::Buildings(
                        vec![BuildingKind::Library],
                    )),
                    rate: OrderProductionRate(30),
                },
            )),
            Modifier::City(CityModifier::YieldPercent(Adjustment {
                conditions: vec![],
                value: Yields {
                    production: 30,
                    ..Yields::ZERO
                },
            })),
            Modifier::Building(BuildingModifier::FlatYields(Adjustment {
                conditions: vec![BuildingCondition::Family(BuildingKind::Library)],
                value: Yields {
                    science: 100,
                    ..Yields::ZERO
                },
            })),
        ];
        for declaration in declarations {
            let json = serde_json::to_value(&declaration).unwrap();
            assert_eq!(
                serde_json::from_value::<Modifier>(json).unwrap(),
                declaration
            );
        }
    }

    #[test]
    fn typed_rules_reject_conditions_and_effects_of_other_recipients() {
        for json in [
            serde_json::json!({"Unit": {"Movement": {
                "conditions": [{"City": "Capital"}], "value": 2
            }}}),
            serde_json::json!({"Plot": {"BorderTileGoldDiscountPercent": {"value": 20}}}),
            serde_json::json!({"City": {"ProductionOrderPercent": {
                "selector": {"Units": "All"}, "rate": 25, "source": "policy"
            }}}),
        ] {
            assert!(serde_json::from_value::<Modifier>(json).is_err());
        }
    }
}
