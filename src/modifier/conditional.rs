//! Definition-owned recurring adjustments and their live recipient assessment.
use super::{
    Condition, Context, DistrictAdjacencyYieldCopy, PillageRewardChannel, UnitAcquisitionSource,
    UpgradeCostChannel,
    recipient::{
        self, CityCondition as TypedCityCondition, PlayerCondition, ProductionOrderModifier,
    },
};
use crate::model::BuildingKind;
use crate::model::ImprovementKind;
use crate::{
    civilization::infrastructure,
    culture::Class,
    diplomacy::{CityStateCategory, suzerain},
    environment::ActorPowerLookup,
    hex::Board,
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{
        City, District, DistrictKind, Era, Feature, Game, PermanentUnitAbility, PlayerKind, Plot,
        Production, Terrain,
    },
    ordinary_content::{
        ActivePolicySources, BuildingEffect, CityCondition, POWERED_AMENITY_BUILDINGS,
        PolicyEffect, TourismSource, WonderEffect, city_condition, intact_building_definitions,
        operating_building_definitions,
    },
    rules::{
        BuildingDef, Domain, ResourceClass, Ruleset, UnitClass, UnitDef, WonderDef, WonderKind,
    },
    yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Borrow,
    cell::{Cell, LazyCell, OnceCell},
    cmp::Reverse,
    collections::BTreeMap,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecipientKind {
    City,
    /// Each matching operating building contributes its yields to the local city.
    CityPerOperatingBuilding,
    /// Each completed World Wonder contributes yields to the local city.
    CityPerCompletedWonder,
    /// A plot owned by the city owner and assigned to the city.
    Plot,
    Unit,
    /// A unit trained or purchased in the operating building's city.
    TrainedUnit,
    /// A newly created unit, evaluated once at acquisition.
    AcquiredUnit,
    /// A plot assessed using the selected city's owner for source eligibility.
    /// The plot need not belong to that city or be available to work.
    PlotInCityContext,
    /// A plot with an owner, including plots outside a city's territory.
    OwnedPlot,
    /// A district whose matching yield adjustments go to its city.
    District,
    Player,
    /// Flat Trade Route yields paid to this endpoint.
    TradeRoute(TradeRouteEndpoint),
    /// Trade Route Gold paid to the origin for each matching resource plot.
    TradeRouteOriginPerResource(TradeRouteResourceSelector),
    /// Trade Route Gold paid to the origin for each matching operating district.
    TradeRouteOriginPerOperatingDistrict,
    /// Trade Route Gold paid to the origin for each operating building in matching districts.
    TradeRouteOriginPerOperatingBuilding,
    /// Trade Route Gold paid to the origin for each operating specialty district at the destination.
    TradeRouteOriginPerDestinationSpecialtyDistrict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TradeRouteEndpoint {
    Origin,
    Destination,
}

/// Selects resource plots owned by and assigned to one Trade Route endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TradeRouteResourceSelector {
    pub endpoint: TradeRouteEndpoint,
    pub class: TradeRouteResourceClass,
    #[serde(
        alias = "requires_connection",
        deserialize_with = "TradeRouteResourceConnection::deserialize_compatible"
    )]
    pub connection: TradeRouteResourceConnection,
    /// Maximum distance from the endpoint city center, when present.
    pub radius: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TradeRouteResourceClass {
    Bonus,
    Luxury,
    Strategic,
    LuxuryOrStrategic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TradeRouteResourceConnection {
    NotRequired,
    Physical,
    /// Also accepts deposits connected by valid Wonder site reservations.
    Site,
}

impl TradeRouteResourceConnection {
    fn deserialize_compatible<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum SerializedConnection {
            Explicit(TradeRouteResourceConnection),
            Legacy(bool),
        }

        Ok(match SerializedConnection::deserialize(deserializer)? {
            SerializedConnection::Explicit(connection) => connection,
            SerializedConnection::Legacy(true) => Self::Physical,
            SerializedConnection::Legacy(false) => Self::NotRequired,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TradeRouteCondition {
    OriginIsSourceCity,
    DestinationIsSourceCity,
    Domestic,
    International,
}

/// A plot is evaluated with the supplied city as context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recipient {
    City(CityId),
    Plot { city: CityId, plot: PlotId },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecipientCondition {
    SameOwner,
    DifferentOwner,
    SameCity,
    /// A source city must exist and differ from the recipient's city.
    OtherCity,
    /// The operating building's city must meet its full live Power demand.
    SourceCityPowered,
    WithinRadius(u32),
    OtherUnit,
    UnitDomain(Domain),
    UnitClass(UnitClass),
    /// Matches the unit's current definition key.
    UnitKind(crate::model::UnitKind),
    /// A military-class unit with positive melee, ranged, or bombard strength.
    MilitaryCombatUnit,
    /// Land military units eligible for a category of training instruction.
    LandTraining(LandTraining),
    /// Matches units whose installed definition can build improvements.
    UnitCanImprove,
    UnitAcquiredFrom(Vec<UnitAcquisitionSource>),
    ExcludesFeature(Feature),
    HasFeature(Feature),
    Lake,
    OperatingImprovement(ImprovementKind),
    /// A pillaged improvement still occupies the plot.
    NoImprovement,
    Freshwater,
    ResourceClass(ResourceClass),
    /// A revealed deposit worked by an operating extracting improvement.
    ExtractingResourceClass(ResourceClass),
    VolcanicSoil,
    /// Each alternative is a conjunction. The rule applies once if any alternative matches.
    AnyOf(Vec<Vec<RecipientCondition>>),
    /// Matches an operating district recipient from this district family.
    DistrictFamily(DistrictKind),
    /// An operating district of this family in the recipient city abuts a river.
    CityOperatingDistrictOnRiver(DistrictKind),
    /// Counts placed specialty districts, including unfinished or pillaged districts.
    CityPlacedSpecialtyDistricts(u32),
    /// Current Appeal of the district or Pantheon plot.
    AppealAtLeast(i16),
    /// The recipient city's current Loyalty, including the city assigned to a plot.
    LoyaltyAtLeast(i32),
    /// The recipient city differs from its current owner's original capital continent.
    ForeignContinentFromOriginalCapital,
    /// The recipient owner is Suzerain of at least this many living City-States of the category.
    OwnerSuzerainties {
        category: CityStateCategory,
        minimum: u32,
    },
    Fact(Condition),
    /// A condition on the recipient city itself, including its operating infrastructure.
    City(CityCondition),
    /// Matches an installed building or a replacement of the named building.
    BuildingFamily(BuildingKind),
    /// Unfinished districts are excluded. A completed, pillaged specialty district counts.
    NoCompletedSpecialtyDistrict,
    /// Counts terrain in the recipient city's territory within radius of its center.
    CityTerritoryTerrain {
        terrain: Terrain,
        radius: u32,
        minimum: u32,
    },
    TradeRoute(TradeRouteCondition),
    /// Matches a counted district or a counted building's district in the origin city.
    TradeRouteDistrictFamily(DistrictKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LandTraining {
    All,
    Barracks,
    Stable,
    /// Encampment combat classes. Recon exceptions use unit definition conditions.
    Encampment,
}

impl LandTraining {
    fn matches(self, unit: &UnitDef) -> bool {
        if unit.domain != Domain::Land
            || matches!(
                unit.class,
                UnitClass::Civilian
                    | UnitClass::Support
                    | UnitClass::Religious
                    | UnitClass::GiantDeathRobot
            )
        {
            return false;
        }
        let stable = unit.cavalry_training
            || matches!(
                unit.class,
                UnitClass::LightCavalry | UnitClass::HeavyCavalry | UnitClass::Siege
            );
        match self {
            Self::All => true,
            Self::Barracks => !stable,
            Self::Stable => stable,
            Self::Encampment => matches!(
                unit.class,
                UnitClass::Melee
                    | UnitClass::Ranged
                    | UnitClass::AntiCavalry
                    | UnitClass::LightCavalry
                    | UnitClass::HeavyCavalry
                    | UnitClass::Siege
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Value {
    Food(i32),
    Production(i32),
    Gold(i32),
    /// Gold in hundredths deducted once per unit after formation scaling and surcharges.
    UnitGoldMaintenanceReduction(i32),
    /// Gold in hundredths charged once per unit after formation scaling.
    UnitGoldMaintenanceSurcharge(i32),
    Science(i32),
    Culture(i32),
    Faith(i32),
    /// The installed building definition's base yield, added to a city yield channel.
    IntrinsicBuildingYield {
        source: YieldChannel,
        target: YieldChannel,
    },
    Amenities(i32),
    Loyalty(i32),
    /// A population growth percentage applied to surplus Food.
    Growth(i32),
    CombatStrength(i32),
    CityDefenseStrength(i32),
    CityRangedStrikeStrength(i32),
    ReligiousStrength(i32),
    /// Additional HP on ordinary unit recovery.
    Healing(i32),
    /// Whole attack range from siege support.
    SiegeRange(i32),
    /// Unit strength from siege support, independent of nearby combat-strength bonuses.
    SiegeStrength(i32),
    /// Whole Movement points.
    Movement(i32),
    /// Whole Movement points granted to nearby same-owner surface units at activation.
    StartMovement(u8),
    /// Percentage points added to experience earned by the trained unit.
    Experience(i32),
    /// Whole housing units.
    Housing(i32),
    Appeal(i32),
    /// A Great Person class's flat points in hundredths.
    GreatPersonPoints {
        class: Class,
        amount: i32,
    },
    /// Whole Trade Route slots.
    TradeCapacity(u32),
    /// Additional whole build charges.
    BuildCharges(u32),
    /// Percentage points applied to Tourism at the scope specified by the modifier.
    Tourism {
        source: TourismSource,
        percent: i32,
    },
    /// Percentage points applied to renewable Power generation.
    RenewablePower(i32),
    /// Copies one live adjacency yield from an operating district to its city.
    DistrictAdjacencyYieldCopy(DistrictAdjacencyYieldCopy),
    /// Percentage points added to a pillage or plunder yield reward.
    PillageReward {
        channel: PillageRewardChannel,
        percent: i32,
    },
    /// Percentage points added to the ordinary policy discount on a field upgrade fee.
    UpgradeCostDiscount {
        channel: UpgradeCostChannel,
        percent: i32,
    },
    /// Percentage points added to the Gold discount on a border tile purchase.
    TilePurchaseGoldDiscount(i32),
    /// Whole units of a Strategic Resource produced per eligible deposit each turn.
    StrategicResourceIncome(i32),
    /// Whole effective ranks during a spy check, relative to the recipient's side.
    SpyRank(i32),
    /// Percentage points applied to a spy mission's start-time clock.
    SpyMissionDuration(i32),
}

pub(crate) struct LiveSuzerainties<'a> {
    game: &'a Game,
    owner: PlayerId,
    counts: [OnceCell<u32>; 6],
}

impl<'a> LiveSuzerainties<'a> {
    pub(crate) fn new(game: &'a Game, owner: PlayerId) -> Self {
        Self {
            game,
            owner,
            counts: Default::default(),
        }
    }

    pub(crate) fn count(&self, category: CityStateCategory) -> u32 {
        let index = match category {
            CityStateCategory::Scientific => 0,
            CityStateCategory::Cultural => 1,
            CityStateCategory::Religious => 2,
            CityStateCategory::Militaristic => 3,
            CityStateCategory::Industrial => 4,
            CityStateCategory::Trade => 5,
        };
        *self.counts[index].get_or_init(|| {
            self.game
                .systems
                .diplomacy
                .city_states
                .iter()
                .filter(|&(id, state)| {
                    state.category == category
                        && self
                            .game
                            .players
                            .get(*id)
                            .is_some_and(|p| p.alive && p.kind == PlayerKind::CityState)
                        && suzerain(self.game, *id) == Some(self.owner)
                })
                .count()
                .try_into()
                .unwrap_or(u32::MAX)
        })
    }
}

impl Value {
    pub(crate) fn is_yield(self) -> bool {
        matches!(
            self,
            Self::Food(_)
                | Self::Production(_)
                | Self::Gold(_)
                | Self::Science(_)
                | Self::Culture(_)
                | Self::Faith(_)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum YieldChannel {
    Food,
    Production,
    Gold,
    Science,
    Culture,
    Faith,
}

impl YieldChannel {
    pub(crate) fn amount(self, yields: Yields) -> i32 {
        match self {
            Self::Food => yields.food,
            Self::Production => yields.production,
            Self::Gold => yields.gold,
            Self::Science => yields.science,
            Self::Culture => yields.culture,
            Self::Faith => yields.faith,
        }
    }

    pub(crate) fn value(self, amount: i32) -> Value {
        match self {
            Self::Food => Value::Food(amount),
            Self::Production => Value::Production(amount),
            Self::Gold => Value::Gold(amount),
            Self::Science => Value::Science(amount),
            Self::Culture => Value::Culture(amount),
            Self::Faith => Value::Faith(amount),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Operation {
    Add(Value),
    AddPercent(Value),
}

impl Operation {
    fn appeal(self) -> Option<i32> {
        match self {
            Self::Add(Value::Appeal(amount)) => Some(amount),
            _ => None,
        }
    }

    pub(crate) fn great_person_points(self) -> Option<(Class, i32)> {
        match self {
            Self::Add(Value::GreatPersonPoints { class, amount }) => Some((class, amount)),
            _ => None,
        }
    }

    pub(crate) fn tourism_percent(self) -> Option<(TourismSource, i32)> {
        match self {
            Self::AddPercent(Value::Tourism { source, percent }) => Some((source, percent)),
            _ => None,
        }
    }
}

/// Selects wonder rules before resolving their recipient conditions.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WonderChannel {
    /// All channels collected by Adjustments.
    All,
    Yields,
    FlatYields,
    YieldPercent,
    SuzeraintyYieldPercent,
    Amenities,
    Housing,
    GrowthPercent,
    Loyalty,
    GreatPersonPoints,
}

impl WonderChannel {
    fn selects(self, operation: Operation) -> bool {
        let (Operation::Add(value) | Operation::AddPercent(value)) = operation;
        match self {
            Self::All => !matches!(
                value,
                Value::GreatPersonPoints { .. }
                    | Value::TradeCapacity(_)
                    | Value::BuildCharges(_)
                    | Value::Experience(_)
                    | Value::Tourism { .. }
                    | Value::RenewablePower(_)
                    | Value::DistrictAdjacencyYieldCopy(_)
                    | Value::UnitGoldMaintenanceReduction(_)
                    | Value::UnitGoldMaintenanceSurcharge(_)
                    | Value::PillageReward { .. }
                    | Value::UpgradeCostDiscount { .. }
                    | Value::TilePurchaseGoldDiscount(_)
                    | Value::StrategicResourceIncome(_)
                    | Value::SpyRank(_)
                    | Value::SpyMissionDuration(_)
                    | Value::IntrinsicBuildingYield { .. }
            ),
            Self::Yields => value.is_yield(),
            Self::FlatYields => matches!(operation, Operation::Add(_)) && value.is_yield(),
            Self::YieldPercent | Self::SuzeraintyYieldPercent => {
                matches!(operation, Operation::AddPercent(_)) && value.is_yield()
            }
            Self::Amenities => matches!(value, Value::Amenities(_)),
            Self::Housing => matches!(operation, Operation::Add(Value::Housing(_))),
            Self::GrowthPercent => matches!(operation, Operation::AddPercent(Value::Growth(_))),
            Self::Loyalty => matches!(value, Value::Loyalty(_)),
            Self::GreatPersonPoints => operation.great_person_points().is_some(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub recipient: RecipientKind,
    /// All conditions must match the same source and recipient.
    #[serde(default)]
    pub conditions: Vec<RecipientCondition>,
    pub operations: Vec<Operation>,
}

impl Rule {
    pub(crate) fn uses_district_adjacency_copy(&self) -> bool {
        self.operations.iter().any(|operation| {
            matches!(
                operation,
                Operation::Add(Value::DistrictAdjacencyYieldCopy(_))
                    | Operation::AddPercent(Value::DistrictAdjacencyYieldCopy(_))
            )
        })
    }

    pub(crate) fn host_district_adjacency(&self) -> Option<DistrictAdjacencyYieldCopy> {
        match (
            self.recipient,
            self.conditions.as_slice(),
            self.operations.as_slice(),
        ) {
            (
                RecipientKind::City,
                [RecipientCondition::SameCity],
                [Operation::Add(Value::DistrictAdjacencyYieldCopy(copy))],
            ) => Some(*copy),
            _ => None,
        }
    }

    /// Match this rule after the caller has established ownership of the source.
    pub(crate) fn matches_owner_scope(
        &self,
        same_city: bool,
        suzerainties: impl Fn(CityStateCategory) -> u32,
    ) -> bool {
        use RecipientCondition::{OwnerSuzerainties, SameCity, SameOwner};
        let conditions = match (self.recipient, self.conditions.as_slice()) {
            (RecipientKind::City | RecipientKind::Player, [SameOwner, conditions @ ..]) => {
                conditions
            }
            (RecipientKind::City, [SameCity, conditions @ ..]) if same_city => conditions,
            _ => return false,
        };
        conditions.iter().all(|condition| match condition {
            OwnerSuzerainties { category, minimum } => {
                *minimum > 0 && suzerainties(*category) >= *minimum
            }
            _ => false,
        })
    }

    pub(crate) fn has_suzerainty_condition(&self) -> bool {
        self.conditions
            .iter()
            .any(|condition| matches!(condition, RecipientCondition::OwnerSuzerainties { .. }))
    }

    pub(crate) fn sum_owner_scoped_percents(
        &self,
        percents: impl Iterator<Item = i32>,
        same_city: bool,
        suzerainties: impl Fn(CityStateCategory) -> u32,
    ) -> i64 {
        let percent = percents.map(i64::from).sum();
        if percent != 0 && self.matches_owner_scope(same_city, suzerainties) {
            percent
        } else {
            0
        }
    }

    pub(crate) fn owner_science_percents(&self) -> impl Iterator<Item = i32> + '_ {
        self.operations
            .iter()
            .filter_map(|operation| match operation {
                Operation::AddPercent(Value::Science(percent))
                    if self.recipient == RecipientKind::Player =>
                {
                    Some(*percent)
                }
                _ => None,
            })
    }

    pub(crate) fn counts_trade_route_infrastructure(&self) -> bool {
        matches!(
            self.recipient,
            RecipientKind::TradeRouteOriginPerOperatingDistrict
                | RecipientKind::TradeRouteOriginPerOperatingBuilding
        )
    }

    pub(crate) fn trade_route_district_family(&self) -> Option<DistrictKind> {
        let mut families = self
            .conditions
            .iter()
            .filter_map(|condition| match condition {
                RecipientCondition::TradeRouteDistrictFamily(key) => Some(*key),
                _ => None,
            });
        let family = families.next()?;
        families.next().is_none().then_some(family)
    }

    /// A follower rule's operating building family is also its Housing attribution.
    pub(crate) fn follower_building(&self) -> Option<BuildingKind> {
        match (self.recipient, self.conditions.as_slice()) {
            (RecipientKind::City, [RecipientCondition::City(CityCondition::Building(key))]) => {
                Some(*key)
            }
            _ => None,
        }
    }

    pub(crate) fn operating_building_family(&self) -> Option<BuildingKind> {
        match (self.recipient, self.conditions.as_slice()) {
            (
                RecipientKind::CityPerOperatingBuilding,
                [RecipientCondition::BuildingFamily(key)],
            ) => Some(*key),
            _ => None,
        }
    }

    /// The caller selects units that can improve and share the wonder owner's identity.
    pub(crate) fn owner_builder_charges(&self) -> impl Iterator<Item = u32> + '_ {
        use RecipientCondition::{SameOwner, UnitCanImprove};
        let targets_builders = self.recipient == RecipientKind::Unit
            && matches!(
                self.conditions.as_slice(),
                [SameOwner, UnitCanImprove] | [UnitCanImprove, SameOwner]
            );
        self.operations
            .iter()
            .filter(move |_| targets_builders)
            .filter_map(|operation| operation.build_charges())
    }

    /// The caller resolves the source's live owner before applying these slots.
    pub(crate) fn owner_trade_capacity(&self) -> impl Iterator<Item = u32> + '_ {
        let targets_owner = self.recipient == RecipientKind::Player
            && self.conditions == [RecipientCondition::SameOwner];
        self.operations
            .iter()
            .filter_map(move |operation| match operation {
                Operation::Add(Value::TradeCapacity(amount)) if targets_owner => Some(*amount),
                _ => None,
            })
    }

    /// The caller resolves the wonder's live owner before applying this Power bonus.
    pub(crate) fn owner_renewable_power_percent(&self) -> impl Iterator<Item = i32> + '_ {
        let targets_owner = self.recipient == RecipientKind::Player
            && self.conditions == [RecipientCondition::SameOwner];
        self.operations
            .iter()
            .filter_map(move |operation| match operation {
                Operation::AddPercent(Value::RenewablePower(percent)) if targets_owner => {
                    Some(*percent)
                }
                _ => None,
            })
    }

    /// The caller resolves the wonder's live city and owner.
    pub(crate) fn wonder_tourism_percent(&self) -> impl Iterator<Item = (TourismSource, i32)> + '_ {
        self.operations.iter().filter_map(|operation| {
            let (source, percent) = operation.tourism_percent()?;
            match (self.recipient, self.conditions.as_slice(), source) {
                (
                    RecipientKind::City,
                    [RecipientCondition::SameCity],
                    TourismSource::NationalParks
                    | TourismSource::Improvements
                    | TourismSource::Religious,
                )
                | (
                    RecipientKind::Player,
                    [RecipientCondition::SameOwner],
                    TourismSource::SeasideResorts,
                ) => Some((source, percent)),
                _ => None,
            }
        })
    }

    pub(crate) fn regional_plot_amenities(kind: ImprovementKind, radius: u32, amount: i32) -> Self {
        Self {
            recipient: RecipientKind::Plot,
            conditions: vec![
                RecipientCondition::SameOwner,
                RecipientCondition::OperatingImprovement(kind),
                RecipientCondition::WithinRadius(radius),
            ],
            operations: vec![Operation::Add(Value::Amenities(amount))],
        }
    }

    pub(crate) fn uses_wonder_amenity_neighborhood(&self) -> bool {
        self.recipient == RecipientKind::PlotInCityContext
            && self.conditions.contains(&RecipientCondition::SameCity)
            && self
                .conditions
                .iter()
                .any(|condition| matches!(condition, RecipientCondition::WithinRadius(0..=1)))
    }

    fn has_plot_amenities(&self) -> bool {
        (self.recipient == RecipientKind::Plot || self.uses_wonder_amenity_neighborhood())
            && self
                .operations
                .iter()
                .any(|op| matches!(op, Operation::Add(Value::Amenities(_))))
    }

    pub(crate) fn regional_building_amenities(radius: u32, amount: i32) -> Self {
        Self {
            recipient: RecipientKind::City,
            conditions: vec![
                RecipientCondition::SameOwner,
                RecipientCondition::WithinRadius(radius),
            ],
            operations: vec![Operation::Add(Value::Amenities(amount))],
        }
    }

    pub(crate) fn regional_building_value(&self) -> Option<(u32, i32)> {
        let [Operation::Add(Value::Amenities(amount))] = self.operations.as_slice() else {
            return None;
        };
        if self.recipient != RecipientKind::City {
            return None;
        }
        let radius = match self.conditions.as_slice() {
            [
                RecipientCondition::SameOwner,
                RecipientCondition::WithinRadius(radius),
            ]
            | [
                RecipientCondition::WithinRadius(radius),
                RecipientCondition::SameOwner,
            ] => *radius,
            _ => return None,
        };
        Some((radius, *amount))
    }

    pub(crate) fn powered_building_amenities(radius: Option<u32>, amount: i32) -> Self {
        let mut rule = radius.map_or_else(
            || Self {
                recipient: RecipientKind::City,
                conditions: vec![RecipientCondition::SameCity],
                operations: vec![Operation::Add(Value::Amenities(amount))],
            },
            |radius| Self::regional_building_amenities(radius, amount),
        );
        rule.conditions.push(RecipientCondition::SourceCityPowered);
        rule
    }

    pub(crate) fn powered_building_value(&self) -> Option<(Option<u32>, i32)> {
        use RecipientCondition::{SameCity, SameOwner, SourceCityPowered, WithinRadius};

        let [Operation::Add(Value::Amenities(amount))] = self.operations.as_slice() else {
            return None;
        };
        if self.recipient != RecipientKind::City || !self.conditions.contains(&SourceCityPowered) {
            return None;
        }
        match self.conditions.len() {
            2 if self.conditions.contains(&SameCity) => Some((None, *amount)),
            3 if self.conditions.contains(&SameOwner) => {
                self.conditions
                    .iter()
                    .find_map(|condition| match condition {
                        WithinRadius(radius) => Some((Some(*radius), *amount)),
                        _ => None,
                    })
            }
            _ => None,
        }
    }

    pub(crate) fn local_powered_building_yields(&self) -> Option<Yields> {
        use RecipientCondition::{SameCity, SameOwner, SourceCityPowered};

        if self.recipient != RecipientKind::City
            || self.conditions.len() != 3
            || !self.conditions.contains(&SourceCityPowered)
            || !self.conditions.contains(&SameCity)
            || !self.conditions.contains(&SameOwner)
            || self.operations.is_empty()
        {
            return None;
        }
        let mut values = Values::default();
        for &operation in &self.operations {
            let Operation::Add(value) = operation else {
                return None;
            };
            if !value.is_yield() {
                return None;
            }
            values.add(value);
        }
        Some(values.yields)
    }

    pub(crate) fn unit_start_movement_bonus(&self) -> Option<u8> {
        use RecipientCondition::{SameOwner, WithinRadius};
        if self.recipient != RecipientKind::Unit
            || !matches!(
                self.conditions.as_slice(),
                [SameOwner, WithinRadius(1)] | [WithinRadius(1), SameOwner]
            )
        {
            return None;
        }
        let mut amounts = self
            .operations
            .iter()
            .filter_map(|operation| match operation {
                Operation::Add(Value::StartMovement(amount)) => Some(*amount),
                _ => None,
            });
        let amount = amounts.next()?;
        (amount > 0 && amounts.next().is_none()).then_some(amount)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Values {
    pub yields: Yields,
    pub amenities: i32,
    pub loyalty: i32,
    pub growth: i32,
    pub housing: i32,
    pub appeal: i32,
    pub city_defense_strength: i32,
    pub city_ranged_strike_strength: i32,
}

impl Values {
    pub(crate) fn add(&mut self, value: Value) {
        let (total, amount) = match value {
            Value::Food(n) => (&mut self.yields.food, n),
            Value::Production(n) => (&mut self.yields.production, n),
            Value::Gold(n) => (&mut self.yields.gold, n),
            Value::Science(n) => (&mut self.yields.science, n),
            Value::Culture(n) => (&mut self.yields.culture, n),
            Value::Faith(n) => (&mut self.yields.faith, n),
            Value::Amenities(n) => (&mut self.amenities, n),
            Value::Loyalty(n) => (&mut self.loyalty, n),
            Value::Growth(n) => (&mut self.growth, n),
            Value::Housing(n) => (&mut self.housing, n),
            Value::Appeal(n) => (&mut self.appeal, n),
            Value::CityDefenseStrength(n) => (&mut self.city_defense_strength, n),
            Value::CityRangedStrikeStrength(n) => (&mut self.city_ranged_strike_strength, n),
            Value::CombatStrength(_)
            | Value::ReligiousStrength(_)
            | Value::Healing(_)
            | Value::SiegeRange(_)
            | Value::SiegeStrength(_)
            | Value::Movement(_)
            | Value::StartMovement(_)
            | Value::GreatPersonPoints { .. }
            | Value::TradeCapacity(_)
            | Value::BuildCharges(_)
            | Value::Experience(_)
            | Value::RenewablePower(_)
            | Value::DistrictAdjacencyYieldCopy(_)
            | Value::UnitGoldMaintenanceReduction(_)
            | Value::UnitGoldMaintenanceSurcharge(_)
            | Value::PillageReward { .. }
            | Value::UpgradeCostDiscount { .. }
            | Value::TilePurchaseGoldDiscount(_)
            | Value::StrategicResourceIncome(_)
            | Value::SpyRank(_)
            | Value::SpyMissionDuration(_)
            | Value::IntrinsicBuildingYield { .. }
            | Value::Tourism { .. } => return,
        };
        *total = total.saturating_add(amount);
    }

    fn accumulate(&mut self, other: Self) {
        self.yields += other.yields;
        self.amenities = self.amenities.saturating_add(other.amenities);
        self.loyalty = self.loyalty.saturating_add(other.loyalty);
        self.growth = self.growth.saturating_add(other.growth);
        self.housing = self.housing.saturating_add(other.housing);
        self.appeal = self.appeal.saturating_add(other.appeal);
        self.city_defense_strength = self
            .city_defense_strength
            .saturating_add(other.city_defense_strength);
        self.city_ranged_strike_strength = self
            .city_ranged_strike_strength
            .saturating_add(other.city_ranged_strike_strength);
    }
}

/// Live endpoint facts for an operational Trade Route or a legal preview.
#[derive(Clone, Copy)]
pub(crate) struct TradeRouteContext {
    origin: CityId,
    destination: CityId,
    foreign: bool,
}

impl TradeRouteResourceSelector {
    pub(crate) const ORIGIN_BONUS_WITHIN_THREE: Self = Self {
        endpoint: TradeRouteEndpoint::Origin,
        class: TradeRouteResourceClass::Bonus,
        connection: TradeRouteResourceConnection::NotRequired,
        radius: Some(3),
    };

    pub(crate) const CONNECTED_DESTINATION_LUXURIES: Self = Self {
        endpoint: TradeRouteEndpoint::Destination,
        class: TradeRouteResourceClass::Luxury,
        connection: TradeRouteResourceConnection::Physical,
        radius: None,
    };

    pub(crate) const CONNECTED_DESTINATION_LUXURIES_AND_STRATEGICS: Self = Self {
        endpoint: TradeRouteEndpoint::Destination,
        class: TradeRouteResourceClass::LuxuryOrStrategic,
        connection: TradeRouteResourceConnection::Site,
        radius: None,
    };

    fn count(self, rules: &Ruleset, game: &Game, route: TradeRouteContext) -> i32 {
        let endpoint = match self.endpoint {
            TradeRouteEndpoint::Origin => route.origin,
            TradeRouteEndpoint::Destination => route.destination,
        };
        let Some(city) = game.cities.get(endpoint) else {
            return 0;
        };
        let count = city
            .territory
            .iter()
            .filter_map(|&id| game.board.get(id).map(|tile| (id, tile)))
            .filter(|&(id, tile)| {
                if tile.owner != Some(city.owner) {
                    return false;
                }
                let key = match self.connection {
                    TradeRouteResourceConnection::NotRequired => tile.resource,
                    TradeRouteResourceConnection::Physical => {
                        crate::resources::connected_deposit(rules, game, id)
                    }
                    TradeRouteResourceConnection::Site => {
                        crate::resources::connected_site_deposit(rules, game, id)
                    }
                };
                key.and_then(|key| rules.resources.get(key))
                    .is_some_and(|def| {
                        use TradeRouteResourceClass::*;

                        matches!(
                            (self.class, def.class),
                            (Bonus, ResourceClass::Bonus)
                                | (Luxury, ResourceClass::Luxury)
                                | (Strategic, ResourceClass::Strategic)
                                | (
                                    LuxuryOrStrategic,
                                    ResourceClass::Luxury | ResourceClass::Strategic
                                )
                        )
                    })
                    && self.radius.is_none_or(|radius| {
                        game.board
                            .distance(city.plot, id)
                            .is_some_and(|d| d <= radius)
                    })
            })
            .count();
        i32::try_from(count).unwrap_or(i32::MAX)
    }
}

impl TradeRouteContext {
    pub(crate) fn new(origin: CityId, destination: CityId, foreign: bool) -> Self {
        Self {
            origin,
            destination,
            foreign,
        }
    }

    pub(crate) fn is_international(self) -> bool {
        self.foreign
    }

    fn matches_relationship(international: bool, condition: &RecipientCondition) -> bool {
        match condition {
            RecipientCondition::TradeRoute(TradeRouteCondition::Domestic) => !international,
            RecipientCondition::TradeRoute(TradeRouteCondition::International) => international,
            _ => false,
        }
    }

    fn matches(self, source_city: CityId, condition: &RecipientCondition) -> bool {
        match condition {
            RecipientCondition::TradeRoute(TradeRouteCondition::OriginIsSourceCity) => {
                self.origin == source_city
            }
            RecipientCondition::TradeRoute(TradeRouteCondition::DestinationIsSourceCity) => {
                self.destination == source_city
            }
            _ => Self::matches_relationship(self.foreign, condition),
        }
    }

    pub(crate) fn add_wonder_yields(
        self,
        rules: &Ruleset,
        game: &Game,
        recipient: TradeRouteEndpoint,
        out: &mut Yields,
    ) {
        // Screen sources by city before looking up definitions, keeping key order.
        let city_wonders = |source| {
            game.world
                .operational_wonders()
                .filter(move |&(_, &city)| city == source)
                .filter_map(|(key, _)| rules.wonders.get(*key))
        };
        if recipient == TradeRouteEndpoint::Origin {
            // Host bonuses precede the destination's international sender payouts.
            for wonder in city_wonders(self.origin) {
                self.add_origin_resource_gold(rules, game, wonder, out);
            }
            if !self.foreign {
                return;
            }
        }
        for wonder in city_wonders(self.destination) {
            for effect in &wonder.effects {
                match (recipient, effect) {
                    (
                        TradeRouteEndpoint::Origin,
                        WonderEffect::CityTradeIncomingForeign(yields),
                    )
                    | (TradeRouteEndpoint::Destination, WonderEffect::CityTradeIncoming(yields)) => {
                        *out += *yields;
                    }
                    (
                        TradeRouteEndpoint::Destination,
                        WonderEffect::CityTradeIncomingDomestic(yields),
                    ) if !self.foreign => *out += *yields,
                    _ => {}
                }
            }
            for rule in &wonder.modifier_rules {
                if rule.recipient != RecipientKind::TradeRoute(recipient)
                    || !rule
                        .conditions
                        .iter()
                        .all(|condition| self.matches(self.destination, condition))
                {
                    continue;
                }
                // Add operations directly to the running total so mixed signs
                // retain their effect order at the saturation limits.
                let mut values = Values {
                    yields: *out,
                    ..Values::default()
                };
                for &operation in &rule.operations {
                    if let Operation::Add(value) = operation {
                        values.add(value);
                    }
                }
                *out = values.yields;
            }
        }
    }

    fn add_origin_resource_gold(
        self,
        rules: &Ruleset,
        game: &Game,
        wonder: &WonderDef,
        out: &mut Yields,
    ) {
        use TradeRouteResourceSelector as Selector;

        for effect in &wonder.effects {
            let (selector, amount) = match *effect {
                WonderEffect::CityTradeGoldPerBonus(amount) => {
                    (Selector::ORIGIN_BONUS_WITHIN_THREE, amount)
                }
                WonderEffect::CityTradeGoldPerDestinationLuxury(amount) if self.foreign => {
                    (Selector::CONNECTED_DESTINATION_LUXURIES, amount)
                }
                _ => continue,
            };
            Self::add_counted_gold(selector.count(rules, game, self), [amount], out);
        }
        for rule in &wonder.modifier_rules {
            self.add_counted_gold_rule(rules, game, rule, out);
        }
    }

    pub(crate) fn add_legacy_policy_resource_gold(
        self,
        rules: &Ruleset,
        game: &Game,
        amount: i32,
        out: &mut Yields,
    ) {
        if self.foreign {
            let count = TradeRouteResourceSelector::CONNECTED_DESTINATION_LUXURIES_AND_STRATEGICS
                .count(rules, game, self);
            Self::add_counted_gold(count, [amount], out);
        }
    }

    pub(crate) fn add_legacy_policy_destination_district_gold(
        self,
        rules: &Ruleset,
        game: &Game,
        amount: i32,
        out: &mut Yields,
    ) {
        let count = Self::count_destination_specialty_districts(rules, game, self.destination);
        Self::add_counted_gold(count, [amount], out);
    }

    pub(crate) fn add_destination_specialty_district_gold_rule(
        rules: &Ruleset,
        game: &Game,
        destination: CityId,
        international: bool,
        rule: &Rule,
        out: &mut Yields,
    ) {
        if rule.recipient == RecipientKind::TradeRouteOriginPerDestinationSpecialtyDistrict
            && rule
                .conditions
                .iter()
                .all(|condition| Self::matches_relationship(international, condition))
        {
            let count = Self::count_destination_specialty_districts(rules, game, destination);
            Self::add_counted_gold_operations(count, &rule.operations, out);
        }
    }

    fn count_destination_specialty_districts(
        rules: &Ruleset,
        game: &Game,
        destination: CityId,
    ) -> i32 {
        i32::try_from(crate::ordinary_content::specialty_district_count(
            rules,
            game,
            destination,
        ))
        .unwrap_or(i32::MAX)
    }

    pub(crate) fn add_counted_gold_rule(
        self,
        rules: &Ruleset,
        game: &Game,
        rule: &Rule,
        out: &mut Yields,
    ) {
        let counts_infrastructure = rule.counts_trade_route_infrastructure();
        if !(counts_infrastructure
            || matches!(
                rule.recipient,
                RecipientKind::TradeRouteOriginPerResource(_)
            ))
            || !rule.conditions.iter().all(|condition| {
                (counts_infrastructure
                    && matches!(condition, RecipientCondition::TradeRouteDistrictFamily(_)))
                    || self.matches(self.origin, condition)
            })
        {
            return;
        }
        let count = match rule.recipient {
            RecipientKind::TradeRouteOriginPerResource(selector) => {
                selector.count(rules, game, self)
            }
            recipient => {
                let Some(family) = rule.trade_route_district_family() else {
                    return;
                };
                self.count_origin_infrastructure(
                    rules,
                    game,
                    family,
                    recipient == RecipientKind::TradeRouteOriginPerOperatingBuilding,
                )
            }
        };
        Self::add_counted_gold_operations(count, &rule.operations, out);
    }

    fn add_counted_gold_operations(count: i32, operations: &[Operation], out: &mut Yields) {
        let amounts = operations.iter().filter_map(|operation| {
            if let Operation::Add(Value::Gold(amount)) = *operation {
                Some(amount)
            } else {
                None
            }
        });
        Self::add_counted_gold(count, amounts, out);
    }

    fn count_origin_infrastructure(
        self,
        rules: &Ruleset,
        game: &Game,
        family: DistrictKind,
        count_buildings: bool,
    ) -> i32 {
        let count: usize = game
            .cities
            .get(self.origin)
            .into_iter()
            .flat_map(|city| &city.districts)
            .filter_map(|&id| game.districts.get(id))
            .filter(|district| {
                crate::production::district_operational(district)
                    && crate::civilization::is_district(rules, district.kind, family)
            })
            .map(|district| {
                if count_buildings {
                    district.operating_buildings().count()
                } else {
                    1
                }
            })
            .sum();
        i32::try_from(count).unwrap_or(i32::MAX)
    }

    fn add_counted_gold(count: i32, amounts: impl IntoIterator<Item = i32>, out: &mut Yields) {
        for amount in amounts {
            out.gold = out.gold.saturating_add(amount.saturating_mul(count));
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Adjustments {
    pub add: Values,
    pub percent: Values,
}

impl Adjustments {
    pub(crate) fn from_operations(operations: &[Operation]) -> Self {
        let mut result = Self::default();
        for &operation in operations {
            match operation {
                Operation::Add(value) => result.add.add(value),
                Operation::AddPercent(value) => result.percent.add(value),
            }
        }
        result
    }

    fn add_adjustments(&mut self, other: Self) {
        self.add.accumulate(other.add);
        self.percent.accumulate(other.percent);
    }
}

/// An applicable adjustment from a completed wonder, in definition order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WonderModifier {
    pub wonder: WonderKind,
    pub city: CityId,
    /// Absent for legacy direct adjustments.
    pub rule_index: Option<usize>,
    pub adjustments: Adjustments,
}

/// An applicable city or plot adjustment from a policy active for the city's current owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicyModifier {
    pub policy: crate::model::PolicyKind,
    pub owner: PlayerId,
    pub effect_index: usize,
    pub building: Option<BuildingKind>,
    pub adjustments: Adjustments,
}

/// An applicable rule from an operating building in the recipient city.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildingModifier {
    pub building: BuildingKind,
    pub district: DistrictId,
    pub city: CityId,
    pub owner: PlayerId,
    pub rule_index: usize,
    pub adjustments: Adjustments,
}

pub(crate) enum CityPolicyEffect<'a> {
    Modifier(PolicyModifier),
    Other(&'a PolicyEffect),
}

/// City policy conditions already resolved during the round Loyalty calculation.
#[derive(Clone, Copy, Default)]
pub(crate) struct CityPolicyLoyaltyFacts {
    pub garrison: Option<bool>,
    pub assigned_governor: bool,
    pub governor_rank: Option<i32>,
}

impl<'a> CityPolicyEffect<'a> {
    pub(crate) fn modifier(self) -> Option<PolicyModifier> {
        match self {
            Self::Modifier(modifier) => Some(modifier),
            Self::Other(_) => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RecipientLocation {
    pub owner: PlayerId,
    pub plot: PlotId,
}

impl RecipientLocation {
    pub(crate) fn same_owner(self, source_owner: PlayerId) -> bool {
        self.owner == source_owner
    }

    pub(crate) fn within_radius(self, board: &Board, source_plot: PlotId, radius: u32) -> bool {
        self.within_radius_with_bonus(board, source_plot, radius, || 0)
    }

    fn within_radius_with_bonus(
        self,
        board: &Board,
        source_plot: PlotId,
        radius: u32,
        range_bonus: impl FnOnce() -> u32,
    ) -> bool {
        board
            .distance(source_plot, self.plot)
            .is_some_and(|distance| {
                distance <= radius || distance <= radius.saturating_add(range_bonus())
            })
    }

    /// Leaves conditions outside ownership and range to the recipient evaluator.
    pub(crate) fn matches_condition(
        self,
        board: &Board,
        source_owner: PlayerId,
        source_plot: impl FnOnce() -> Option<PlotId>,
        condition: &RecipientCondition,
    ) -> Option<bool> {
        match condition {
            RecipientCondition::SameOwner => Some(self.same_owner(source_owner)),
            RecipientCondition::DifferentOwner => Some(!self.same_owner(source_owner)),
            RecipientCondition::WithinRadius(radius) => {
                Some(source_plot().is_some_and(|plot| self.within_radius(board, plot, *radius)))
            }
            _ => None,
        }
    }

    fn matches_plot_condition(
        self,
        rules: Option<&Ruleset>,
        game: &Game,
        plot: Option<&Plot>,
        condition: &RecipientCondition,
    ) -> Option<bool> {
        Some(match condition {
            RecipientCondition::ExcludesFeature(feature) => {
                plot.is_some_and(|plot| plot.feature != Some(*feature))
            }
            RecipientCondition::HasFeature(feature) => {
                plot.is_some_and(|plot| plot.feature == Some(*feature))
            }
            RecipientCondition::Lake => crate::ordinary_content::is_lake(game, self.plot),
            RecipientCondition::OperatingImprovement(kind) => {
                plot.and_then(operating_improvement) == Some(*kind)
            }
            RecipientCondition::NoImprovement => {
                plot.is_some_and(|plot| plot.improvement.is_none())
            }
            RecipientCondition::Freshwater => crate::geography::has_freshwater(game, self.plot),
            RecipientCondition::ResourceClass(class) => plot
                .and_then(|plot| plot.resource)
                .and_then(|resource| rules?.resources.get(resource))
                .is_some_and(|resource| resource.class == *class),
            RecipientCondition::Fact(Condition::Terrain(terrain)) => {
                plot.is_some_and(|plot| plot.terrain == *terrain)
            }
            RecipientCondition::Fact(Condition::District(kind)) => plot
                .and_then(|plot| game.districts.get(plot.district?))
                .is_some_and(|district| {
                    crate::production::district_operational(district) && district.kind == *kind
                }),
            _ => return None,
        })
    }

    fn matches_pantheon_plot_condition(
        self,
        rules: &Ruleset,
        game: &Game,
        tile: &Plot,
        condition: &RecipientCondition,
    ) -> bool {
        match condition {
            RecipientCondition::ExtractingResourceClass(class) => {
                crate::resources::owned_revealed_deposit(rules, game, self.owner, self.plot, *class)
                    .is_some_and(|deposit| deposit.extracting_improvement)
            }
            RecipientCondition::VolcanicSoil => game
                .systems
                .environment
                .hazards
                .get(&self.plot)
                .is_some_and(|hazard| hazard.volcanic_soil),
            RecipientCondition::AnyOf(alternatives) => alternatives.iter().any(|conditions| {
                conditions.iter().all(|condition| {
                    self.matches_pantheon_plot_condition(rules, game, tile, condition)
                })
            }),
            RecipientCondition::AppealAtLeast(minimum) => {
                crate::geography::appeal_value(game, self.plot) >= *minimum
            }
            _ => {
                self.matches_plot_condition(Some(rules), game, Some(tile), condition) == Some(true)
            }
        }
    }
}

pub(crate) fn pantheon_plot_yields(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    plot: PlotId,
    modifiers: &[Rule],
) -> Yields {
    let Some(tile) = game
        .board
        .get(plot)
        .filter(|tile| tile.owner == Some(owner))
    else {
        return Yields::ZERO;
    };
    let recipient = RecipientLocation { owner, plot };
    let mut total = Values::default();
    for rule in modifiers.iter().filter(|rule| {
        rule.recipient == RecipientKind::OwnedPlot
            && rule.conditions.iter().all(|condition| {
                recipient.matches_pantheon_plot_condition(rules, game, tile, condition)
            })
    }) {
        for &operation in &rule.operations {
            if let Operation::Add(value) = operation
                && value.is_yield()
            {
                total.add(value);
            }
        }
    }
    total.yields
}

/// Facts shared by live modifiers that affect one city.
pub(crate) struct CityModifierFacts<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
    recipient: OnceCell<Option<RecipientFacts<'a>>>,
    suzerainties: LiveSuzerainties<'a>,
}

impl<'a> CityModifierFacts<'a> {
    pub(crate) fn new(rules: &'a Ruleset, game: &'a Game, city: CityId, owner: PlayerId) -> Self {
        Self {
            rules,
            game,
            city,
            recipient: OnceCell::new(),
            suzerainties: LiveSuzerainties::new(game, owner),
        }
    }

    pub(crate) fn percent(
        &self,
        modifier: &ProductionOrderModifier,
        source: Option<CityId>,
        order: &Production,
        prerequisite_free_wonder_era: Option<Era>,
    ) -> Option<i32> {
        (modifier.selector.matches_with_wonder_era_default(
            self.rules,
            order,
            prerequisite_free_wonder_era,
        ) && self.matches(&modifier.conditions, source))
        .then_some(modifier.rate.0)
    }

    pub(crate) fn matches(
        &self,
        conditions: &[TypedCityCondition],
        source: Option<CityId>,
    ) -> bool {
        conditions
            .iter()
            .all(|&condition| self.matches_condition(condition, source))
    }

    pub(crate) fn suzerainty_count(&self, category: CityStateCategory) -> u32 {
        self.suzerainties.count(category)
    }

    pub(crate) fn matches_condition(
        &self,
        condition: TypedCityCondition,
        source: Option<CityId>,
    ) -> bool {
        let Some(facts) = self
            .recipient
            .get_or_init(|| {
                RecipientFacts::resolve(self.rules, self.game, Recipient::City(self.city))
            })
            .as_ref()
        else {
            return false;
        };
        facts.matches_typed_city_condition(
            self.rules,
            self.game,
            &self.suzerainties,
            condition,
            source,
        )
    }
}

impl<'a> RecipientFacts<'a> {
    fn matches_typed_city_condition(
        &self,
        rules: &Ruleset,
        game: &'a Game,
        suzerainties: &LiveSuzerainties<'_>,
        condition: TypedCityCondition,
        source: Option<CityId>,
    ) -> bool {
        match condition {
            TypedCityCondition::Owner(PlayerCondition::HasTechnology(key)) => game
                .players
                .get(self.city.owner)
                .is_some_and(|player| player.technologies.contains(&key)),
            TypedCityCondition::Owner(PlayerCondition::HasCivic(key)) => game
                .players
                .get(self.city.owner)
                .is_some_and(|player| player.civics.contains(&key)),
            TypedCityCondition::Owner(PlayerCondition::AtWar) => self.context(game).at_war,
            TypedCityCondition::Owner(PlayerCondition::SuzeraintiesAtLeast {
                category,
                minimum,
            }) => minimum > 0 && suzerainties.count(category) >= minimum,
            TypedCityCondition::City(fact) => self.matches_city(game, &fact),
            TypedCityCondition::SameCity => source == Some(self.city_id),
            TypedCityCondition::SourceCityPowered => source.is_some_and(|city| {
                ActorPowerLookup::new(rules, game, self.city.owner).is_powered(city)
            }),
            TypedCityCondition::WithinSourceRadius(radius) => source
                .and_then(|city| game.cities.get(city))
                .is_some_and(|city| {
                    self.location
                        .within_radius_with_bonus(&game.board, city.plot, radius, || 0)
                }),
            TypedCityCondition::OperatingDistrictOnRiver(kind) => {
                self.operating_district_on_river(game, kind)
            }
            TypedCityCondition::PlacedSpecialtyDistrictsAtLeast(minimum) => {
                self.placed_specialty_districts_at_least(game, minimum)
            }
            TypedCityCondition::LoyaltyAtLeast(minimum) => self.loyalty_at_least(minimum),
            TypedCityCondition::NoCompletedSpecialtyDistrict => {
                self.has_no_completed_specialty_district(game)
            }
            TypedCityCondition::Terrain(terrain) => {
                self.plot.is_some_and(|plot| plot.terrain == terrain)
            }
            TypedCityCondition::ForeignContinentFromOriginalCapital => {
                self.foreign_continent_from_original_capital(game)
            }
            TypedCityCondition::TerritoryTerrain {
                terrain,
                radius,
                minimum,
            } => self.territory_terrain_at_least(game, terrain, radius, minimum),
        }
    }
}

#[derive(Clone)]
pub(crate) struct RecipientFacts<'a> {
    rules: Option<&'a Ruleset>,
    kind: RecipientKind,
    city_id: CityId,
    city: &'a City,
    location: RecipientLocation,
    plot: Option<&'a Plot>,
    district: Option<(&'a District, OnceCell<i16>)>,
    context: OnceCell<Context<'a>>,
    policy_loyalty: CityPolicyLoyaltyFacts,
}

fn operating_improvement(plot: &Plot) -> Option<ImprovementKind> {
    plot.improvement
        .as_ref()
        .filter(|improvement| !improvement.pillaged)
        .map(|improvement| improvement.kind)
}

impl<'a> RecipientFacts<'a> {
    pub(crate) fn resolve(
        rules: &'a Ruleset,
        game: &'a Game,
        recipient: Recipient,
    ) -> Option<Self> {
        let (city_id, explicit_plot) = match recipient {
            Recipient::City(city) => (city, None),
            Recipient::Plot { city, plot } => (city, Some(plot)),
        };
        let city = game.cities.get(city_id)?;
        let plot_id = explicit_plot.unwrap_or(city.plot);
        let plot = game.board.get(plot_id);
        let kind = if explicit_plot.is_some() {
            if plot?.owner == Some(city.owner) && city.territory.contains(&plot_id) {
                RecipientKind::Plot
            } else {
                RecipientKind::PlotInCityContext
            }
        } else {
            RecipientKind::City
        };
        Some(Self {
            rules: Some(rules),
            kind,
            city_id,
            city,
            location: RecipientLocation {
                owner: city.owner,
                plot: plot_id,
            },
            plot,
            district: None,
            context: OnceCell::new(),
            policy_loyalty: CityPolicyLoyaltyFacts::default(),
        })
    }

    fn matches_city(&self, game: &Game, condition: &CityCondition) -> bool {
        let known = match condition {
            CityCondition::Garrison => self.policy_loyalty.garrison,
            CityCondition::Governor if self.policy_loyalty.assigned_governor => Some(true),
            _ => None,
        };
        self.kind == RecipientKind::City
            && known.unwrap_or_else(|| {
                self.rules
                    .is_some_and(|rules| city_condition(rules, game, self.city_id, condition))
            })
    }

    fn context(&self, game: &'a Game) -> &Context<'a> {
        self.context.get_or_init(|| {
            let mut context = crate::query::city_context(game, self.city);
            context.terrain = self.plot.map(|plot| plot.terrain);
            context
        })
    }

    fn loyalty_at_least(&self, minimum: i32) -> bool {
        self.city.loyalty_units() >= minimum.saturating_mul(City::LOYALTY_SCALE)
    }

    fn foreign_continent_from_original_capital(&self, game: &Game) -> bool {
        crate::geography::continent(game, self.city.plot)
            .zip(crate::geography::original_capital_continent(
                game,
                self.city.owner,
            ))
            .is_some_and(|(city, home)| city != home)
    }

    fn operating_district_on_river(&self, game: &Game, kind: DistrictKind) -> bool {
        self.kind == RecipientKind::City
            && self.rules.is_some_and(|rules| {
                self.city
                    .districts
                    .iter()
                    .filter_map(|id| game.districts.get(*id))
                    .any(|district| {
                        crate::production::district_operational(district)
                            && crate::civilization::is_district(rules, district.kind, kind)
                            && game.board.get(district.plot).is_some_and(|plot| plot.river)
                    })
            })
    }

    fn placed_specialty_districts_at_least(&self, game: &Game, minimum: u32) -> bool {
        self.kind == RecipientKind::City
            && self.rules.is_some_and(|rules| {
                let minimum = minimum as usize;
                self.city
                    .districts
                    .iter()
                    .filter_map(|id| game.districts.get(*id))
                    .filter(|district| {
                        rules
                            .districts
                            .get(district.kind)
                            .is_some_and(|def| def.specialty)
                    })
                    .take(minimum)
                    .count()
                    == minimum
            })
    }

    fn has_no_completed_specialty_district(&self, game: &Game) -> bool {
        self.kind == RecipientKind::City
            && self.rules.is_some_and(|rules| {
                !self
                    .city
                    .districts
                    .iter()
                    .filter_map(|&id| game.districts.get(id))
                    .any(|district| {
                        crate::production::district_completed(district)
                            && rules
                                .districts
                                .get(district.kind)
                                .is_some_and(|definition| definition.specialty)
                    })
            })
    }

    fn territory_terrain_at_least(
        &self,
        game: &Game,
        terrain: Terrain,
        radius: u32,
        minimum: u32,
    ) -> bool {
        self.kind == RecipientKind::City
            && self
                .city
                .territory
                .iter()
                .filter(|&&plot| {
                    game.board.get(plot).is_some_and(|p| p.terrain == terrain)
                        && game
                            .board
                            .distance(self.city.plot, plot)
                            .is_some_and(|distance| distance <= radius)
                })
                .take(minimum as usize)
                .count()
                == minimum as usize
    }

    pub(super) fn matches(
        &self,
        game: &'a Game,
        source_city: Option<CityId>,
        source_owner: PlayerId,
        source_plot: impl Fn() -> Option<PlotId>,
        range_bonus: u32,
        condition: &RecipientCondition,
    ) -> bool {
        match condition {
            RecipientCondition::Fact(Condition::District(kind))
                if let Some((district, _)) = &self.district =>
            {
                return district.kind == *kind && crate::production::district_operational(district);
            }
            RecipientCondition::AppealAtLeast(minimum) => {
                return self.district.as_ref().is_some_and(|(district, appeal)| {
                    *appeal.get_or_init(|| crate::geography::appeal_value(game, district.plot))
                        >= *minimum
                });
            }
            RecipientCondition::WithinRadius(radius) => {
                return source_plot().is_some_and(|plot| {
                    self.location
                        .within_radius_with_bonus(&game.board, plot, *radius, || range_bonus)
                });
            }
            _ => {}
        }
        if let Some(matches) = self
            .location
            .matches_condition(&game.board, source_owner, source_plot, condition)
            .or_else(|| {
                self.location
                    .matches_plot_condition(self.rules, game, self.plot, condition)
            })
        {
            return matches;
        }
        match condition {
            RecipientCondition::SameCity => source_city == Some(self.city_id),
            RecipientCondition::OtherCity => source_city.is_some_and(|city| city != self.city_id),
            RecipientCondition::LoyaltyAtLeast(minimum) => self.loyalty_at_least(*minimum),
            RecipientCondition::ForeignContinentFromOriginalCapital => {
                self.foreign_continent_from_original_capital(game)
            }
            RecipientCondition::City(condition) => self.matches_city(game, condition),
            RecipientCondition::CityOperatingDistrictOnRiver(kind) => {
                self.operating_district_on_river(game, *kind)
            }
            RecipientCondition::CityPlacedSpecialtyDistricts(minimum) => {
                self.placed_specialty_districts_at_least(game, *minimum)
            }
            RecipientCondition::NoCompletedSpecialtyDistrict => {
                self.has_no_completed_specialty_district(game)
            }
            RecipientCondition::CityTerritoryTerrain {
                terrain,
                radius,
                minimum,
            } => self.territory_terrain_at_least(game, *terrain, *radius, *minimum),
            RecipientCondition::Fact(Condition::Capital) => {
                crate::capital::is_current(game, self.city_id)
            }
            RecipientCondition::Fact(Condition::Always) => true,
            RecipientCondition::Fact(condition) => condition.matches(self.context(game)),
            _ => false,
        }
    }

    fn rule_applies(
        &self,
        game: &'a Game,
        source_city: Option<CityId>,
        source_owner: PlayerId,
        source_plot: impl Fn() -> Option<PlotId>,
        range_bonus: u32,
        rule: &Rule,
    ) -> bool {
        self.selects_recipient(rule.recipient)
            && rule.conditions.iter().all(|condition| {
                self.matches(
                    game,
                    source_city,
                    source_owner,
                    &source_plot,
                    range_bonus,
                    condition,
                )
            })
    }

    fn selects_recipient(&self, kind: RecipientKind) -> bool {
        self.kind == kind
            || (matches!(
                kind,
                RecipientKind::PlotInCityContext | RecipientKind::OwnedPlot
            ) && self.kind == RecipientKind::Plot)
    }

    pub(crate) fn assess(
        &self,
        game: &'a Game,
        source_city: Option<CityId>,
        source_owner: PlayerId,
        source_plot: impl Fn() -> Option<PlotId>,
        rule: &Rule,
    ) -> Option<Adjustments> {
        self.assess_with_range_bonus(game, source_city, source_owner, source_plot, 0, rule)
    }

    pub(crate) fn matches_plot_building_rule(
        &self,
        game: &'a Game,
        source: PlotId,
        rule: &Rule,
    ) -> bool {
        self.rule_applies(
            game,
            Some(self.city_id),
            self.location.owner,
            || Some(source),
            0,
            rule,
        )
    }

    pub(crate) fn matches_local_city_rule(&self, game: &'a Game, rule: &Rule) -> bool {
        rule.recipient == RecipientKind::City
            && self.rule_applies(
                game,
                Some(self.city_id),
                self.city.owner,
                || Some(self.city.plot),
                0,
                rule,
            )
    }

    fn wonder_rule_applies(
        &self,
        game: &'a Game,
        source: WonderSource<'a>,
        source_plot: impl Fn() -> Option<PlotId>,
        rule: &Rule,
        channel: WonderChannel,
        suzerainties: &LiveSuzerainties<'_>,
    ) -> bool {
        if !self.selects_recipient(rule.recipient)
            || !rule.operations.iter().any(|&op| channel.selects(op))
        {
            return false;
        }
        if rule.has_suzerainty_condition() {
            self.location.same_owner(source.owner)
                && rule.matches_owner_scope(source.city == self.city_id, |category| {
                    suzerainties.count(category)
                })
        } else {
            channel != WonderChannel::SuzeraintyYieldPercent
                && self.rule_applies(game, Some(source.city), source.owner, source_plot, 0, rule)
        }
    }

    fn assess_with_range_bonus(
        &self,
        game: &'a Game,
        source_city: Option<CityId>,
        source_owner: PlayerId,
        source_plot: impl Fn() -> Option<PlotId>,
        range_bonus: u32,
        rule: &Rule,
    ) -> Option<Adjustments> {
        self.rule_applies(
            game,
            source_city,
            source_owner,
            source_plot,
            range_bonus,
            rule,
        )
        .then(|| Adjustments::from_operations(&rule.operations))
    }
}

struct AppealRecipient<'a> {
    rules: Option<&'a Ruleset>,
    location: RecipientLocation,
    plot: &'a Plot,
    context: OnceCell<Context<'a>>,
}

impl<'a> AppealRecipient<'a> {
    fn new(rules: Option<&'a Ruleset>, plot: PlotId, tile: &'a Plot) -> Option<Self> {
        Some(Self {
            rules,
            location: RecipientLocation {
                owner: tile.owner?,
                plot,
            },
            plot: tile,
            context: OnceCell::new(),
        })
    }

    fn assigned_city(&self, game: &'a Game) -> Option<(CityId, &'a City)> {
        game.cities.iter().find(|(_, city)| {
            self.location.same_owner(city.owner) && city.territory.contains(&self.location.plot)
        })
    }

    fn matches_owned_plot(
        &self,
        game: &'a Game,
        source_owner: PlayerId,
        source_plot: impl FnOnce() -> Option<PlotId>,
        condition: &RecipientCondition,
    ) -> bool {
        if let Some(matches) = self
            .location
            .matches_condition(&game.board, source_owner, source_plot, condition)
            .or_else(|| {
                self.location
                    .matches_plot_condition(self.rules, game, Some(self.plot), condition)
            })
        {
            return matches;
        }
        match condition {
            RecipientCondition::Fact(Condition::Always) => true,
            RecipientCondition::Fact(
                condition @ (Condition::HasTechnology(_)
                | Condition::HasCivic(_)
                | Condition::AtWar),
            ) => condition.matches(self.context.get_or_init(|| {
                let owner = self.location.owner;
                let player = game.players.get(owner);
                Context {
                    technologies: player.map(|p| &p.technologies),
                    civics: player.map(|p| &p.civics),
                    at_war: game
                        .players
                        .ids()
                        .any(|id| crate::query::at_war(game, owner, id)),
                    ..Context::default()
                }
            })),
            _ => false,
        }
    }

    fn rule_amount(
        &self,
        game: &'a Game,
        source_city: CityId,
        source_owner: PlayerId,
        source_plot: impl Fn() -> Option<PlotId>,
        assigned_city: impl FnOnce() -> Option<(CityId, &'a City)>,
        rule: &Rule,
    ) -> i64 {
        if !rule.operations.iter().any(|op| op.appeal().is_some()) {
            return 0;
        }
        let applies = match rule.recipient {
            RecipientKind::OwnedPlot => rule.conditions.iter().all(|condition| {
                self.matches_owned_plot(game, source_owner, &source_plot, condition)
            }),
            RecipientKind::Plot => assigned_city().is_some_and(|(city_id, city)| {
                let facts = RecipientFacts {
                    rules: self.rules,
                    kind: RecipientKind::Plot,
                    city_id,
                    city,
                    location: self.location,
                    plot: Some(self.plot),
                    district: None,
                    context: OnceCell::new(),
                    policy_loyalty: CityPolicyLoyaltyFacts::default(),
                };
                facts.rule_applies(game, Some(source_city), source_owner, source_plot, 0, rule)
            }),
            _ => false,
        };
        if applies {
            rule.operations
                .iter()
                .filter_map(|op| op.appeal())
                .map(i64::from)
                .sum()
        } else {
            0
        }
    }
}

pub(crate) fn stock_wonder_plot_appeal(
    game: &Game,
    plot: PlotId,
    tile: &Plot,
    rules: &[(WonderKind, Rule)],
) -> i32 {
    let Some(facts) = AppealRecipient::new(None, plot, tile) else {
        return 0;
    };
    rules
        .iter()
        .filter_map(|(key, rule)| {
            let city_id = game.world.operational_wonder(*key)?;
            let city = game.cities.get(city_id)?;
            facts.location.same_owner(city.owner).then(|| {
                facts.rule_amount(
                    game,
                    city_id,
                    city.owner,
                    || crate::ordinary_content::wonder_plot(game, city_id, *key),
                    || city.territory.contains(&plot).then_some((city_id, city)),
                    rule,
                ) as i32
            })
        })
        .sum()
}

pub(crate) fn installed_wonder_plot_appeal(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    marsh_sources: impl FnOnce(&Plot) -> i32,
) -> i64 {
    let Some(facts) = game
        .board
        .get(plot)
        .and_then(|tile| AppealRecipient::new(Some(rules), plot, tile))
    else {
        return 0;
    };
    let assigned = OnceCell::new();
    let assigned_city = || *assigned.get_or_init(|| facts.assigned_city(game));
    let marsh_sources = LazyCell::new(|| marsh_sources(facts.plot));
    wonder_sources(rules, game)
        .filter(|source| facts.location.same_owner(source.owner))
        .map(|source| {
            let site = OnceCell::new();
            let source_plot = || {
                *site.get_or_init(|| {
                    crate::ordinary_content::wonder_plot(game, source.city, source.key)
                })
            };
            let flat = source
                .definition
                .modifier_rules
                .iter()
                .map(|rule| {
                    facts.rule_amount(
                        game,
                        source.city,
                        source.owner,
                        source_plot,
                        assigned_city,
                        rule,
                    )
                })
                .sum::<i64>();
            let legacy = source
                .definition
                .effects
                .iter()
                .map(|effect| match *effect {
                    WonderEffect::Appeal(amount) => i64::from(amount),
                    WonderEffect::CityAppeal(amount)
                        if assigned_city().is_some_and(|(city, _)| city == source.city) =>
                    {
                        i64::from(amount)
                    }
                    WonderEffect::MarshAdjacentAppeal(amount) => {
                        i64::from(amount) * i64::from(*marsh_sources)
                    }
                    _ => 0,
                })
                .sum::<i64>();
            flat + legacy
        })
        .sum()
}

#[derive(Clone, Copy)]
struct WonderSource<'a> {
    key: WonderKind,
    city: CityId,
    owner: PlayerId,
    definition: &'a WonderDef,
}

impl<'a> WonderSource<'a> {
    fn legacy_add_modifier(self, values: Values) -> WonderModifier {
        WonderModifier {
            wonder: self.key,
            city: self.city,
            rule_index: None,
            adjustments: Adjustments {
                add: values,
                ..Adjustments::default()
            },
        }
    }

    fn legacy_city_modifier(
        self,
        facts: &RecipientFacts<'a>,
        channel: WonderChannel,
    ) -> Option<WonderModifier> {
        if facts.kind != RecipientKind::City || facts.city_id != self.city {
            return None;
        }
        let mut values = Values::default();
        if matches!(
            channel,
            WonderChannel::All | WonderChannel::Yields | WonderChannel::FlatYields
        ) {
            values.yields = self.definition.yields;
        }
        if matches!(channel, WonderChannel::All | WonderChannel::Housing) {
            values.housing = self.definition.housing;
        }
        (values != Values::default()).then(|| self.legacy_add_modifier(values))
    }

    fn legacy_plot_yields(
        self,
        facts: &RecipientFacts<'a>,
        game: &'a Game,
        effect: &WonderEffect,
    ) -> Option<Yields> {
        let plot = facts.plot?;
        let matches =
            |condition| facts.matches(game, Some(self.city), self.owner, || None, 0, &condition);
        let same_city = || matches(RecipientCondition::SameCity);
        let terrain_matches =
            |terrain| matches(RecipientCondition::Fact(Condition::Terrain(terrain)));
        match effect {
            WonderEffect::PlotYields {
                empire,
                terrain,
                feature,
                improvement,
                hills,
                exclude_floodplains,
                yields,
            } if (*empire || same_city())
                && terrain.is_none_or(terrain_matches)
                && feature
                    .is_none_or(|feature| matches(RecipientCondition::HasFeature(feature)))
                && hills.is_none_or(|hills| plot.hills == hills)
                && (!exclude_floodplains
                    || matches(RecipientCondition::ExcludesFeature(Feature::Floodplains)))
                && improvement.is_none_or(|kind| operating_improvement(plot) == Some(kind)) =>
            {
                Some(*yields)
            }
            WonderEffect::MineQuarryProduction(amount)
                if same_city()
                    && matches!(
                        operating_improvement(plot),
                        Some(ImprovementKind::Mine | ImprovementKind::Quarry)
                    ) =>
            {
                Some(Yields {
                    production: *amount,
                    ..Yields::ZERO
                })
            }
            WonderEffect::TundraYields(yields)
                if same_city() && terrain_matches(Terrain::Tundra) =>
            {
                Some(*yields)
            }
            WonderEffect::LakeYields(yields) if matches(RecipientCondition::Lake) => Some(*yields),
            _ => None,
        }
    }

    fn matching_rules<'facts>(
        self,
        facts: Option<impl Borrow<RecipientFacts<'a>> + 'facts>,
        game: &'a Game,
        channel: WonderChannel,
    ) -> impl Iterator<Item = (usize, &'a Rule)> + 'facts
    where
        'a: 'facts,
    {
        let source_plot = OnceCell::new();
        let suzerainties = LiveSuzerainties::new(game, self.owner);
        self.definition
            .modifier_rules
            .iter()
            .enumerate()
            .filter(move |(_, rule)| {
                facts.as_ref().is_some_and(|facts| {
                    facts.borrow().wonder_rule_applies(
                        game,
                        self,
                        || {
                            *source_plot.get_or_init(|| {
                                crate::ordinary_content::wonder_plot(game, self.city, self.key)
                            })
                        },
                        rule,
                        channel,
                        &suzerainties,
                    )
                })
            })
    }
}

fn wonder_sources<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
) -> impl Iterator<Item = WonderSource<'a>> + 'a {
    game.world
        .operational_wonders()
        .filter_map(move |(key, &city)| {
            Some(WonderSource {
                key: *key,
                city,
                owner: game.cities.get(city)?.owner,
                definition: rules.wonders.get(*key)?,
            })
        })
}

/// Resolve the city and plot channels represented by [`Adjustments`] from live recipient facts.
/// Results follow wonder key order, with legacy adjustments before declared rules.
pub fn wonder_modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    recipient: Recipient,
) -> impl Iterator<Item = WonderModifier> + 'a {
    wonder_modifiers_in_channel(rules, game, recipient, WonderChannel::All)
}

pub(crate) fn wonder_modifiers_in_channel<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    recipient: Recipient,
    channel: WonderChannel,
) -> impl Iterator<Item = WonderModifier> + 'a {
    let facts = RecipientFacts::resolve(rules, game, recipient);
    wonder_sources(rules, game).flat_map(move |source| {
        let flat_yields = matches!(
            channel,
            WonderChannel::All | WonderChannel::Yields | WonderChannel::FlatYields
        );
        let legacy_city = facts
            .as_ref()
            .and_then(|facts| source.legacy_city_modifier(facts, channel));
        let legacy_plot = facts
            .as_ref()
            .filter(|facts| {
                flat_yields
                    && facts.selects_recipient(RecipientKind::PlotInCityContext)
                    && facts.location.same_owner(source.owner)
            })
            .cloned()
            .into_iter()
            .flat_map(move |facts| {
                source.definition.effects.iter().filter_map(move |effect| {
                    let yields = source.legacy_plot_yields(&facts, game, effect)?;
                    Some(source.legacy_add_modifier(Values {
                        yields,
                        ..Values::default()
                    }))
                })
            });
        let matched =
            source
                .matching_rules(facts.clone(), game, channel)
                .map(move |(index, rule)| WonderModifier {
                    wonder: source.key,
                    city: source.city,
                    rule_index: Some(index),
                    adjustments: Adjustments::from_operations(&rule.operations),
                });
        legacy_city.into_iter().chain(legacy_plot).chain(matched)
    })
}

pub(crate) fn wonder_great_person_points<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
) -> impl Iterator<Item = (Class, i32)> + 'a {
    let facts = RecipientFacts::resolve(rules, game, Recipient::City(city));
    wonder_sources(rules, game).flat_map(move |source| {
        let effects = if source.city == city {
            source.definition.effects.as_slice()
        } else {
            &[]
        };
        let legacy = effects.iter().filter_map(|effect| match effect {
            WonderEffect::GreatPeople { class, points } => Some((*class, *points)),
            _ => None,
        });
        let matched = source
            .matching_rules(facts.clone(), game, WonderChannel::GreatPersonPoints)
            .flat_map(|(_, rule)| {
                rule.operations
                    .iter()
                    .filter_map(|op| op.great_person_points())
            });
        legacy.chain(matched)
    })
}

fn active_indexed_policy_effects<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    policies: Option<&'a ActivePolicySources<'a>>,
) -> impl Iterator<Item = (crate::model::PolicyKind, usize, &'a PolicyEffect)> + 'a {
    ActivePolicySources::definitions(rules, game, owner, policies).flat_map(
        |(policy, definition)| {
            definition
                .effects
                .iter()
                .enumerate()
                .map(move |(index, effect)| (policy, index, effect))
        },
    )
}

/// Resolve additive plot adjustments in active policy key and effect order.
pub fn plot_policy_modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
    plot: PlotId,
) -> impl Iterator<Item = PolicyModifier> + 'a {
    plot_policy_modifiers_with_sources(rules, game, city, plot, None)
}

pub(crate) fn plot_policy_modifiers_with_sources<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
    plot: PlotId,
    policies: Option<&'a ActivePolicySources<'a>>,
) -> impl Iterator<Item = PolicyModifier> + 'a {
    let recipient = game
        .board
        .get(plot)
        .and_then(operating_improvement)
        .and_then(|improvement| {
            let facts = RecipientFacts::resolve(rules, game, Recipient::Plot { city, plot })?;
            Some((facts, improvement))
        });
    recipient.into_iter().flat_map(move |(facts, improvement)| {
        let owner = facts.location.owner;
        active_indexed_policy_effects(rules, game, owner, policies).filter_map(
            move |(policy, effect_index, effect)| {
                let adjustments = match effect {
                    PolicyEffect::PlotModifier(rule) => {
                        facts.assess(game, None, owner, || None, rule)?
                    }
                    PolicyEffect::ImprovementYields(kind, yields) if *kind == improvement => {
                        Adjustments {
                            add: Values {
                                yields: *yields,
                                ..Values::default()
                            },
                            ..Adjustments::default()
                        }
                    }
                    _ => return None,
                };
                Some(PolicyModifier {
                    policy,
                    owner,
                    effect_index,
                    building: None,
                    adjustments,
                })
            },
        )
    })
}

/// Resolve recurring city adjustments in active policy key and effect order.
/// A district-scoped effect reports the sum of its matching district grants.
pub fn city_policy_modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
) -> impl Iterator<Item = PolicyModifier> + 'a {
    city_policy_effects(rules, game, city, |_| true, None).filter_map(CityPolicyEffect::modifier)
}

pub(crate) fn city_policy_defense_strength(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    city_policy_strength(rules, game, city, |values| values.city_defense_strength)
}

pub(crate) fn city_policy_ranged_strike_strength(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> i32 {
    city_policy_strength(rules, game, city, |values| {
        values.city_ranged_strike_strength
    })
}

fn city_policy_strength(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    strength: impl Fn(&Values) -> i32 + Copy,
) -> i32 {
    city_policy_effects(rules, game, city, |a| strength(&a.add) != 0, None)
        .filter_map(CityPolicyEffect::modifier)
        .map(|modifier| strength(&modifier.adjustments.add))
        .sum()
}

pub(crate) fn city_policy_effects_with_loyalty_facts<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
    loyalty_facts: CityPolicyLoyaltyFacts,
    include: impl Fn(&Adjustments) -> bool + Copy + 'a,
) -> impl Iterator<Item = CityPolicyEffect<'a>> + 'a {
    city_policy_effects_inner(rules, game, city, loyalty_facts, include, None)
}

/// A city query supplies its adjustment channel so unrelated rules skip condition checks.
pub(crate) fn city_policy_effects<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
    include: impl Fn(&Adjustments) -> bool + Copy + 'a,
    policies: Option<&'a ActivePolicySources<'a>>,
) -> impl Iterator<Item = CityPolicyEffect<'a>> + 'a {
    city_policy_effects_inner(
        rules,
        game,
        city,
        CityPolicyLoyaltyFacts::default(),
        include,
        policies,
    )
}

fn city_policy_effects_inner<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
    loyalty_facts: CityPolicyLoyaltyFacts,
    include: impl Fn(&Adjustments) -> bool + Copy + 'a,
    policies: Option<&'a ActivePolicySources<'a>>,
) -> impl Iterator<Item = CityPolicyEffect<'a>> + 'a {
    RecipientFacts::resolve(rules, game, Recipient::City(city))
        .into_iter()
        .flat_map(move |mut facts| {
            facts.policy_loyalty = loyalty_facts;
            let owner = facts.location.owner;
            let city_districts = &facts.city.districts;
            let districts = LazyCell::new(move || {
                city_districts
                    .iter()
                    .filter_map(|&id| game.districts.get(id))
                    .filter(|district| {
                        district.city == city && crate::production::district_operational(district)
                    })
                    .filter_map(|district| {
                        let tile = game.board.get(district.plot)?;
                        Some(super::DistrictModifierFacts::new(
                            rules,
                            game,
                            owner,
                            Some(city),
                            district.plot,
                            tile.terrain,
                            district.kind,
                        ))
                    })
                    .collect::<Vec<_>>()
            });
            let buildings = LazyCell::new(move || {
                operating_building_definitions(rules, game, city)
                    .filter_map(|(district, _, building, _)| {
                        let district = game.districts.get(district)?;
                        crate::production::district_operational(district)
                            .then_some((building, district.kind))
                    })
                    .collect::<Vec<_>>()
            });
            let suzerainties = LiveSuzerainties::new(game, owner);
            ActivePolicySources::definitions(rules, game, owner, policies)
                .flat_map(|(policy, definition)| {
                    definition
                        .modifiers
                        .iter()
                        .map(Ok)
                        .chain(definition.effects.iter().map(Err))
                        .enumerate()
                        .map(move |(index, grant)| (policy, index, grant))
                })
                .filter_map(move |(policy, effect_index, grant)| {
                    let mut building = None;
                    let adjustments = match grant {
                        Ok(recipient::Modifier::City(modifier)) => {
                            if let Some((conditions, adjustments)) =
                                city_policy_adjustments(modifier)
                            {
                                if !include(&adjustments)
                                    || !conditions.iter().all(|&condition| {
                                        facts.matches_typed_city_condition(
                                            rules,
                                            game,
                                            &suzerainties,
                                            condition,
                                            None,
                                        )
                                    })
                                {
                                    return None;
                                }
                                adjustments
                            } else {
                                use recipient::CityModifier::*;
                                let mut adjustments = Adjustments::default();
                                match modifier {
                                    LoyaltyPerGovernorPromotion(amount) => {
                                        adjustments.add.loyalty = *amount;
                                        if !include(&adjustments) {
                                            return None;
                                        }
                                        let rank =
                                            loyalty_facts.governor_rank.unwrap_or_else(|| {
                                                crate::diplomacy::established_governor(game, city)
                                                    .map_or(0, |governor| {
                                                        governor.promotions.len() as i32
                                                    })
                                            });
                                        adjustments.add.loyalty = amount.saturating_mul(rank);
                                    }
                                    FlatYieldsPerCitizen(a) | FlatYieldsPerCompletedWonder(a) => {
                                        adjustments.add.yields = a.value;
                                        if !include(&adjustments)
                                            || !a.conditions.iter().all(|&condition| {
                                                facts.matches_typed_city_condition(
                                                    rules,
                                                    game,
                                                    &suzerainties,
                                                    condition,
                                                    None,
                                                )
                                            })
                                        {
                                            return None;
                                        }
                                        let count = match modifier {
                                            FlatYieldsPerCitizen(_) => facts.city.population as i32,
                                            _ => game
                                                .world
                                                .wonders
                                                .values()
                                                .filter(|&&source| source == city)
                                                .count()
                                                as i32,
                                        };
                                        adjustments.add.yields =
                                            a.value.scale_percent(count.saturating_mul(100));
                                    }
                                    RegionalBuildingAmenities {
                                        building,
                                        radius,
                                        amount,
                                    } => {
                                        adjustments.add.amenities = *amount;
                                        if !include(&adjustments)
                                            || !regional_policy_building_in_range(
                                                rules,
                                                game,
                                                facts.location,
                                                *building,
                                                *radius,
                                            )
                                        {
                                            return None;
                                        }
                                    }
                                    _ => return None,
                                }
                                adjustments
                            }
                        }
                        Ok(recipient::Modifier::District(
                            recipient::DistrictModifier::FlatYields(a),
                        )) => {
                            let mut adjustments = Adjustments::default();
                            adjustments.add.yields = a.value;
                            if !include(&adjustments) {
                                return None;
                            }
                            districts
                                .iter()
                                .filter(|district| {
                                    a.conditions
                                        .iter()
                                        .all(|&condition| district.matches(condition))
                                })
                                .map(|_| adjustments)
                                .reduce(|mut total, grant| {
                                    total.add_adjustments(grant);
                                    total
                                })?
                        }
                        Ok(recipient::Modifier::Building(modifier)) => {
                            use recipient::{BuildingCondition, BuildingModifier::*};
                            let mut adjustments = Adjustments::default();
                            match modifier {
                                WallHousing { wall, amount } => {
                                    adjustments.add.housing = *amount;
                                    if !include(&adjustments)
                                        || !crate::ordinary_content::has_building(
                                            rules, game, city, *wall,
                                        )
                                    {
                                        return None;
                                    }
                                    building = Some(*wall);
                                }
                                FlatYields(a) => {
                                    adjustments.add.yields = a.value;
                                    if !include(&adjustments) {
                                        return None;
                                    }
                                    let mut grants =
                                        buildings.iter().filter(|&&(building, district)| {
                                            a.conditions.iter().all(|condition| match *condition {
                                                BuildingCondition::Family(kind) => {
                                                    infrastructure::building_matches(
                                                        rules, building, kind,
                                                    )
                                                }
                                                BuildingCondition::DistrictFamily(kind) => {
                                                    crate::civilization::is_district(
                                                        rules, district, kind,
                                                    )
                                                }
                                                BuildingCondition::City(condition) => {
                                                    facts.matches_city(game, &condition)
                                                }
                                            })
                                        });
                                    grants.next()?;
                                    for _ in grants {
                                        adjustments.add.yields += a.value;
                                    }
                                }
                                FlatYieldsPerGovernmentBuilding(value) => {
                                    adjustments.add.yields = *value;
                                    if !include(&adjustments) {
                                        return None;
                                    }
                                    let count = crate::ordinary_content::government_building_count(
                                        rules, game, city,
                                    );
                                    adjustments.add.yields =
                                        value.scale_percent(count.saturating_mul(100));
                                }
                                _ => return None,
                            }
                            adjustments
                        }
                        Err(
                            effect @ (PolicyEffect::SuzerainYields(_)
                            | PolicyEffect::SuzerainYieldPercent(_)),
                        ) => return Some(CityPolicyEffect::Other(effect)),
                        Err(_) => return None,
                        Ok(_) => return None,
                    };
                    Some(CityPolicyEffect::Modifier(PolicyModifier {
                        policy,
                        owner,
                        effect_index,
                        building,
                        adjustments,
                    }))
                })
        })
}

fn regional_policy_building_in_range(
    rules: &Ruleset,
    game: &Game,
    location: RecipientLocation,
    building: BuildingKind,
    radius: u32,
) -> bool {
    let range_bonus =
        LazyCell::new(|| crate::diplomacy::citystate_regional_range(game, location.owner));
    game.cities
        .iter()
        .filter(|(_, source)| location.same_owner(source.owner))
        .flat_map(|(source, _)| operating_building_definitions(rules, game, source))
        .any(|(_, plot, key, _)| {
            infrastructure::building_matches(rules, key, building)
                && location.within_radius_with_bonus(&game.board, plot, radius, || *range_bonus)
        })
}

fn city_policy_adjustments(
    modifier: &recipient::CityModifier,
) -> Option<(&[TypedCityCondition], Adjustments)> {
    use recipient::CityModifier::*;
    let mut adjustments = Adjustments::default();
    let conditions = match modifier {
        FlatYields(a) => {
            adjustments.add.yields = a.value;
            &a.conditions
        }
        YieldPercent(a) => {
            adjustments.percent.yields = a.value;
            &a.conditions
        }
        Amenities(a) => {
            adjustments.add.amenities = a.value;
            &a.conditions
        }
        Housing(a) => {
            adjustments.add.housing = a.value;
            &a.conditions
        }
        Loyalty(a) => {
            adjustments.add.loyalty = a.value;
            &a.conditions
        }
        GrowthPercent(a) => {
            adjustments.percent.growth = a.value;
            &a.conditions
        }
        DefenseStrength(a) => {
            adjustments.add.city_defense_strength = a.value;
            &a.conditions
        }
        RangedStrikeStrength(a) => {
            adjustments.add.city_ranged_strike_strength = a.value;
            &a.conditions
        }
        _ => return None,
    };
    Some((conditions, adjustments))
}

struct TrainingRecipient<'a> {
    city: CityId,
    kind: crate::model::UnitKind,
    definition: &'a UnitDef,
}

impl TrainingRecipient<'_> {
    fn matches(&self, source_city: CityId, condition: &RecipientCondition) -> bool {
        match condition {
            // Local building sources and trained units both belong to the city's current owner.
            RecipientCondition::SameCity | RecipientCondition::SameOwner => {
                self.city == source_city
            }
            RecipientCondition::UnitDomain(domain) => self.definition.domain == *domain,
            RecipientCondition::UnitClass(class) => self.definition.class == *class,
            RecipientCondition::UnitKind(kind) => self.kind == *kind,
            RecipientCondition::LandTraining(training) => training.matches(self.definition),
            _ => false,
        }
    }
}

pub(crate) struct BuildingTrainingExperience {
    pub ability: Option<(PermanentUnitAbility, i32)>,
    pub total: i64,
}

/// Collect instruction once per family, using the strongest intact family member's total.
pub(crate) fn building_training_experience_sources(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    kind: crate::model::UnitKind,
) -> Vec<BuildingTrainingExperience> {
    let Some(definition) = rules.units.get(kind) else {
        return Vec::new();
    };
    let recipient = TrainingRecipient {
        city,
        kind,
        definition,
    };
    let mut families = BTreeMap::<_, BuildingTrainingExperience>::new();
    for (_, _, building, definition) in intact_building_definitions(rules, game, city) {
        let mut amounts = definition
            .modifier_rules
            .iter()
            .filter(|rule| {
                rule.recipient == RecipientKind::TrainedUnit
                    && rule
                        .conditions
                        .iter()
                        .all(|condition| recipient.matches(city, condition))
            })
            .flat_map(|rule| &rule.operations)
            .filter_map(|operation| match *operation {
                Operation::AddPercent(Value::Experience(amount)) => Some(i64::from(amount)),
                _ => None,
            });
        if let Some(first) = amounts.next()
            && let Ok(family) = infrastructure::building_root(rules, building)
        {
            let ability = named_training_experience(building);
            let (total, grants_ability) = amounts.fold(
                (
                    first,
                    ability.is_some_and(|(_, expected)| first == i64::from(expected)),
                ),
                |(total, grants_ability), amount| {
                    (
                        total + amount,
                        grants_ability
                            || ability.is_some_and(|(_, expected)| amount == i64::from(expected)),
                    )
                },
            );
            let ability = ability.filter(|_| grants_ability);
            families
                .entry(family)
                .and_modify(|source| {
                    if total > source.total {
                        *source = BuildingTrainingExperience { ability, total };
                    }
                })
                .or_insert(BuildingTrainingExperience { ability, total });
        }
    }
    families.into_values().collect()
}

fn named_training_experience(building: BuildingKind) -> Option<(PermanentUnitAbility, i32)> {
    use PermanentUnitAbility::*;
    Some(match building {
        BuildingKind::Barracks => (BarracksExperience, 25),
        BuildingKind::BasilikoiPaides => (BasilikoiPaidesExperience, 25),
        BuildingKind::Stable => (StableExperience, 25),
        BuildingKind::Ordu => (OrduExperience, 25),
        BuildingKind::Armory => (ArmoryExperience, 25),
        BuildingKind::MilitaryAcademy => (MilitaryAcademyExperience, 25),
        BuildingKind::Lighthouse => (LighthouseExperience, 25),
        BuildingKind::Shipyard => (ShipyardExperience, 25),
        BuildingKind::Seaport => (SeaportExperience, 25),
        BuildingKind::Hangar => (HangarExperience, 25),
        BuildingKind::Airport => (AirportExperience, 50),
        _ => return None,
    })
}

/// Resolve matching flat local yield rules in city district, building key and rule order.
pub fn city_building_modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
) -> impl Iterator<Item = BuildingModifier> + 'a {
    let powered = LazyCell::new(move || {
        game.cities
            .get(city)
            .is_some_and(|source| ActorPowerLookup::new(rules, game, source.owner).is_powered(city))
    });
    local_building_modifiers(rules, game, city, move || *powered)
}

pub(crate) fn city_building_modifiers_without_power<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
) -> impl Iterator<Item = BuildingModifier> + 'a {
    // Powered building yields are scaled by building policies in the Power stage.
    local_building_modifiers(rules, game, city, || false)
}

fn local_building_modifiers<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
    powered: impl Fn() -> bool + 'a,
) -> impl Iterator<Item = BuildingModifier> + 'a {
    let facts = RecipientFacts::resolve(rules, game, Recipient::City(city));
    intact_building_definitions(rules, game, city)
        .flat_map(|(district, plot, building, definition)| {
            definition
                .modifier_rules
                .iter()
                .enumerate()
                .map(move |(index, rule)| (district, plot, building, index, rule))
        })
        .filter_map(move |(district, plot, building, rule_index, rule)| {
            let facts = facts.as_ref()?;
            let owner = facts.location.owner;
            let adjustments = if rule
                .conditions
                .contains(&RecipientCondition::SourceCityPowered)
            {
                let yields = rule.local_powered_building_yields()?;
                if !powered() {
                    return None;
                }
                Adjustments {
                    add: Values {
                        yields,
                        ..Values::default()
                    },
                    ..Adjustments::default()
                }
            } else {
                // Host adjacency copies contribute at the environment yield stage.
                if rule.regional_building_value().is_some() || rule.uses_district_adjacency_copy() {
                    return None;
                }
                facts.assess(game, Some(city), owner, || Some(plot), rule)?
            };
            Some(BuildingModifier {
                building,
                district,
                city,
                owner,
                rule_index,
                adjustments,
            })
        })
}

fn regional_building_values(definition: &BuildingDef) -> impl Iterator<Item = (u32, i32)> {
    let declared = definition
        .modifier_rules
        .iter()
        .filter_map(Rule::regional_building_value);
    let legacy = definition.effects.iter().filter_map(|effect| {
        let BuildingEffect::RegionalAmenities { radius, amount } = *effect else {
            return None;
        };
        Some((radius, amount))
    });
    declared.chain(legacy)
}

#[derive(Clone, Copy)]
struct RegionalBuildingSource {
    city: CityId,
    plot: PlotId,
    building: BuildingKind,
    value: (u32, i32),
}

fn intact_amenity_buildings(district: &District, non_sources: u128) -> u128 {
    let candidates = district.buildings.membership_mask(false) & !non_sources;
    if candidates != 0 && crate::production::district_completed(district) {
        candidates
    } else {
        0
    }
}

fn regional_building_sources<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    non_sources: &'a Cell<u128>,
) -> impl Iterator<Item = RegionalBuildingSource> + 'a {
    game.cities
        .iter()
        .filter(move |(_, city)| city.owner == owner)
        .flat_map(move |(city, state)| {
            state.districts.iter().filter_map(move |&id| {
                let district = game.districts.get(id)?;
                (district.city == city).then_some(district)
            })
        })
        .flat_map(move |district| {
            BuildingKind::in_membership_mask(intact_amenity_buildings(district, non_sources.get()))
                .flat_map(move |building| {
                    let mut values = rules
                        .buildings
                        .get(building)
                        .into_iter()
                        .flat_map(regional_building_values)
                        .peekable();
                    if values.peek().is_none() {
                        non_sources.set(non_sources.get() | building.membership_bit());
                    }
                    values.map(move |value| RegionalBuildingSource {
                        city: district.city,
                        plot: district.plot,
                        building,
                        value,
                    })
                })
        })
}

/// Discover regional grants from intact buildings once for a group of city Amenity queries.
pub(crate) struct RegionalBuildingAmenities<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    sources: OnceCell<Vec<RegionalBuildingSource>>,
    range_bonus: OnceCell<u32>,
}

impl<'a> RegionalBuildingAmenities<'a> {
    pub(crate) fn new(rules: &'a Ruleset, game: &'a Game, owner: PlayerId) -> Self {
        Self {
            rules,
            game,
            owner,
            sources: OnceCell::new(),
            range_bonus: OnceCell::new(),
        }
    }

    pub(crate) fn for_city(&self, city: CityId, plot: PlotId) -> i32 {
        let sources = self.sources.get_or_init(|| {
            regional_building_sources(self.rules, self.game, self.owner, &Cell::new(0)).collect()
        });
        regional_amenities_from_sources(
            self.rules,
            &self.game.board,
            city,
            RecipientLocation {
                owner: self.owner,
                plot,
            },
            || {
                *self.range_bonus.get_or_init(|| {
                    crate::diplomacy::citystate_regional_range(self.game, self.owner)
                })
            },
            sources.iter().copied(),
        )
    }
}

fn building_parent(rules: &Ruleset, building: BuildingKind) -> Option<BuildingKind> {
    rules.unique_content.buildings.get(building)?.replaces
}

#[derive(Default)]
struct RegionalCoverage {
    declared: bool,
    local: bool,
    extended: Option<i32>,
}

impl RegionalCoverage {
    fn needs_declaration(&self) -> bool {
        self.extended.is_some() && !self.local && !self.declared
    }
}

pub(crate) fn regional_building_amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(recipient) = game.cities.get(city) else {
        return 0;
    };
    let owner = recipient.owner;
    let range_bonus = LazyCell::new(|| crate::diplomacy::citystate_regional_range(game, owner));
    regional_amenities_from_sources(
        rules,
        &game.board,
        city,
        RecipientLocation {
            owner,
            plot: recipient.plot,
        },
        || *range_bonus,
        regional_building_sources(rules, game, owner, &Cell::new(0)),
    )
}

fn regional_amenities_from_sources<'a>(
    rules: &'a Ruleset,
    board: &Board,
    city: CityId,
    recipient: RecipientLocation,
    range_bonus: impl Fn() -> u32,
    sources: impl Iterator<Item = RegionalBuildingSource>,
) -> i32 {
    let mut families = BTreeMap::<BuildingKind, BTreeMap<(u32, i32), RegionalCoverage>>::new();
    for source in sources {
        let local = source.city == city;
        let (radius, amount) = source.value;
        if !local && !recipient.within_radius_with_bonus(board, source.plot, radius, &range_bonus) {
            continue;
        }
        if infrastructure::building_root(rules, source.building).is_err() {
            continue;
        }
        let family = building_parent(rules, source.building).unwrap_or(source.building);
        let extended = (!local).then_some(amount);
        for ancestor in
            std::iter::successors(Some(source.building), |key| building_parent(rules, *key))
        {
            let coverage = families
                .entry(ancestor)
                .or_default()
                .entry(source.value)
                .or_default();
            coverage.declared |= ancestor == family;
            coverage.local |= local;
            coverage.extended = coverage.extended.or(extended);
        }
    }

    // Each declaration uses its direct replacement parent (or its own key).
    // In custom ancestry, an uninstalled definition can declare a bucket used
    // by an operating building with the same rule. Check those declarations
    // only when the operating buildings left a candidate bucket unresolved.
    families.retain(|_, values| {
        values.retain(|_, coverage| coverage.extended.is_some() && !coverage.local);
        !values.is_empty()
    });
    if families
        .values()
        .flatten()
        .any(|(_, coverage)| coverage.needs_declaration())
    {
        for (family, values) in &mut families {
            if building_parent(rules, *family).is_none()
                && let Some(definition) = rules.buildings.get(*family)
            {
                for value in regional_building_values(definition) {
                    if let Some(coverage) = values.get_mut(&value) {
                        coverage.declared = true;
                    }
                }
            }
        }
        for (key, unique) in rules.unique_content.buildings.iter() {
            if let Some(parent) = unique.replaces
                && let Some(values) = families.get_mut(&parent)
                && values.values().any(RegionalCoverage::needs_declaration)
                && let Some(definition) = rules.buildings.get(key)
            {
                for value in regional_building_values(definition) {
                    if let Some(coverage) = values.get_mut(&value) {
                        coverage.declared = true;
                    }
                }
            }
        }
    }
    families
        .into_values()
        .flat_map(BTreeMap::into_values)
        .filter_map(|coverage| coverage.declared.then_some(coverage.extended).flatten())
        .fold(0, i32::saturating_add)
}

struct PoweredAmenityBuilding {
    family: BuildingKind,
    grants: Vec<(Option<u32>, i32)>,
}

fn powered_amenity_building(rules: &Ruleset, key: BuildingKind) -> Option<PoweredAmenityBuilding> {
    let definition = rules.buildings.get(key)?;
    let mut grants: Vec<_> = definition
        .modifier_rules
        .iter()
        .filter_map(Rule::powered_building_value)
        .collect();
    if grants.is_empty() {
        // Old definitions used implicit grants for these exact keys. A
        // declaration (even a zero grant) takes precedence over that default.
        let &(_, radius, amount) = POWERED_AMENITY_BUILDINGS
            .iter()
            .find(|(building, _, _)| *building == key)?;
        grants.push((radius, amount));
    }
    let family = infrastructure::building_root(rules, key).ok()?;
    Some(PoweredAmenityBuilding { family, grants })
}

struct PoweredAmenityGrant {
    source: CityId,
    plot: PlotId,
    radius: Option<u32>,
    amount: i32,
}

/// Reuse source discovery and live Power across one owner's immutable city queries.
pub(crate) struct PoweredBuildingAmenities<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    families: OnceCell<BTreeMap<BuildingKind, Vec<PoweredAmenityGrant>>>,
    range_bonus: OnceCell<u32>,
    power: ActorPowerLookup<'a>,
}

impl<'a> PoweredBuildingAmenities<'a> {
    pub(crate) fn new(rules: &'a Ruleset, game: &'a Game, owner: PlayerId) -> Self {
        Self {
            rules,
            game,
            owner,
            families: OnceCell::new(),
            range_bonus: OnceCell::new(),
            power: ActorPowerLookup::new(rules, game, owner),
        }
    }

    pub(crate) fn power_lookup(&self) -> &ActorPowerLookup<'a> {
        &self.power
    }

    fn discover_sources(&self) -> BTreeMap<BuildingKind, Vec<PoweredAmenityGrant>> {
        let mut buildings = BTreeMap::new();
        let mut families = BTreeMap::<_, Vec<_>>::new();
        let mut non_sources = 0;
        self.game
            .bookkeeping
            .for_each_intact_building_site(self.game, |site| {
                let candidates = site.buildings & !non_sources;
                let owned = LazyCell::new(|| {
                    self.game
                        .cities
                        .get(site.city)
                        .is_some_and(|city| city.owner == self.owner)
                });
                for key in BuildingKind::in_membership_mask(candidates) {
                    let building = match buildings.entry(key) {
                        std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::btree_map::Entry::Vacant(entry) => {
                            let Some(building) = powered_amenity_building(self.rules, key) else {
                                non_sources |= key.membership_bit();
                                continue;
                            };
                            entry.insert(building)
                        }
                    };
                    if !*owned {
                        break;
                    }
                    let grants = families.entry(building.family).or_default();
                    for &(radius, amount) in &building.grants {
                        grants.push(PoweredAmenityGrant {
                            source: site.city,
                            plot: site.plot,
                            radius,
                            amount,
                        });
                    }
                }
            });
        for grants in families.values_mut() {
            grants.sort_unstable_by_key(|grant| Reverse(grant.amount));
        }
        families
    }

    /// Apply the strongest powered grant per family, including any grant from
    /// the recipient's own city.
    pub(crate) fn for_city(&self, city: CityId, plot: PlotId) -> i32 {
        let families = self.families.get_or_init(|| self.discover_sources());
        let location = RecipientLocation {
            owner: self.owner,
            plot,
        };
        families
            .values()
            .filter_map(|grants| {
                grants
                    .iter()
                    .find(|grant| {
                        let reaches = match grant.radius {
                            None => grant.source == city,
                            Some(radius) => location.within_radius_with_bonus(
                                &self.game.board,
                                grant.plot,
                                radius,
                                || {
                                    *self.range_bonus.get_or_init(|| {
                                        crate::diplomacy::citystate_regional_range(
                                            self.game, self.owner,
                                        )
                                    })
                                },
                            ),
                        };
                        reaches && self.power.is_powered(grant.source)
                    })
                    .map(|grant| grant.amount)
            })
            .fold(0, i32::saturating_add)
    }
}

pub(crate) fn powered_building_amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(recipient) = game.cities.get(city) else {
        return 0;
    };
    PoweredBuildingAmenities::new(rules, game, recipient.owner).for_city(city, recipient.plot)
}

#[derive(Clone, Copy)]
pub(crate) enum PlotBuildingEffect<'a> {
    Legacy(BuildingEffect),
    Rule {
        source: PlotId,
        rule: &'a Rule,
        yields: Yields,
    },
}

/// Prepare additive plot effects in district, building and definition order.
pub(crate) fn plot_building_effects<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    city: CityId,
) -> impl Iterator<Item = PlotBuildingEffect<'a>> + 'a {
    intact_building_definitions(rules, game, city).flat_map(|(_, source, _, definition)| {
        definition
            .effects
            .iter()
            .copied()
            .filter(|effect| effect.is_ordinary_plot_yield())
            .map(PlotBuildingEffect::Legacy)
            .chain(PlotBuildingEffect::modifier_rules(source, definition))
    })
}

impl<'a> PlotBuildingEffect<'a> {
    pub(crate) fn modifier_rules(
        source: PlotId,
        definition: &'a BuildingDef,
    ) -> impl Iterator<Item = Self> + 'a {
        definition.modifier_rules.iter().filter_map(move |rule| {
            if !matches!(
                rule.recipient,
                RecipientKind::Plot | RecipientKind::PlotInCityContext | RecipientKind::OwnedPlot
            ) || !rule
                .operations
                .iter()
                .any(|&op| WonderChannel::FlatYields.selects(op))
            {
                return None;
            }
            let yields = Adjustments::from_operations(&rule.operations).add.yields;
            (yields != Yields::ZERO).then_some(Self::Rule {
                source,
                rule,
                yields,
            })
        })
    }
}

/// Accumulates whole rules that contribute to the selected channel, including bundled operations.
pub(crate) fn city_modifiers(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    channel: WonderChannel,
) -> Adjustments {
    let mut total = Adjustments::default();
    let Some(facts) = RecipientFacts::resolve(rules, game, Recipient::City(city)) else {
        return total;
    };
    for source in wonder_sources(rules, game) {
        if let Some(modifier) = source.legacy_city_modifier(&facts, channel) {
            total.add_adjustments(modifier.adjustments);
        }
        for (_, rule) in source.matching_rules(Some(&facts), game, channel) {
            total.add_adjustments(Adjustments::from_operations(&rule.operations));
        }
    }
    total
}

/// Sum a completed wonder's Amenity grants from assigned plots or from its host's neighborhood.
pub(crate) fn wonder_plot_amenities(
    rules: &Ruleset,
    game: &Game,
    city_id: CityId,
    source_city: CityId,
    wonder: WonderKind,
    definition: &WonderDef,
) -> i32 {
    let amenity_rules = definition
        .modifier_rules
        .iter()
        .filter(|rule| rule.has_plot_amenities());
    if amenity_rules.clone().next().is_none() {
        return 0;
    }
    let (Some(city), Some(source)) = (game.cities.get(city_id), game.cities.get(source_city))
    else {
        return 0;
    };
    if source.owner != city.owner {
        return 0;
    }
    let source_plot =
        LazyCell::new(|| crate::ordinary_content::wonder_plot(game, source_city, wonder));
    let territory = amenity_rules
        .clone()
        .any(|rule| rule.recipient == RecipientKind::Plot)
        .then_some(&city.territory)
        .into_iter()
        .flatten()
        .copied()
        .map(|plot| (RecipientKind::Plot, plot));
    let neighborhood = (source_city == city_id
        && amenity_rules
            .clone()
            .any(Rule::uses_wonder_amenity_neighborhood))
    .then(|| *source_plot)
    .flatten()
    .into_iter()
    .flat_map(|plot| std::iter::once(plot).chain(game.board.neighbors(plot)))
    .map(|plot| (RecipientKind::PlotInCityContext, plot));
    territory
        .chain(neighborhood)
        .filter_map(|(kind, plot)| {
            RecipientFacts::resolve(
                rules,
                game,
                Recipient::Plot {
                    city: city_id,
                    plot,
                },
            )
            .map(|facts| (kind, facts))
        })
        .flat_map(|(kind, facts)| {
            let source_plot = &source_plot;
            amenity_rules
                .clone()
                .filter(move |rule| rule.recipient == kind)
                .filter_map(move |rule| {
                    facts
                        .assess(
                            game,
                            Some(source_city),
                            source.owner,
                            || **source_plot,
                            rule,
                        )
                        .map(|adjustments| adjustments.add.amenities)
                })
        })
        .fold(0, i32::saturating_add)
}

/// Legacy grants extend the running policy yields before infrastructure is added.
pub(crate) fn plot_modifiers(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    plot: PlotId,
    mut policy_and_legacy: Yields,
) -> (Yields, Adjustments) {
    let mut declared = Adjustments::default();
    for grant in wonder_modifiers_in_channel(
        rules,
        game,
        Recipient::Plot { city, plot },
        WonderChannel::Yields,
    ) {
        if grant.rule_index.is_some() {
            declared.add_adjustments(grant.adjustments);
        } else {
            policy_and_legacy += grant.adjustments.add.yields;
        }
    }
    (policy_and_legacy, declared)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        environment::CityPower,
        hex::Board,
        production::ConstructionStatus,
        rules::WonderDef,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn powered_amenities_follow_live_intact_buildings_and_source_owners() {
        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(8, 1, false, Plot::default());
        let owner = game.active_player;
        let rival = game.players.ids().find(|&id| id != owner).unwrap();
        let source = game.cities.insert(City {
            owner,
            plot: PlotId(0),
            power: CityPower {
                required: 2,
                temporary: 2,
                ..CityPower::default()
            },
            ..City::default()
        });
        let recipient = game.cities.insert(City {
            owner,
            plot: PlotId(4),
            power: CityPower {
                required: 2,
                ..CityPower::default()
            },
            ..City::default()
        });
        let stadium = game.districts.insert(District {
            city: source,
            plot: PlotId(1),
            kind: DistrictKind::EntertainmentComplex,
            buildings: [BuildingKind::Stadium].into(),
            construction: ConstructionStatus::Placed,
            pillaged: true,
            ..District::default()
        });
        let market = game.districts.insert(District {
            city: source,
            plot: PlotId(2),
            kind: DistrictKind::CommercialHub,
            buildings: [BuildingKind::Market].into(),
            ..District::default()
        });
        let amenities =
            |rules: &Ruleset, game: &Game| powered_building_amenities(rules, game, recipient);

        assert_eq!(amenities(&rules, &game), 0);
        game.districts.get_mut(stadium).unwrap().construction = ConstructionStatus::Complete;
        assert_eq!(amenities(&rules, &game), 2);
        rules
            .buildings
            .get_mut(BuildingKind::Market)
            .unwrap()
            .modifier_rules
            .push(Rule::powered_building_amenities(Some(2), 5));
        assert_eq!(amenities(&rules, &game), 7);

        game.districts
            .get_mut(stadium)
            .unwrap()
            .buildings
            .set_pillaged(BuildingKind::Stadium, true);
        assert_eq!(amenities(&rules, &game), 5);
        game.cities.get_mut(source).unwrap().power.temporary = 0;
        assert_eq!(amenities(&rules, &game), 0);
        game.cities.get_mut(source).unwrap().power.temporary = 2;
        assert_eq!(amenities(&rules, &game), 5);

        game.cities.get_mut(source).unwrap().owner = rival;
        assert_eq!(amenities(&rules, &game), 0);
        game.districts.get_mut(market).unwrap().city = recipient;
        assert_eq!(amenities(&rules, &game), 0);
        game.cities.get_mut(recipient).unwrap().power.temporary = 2;
        assert_eq!(amenities(&rules, &game), 5);
        game.districts.remove(market);
        assert_eq!(amenities(&rules, &game), 0);
    }

    #[test]
    fn owner_and_wrapped_radius_use_the_same_facts_for_city_and_plot() {
        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(8, 1, true, Plot::default());

        let owner = PlayerId(0);
        let site = PlotId(0);
        let receiving_plot = PlotId(7);
        let source = game.cities.insert(City {
            owner,
            plot: PlotId(4),
            territory: [site, PlotId(4)].into(),
            ..City::default()
        });
        let receiver = game.cities.insert(City {
            owner,
            plot: receiving_plot,
            territory: [receiving_plot].into(),
            ..City::default()
        });
        for plot in [site, PlotId(4), receiving_plot] {
            game.board.get_mut(plot).unwrap().owner = Some(owner);
        }
        game.board.get_mut(site).unwrap().wonder = Some(WonderKind::Colosseum);
        game.world.wonders.insert(WonderKind::Colosseum, source);
        rules.wonders.insert(
            WonderKind::Colosseum,
            WonderDef {
                modifier_rules: [RecipientKind::City, RecipientKind::Plot]
                    .map(|recipient| Rule {
                        recipient,
                        conditions: vec![
                            RecipientCondition::SameOwner,
                            RecipientCondition::WithinRadius(1),
                        ],
                        operations: vec![Operation::Add(Value::Gold(100))],
                    })
                    .into(),
                ..WonderDef::default()
            },
        );
        let city = Recipient::City(receiver);
        let plot = Recipient::Plot {
            city: receiver,
            plot: receiving_plot,
        };
        for (index, recipient) in [city, plot].into_iter().enumerate() {
            let results: Vec<_> = wonder_modifiers(&rules, &game, recipient).collect();
            assert_eq!(results.len(), 1);
            assert_eq!(results[0].wonder, WonderKind::Colosseum);
            assert_eq!(results[0].city, source);
            assert_eq!(results[0].rule_index, Some(index));
            assert_eq!(results[0].adjustments.add.yields.gold, 100);
        }

        game.cities.get_mut(source).unwrap().owner = PlayerId(1);
        game.board.get_mut(site).unwrap().owner = Some(PlayerId(1));
        assert_eq!(wonder_modifiers(&rules, &game, city).count(), 0);
        assert_eq!(wonder_modifiers(&rules, &game, plot).count(), 0);
    }

    #[test]
    fn wonder_channels_skip_unrelated_conditions_and_keep_mixed_rules_in_order() {
        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.board = Board::new(1, 1, false, Plot::default());
        let owner = PlayerId(0);
        let site = PlotId(0);
        let city = game.cities.insert(City {
            owner,
            plot: site,
            territory: [site].into(),
            ..City::default()
        });
        let key = WonderKind::Colosseum;
        game.world.wonders.insert(key, city);
        game.board.get_mut(site).unwrap().wonder = Some(key);
        let science = Rule {
            recipient: RecipientKind::City,
            conditions: vec![RecipientCondition::WithinRadius(0)],
            operations: vec![Operation::AddPercent(Value::Science(20))],
        };
        rules.wonders.insert(
            key,
            WonderDef {
                yields: Yields {
                    gold: i32::MAX,
                    ..Yields::ZERO
                },
                modifier_rules: vec![
                    science,
                    Rule {
                        recipient: RecipientKind::City,
                        conditions: vec![RecipientCondition::SameCity],
                        operations: vec![
                            Operation::Add(Value::Gold(10)),
                            Operation::AddPercent(Value::Growth(15)),
                            Operation::Add(Value::Amenities(2)),
                            Operation::AddPercent(Value::Loyalty(25)),
                            Operation::Add(Value::GreatPersonPoints {
                                class: Class::Writer,
                                amount: 137,
                            }),
                        ],
                    },
                    Rule {
                        recipient: RecipientKind::City,
                        conditions: vec![RecipientCondition::SameCity],
                        operations: vec![
                            Operation::Add(Value::Gold(-8)),
                            Operation::AddPercent(Value::Growth(-3)),
                        ],
                    },
                    Rule {
                        recipient: RecipientKind::City,
                        conditions: vec![RecipientCondition::WithinRadius(0)],
                        operations: vec![Operation::Add(Value::GreatPersonPoints {
                            class: Class::Engineer,
                            amount: 200,
                        })],
                    },
                ],
                ..WonderDef::default()
            },
        );
        let recipient = Recipient::City(city);
        let facts = RecipientFacts::resolve(&rules, &game, recipient).unwrap();
        for (index, channel) in [
            (0, WonderChannel::FlatYields),
            (0, WonderChannel::GrowthPercent),
            (0, WonderChannel::GreatPersonPoints),
            (3, WonderChannel::All),
        ] {
            assert!(!facts.wonder_rule_applies(
                &game,
                WonderSource {
                    key,
                    city,
                    owner,
                    definition: &rules.wonders[key],
                },
                || panic!("an unrelated rule resolved the wonder site"),
                &rules.wonders[key].modifier_rules[index],
                channel,
                &LiveSuzerainties::new(&game, owner),
            ));
        }

        let all: Vec<_> = wonder_modifiers(&rules, &game, recipient)
            .map(|modifier| modifier.rule_index)
            .collect();
        assert_eq!(all, [None, Some(0), Some(1), Some(2)]);
        let amounts = |channel| city_modifiers(&rules, &game, city, channel);
        assert_eq!(
            amounts(WonderChannel::FlatYields).add.yields.gold,
            i32::MAX - 8
        );
        assert_eq!(
            amounts(WonderChannel::YieldPercent).percent.yields.science,
            20
        );
        assert_eq!(amounts(WonderChannel::GrowthPercent).percent.growth, 12);
        assert_eq!(amounts(WonderChannel::Amenities).add.amenities, 2);
        assert_eq!(amounts(WonderChannel::Loyalty).percent.loyalty, 25);
        assert_eq!(
            wonder_great_person_points(&rules, &game, city).collect::<Vec<_>>(),
            [(Class::Writer, 137), (Class::Engineer, 200)]
        );
        game.board.get_mut(site).unwrap().wonder = None;
        assert_eq!(
            wonder_great_person_points(&rules, &game, city).collect::<Vec<_>>(),
            [(Class::Writer, 137)]
        );
    }

    #[test]
    fn city_wonders_accumulate_legacy_and_declared_values_in_source_order() {
        let mut rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        let city = game.cities.insert(City::default());
        let mut kinds = [WonderKind::Colosseum, WonderKind::ForbiddenCity];
        kinds.sort();
        for (kind, base, change) in [(kinds[1], -10, 2), (kinds[0], i32::MAX, 7)] {
            game.world.wonders.insert(kind, city);
            rules.wonders.insert(
                kind,
                WonderDef {
                    yields: Yields {
                        gold: base,
                        ..Yields::ZERO
                    },
                    modifier_rules: vec![Rule {
                        recipient: RecipientKind::City,
                        conditions: vec![RecipientCondition::SameCity],
                        operations: vec![
                            Operation::Add(Value::Gold(change)),
                            Operation::AddPercent(Value::Science(5)),
                        ],
                    }],
                    ..WonderDef::default()
                },
            );
        }
        let recipient = Recipient::City(city);
        assert_eq!(
            wonder_modifiers(&rules, &game, recipient)
                .map(|modifier| (modifier.wonder, modifier.rule_index))
                .collect::<Vec<_>>(),
            [
                (kinds[0], None),
                (kinds[0], Some(0)),
                (kinds[1], None),
                (kinds[1], Some(0))
            ]
        );
        let amounts = city_modifiers(&rules, &game, city, WonderChannel::FlatYields);
        assert_eq!(amounts.add.yields.gold, i32::MAX - 8);
        assert_eq!(amounts.percent.yields.science, 10);

        game.world.pillaged_wonders.insert(kinds[0]);
        let amounts = city_modifiers(&rules, &game, city, WonderChannel::FlatYields);
        assert_eq!(amounts.add.yields.gold, -8);
        assert_eq!(amounts.percent.yields.science, 5);
        assert_eq!(
            city_modifiers(&rules, &game, CityId(u32::MAX), WonderChannel::All),
            Adjustments::default()
        );
    }

    #[test]
    fn additive_amounts_and_percentages_accumulate_independently() {
        let adjustments = Adjustments::from_operations(&[
            Operation::Add(Value::Gold(200)),
            Operation::AddPercent(Value::Gold(25)),
            Operation::Add(Value::Gold(-50)),
            Operation::Add(Value::Amenities(2)),
            Operation::Add(Value::Loyalty(2)),
            Operation::AddPercent(Value::Gold(10)),
        ]);

        assert_eq!(adjustments.add.yields.gold, 150);
        assert_eq!(adjustments.percent.yields.gold, 35);
        assert_eq!(adjustments.add.amenities, 2);
        assert_eq!(adjustments.add.loyalty, 2);
    }
}
