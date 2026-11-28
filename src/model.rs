use crate::research::membership::{CivicId, ResearchMembership, TechnologyId};
pub use crate::rules::{
    CivilizationKind, InstalledPolicies, LeaderKind, compiled_buildings::BuildingKind,
    compiled_districts::DistrictKind, compiled_governments::GovernmentKind,
    compiled_improvements::ImprovementKind, compiled_projects::ProjectKind,
    compiled_resources::ResourceKind, compiled_units::UnitKind, compiled_wonders::WonderKind,
};
use crate::{
    hex::Board,
    ids::*,
    modifier::{Modifier, YieldChannel},
    resources::{ResourceBalances, ResourceTypeNames},
    rng::RngStreams,
    rules::{
        PolicySlot, Ruleset,
        compiled_buildings::{BuildingNames, BuildingTypeId},
        compiled_districts::DistrictTypeNames,
        compiled_governments::GovernmentNames,
        compiled_improvements::ImprovementTypeNames,
        compiled_projects::ProjectNames,
        compiled_units::UnitTypeNames,
        compiled_wonders::WonderTypeNames,
    },
    store::Store,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::sync::Arc;

mod district_slots;
pub(crate) use district_slots::{DistrictOwnerSlots, DistrictSlotSite};
pub(crate) mod improvement_ownership;
mod owner_unit_ids;
mod plot_entries;
pub(crate) use plot_entries::MainPlotOccupant;
mod shared;
mod treasury;
pub use improvement_ownership::ImprovementOwnership;
use owner_unit_ids::{StockOwnerUnitId, StockOwnerUnitIds};
pub use shared::Shared;
pub use treasury::Treasury;
pub(crate) use treasury::{GOLD_Q8_SCALE, stock_q8_from_cents, stock_q8_to_cents};

pub type Key = String;
/// Explicit rule metadata independent of custom board dimensions and roster size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapSize {
    Duel,
    Tiny,
    Small,
    #[default]
    Standard,
    Large,
    Huge,
}
impl MapSize {
    pub fn religion_limit(self) -> u32 {
        match self {
            Self::Duel => 2,
            Self::Tiny => 3,
            Self::Small => 4,
            Self::Standard => 5,
            Self::Large => 6,
            Self::Huge => 7,
        }
    }
    pub fn co2_per_climate_point(self) -> i32 {
        match self {
            Self::Duel => 250_000,
            Self::Tiny => 500_000,
            Self::Small => 750_000,
            Self::Standard => 1_000_000,
            Self::Large => 1_250_000,
            Self::Huge => 1_500_000,
        }
    }
}
impl std::str::FromStr for MapSize {
    type Err = String;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "duel" => Ok(Self::Duel),
            "tiny" => Ok(Self::Tiny),
            "small" => Ok(Self::Small),
            "standard" => Ok(Self::Standard),
            "large" => Ok(Self::Large),
            "huge" => Ok(Self::Huge),
            _ => Err("map size must be duel, tiny, small, standard, large or huge".into()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Era {
    #[default]
    Ancient,
    Classical,
    Medieval,
    Renaissance,
    Industrial,
    Modern,
    Atomic,
    Information,
    Future,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Terrain {
    #[default]
    Grassland,
    Plains,
    Desert,
    Tundra,
    Snow,
    Coast,
    Ocean,
    Mountain,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Feature {
    Woods,
    Rainforest,
    Marsh,
    Floodplains,
    Reef,
    Oasis,
    Geothermal,
    BurningWoods,
    BurningRainforest,
    BurntWoods,
    BurntRainforest,
    Ice,
}
impl Feature {
    pub(crate) fn is_fire_affected(self) -> bool {
        matches!(
            self,
            Self::BurningWoods | Self::BurningRainforest | Self::BurntWoods | Self::BurntRainforest
        )
    }
}
/// Original clearable vegetation, independent of the current feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VegetationKind {
    Woods,
    Rainforest,
    Marsh,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OriginalVegetation {
    #[default]
    Absent,
    Intact(VegetationKind),
    Removed(VegetationKind),
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plot {
    pub terrain: Terrain,
    pub hills: bool,
    pub feature: Option<Feature>,
    pub original_vegetation: OriginalVegetation,
    pub resource: Option<ResourceKind>,
    pub river: bool,
    pub owner: Option<PlayerId>,
    pub city: Option<CityId>,
    pub district: Option<DistrictId>,
    pub improvement: Option<Improvement>,
    pub wonder: Option<WonderKind>,
    pub road: crate::RouteTier,
    /// Damage to the road or Railroad on this plot.
    #[serde(rename = "pillaged")]
    pub route_pillaged: bool,
    pub appeal: i16,
}
impl Plot {
    pub fn route_is_pillaged(&self) -> bool {
        self.road.exists() && self.route_pillaged
    }

    pub fn operational_route(&self) -> crate::RouteTier {
        if self.route_pillaged {
            crate::RouteTier::None
        } else {
            self.road
        }
    }

    pub(crate) fn upgrade_route(&mut self, tier: crate::RouteTier) {
        if !self.road.exists() {
            // Older saves could record plot damage before any road existed.
            self.route_pillaged = false;
        }
        self.road = self.road.max(tier);
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Improvement {
    pub kind: ImprovementKind,
    pub pillaged: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayerKind {
    #[default]
    Major,
    CityState,
    FreeCities,
    Barbarian,
}
impl PlayerKind {
    /// Whether this player kind pays recurring Gold costs in authored games.
    pub const fn uses_gold_budget(self) -> bool {
        matches!(self, Self::Major | Self::CityState)
    }

    /// Whether activation charges recurring Gold upkeep and checks for bankruptcy.
    pub(crate) fn uses_gold_budget_in(self, ruleset_id: &str) -> bool {
        if ruleset_id == crate::content::STOCK_RULESET_ID {
            self != Self::Barbarian
        } else {
            self.uses_gold_budget()
        }
    }
}
impl Player {
    /// Signed stock available for new commitments and other spending.
    pub fn available_resource(&self, resource: &str) -> i32 {
        self.resources
            .get(resource)
            .copied()
            .unwrap_or(0)
            .saturating_sub(self.reserved_resources.get(resource).copied().unwrap_or(0))
    }
}

pub type KnownCliffEdges = Shared<BTreeMap<(PlotId, PlotId), bool>>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Player {
    pub name: String,
    pub civilization: CivilizationKind,
    pub leader: LeaderKind,
    pub kind: PlayerKind,
    /// Explicit team identity for an authored match. Unassigned players are independent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u32>,
    pub alive: bool,
    pub gold: Treasury,
    pub faith: crate::religion::FaithBalance,
    pub research: crate::research::ResearchTrack,
    pub civic_research: crate::research::ResearchTrack,
    pub technologies: ResearchMembership<TechnologyId>,
    pub civics: ResearchMembership<CivicId>,
    pub boosted_techs: ResearchMembership<TechnologyId>,
    pub boosted_civics: ResearchMembership<CivicId>,
    pub government: GovernmentKind,
    pub government_history: crate::government::GovernmentHistory,
    /// Adoption order within each installed tier; counts cannot reconstruct it.
    pub last_adopted_government_by_tier: BTreeMap<u8, GovernmentKind>,
    pub government_phase: crate::government::GovernmentPhase,
    /// Policy and government access granted for this turn.
    pub free_configuration: bool,
    /// Last turn on which a government was adopted or restored after anarchy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_government_adoption_turn: Option<u32>,
    /// Newly unlocked government destinations available for one free adoption this activation.
    #[serde(
        default,
        skip_serializing_if = "crate::government::FreeGovernmentDestinations::is_empty"
    )]
    pub free_government_destinations: crate::government::FreeGovernmentDestinations,
    /// Last confirmed policy loadout turn for paid policy pricing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_policy_change_turn: Option<u32>,
    pub policies: InstalledPolicies,
    /// Generic policy-slot grants in attachment order. Absent in legacy or authored state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_slot_grants: Option<Vec<PolicySlot>>,
    pub era: Era,
    pub era_score: i32,
    /// Live cities in ascending owner-local slot order. An authored list with
    /// no free slots assigns consecutive slots in the listed order.
    pub cities: Vec<CityId>,
    /// Released owner-local slots, most recently released last. The occupied
    /// slots are the remaining indices in `0..cities.len() + free_city_slots.len()`.
    pub free_city_slots: Vec<u32>,
    pub units: Vec<UnitId>,
    /// Lifetime city constructions for exact unit types with escalating costs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unit_construction_counts: BTreeMap<UnitKind, u32>,
    pub capital: Option<CityId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub palace_pillaged: bool,
    pub capital_identity: Option<crate::capital::CapitalIdentity>,
    #[serde(default, with = "crate::cliffs::knowledge_serde")]
    pub known_cliff_edges: KnownCliffEdges,
    pub known_plots: Shared<BTreeMap<PlotId, Plot>>,
    pub discovered: BTreeSet<PlotId>,
    pub visible: Shared<BTreeSet<PlotId>>,
    pub met: BTreeSet<PlayerId>,
    /// Raw stockpile, including resources reserved for city production.
    pub resources: ResourceBalances,
    /// Aggregate strategic commitments. The engine updates this independently of raw stock.
    #[serde(default, skip_serializing_if = "ResourceBalances::is_empty")]
    pub reserved_resources: ResourceBalances,
    pub envoys: BTreeMap<PlayerId, u32>,
    pub unassigned_envoys: u32,
    /// Traders still available from this player's opening Settler grants.
    #[serde(
        default,
        skip_serializing_if = "crate::setup::start_era::no_opening_traders"
    )]
    pub opening_traders: u32,
    /// Founded religion; current empire majority is derived from owned cities.
    pub religion: Option<ReligionId>,
    pub pantheon: Option<crate::religion::BeliefKey>,
    pub great_people_points: crate::culture::GreatPersonPoints,
    pub governors: Vec<Governor>,
    /// Unspent Governor Titles available for appointments and promotions.
    pub governor_titles: u32,
    /// Titles consumed by stock appointments and promotions. Together with
    /// unspent titles this gives the lifetime earned total. Older saves and
    /// authored players may omit the count when their spending is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub governor_titles_spent: Option<u32>,
    pub diplomatic_favor: i32,
    pub diplomatic_victory_points: u32,
    pub space_race: crate::space_race::SpaceRacePhase,
    #[serde(
        default,
        skip_serializing_if = "crate::space_race::ExpeditionProjectSources::is_legacy"
    )]
    pub expedition_project_sources: crate::space_race::ExpeditionProjectSources,
    pub modifiers: Vec<Modifier>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Governor {
    pub kind: crate::diplomacy::GovernorIdentity,
    pub city: Option<CityId>,
    pub promotions: crate::diplomacy::GovernorPromotionSet,
    /// Establishment round, or the recovery deadline when unassigned. Stock gameplay uses tenure.
    pub established_turn: u32,
    /// Establishment retained at departure, keyed by city.
    #[serde(default)]
    pub established_departures: BTreeMap<CityId, GovernorDeparture>,
    /// Owner-activation tenure for stock Governors. Older saves use the deadline and departure history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock_establishment: Option<StockGovernorEstablishment>,
}

/// Establishment earned in each city and activations left after neutralization.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StockGovernorEstablishment {
    pub tenure: BTreeMap<CityId, u32>,
    pub recovery_remaining: u32,
}

/// Establishment progress when a governor left a city.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GovernorDeparture {
    /// The integer timestamp encoding used for fully established departures.
    Established(u32),
    Partial {
        turn: u32,
        progress: u32,
    },
}
impl GovernorDeparture {
    pub(crate) fn turn(self) -> u32 {
        match self {
            Self::Established(turn) | Self::Partial { turn, .. } => turn,
        }
    }
}

fn is_zero_u8(n: &u8) -> bool {
    *n == 0
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CityReligionStatus {
    pub majority: Option<ReligionId>,
    /// Followers in the secular pressure bucket, including when there is no majority.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secular_followers: Option<u32>,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub secular_pressure_subunits: u8,
    /// Religions that have held this city's majority with their current pressure bucket.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub initiated: BTreeSet<ReligionId>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct City {
    pub owner: PlayerId,
    pub founder: PlayerId,
    pub name: String,
    pub plot: PlotId,
    /// Stock City Center access for ships, rebuilt on City Center placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub naval_access: Option<bool>,
    pub population: u32,
    pub food: crate::city_economy::FoodBank,
    pub focus: CitizenFocus,
    pub production: Option<Production>,
    pub production_bank: crate::production::ProductionBank,
    #[serde(
        default,
        skip_serializing_if = "crate::environment::CityPower::is_empty"
    )]
    pub power: crate::environment::CityPower,
    pub districts: Vec<DistrictId>,
    pub territory: BTreeSet<PlotId>,
    pub worked_plots: BTreeSet<PlotId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workforce: Option<crate::city_economy::Workforce>,
    pub hp: i32,
    pub outer_defense: crate::fortifications::OuterDefense,
    /// Whole Loyalty points. The fraction below is the remainder of this same value.
    pub loyalty: i32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub loyalty_fraction: u8,
    pub housing_bonus: i32,
    pub amenities_bonus: i32,
    pub religion_followers: BTreeMap<ReligionId, u32>,
    /// Whole component of each organized pressure bucket.
    pub religious_pressure: BTreeMap<ReligionId, i32>,
    /// Fractional component of the same pressure buckets, in units of 1/256.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub religious_pressure_subunits: BTreeMap<ReligionId, u8>,
    /// Organized pressure buckets in discovery order. Unaffiliated pressure is first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub religious_pressure_order: Vec<ReligionId>,
    /// Missing for authored rules and saves from before stock majority settlement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub religion_status: Option<CityReligionStatus>,
    pub governor: Option<Key>,
    pub occupied: bool,
    /// Owner at the start of the city's latest occupation, retained after peace or cession.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_before_occupation: Option<PlayerId>,
    /// Raw stock LastWarmongerPenalty by observer. An absent cache can predate capture history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_grievance_penalties: Option<BTreeMap<PlayerId, i32>>,
    /// The player who liberated this city and whose foreign pressure it ignores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub liberator: Option<PlayerId>,
    pub founded_turn: u32,
    pub completed_projects: BTreeMap<ProjectKind, u32>,
    pub modifiers: Vec<Modifier>,
}
fn is_zero(value: &u8) -> bool {
    *value == 0
}

impl City {
    fn production_orders_mut(&mut self) -> impl Iterator<Item = &mut Production> {
        self.production
            .iter_mut()
            .chain(self.production_bank.queue.iter_mut())
            .chain(self.production_bank.explicit_wonder_front.iter_mut())
            .chain(
                self.production_bank
                    .investments
                    .iter_mut()
                    .map(|entry| &mut entry.item),
            )
    }

    pub const LOYALTY_SCALE: i32 = 256;
    pub const MAX_LOYALTY_UNITS: i32 = 100 * Self::LOYALTY_SCALE;

    /// Loyalty in units of 1/256 of a point.
    pub fn loyalty_units(&self) -> i32 {
        self.loyalty
            .saturating_mul(Self::LOYALTY_SCALE)
            .saturating_add(i32::from(self.loyalty_fraction))
    }

    pub fn set_loyalty(&mut self, points: i32) {
        self.set_loyalty_units(points.saturating_mul(Self::LOYALTY_SCALE));
    }

    pub fn set_loyalty_units(&mut self, units: i32) {
        let units = units.clamp(0, Self::MAX_LOYALTY_UNITS);
        self.loyalty = units / Self::LOYALTY_SCALE;
        self.loyalty_fraction = (units % Self::LOYALTY_SCALE) as u8;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CitizenFocus {
    #[default]
    Balanced,
    Food,
    Production,
    Gold,
    Science,
    Culture,
    Faith,
    /// Stock preferences beyond the named presets.
    Preferences(CitizenYieldPreferences),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum YieldPreference {
    #[default]
    Neutral,
    Favored,
    Ignored,
}

/// A stock city's preference for each yield used to score citizen jobs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitizenYieldPreferences {
    pub food: YieldPreference,
    pub production: YieldPreference,
    pub gold: YieldPreference,
    pub science: YieldPreference,
    pub culture: YieldPreference,
    pub faith: YieldPreference,
}

impl CitizenYieldPreferences {
    pub fn preference(self, channel: YieldChannel) -> YieldPreference {
        match channel {
            YieldChannel::Food => self.food,
            YieldChannel::Production => self.production,
            YieldChannel::Gold => self.gold,
            YieldChannel::Science => self.science,
            YieldChannel::Culture => self.culture,
            YieldChannel::Faith => self.faith,
        }
    }

    fn preference_mut(&mut self, channel: YieldChannel) -> &mut YieldPreference {
        match channel {
            YieldChannel::Food => &mut self.food,
            YieldChannel::Production => &mut self.production,
            YieldChannel::Gold => &mut self.gold,
            YieldChannel::Science => &mut self.science,
            YieldChannel::Culture => &mut self.culture,
            YieldChannel::Faith => &mut self.faith,
        }
    }
}

impl CitizenFocus {
    pub(crate) const YIELD_PRESETS: [(YieldChannel, Self); 6] = [
        (YieldChannel::Food, Self::Food),
        (YieldChannel::Production, Self::Production),
        (YieldChannel::Gold, Self::Gold),
        (YieldChannel::Science, Self::Science),
        (YieldChannel::Culture, Self::Culture),
        (YieldChannel::Faith, Self::Faith),
    ];

    pub fn preferences(self) -> CitizenYieldPreferences {
        if let Self::Preferences(preferences) = self {
            return preferences;
        }
        let mut preferences = CitizenYieldPreferences::default();
        if let Some((channel, _)) = Self::YIELD_PRESETS
            .into_iter()
            .find(|&(_, preset)| preset == self)
        {
            *preferences.preference_mut(channel) = YieldPreference::Favored;
        }
        preferences
    }

    /// The canonical result of clicking one stock yield control.
    pub fn cycle(self, channel: YieldChannel) -> Self {
        let mut preferences = self.preferences();
        let preference = preferences.preference_mut(channel);
        *preference = match *preference {
            YieldPreference::Neutral => YieldPreference::Favored,
            YieldPreference::Favored => YieldPreference::Ignored,
            YieldPreference::Ignored => YieldPreference::Neutral,
        };
        Self::from(preferences)
    }
}

impl From<CitizenYieldPreferences> for CitizenFocus {
    fn from(preferences: CitizenYieldPreferences) -> Self {
        let mut focus = Self::Balanced;
        for (channel, preset) in Self::YIELD_PRESETS {
            match preferences.preference(channel) {
                YieldPreference::Neutral => (),
                YieldPreference::Favored if focus == Self::Balanced => focus = preset,
                YieldPreference::Favored | YieldPreference::Ignored => {
                    return Self::Preferences(preferences);
                }
            }
        }
        focus
    }
}

/// A trainable unit commitment at a specific formation rank.
/// All formation ranks for the same unit kind share one production investment.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UnitOrder {
    pub kind: UnitKind,
    #[serde(default)]
    pub formation: UnitFormation,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum UnitFormation {
    #[default]
    Single,
    CorpsOrFleet,
    ArmyOrArmada,
}
impl UnitFormation {
    pub fn size(self) -> u8 {
        match self {
            Self::Single => 1,
            Self::CorpsOrFleet => 2,
            Self::ArmyOrArmada => 3,
        }
    }
    pub fn production_percent(self) -> i32 {
        match self {
            Self::Single => 100,
            Self::CorpsOrFleet => 150,
            Self::ArmyOrArmada => 225,
        }
    }
}
impl UnitOrder {
    pub fn as_str(&self) -> &str {
        self.kind.as_str()
    }
    pub fn new(kind: impl Into<UnitKind>, formation: UnitFormation) -> Self {
        Self {
            kind: kind.into(),
            formation,
        }
    }
}
impl From<Key> for UnitOrder {
    fn from(kind: Key) -> Self {
        Self::new(kind, UnitFormation::Single)
    }
}
impl From<&str> for UnitOrder {
    fn from(kind: &str) -> Self {
        Self::new(kind, UnitFormation::Single)
    }
}
impl From<&UnitOrder> for UnitOrder {
    fn from(order: &UnitOrder) -> Self {
        order.clone()
    }
}
impl From<&String> for UnitOrder {
    fn from(kind: &String) -> Self {
        kind.as_str().into()
    }
}
impl std::fmt::Display for UnitOrder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.formation {
            UnitFormation::Single => write!(f, "{}", self.kind),
            UnitFormation::CorpsOrFleet => write!(f, "{} corps/fleet", self.kind),
            UnitFormation::ArmyOrArmada => write!(f, "{} army/armada", self.kind),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistrictLayout {
    #[default]
    SinglePlot,
    NavalPassage {
        ports: [PlotId; 2],
    },
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WonderLayout {
    #[default]
    SinglePlot,
    Canal(crate::canals::CanalPlan),
    Bridge {
        axis: u8,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Production {
    Repair(crate::tactics::RepairTarget),
    Unit(UnitOrder),
    Building(BuildingKind),
    District {
        kind: DistrictKind,
        plot: PlotId,
        #[serde(default)]
        layout: DistrictLayout,
    },
    Wonder {
        kind: WonderKind,
        plot: PlotId,
        #[serde(default)]
        layout: WonderLayout,
    },
    Project(ProjectKind),
}

impl Production {
    pub(crate) fn bind_building_kind(&mut self, names: Option<&Arc<BuildingNames>>) {
        if let Self::Building(kind) = self
            && let Some(names) = names
        {
            kind.bind(names);
        }
    }

    pub(crate) fn bind_district_kind(&mut self, names: Option<&Arc<DistrictTypeNames>>) {
        if let Self::District { kind, .. } = self
            && let Some(names) = names
        {
            kind.bind(names);
        }
    }

    pub(crate) fn bind_wonder_kind(&mut self, names: Option<&Arc<WonderTypeNames>>) {
        if let Self::Wonder { kind, .. } = self
            && let Some(names) = names
        {
            kind.bind(names);
        }
    }

    pub(crate) fn bind_project_kind(&mut self, names: Option<&Arc<ProjectNames>>) {
        if let Self::Project(kind) = self
            && let Some(names) = names
        {
            kind.bind(names);
        }
    }

    pub(crate) fn bind_unit_kind(&mut self, units: &UnitStore) {
        if let Self::Unit(order) = self
            && let Some(names) = &units.names
        {
            order.kind.bind(names);
        }
    }
}
/// Physical wonder reservation; production work lives only in ProductionBank.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WonderSite {
    pub city: CityId,
    pub kind: WonderKind,
    pub layout: WonderLayout,
    pub status: crate::production::ConstructionStatus,
    /// Historical placement prerequisite, not a feature to recreate on resume.
    pub admitted_feature: Option<Feature>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct District {
    pub fortification: Option<crate::fortifications::DistrictFortification>,
    #[serde(default)]
    pub layout: DistrictLayout,
    #[serde(default)]
    pub construction: crate::production::ConstructionStatus,
    #[serde(default)]
    pub construction_cost: i32,
    /// True when the stored construction cost is independent of Game Speed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub construction_cost_is_fixed: bool,
    pub city: CityId,
    pub kind: DistrictKind,
    pub plot: PlotId,
    pub buildings: BuildingInventory,
    pub pillaged: bool,
    /// Stock loading restores passage through a completed Canal even if pillaged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub naval_access_while_pillaged: bool,
}

impl District {
    pub(crate) fn set_pillaged(&mut self, pillaged: bool) {
        self.pillaged = pillaged;
        self.naval_access_while_pillaged = false;
    }

    pub fn building_operational(&self, key: &str) -> bool {
        crate::production::district_operational(self) && self.buildings.is_unpillaged(key)
    }

    pub fn operating_buildings(&self) -> impl Iterator<Item = &Key> {
        crate::production::district_operational(self)
            .then(|| self.buildings.unpillaged())
            .into_iter()
            .flatten()
    }

    /// Installed buildings that supply their own information and modifiers.
    pub(crate) fn intact_buildings(&self) -> impl Iterator<Item = &Key> {
        crate::production::district_completed(self)
            .then(|| self.buildings.unpillaged())
            .into_iter()
            .flatten()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildingStatus {
    Intact,
    Pillaged,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum BuildingEntry {
    Status(BuildingStatus),
    Damaged { repair_baseline: u32 },
}

impl BuildingEntry {
    fn status(self) -> BuildingStatus {
        match self {
            Self::Status(status) => status,
            Self::Damaged { .. } => BuildingStatus::Pillaged,
        }
    }
}

/// The district owns all installed buildings in content-key order.
/// Each installed building has its own pillage status.
#[derive(Clone, Default)]
pub struct BuildingInventory(InstalledBuildings);

#[derive(Clone)]
enum InstalledBuildings {
    Named(BTreeMap<Key, BuildingEntry>),
    Bound {
        names: Arc<BuildingNames>,
        entries: Vec<(BuildingTypeId, BuildingEntry)>,
    },
}

impl Default for InstalledBuildings {
    fn default() -> Self {
        Self::Named(BTreeMap::new())
    }
}

impl std::fmt::Debug for BuildingInventory {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_map().entries(self.entries()).finish()
    }
}

impl Serialize for BuildingInventory {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let len = match &self.0 {
            InstalledBuildings::Named(entries) => entries.len(),
            InstalledBuildings::Bound { entries, .. } => entries.len(),
        };
        let mut map = serializer.serialize_map(Some(len))?;
        for (key, status) in self.entries() {
            map.serialize_entry(key, &status)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for BuildingInventory {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BTreeMap::deserialize(deserializer).map(|entries| Self(InstalledBuildings::Named(entries)))
    }
}

impl BuildingInventory {
    pub(crate) fn bind(&mut self, names: &Arc<BuildingNames>) {
        if matches!(&self.0, InstalledBuildings::Bound { names: current, .. }
            if Arc::ptr_eq(current, names))
        {
            return;
        }
        let entries: Option<Vec<_>> = self
            .entries()
            .map(|(key, status)| names.resolve(key).map(|id| (id, status)))
            .collect();
        if let Some(entries) = entries {
            self.0 = InstalledBuildings::Bound {
                names: Arc::clone(names),
                entries,
            };
        } else {
            self.unbind();
        }
    }

    fn unbind(&mut self) {
        if matches!(self.0, InstalledBuildings::Bound { .. }) {
            self.0 = InstalledBuildings::Named(
                self.entries()
                    .map(|(key, status)| (key.clone(), status))
                    .collect(),
            );
        }
    }

    fn entry(&self, key: &str) -> Option<BuildingEntry> {
        match &self.0 {
            InstalledBuildings::Named(entries) => entries.get(key).copied(),
            InstalledBuildings::Bound { names, entries } => {
                let i = entries
                    .binary_search_by(|(id, _)| names.key(*id).as_str().cmp(key))
                    .ok()?;
                Some(entries[i].1)
            }
        }
    }

    pub fn status(&self, key: &str) -> Option<BuildingStatus> {
        self.entry(key).map(BuildingEntry::status)
    }

    /// Whole Production already invested at the time of damage.
    pub(crate) fn repair_baseline(&self, key: &str) -> Option<u32> {
        match self.entry(key)? {
            BuildingEntry::Status(_) => None,
            BuildingEntry::Damaged { repair_baseline } => Some(repair_baseline),
        }
    }

    pub(crate) fn status_kind(&self, kind: &BuildingKind) -> Option<BuildingStatus> {
        if let InstalledBuildings::Bound { names, entries } = &self.0
            && let Some(id) = kind.bound_id(names)
        {
            let i = entries
                .binary_search_by_key(&id, |(installed, _)| *installed)
                .ok()?;
            return Some(entries[i].1.status());
        }
        self.status(kind.as_str())
    }

    pub fn is_installed(&self, key: &str) -> bool {
        self.status(key).is_some()
    }

    pub fn is_unpillaged(&self, key: &str) -> bool {
        self.status(key) == Some(BuildingStatus::Intact)
    }

    pub fn is_pillaged(&self, key: &str) -> bool {
        self.status(key) == Some(BuildingStatus::Pillaged)
    }

    pub fn is_empty(&self) -> bool {
        match &self.0 {
            InstalledBuildings::Named(entries) => entries.is_empty(),
            InstalledBuildings::Bound { entries, .. } => entries.is_empty(),
        }
    }

    pub fn installed(&self) -> impl Iterator<Item = &Key> {
        self.entries().map(|(key, _)| key)
    }

    /// Installed definitions in key order, using the IDs from `names`.
    pub(crate) fn installed_ids<'a>(
        &'a self,
        names: &'a Arc<BuildingNames>,
    ) -> impl Iterator<Item = (BuildingTypeId, BuildingStatus)> + 'a {
        let bound = match &self.0 {
            InstalledBuildings::Bound {
                names: current,
                entries,
            } if Arc::ptr_eq(current, names) => Some(entries),
            _ => None,
        };
        bound
            .into_iter()
            .flatten()
            .map(|&(id, entry)| (id, entry.status()))
            .chain(
                (bound.is_none())
                    .then(|| {
                        self.entries()
                            .filter_map(|(key, entry)| Some((names.resolve(key)?, entry.status())))
                    })
                    .into_iter()
                    .flatten(),
            )
    }

    pub fn unpillaged(&self) -> impl Iterator<Item = &Key> {
        self.with_status(BuildingStatus::Intact)
    }

    pub fn pillaged(&self) -> impl Iterator<Item = &Key> {
        self.with_status(BuildingStatus::Pillaged)
    }

    fn entries(&self) -> impl Iterator<Item = (&Key, BuildingEntry)> {
        let (named, bound) = match &self.0 {
            InstalledBuildings::Named(entries) => (Some(entries), None),
            InstalledBuildings::Bound { names, entries } => (None, Some((names, entries))),
        };
        named
            .into_iter()
            .flat_map(|entries| entries.iter().map(|(key, &status)| (key, status)))
            .chain(bound.into_iter().flat_map(|(names, entries)| {
                entries
                    .iter()
                    .map(move |&(id, status)| (names.key(id), status))
            }))
    }

    fn with_status(&self, wanted: BuildingStatus) -> impl Iterator<Item = &Key> {
        self.entries()
            .filter_map(move |(key, entry)| (entry.status() == wanted).then_some(key))
    }

    pub fn install(&mut self, key: Key) {
        if let InstalledBuildings::Bound { names, entries } = &mut self.0
            && let Some(id) = names.resolve(&key)
        {
            Self::install_id(entries, id);
            return;
        }
        self.install_named(key);
    }

    pub(crate) fn install_kind(&mut self, kind: &BuildingKind) {
        if let InstalledBuildings::Bound { names, entries } = &mut self.0
            && let Some(id) = kind.id_for(names)
        {
            Self::install_id(entries, id);
            return;
        }
        self.install_named(kind.as_str().to_owned());
    }

    fn install_id(entries: &mut Vec<(BuildingTypeId, BuildingEntry)>, id: BuildingTypeId) {
        if let Err(index) = entries.binary_search_by_key(&id, |(id, _)| *id) {
            entries.insert(index, (id, BuildingEntry::Status(BuildingStatus::Intact)));
        }
    }

    fn install_named(&mut self, key: Key) {
        self.unbind();
        if let InstalledBuildings::Named(entries) = &mut self.0 {
            entries
                .entry(key)
                .or_insert(BuildingEntry::Status(BuildingStatus::Intact));
        }
    }

    /// Ownership conversion preserves the installed damage status.
    pub(crate) fn rekey(&mut self, keys: &BTreeMap<Key, Key>) {
        let previous = std::mem::take(self);
        self.0 = InstalledBuildings::Named(
            previous
                .entries()
                .map(|(key, status)| (keys.get(key).unwrap_or(key).clone(), status))
                .collect(),
        );
        if let InstalledBuildings::Bound { names, .. } = previous.0 {
            self.bind(&names);
        }
    }

    pub fn remove(&mut self, key: &str) {
        match &mut self.0 {
            InstalledBuildings::Named(entries) => {
                entries.remove(key);
            }
            InstalledBuildings::Bound { names, entries } => {
                if let Ok(i) = entries.binary_search_by(|(id, _)| names.key(*id).as_str().cmp(key))
                {
                    entries.remove(i);
                }
            }
        }
    }

    fn entry_mut(&mut self, key: &str) -> Option<&mut BuildingEntry> {
        match &mut self.0 {
            InstalledBuildings::Named(entries) => entries.get_mut(key),
            InstalledBuildings::Bound { names, entries } => entries
                .binary_search_by(|(id, _)| names.key(*id).as_str().cmp(key))
                .ok()
                .map(|i| &mut entries[i].1),
        }
    }

    pub fn set_pillaged(&mut self, key: &str, pillaged: bool) {
        let status = if pillaged {
            BuildingStatus::Pillaged
        } else {
            BuildingStatus::Intact
        };
        if let Some(entry) = self.entry_mut(key)
            && entry.status() != status
        {
            *entry = BuildingEntry::Status(status);
        }
    }

    pub(crate) fn set_repair_baseline(&mut self, key: &str, repair_baseline: u32) {
        if let Some(entry) = self.entry_mut(key) {
            *entry = BuildingEntry::Damaged { repair_baseline };
        }
    }

    pub fn pillage_all(&mut self) -> bool {
        fn pillage<'a>(entries: impl Iterator<Item = &'a mut BuildingEntry>) -> bool {
            let mut changed = false;
            for entry in entries {
                if entry.status() == BuildingStatus::Intact {
                    changed = true;
                    *entry = BuildingEntry::Status(BuildingStatus::Pillaged);
                }
            }
            changed
        }
        match &mut self.0 {
            InstalledBuildings::Named(entries) => pillage(entries.values_mut()),
            InstalledBuildings::Bound { entries, .. } => {
                pillage(entries.iter_mut().map(|(_, status)| status))
            }
        }
    }
}

impl Extend<Key> for BuildingInventory {
    fn extend<I: IntoIterator<Item = Key>>(&mut self, iter: I) {
        for key in iter {
            self.install(key);
        }
    }
}

impl FromIterator<Key> for BuildingInventory {
    fn from_iter<I: IntoIterator<Item = Key>>(iter: I) -> Self {
        Self(InstalledBuildings::Named(
            iter.into_iter()
                .map(|key| (key, BuildingEntry::Status(BuildingStatus::Intact)))
                .collect(),
        ))
    }
}

impl<const N: usize> From<[Key; N]> for BuildingInventory {
    fn from(keys: [Key; N]) -> Self {
        keys.into_iter().collect()
    }
}
/// Authoritative action history for the current activation, independent of readiness.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitActivity {
    #[default]
    Idle,
    Active,
    Attacked,
}
/// Waiting activity and continuing order, independent of movement and attack history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StandingOrder {
    #[default]
    None,
    Sleep,
    Alert,
    Fortify,
    HealUntilFull,
    MoveTo {
        destination: PlotId,
        /// Attack permission is fixed by sight when the order begins.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        allow_attack: bool,
    },
    AutomateExploration,
    /// Temporary attention order issued by Skip Turn.
    Hold,
    /// Stock waiting activity with an independently retained operation.
    Waiting {
        activity: WaitingActivity,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        operation: Option<WaitingOperation>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitingActivity {
    Awake,
    Hold,
    Operation,
    Sentry,
    Heal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitingOperation {
    Alert,
    Fortify,
    FortifyUntilHealed,
    RestAndRepair,
}

impl StandingOrder {
    pub(crate) fn automates_movement(self) -> bool {
        matches!(self, Self::MoveTo { .. } | Self::AutomateExploration)
    }
}
/// Identity of a permanent ability granted to an individual unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PermanentUnitAbility {
    BarracksExperience,
    BasilikoiPaidesExperience,
    StableExperience,
    ArmoryExperience,
    MilitaryAcademyExperience,
    LighthouseExperience,
    ShipyardExperience,
    SeaportExperience,
    HangarExperience,
    AirportExperience,
    OrduExperience,
    OrduMovement,
    RoyalNavyDockyardMovement,
    ToquiFoundedCityExperience,
    ToquiConqueredCityExperience,
    HimeriosExperience,
    TimurExperience,
    LaskarinaBouboulinaExperience,
    JohnMonashExperience,
    SergeyGorshkovExperience,
    ClancyFernandoExperience,
    VijayaWimalaratneExperience,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PermanentAbilityEffect {
    TrainingExperience,
    TrainingMovement,
    RetirementExperience,
}

impl PermanentUnitAbility {
    /// The replacement must accept the ability's stock unit-class tags.
    pub(crate) fn eligible_for(self, key: &str, definition: &crate::rules::UnitDef) -> bool {
        use crate::rules::UnitClass::*;
        use PermanentUnitAbility::*;

        let class = definition.class;
        // The Keshig shares the Ranged promotion class, but has its own stock ability tags.
        let keshig = key == "keshig";
        let infantry = !keshig && matches!(class, AntiCavalry | Melee | Ranged);
        let cavalry = matches!(class, HeavyCavalry | LightCavalry);
        let siege = class == Siege;
        let recon = class == Recon;
        let aircraft = matches!(class, AirFighter | AirBomber);
        let naval_combat = matches!(class, NavalMelee | NavalRanged | NavalRaider);
        match self {
            BarracksExperience => infantry,
            BasilikoiPaidesExperience => infantry || siege || key == "hetairoi",
            StableExperience => cavalry || siege,
            ArmoryExperience | MilitaryAcademyExperience => infantry || cavalry || siege,
            OrduExperience => cavalry || siege || keshig,
            OrduMovement => cavalry || keshig,
            HangarExperience | AirportExperience => aircraft,
            LighthouseExperience
            | ShipyardExperience
            | SeaportExperience
            | RoyalNavyDockyardMovement
            | HimeriosExperience
            | LaskarinaBouboulinaExperience
            | SergeyGorshkovExperience
            | ClancyFernandoExperience => naval_combat || class == NavalCarrier,
            ToquiFoundedCityExperience | ToquiConqueredCityExperience => {
                infantry || cavalry || siege || recon || aircraft || naval_combat || keshig
            }
            TimurExperience | JohnMonashExperience | VijayaWimalaratneExperience => {
                infantry || cavalry || siege || recon
            }
        }
    }

    pub(crate) fn effect(self) -> PermanentAbilityEffect {
        use PermanentAbilityEffect::*;
        match self {
            Self::BarracksExperience
            | Self::BasilikoiPaidesExperience
            | Self::StableExperience
            | Self::ArmoryExperience
            | Self::MilitaryAcademyExperience
            | Self::LighthouseExperience
            | Self::ShipyardExperience
            | Self::SeaportExperience
            | Self::HangarExperience
            | Self::AirportExperience
            | Self::OrduExperience
            | Self::ToquiFoundedCityExperience
            | Self::ToquiConqueredCityExperience => TrainingExperience,
            Self::OrduMovement | Self::RoyalNavyDockyardMovement => TrainingMovement,
            Self::HimeriosExperience
            | Self::TimurExperience
            | Self::LaskarinaBouboulinaExperience
            | Self::JohnMonashExperience
            | Self::SergeyGorshkovExperience
            | Self::ClancyFernandoExperience
            | Self::VijayaWimalaratneExperience => RetirementExperience,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Unit {
    /// Original player eligible for founding grants from this starting Settler.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening_settler_for: Option<PlayerId>,
    /// Additional charged maintenance capabilities recorded on legacy units.
    #[serde(default)]
    pub inherited_worker: crate::rules::WorkerCapabilities,
    pub owner: PlayerId,
    pub kind: UnitKind,
    pub plot: PlotId,
    pub hp: i32,
    pub movement: crate::MovementPoints,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movement_start: Option<crate::MovementPoints>,
    pub attacks_remaining: u32,
    /// An inherited attack activity cannot authorize a follow-up on a fresh replacement.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub upgrade_finished_moves: bool,
    pub experience: u32,
    /// A pending promotion independent of earned experience and free promotion credits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub promotion_ready: bool,
    /// Experience instruction without a named ability and legacy snapshot bonuses.
    #[serde(default)]
    pub training_experience_percent: i64,
    /// Additional stock experience multiplier from a field upgrade, in units of 1/256.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub upgrade_experience_modifier_q8: u64,
    /// Construction-time instruction without a named ability and legacy snapshot bonuses.
    #[serde(default)]
    pub training_movement_bonus: i32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub permanent_abilities: BTreeMap<PermanentUnitAbility, i32>,
    pub promotions: crate::tactics::PromotionSet,
    pub charges: u32,
    /// Action history since the last activation began. Budget grants do not clear it.
    #[serde(default)]
    pub activity: UnitActivity,
    /// Eligibility captured by movement refresh and changed by recovery-breaking actions.
    /// Older snapshots infer eligibility from the recorded activity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_eligible: Option<bool>,
    pub fortified: bool,
    #[serde(default)]
    pub fortified_turns: u8,
    pub standing_order: StandingOrder,
    pub religion: Option<ReligionId>,
    pub religious_strength: i32,
    pub embarked: bool,
}
/// Stable unit instances with a shared, ruleset-bound key catalog in managed play.
#[derive(Clone, Debug, Default)]
pub struct UnitStore {
    store: Store<UnitId, Shared<StoredUnit>>,
    last_plot_entry: u64,
    person_plot_entries: Shared<BTreeMap<u32, PlotEntry>>,
    unplaced: Shared<BTreeMap<UnitId, UnplacedUnit>>,
    owner_rosters: Shared<BTreeMap<PlayerId, Shared<OwnerUnitRoster>>>,
    /// Saves without this marker have unknown stock allocator histories.
    stock_owner_unit_ids: bool,
    detached_owner_units: Option<Shared<BTreeSet<UnitId>>>,
    names: Option<Arc<UnitTypeNames>>,
}

/// A registered stock unit whose placement failed.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct UnplacedUnit {
    pub(crate) owner: PlayerId,
    pub(crate) kind: UnitKind,
    pub(crate) formation: UnitFormation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) religion: Option<ReligionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) upgrade: Option<UnitUpgradeProgress>,
    #[serde(default, skip_serializing_if = "UnitTraining::is_empty")]
    pub(crate) training: UnitTraining,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) readiness: Option<UnplacedUnitReadiness>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) original_owner: Option<PlayerId>,
}

/// Instruction granted by a city when a unit finishes training.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct UnitTraining {
    pub(crate) experience_percent: i64,
    pub(crate) movement_bonus: i32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) permanent_abilities: BTreeMap<PermanentUnitAbility, i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) promotion_progress: Option<UnplacedPromotionProgress>,
}

impl UnitTraining {
    pub(crate) fn is_empty(&self) -> bool {
        self.experience_percent == 0
            && self.movement_bonus == 0
            && self.permanent_abilities.is_empty()
            && self.promotion_progress.is_none()
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct UnplacedUnitReadiness {
    pub(crate) movement: crate::MovementPoints,
    pub(crate) attacks_remaining: u32,
}

impl UnplacedUnit {
    pub(crate) fn hp(&self) -> i32 {
        self.upgrade.as_ref().map_or(100, |progress| progress.hp)
    }

    pub(crate) fn promotion_progress(&self) -> Option<&UnplacedPromotionProgress> {
        match &self.upgrade {
            Some(upgrade) => Some(&upgrade.promotion_progress),
            None => self.training.promotion_progress.as_ref(),
        }
    }

    pub(crate) fn promotion_progress_mut(&mut self) -> Option<&mut UnplacedPromotionProgress> {
        match &mut self.upgrade {
            Some(upgrade) => Some(&mut upgrade.promotion_progress),
            None => self.training.promotion_progress.as_mut(),
        }
    }

    pub(crate) fn reset_readiness(&mut self, readiness: UnplacedUnitReadiness) {
        self.readiness = Some(readiness);
        if let Some(progress) = &mut self.upgrade {
            progress.upgrade_finished_moves = false;
        }
    }

    pub(crate) fn training_movement_bonus(&self) -> i32 {
        let (abilities, base) = self.upgrade.as_ref().map_or(
            (
                &self.training.permanent_abilities,
                self.training.movement_bonus,
            ),
            |progress| (&progress.permanent_abilities, 0),
        );
        permanent_ability_total(
            abilities,
            PermanentAbilityEffect::TrainingMovement,
            i64::from(base),
        )
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct UnplacedPromotionProgress {
    pub(crate) experience: u32,
    pub(crate) promotions: crate::tactics::PromotionSet,
    pub(crate) promotion_level: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) promotion_ready: bool,
}

/// Progress retained by an upgrade even if its successor cannot enter the map.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct UnitUpgradeProgress {
    pub(crate) hp: i32,
    #[serde(flatten)]
    pub(crate) promotion_progress: UnplacedPromotionProgress,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub(crate) upgrade_experience_modifier_q8: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    permanent_abilities: BTreeMap<PermanentUnitAbility, i32>,
    upgrade_finished_moves: bool,
}

impl UnitUpgradeProgress {
    pub(crate) fn from_unit(
        unit: &Unit,
        promotion_level: u32,
        target: &str,
        definition: &crate::rules::UnitDef,
    ) -> Self {
        Self {
            hp: unit.hp,
            promotion_progress: UnplacedPromotionProgress {
                experience: unit.experience,
                promotions: unit.promotions.clone(),
                promotion_level,
                promotion_ready: unit.promotion_ready,
            },
            upgrade_experience_modifier_q8: 0,
            permanent_abilities: unit
                .permanent_abilities
                .iter()
                .filter_map(|(&ability, &amount)| {
                    ability
                        .eligible_for(target, definition)
                        .then_some((ability, amount))
                })
                .collect(),
            upgrade_finished_moves: true,
        }
    }

    pub(crate) fn apply_to(self, unit: &mut Unit) {
        unit.hp = self.hp;
        self.apply_after_damage(unit);
    }

    pub(crate) fn apply_after_damage(self, unit: &mut Unit) {
        unit.experience = self.promotion_progress.experience;
        unit.upgrade_experience_modifier_q8 = self.upgrade_experience_modifier_q8;
        unit.promotions = self.promotion_progress.promotions;
        unit.promotion_ready |= self.promotion_progress.promotion_ready;
        for (ability, amount) in self.permanent_abilities {
            unit.permanent_abilities.entry(ability).or_insert(amount);
        }
        unit.upgrade_finished_moves = self.upgrade_finished_moves;
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct OwnerUnitRoster {
    slots: Vec<Option<OwnerUnitSlot>>,
    released: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stock_ids: Option<StockOwnerUnitIds>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub(crate) struct HeldUnitFacts {
    /// Rank at detachment. Older records may lack the unit's historical rank.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) formation: Option<UnitFormation>,
    #[serde(default)]
    pub(crate) resource_exempt: bool,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub(crate) spy_acquired_promotions: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum OwnerUnitSlot {
    Live(UnitId),
    Held {
        id: UnitId,
        unit: Shared<Unit>,
        #[serde(default)]
        facts: HeldUnitFacts,
    },
    HeldUnplaced {
        id: UnitId,
        unplaced: UnplacedUnit,
    },
}

pub(crate) enum OwnerRosterUnit<'a> {
    Placed(&'a Unit, Option<HeldUnitFacts>),
    Unplaced(&'a UnplacedUnit, bool),
}

impl<'a> OwnerRosterUnit<'a> {
    pub(crate) fn kind(&self) -> &'a UnitKind {
        match self {
            Self::Placed(unit, _) => &unit.kind,
            Self::Unplaced(unit, _) => &unit.kind,
        }
    }

    pub(crate) fn held(&self) -> Option<HeldUnitFacts> {
        match self {
            Self::Placed(_, held) => *held,
            Self::Unplaced(_, held) => held.then(HeldUnitFacts::default),
        }
    }
}

impl OwnerUnitRoster {
    fn insert(&mut self, id: UnitId, track_stock_ids: bool) {
        let live = Some(OwnerUnitSlot::Live(id));
        let slot = self.released.pop().unwrap_or(self.slots.len());
        if track_stock_ids {
            self.stock_ids.get_or_insert_default().register(slot);
        }
        if slot == self.slots.len() {
            self.slots.push(live);
        } else {
            self.slots[slot] = live;
        }
    }

    fn release_slot(&mut self, slot: usize) {
        self.slots[slot] = None;
        self.released.push(slot);
        if let Some(ids) = &mut self.stock_ids {
            ids.release(slot);
        }
    }

    fn remove(&mut self, id: UnitId, held: Option<OwnerUnitSlot>) -> bool {
        let Some(slot) = self
            .slots
            .iter()
            .position(|slot| matches!(slot, Some(OwnerUnitSlot::Live(unit)) if *unit == id))
        else {
            return false;
        };
        if held.is_some() {
            self.slots[slot] = held;
        } else {
            self.release_slot(slot);
        }
        true
    }
}

/// One bounded owner pass, with reclamation deferred until after its final slot.
pub(crate) struct OwnerUnitClose {
    owner: PlayerId,
    remaining: std::ops::Range<usize>,
    delayed: Vec<usize>,
}

impl OwnerUnitClose {
    /// Check each slot against current state because visiting a unit can kill its cargo.
    pub(crate) fn next_live(&mut self, units: &UnitStore) -> Option<UnitId> {
        let roster = units.owner_rosters.get(&self.owner)?;
        for slot in self.remaining.by_ref() {
            match &roster.slots[slot] {
                Some(OwnerUnitSlot::Live(id)) if units.contains(*id) => return Some(*id),
                Some(OwnerUnitSlot::Held { .. } | OwnerUnitSlot::HeldUnplaced { .. }) => {
                    self.delayed.push(slot)
                }
                Some(OwnerUnitSlot::Live(_)) | None => {}
            }
        }
        None
    }

    pub(crate) fn finish(self, units: &mut UnitStore) {
        debug_assert!(self.remaining.is_empty());
        if self.delayed.is_empty() {
            return;
        }
        let roster = units.owner_rosters.get_mut(&self.owner).unwrap();
        for slot in self.delayed {
            debug_assert!(matches!(
                roster.slots[slot],
                Some(OwnerUnitSlot::Held { .. } | OwnerUnitSlot::HeldUnplaced { .. })
            ));
            roster.release_slot(slot);
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredUnit {
    #[serde(flatten)]
    unit: Unit,
    #[serde(default, skip_serializing)]
    plot_entry: Option<PlotEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original_owner: Option<PlayerId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PlotEntry {
    plot: PlotId,
    order: u64,
}

impl Serialize for UnitStore {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;

        struct Slots<'a>(&'a Store<UnitId, Shared<StoredUnit>>);

        impl Serialize for Slots<'_> {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_seq(self.0.slots())
            }
        }

        struct PlotEntries<'a>(&'a Store<UnitId, Shared<StoredUnit>>);

        impl Serialize for PlotEntries<'_> {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_map(
                    self.0
                        .iter()
                        .filter_map(|(id, slot)| slot.plot_entry.map(|entry| (id, entry))),
                )
            }
        }

        let has_rosters = !self.owner_rosters.is_empty();
        let has_unplaced = !self.unplaced.is_empty();
        let has_person_entries = !self.person_plot_entries.is_empty();
        let mut saved = serializer.serialize_struct(
            "UnitStore",
            3 + usize::from(has_rosters)
                + usize::from(has_unplaced)
                + usize::from(has_person_entries)
                + usize::from(self.stock_owner_unit_ids)
                + usize::from(self.detached_owner_units.is_some()),
        )?;
        saved.serialize_field("slots", &Slots(&self.store))?;
        saved.serialize_field("last_plot_entry", &self.last_plot_entry)?;
        saved.serialize_field("plot_entries", &PlotEntries(&self.store))?;
        if has_person_entries {
            saved.serialize_field("person_plot_entries", &self.person_plot_entries)?;
        }
        if has_unplaced {
            saved.serialize_field("unplaced", &self.unplaced)?;
        }
        if has_rosters {
            saved.serialize_field("owner_rosters", &self.owner_rosters)?;
        }
        if self.stock_owner_unit_ids {
            saved.serialize_field("stock_owner_unit_ids", &true)?;
        }
        if let Some(detached) = &self.detached_owner_units {
            saved.serialize_field("detached_owner_units", detached)?;
        }
        saved.end()
    }
}

fn deserialize_plot_entries<'de, D, I>(deserializer: D) -> Result<BTreeMap<I, PlotEntry>, D::Error>
where
    D: serde::Deserializer<'de>,
    I: Deserialize<'de> + Ord,
{
    use serde::de::{Error, MapAccess, Visitor};

    struct PlotEntries<I>(std::marker::PhantomData<I>);

    impl<'de, I: Deserialize<'de> + Ord> Visitor<'de> for PlotEntries<I> {
        type Value = BTreeMap<I, PlotEntry>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map from occupant IDs to plot entries")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((id, entry)) = map.next_entry()? {
                if entries.insert(id, entry).is_some() {
                    return Err(A::Error::custom("duplicate plot entry for occupant"));
                }
            }
            Ok(entries)
        }
    }

    deserializer.deserialize_map(PlotEntries(std::marker::PhantomData))
}

impl<'de> Deserialize<'de> for UnitStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Saved {
            #[serde(flatten)]
            store: Store<UnitId, Shared<StoredUnit>>,
            #[serde(default)]
            last_plot_entry: u64,
            #[serde(default, deserialize_with = "deserialize_plot_entries")]
            plot_entries: BTreeMap<UnitId, PlotEntry>,
            #[serde(default, deserialize_with = "deserialize_plot_entries")]
            person_plot_entries: BTreeMap<u32, PlotEntry>,
            #[serde(default)]
            owner_rosters: Option<BTreeMap<PlayerId, Shared<OwnerUnitRoster>>>,
            #[serde(default)]
            stock_owner_unit_ids: bool,
            #[serde(default)]
            unplaced: Shared<BTreeMap<UnitId, UnplacedUnit>>,
            #[serde(default)]
            detached_owner_units: Option<Shared<BTreeSet<UnitId>>>,
        }

        let Saved {
            mut store,
            last_plot_entry,
            plot_entries,
            person_plot_entries,
            owner_rosters,
            stock_owner_unit_ids,
            detached_owner_units,
            unplaced,
        } = Saved::deserialize(deserializer)?;
        // Leave room for future placements even in a snapshot with an authored counter.
        if last_plot_entry > i64::MAX as u64 {
            return Err(serde::de::Error::custom(
                "unit plot entry counter out of range",
            ));
        }
        for (id, entry) in plot_entries {
            let slot = store
                .get_mut(id)
                .ok_or_else(|| serde::de::Error::custom("plot entry for missing unit"))?;
            if slot.plot_entry.is_some_and(|inline| inline != entry) {
                return Err(serde::de::Error::custom(
                    "conflicting plot entries for unit",
                ));
            }
            slot.plot_entry = Some(entry);
        }
        let mut used_orders = BTreeSet::new();
        let unit_entries = store.iter().filter_map(|(_, slot)| slot.plot_entry);
        for entry in unit_entries.chain(person_plot_entries.values().copied()) {
            if entry.order == 0 || entry.order > last_plot_entry || !used_orders.insert(entry.order)
            {
                return Err(serde::de::Error::custom("invalid plot entry order"));
            }
        }
        let owner_rosters = owner_rosters.unwrap_or_else(|| {
            // Older snapshots have no owner information for tombstoned units.
            // Allocate their live units in stable ID order.
            let mut rosters: BTreeMap<PlayerId, Shared<OwnerUnitRoster>> = BTreeMap::new();
            for (id, slot) in store.iter() {
                rosters
                    .entry(slot.unit.owner)
                    .or_default()
                    .insert(id, false);
            }
            rosters
        });
        let units = Self {
            store,
            last_plot_entry,
            person_plot_entries: person_plot_entries.into(),
            owner_rosters: owner_rosters.into(),
            stock_owner_unit_ids,
            detached_owner_units,
            unplaced,
            names: None,
        };
        if !units.owner_rosters_valid(|_| true) {
            return Err(serde::de::Error::custom("invalid owner-local unit roster"));
        }
        Ok(units)
    }
}

impl UnitStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn new_stock() -> Self {
        Self {
            stock_owner_unit_ids: true,
            ..Self::default()
        }
    }

    pub(crate) fn tracks_stock_owner_unit_ids(&self) -> bool {
        self.stock_owner_unit_ids
    }

    fn register_owner_slot(&mut self, owner: PlayerId, id: UnitId) {
        let track_stock_ids = self.tracks_stock_owner_unit_ids();
        self.owner_rosters
            .entry(owner)
            .or_default()
            .insert(id, track_stock_ids);
    }

    /// The stock ID word for a unit's current registration when its allocator history is known.
    pub(crate) fn stock_owner_unit_id(&self, id: UnitId) -> Option<StockOwnerUnitId> {
        let owner = self.registered_owner(id)?;
        self.owner_rosters.get(&owner)?.stock_id(id)
    }

    pub fn insert(&mut self, mut unit: Unit) -> UnitId {
        if let Some(names) = &self.names {
            unit.kind.bind(names);
        }
        let plot_entry = Some(self.next_plot_entry(unit.plot));
        let owner = unit.owner;
        let id = self.store.insert(
            StoredUnit {
                unit,
                plot_entry,
                original_owner: None,
            }
            .into(),
        );
        self.register_owner_slot(owner, id);
        id
    }

    pub(crate) fn insert_unplaced(&mut self, unit: UnplacedUnit) -> UnitId {
        let id = self.store.reserve();
        self.register_owner_slot(unit.owner, id);
        self.unplaced.insert(id, unit);
        id
    }

    pub(crate) fn unplaced(&self, id: UnitId) -> Option<&UnplacedUnit> {
        self.unplaced.get(&id)
    }

    pub(crate) fn unplaced_mut(&mut self, id: UnitId) -> Option<&mut UnplacedUnit> {
        self.unplaced.get_mut(&id)
    }

    /// Enter the map without changing the registration or owner-local slot.
    pub(crate) fn place_unplaced_aircraft(
        &mut self,
        id: UnitId,
        plot: PlotId,
        readiness: UnplacedUnitReadiness,
    ) -> u32 {
        let registration = self.unplaced.remove(&id).expect("registered unplaced unit");
        debug_assert_eq!(registration.formation, UnitFormation::Single);
        let mut unit = Unit {
            owner: registration.owner,
            kind: registration.kind,
            plot,
            religion: registration.religion,
            movement: readiness.movement,
            movement_start: Some(readiness.movement),
            attacks_remaining: readiness.attacks_remaining,
            ..Unit::default()
        };
        let level = if let Some(progress) = registration.upgrade {
            let level = progress.promotion_progress.promotion_level;
            progress.apply_to(&mut unit);
            level
        } else {
            let training = registration.training;
            let progress = training.promotion_progress.unwrap_or_default();
            unit.hp = 100;
            unit.recovery_eligible = Some(false);
            unit.training_experience_percent = training.experience_percent;
            unit.training_movement_bonus = training.movement_bonus;
            unit.permanent_abilities = training.permanent_abilities;
            unit.experience = progress.experience;
            unit.promotions = progress.promotions;
            unit.promotion_ready = progress.promotion_ready;
            progress.promotion_level
        };
        let plot_entry = Some(self.next_plot_entry(plot));
        self.store.fill_reserved(
            id,
            StoredUnit {
                unit,
                plot_entry,
                original_owner: registration.original_owner,
            }
            .into(),
        );
        level
    }

    pub(crate) fn registered_owner(&self, id: UnitId) -> Option<PlayerId> {
        self.get(id)
            .map(|unit| unit.owner)
            .or_else(|| self.unplaced(id).map(|unit| unit.owner))
    }

    pub(crate) fn live_unplaced_units(
        &self,
        owner: PlayerId,
    ) -> impl Iterator<Item = &UnplacedUnit> {
        self.unplaced
            .values()
            .filter(move |unit| unit.owner == owner)
    }

    pub(crate) fn unplaced_religions(&self) -> impl Iterator<Item = ReligionId> + '_ {
        self.unplaced
            .values()
            .chain(self.owner_rosters.values().flat_map(|roster| {
                roster.slots.iter().filter_map(|slot| match slot {
                    Some(OwnerUnitSlot::HeldUnplaced { unplaced, .. }) => Some(unplaced),
                    _ => None,
                })
            }))
            .filter_map(|unit| unit.religion)
    }

    pub(crate) fn remove_unplaced(&mut self, id: UnitId, delayed: bool) -> Option<UnplacedUnit> {
        let unit = self.unplaced.remove(&id)?;
        let held = delayed.then(|| OwnerUnitSlot::HeldUnplaced {
            id,
            unplaced: unit.clone(),
        });
        self.release_owner_slot(unit.owner, id, held);
        Some(unit)
    }

    /// Live units, including unplaced units, in ascending owner-local slot order.
    pub(crate) fn ids_for_owner_in_slot_order(
        &self,
        owner: PlayerId,
    ) -> impl Iterator<Item = UnitId> + '_ {
        self.owner_rosters
            .get(&owner)
            .into_iter()
            .flat_map(|roster| &roster.slots)
            .filter_map(|slot| match slot {
                Some(OwnerUnitSlot::Live(id)) => Some(*id),
                _ => None,
            })
    }

    pub(crate) fn unplaced_units_in_slot_order(
        &self,
        owner: PlayerId,
    ) -> impl Iterator<Item = (UnitId, &UnplacedUnit)> + '_ {
        (!self.unplaced.is_empty())
            .then_some(owner)
            .into_iter()
            .flat_map(move |owner| self.ids_for_owner_in_slot_order(owner))
            .filter_map(|id| self.unplaced(id).map(|unit| (id, unit)))
    }

    pub(crate) fn owner_roster_count(&self, owner: PlayerId) -> usize {
        self.owner_rosters
            .get(&owner)
            .map_or(0, |roster| roster.slots.len() - roster.released.len())
    }

    /// Live units and delayed-death records in ascending owner-local slot order.
    pub(crate) fn owner_roster(
        &self,
        owner: PlayerId,
    ) -> impl Iterator<Item = (UnitId, OwnerRosterUnit<'_>)> {
        self.owner_rosters
            .get(&owner)
            .into_iter()
            .flat_map(|roster| &roster.slots)
            .filter_map(|slot| match slot.as_ref()? {
                OwnerUnitSlot::Live(id) => {
                    let unit = if let Some(unit) = self.get(*id) {
                        OwnerRosterUnit::Placed(unit, None)
                    } else {
                        OwnerRosterUnit::Unplaced(self.unplaced(*id)?, false)
                    };
                    Some((*id, unit))
                }
                OwnerUnitSlot::Held { id, unit, facts } => {
                    Some((*id, OwnerRosterUnit::Placed(unit, Some(*facts))))
                }
                OwnerUnitSlot::HeldUnplaced { id, unplaced } => {
                    Some((*id, OwnerRosterUnit::Unplaced(unplaced, true)))
                }
            })
    }

    /// Map units and their delayed-death records in owner-local slot order.
    pub(crate) fn units_for_owner_in_slot_order_including_held(
        &self,
        owner: PlayerId,
    ) -> impl Iterator<Item = (UnitId, &Unit, Option<HeldUnitFacts>)> + '_ {
        self.owner_roster(owner)
            .filter_map(|(id, unit)| match unit {
                OwnerRosterUnit::Placed(unit, held) => Some((id, unit, held)),
                OwnerRosterUnit::Unplaced(..) => None,
            })
    }

    pub(crate) fn owner_rosters_valid(&self, has_owner: impl Fn(PlayerId) -> bool) -> bool {
        let mut seen = BTreeSet::new();
        for (&owner, roster) in self.owner_rosters.iter() {
            let released: BTreeSet<_> = roster.released.iter().copied().collect();
            if !has_owner(owner)
                || roster.slots.is_empty()
                || released.len() != roster.released.len()
                || released.iter().any(|&slot| slot >= roster.slots.len())
                || !roster.stock_ids_valid(self.stock_owner_unit_ids)
            {
                return false;
            }
            for (slot, unit) in roster.slots.iter().enumerate() {
                let available = released.contains(&slot);
                match unit {
                    Some(OwnerUnitSlot::Live(id))
                        if !available
                            && seen.insert(*id)
                            && (self.get(*id).is_some_and(|u| u.owner == owner)
                                || (self.store.is_tombstone(*id)
                                    && self.unplaced(*id).is_some_and(|u| {
                                        u.owner == owner && u.original_owner.is_none_or(&has_owner)
                                    }))) => {}
                    Some(OwnerUnitSlot::Held { id, unit, facts })
                        if !available
                            && unit.owner == owner
                            && (facts.spy_acquired_promotions == 0 || unit.kind == "spy")
                            && usize::from(facts.spy_acquired_promotions)
                                <= crate::espionage::PROMOTIONS.len()
                            && (self.contains(*id) || self.store.is_tombstone(*id)) => {}
                    Some(OwnerUnitSlot::HeldUnplaced { id, unplaced })
                        if !available
                            && unplaced.owner == owner
                            && unplaced.original_owner.is_none_or(&has_owner)
                            && self.store.is_tombstone(*id)
                            && self.unplaced(*id).is_none() => {}
                    None if available => {}
                    _ => return false,
                }
            }
        }
        if let Some(detached) = &self.detached_owner_units {
            for &id in detached.iter() {
                if !seen.insert(id) || !self.get(id).is_some_and(|unit| unit.kind == "spy") {
                    return false;
                }
            }
        }
        seen.len() == self.len() + self.unplaced.len()
            && self
                .store
                .iter()
                .all(|(_, slot)| slot.original_owner.is_none_or(&has_owner))
    }

    fn release_owner_slot(&mut self, owner: PlayerId, id: UnitId, held: Option<OwnerUnitSlot>) {
        if self
            .owner_rosters
            .get_mut(&owner)
            .is_some_and(|roster| roster.remove(id, held.clone()))
        {
            return;
        }
        // Raw fixture edits can change Unit.owner without transferring the slot.
        self.owner_rosters
            .values_mut()
            .any(|roster| roster.remove(id, held.clone()));
    }

    pub(crate) fn transfer_owner(
        &mut self,
        id: UnitId,
        recipient: PlayerId,
        held: Option<HeldUnitFacts>,
    ) -> Option<&mut Unit> {
        let unit = self.get(id)?;
        let (owner, plot) = (unit.owner, unit.plot);
        if owner != recipient {
            let detached = self
                .detached_owner_units
                .as_ref()
                .is_some_and(|units| units.contains(&id));
            if !detached {
                let stock = held.is_some();
                let held = held.map(|facts| OwnerUnitSlot::Held {
                    id,
                    unit: self.get(id).unwrap().clone().into(),
                    facts,
                });
                self.release_owner_slot(owner, id, held);
                self.register_owner_slot(recipient, id);
                if stock {
                    // Stock ownership transfers replace the unit at its current plot.
                    self.place(id, plot);
                }
            }
            let slot = self.store.get_mut(id).unwrap();
            slot.original_owner.get_or_insert(owner);
            slot.unit.owner = recipient;
        }
        self.get_mut(id)
    }

    pub(crate) fn restore_legacy_detached_units(&mut self, ids: impl IntoIterator<Item = UnitId>) {
        if self.detached_owner_units.is_some() {
            return;
        }
        for id in ids {
            self.detach_owner_slot(id, None);
        }
    }

    pub(crate) fn detached_owner_units(&self) -> Option<&BTreeSet<UnitId>> {
        self.detached_owner_units.as_deref()
    }

    pub(crate) fn detach_owner_slot(&mut self, id: UnitId, held: Option<HeldUnitFacts>) {
        let Some(unit) = self.get(id) else {
            return;
        };
        let owner = unit.owner;
        let held = held.map(|facts| OwnerUnitSlot::Held {
            id,
            unit: unit.clone().into(),
            facts,
        });
        if self
            .detached_owner_units
            .get_or_insert_with(Shared::default)
            .insert(id)
        {
            self.release_owner_slot(owner, id, held);
        }
    }

    pub(crate) fn reattach_owner_slot(&mut self, id: UnitId) {
        if self
            .detached_owner_units
            .as_mut()
            .is_some_and(|units| units.remove(&id))
            && let Some(owner) = self.get(id).map(|unit| unit.owner)
        {
            self.register_owner_slot(owner, id);
        }
    }

    pub(crate) fn begin_owner_unit_close(&self, owner: PlayerId) -> OwnerUnitClose {
        let end = self
            .owner_rosters
            .get(&owner)
            .map_or(0, |roster| roster.slots.len());
        OwnerUnitClose {
            owner,
            remaining: 0..end,
            delayed: Vec::new(),
        }
    }

    /// Move between plots, leaving placement order intact when already at the destination.
    pub(crate) fn relocate(&mut self, id: UnitId, plot: PlotId) -> Option<&mut Unit> {
        if self.get(id)?.plot == plot {
            return self.get_mut(id);
        }
        self.place(id, plot)
    }

    /// Commit a placement, appending even when the destination is the current plot.
    pub(crate) fn place(&mut self, id: UnitId, plot: PlotId) -> Option<&mut Unit> {
        self.get(id)?;
        let entry = self.next_plot_entry(plot);
        let slot = self.store.get_mut(id).unwrap();
        slot.plot_entry = Some(entry);
        slot.unit.plot = plot;
        Some(&mut slot.unit)
    }

    fn next_plot_entry(&mut self, plot: PlotId) -> PlotEntry {
        self.last_plot_entry = self
            .last_plot_entry
            .checked_add(1)
            .expect("plot entry order exhausted");
        PlotEntry {
            plot,
            order: self.last_plot_entry,
        }
    }

    /// Plot residents in entry order. Legacy residents and raw fixture placements
    /// with no matching stamp precede tracked entries in stable unit ID order.
    pub fn ids_at_plot_in_entry_order(&self, plot: PlotId) -> Vec<UnitId> {
        let mut residents: Vec<_> = self
            .units_at_plot_with_order(plot)
            .map(|(id, _, order)| (order, id))
            .collect();
        residents.sort_unstable();
        residents.into_iter().map(|(_, id)| id).collect()
    }

    pub(crate) fn plot_entry_order(&self, id: UnitId) -> Option<u64> {
        let slot = self.store.get(id)?;
        slot.plot_entry
            .filter(|entry| entry.plot == slot.unit.plot)
            .map(|entry| entry.order)
    }

    fn units_at_plot_with_order(
        &self,
        plot: PlotId,
    ) -> impl Iterator<Item = (UnitId, &Unit, Option<u64>)> {
        self.store
            .iter()
            .filter(move |(_, slot)| slot.unit.plot == plot)
            .map(move |(id, slot)| {
                let order = slot
                    .plot_entry
                    .filter(|entry| entry.plot == plot)
                    .map(|entry| entry.order);
                (id, &slot.unit, order)
            })
    }

    pub fn get(&self, id: UnitId) -> Option<&Unit> {
        self.store.get(id).map(|slot| &slot.unit)
    }

    pub(crate) fn original_owner(&self, id: UnitId) -> Option<PlayerId> {
        if let Some(slot) = self.store.get(id) {
            Some(slot.original_owner.unwrap_or(slot.unit.owner))
        } else {
            self.unplaced(id)
                .map(|unit| unit.original_owner.unwrap_or(unit.owner))
        }
    }

    pub(crate) fn restore_original_owner(&mut self, id: UnitId, owner: PlayerId) {
        if let Some(slot) = self.store.get_mut(id) {
            slot.original_owner.get_or_insert(owner);
        } else if let Some(unit) = self.unplaced.get_mut(&id) {
            unit.original_owner.get_or_insert(owner);
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (UnitId, &Unit)> {
        self.store.iter().map(|(id, slot)| (id, &slot.unit))
    }

    pub fn ids(&self) -> impl Iterator<Item = UnitId> + '_ {
        self.store.ids()
    }

    pub fn contains(&self, id: UnitId) -> bool {
        self.store.contains(id)
    }

    pub fn len(&self) -> usize {
        self.store.len()
    }

    pub fn is_empty(&self) -> bool {
        self.store.is_empty()
    }

    pub fn get_mut(&mut self, id: UnitId) -> Option<&mut Unit> {
        self.store.get_mut(id).map(|slot| &mut slot.unit)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (UnitId, &mut Unit)> {
        self.store.iter_mut().map(|(id, slot)| (id, &mut slot.unit))
    }

    pub fn remove(&mut self, id: UnitId) -> Option<Unit> {
        let unit = self.store.remove(id)?.into_inner().unit;
        if !self
            .detached_owner_units
            .as_mut()
            .is_some_and(|detached| detached.remove(&id))
        {
            self.release_owner_slot(unit.owner, id, None);
        }
        Some(unit)
    }

    pub(crate) fn remove_with_delayed_owner_slot(
        &mut self,
        id: UnitId,
        facts: HeldUnitFacts,
    ) -> Option<Shared<Unit>> {
        let unit = Shared::from(self.store.remove(id)?.into_inner().unit);
        if !self
            .detached_owner_units
            .as_mut()
            .is_some_and(|detached| detached.remove(&id))
        {
            self.release_owner_slot(
                unit.owner,
                id,
                Some(OwnerUnitSlot::Held {
                    id,
                    unit: unit.clone(),
                    facts,
                }),
            );
        }
        Some(unit)
    }

    pub(crate) fn bind_types(&mut self, rules: &Ruleset) -> Arc<UnitTypeNames> {
        let names = rules.units.names();
        self.names = Some(Arc::clone(&names));
        for (_, unit) in self.iter_mut() {
            unit.kind.bind(&names);
        }
        for unit in self.unplaced.values_mut() {
            unit.kind.bind(&names);
        }
        names
    }

    pub(crate) fn kind_for_key(&self, key: &str) -> UnitKind {
        self.names
            .as_ref()
            .map_or_else(|| key.into(), |names| names.kind(key))
    }
}

fn permanent_ability_total(
    abilities: &BTreeMap<PermanentUnitAbility, i32>,
    effect: PermanentAbilityEffect,
    base: i64,
) -> i32 {
    let total = abilities
        .iter()
        .filter(|(ability, _)| ability.effect() == effect)
        .map(|(_, &value)| i64::from(value))
        .sum::<i64>();
    base.saturating_add(total)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

impl Unit {
    pub(crate) fn permanent_ability_total(&self, effect: PermanentAbilityEffect, base: i64) -> i32 {
        permanent_ability_total(&self.permanent_abilities, effect, base)
    }

    pub fn training_experience_bonus(&self) -> i32 {
        self.permanent_ability_total(
            PermanentAbilityEffect::TrainingExperience,
            self.training_experience_percent,
        )
    }

    pub fn training_movement_bonus(&self) -> i32 {
        self.permanent_ability_total(
            PermanentAbilityEffect::TrainingMovement,
            i64::from(self.training_movement_bonus),
        )
    }

    /// Whether this unit requests policy attention; actual legal actions remain independent.
    pub fn needs_orders(&self) -> bool {
        self.standing_order == StandingOrder::None
    }

    pub(crate) fn can_wake(&self, stock: bool) -> bool {
        !self.needs_orders()
            && (!stock || self.is_waiting() || self.standing_order.automates_movement())
    }

    pub(crate) fn is_waiting(&self) -> bool {
        matches!(
            self.standing_order,
            StandingOrder::Hold | StandingOrder::Sleep
        ) || self.waiting().is_some_and(|(activity, _)| {
            matches!(
                activity,
                WaitingActivity::Hold | WaitingActivity::Sentry | WaitingActivity::Heal
            )
        })
    }

    pub(crate) fn is_on_sentry(&self) -> bool {
        self.waiting()
            .is_some_and(|(activity, _)| activity == WaitingActivity::Sentry)
    }

    pub(crate) fn waiting(&self) -> Option<(WaitingActivity, Option<WaitingOperation>)> {
        use WaitingActivity::{Operation, Sentry};
        match self.standing_order {
            StandingOrder::Waiting {
                activity,
                operation,
            } => Some((activity, operation)),
            // Older snapshots kept these orders after reaching the cap.
            StandingOrder::Fortify if self.fortified_turns >= 2 => Some((Sentry, None)),
            StandingOrder::Alert if self.fortified_turns >= 2 => {
                Some((Sentry, Some(WaitingOperation::Alert)))
            }
            StandingOrder::Fortify => Some((Operation, Some(WaitingOperation::Fortify))),
            StandingOrder::Alert => Some((Operation, Some(WaitingOperation::Alert))),
            StandingOrder::HealUntilFull => {
                Some((Operation, Some(WaitingOperation::FortifyUntilHealed)))
            }
            _ => None,
        }
    }

    /// A replacement inherits the waiting activity with an empty operation queue.
    pub(crate) fn upgrade_waiting_order(&self) -> StandingOrder {
        match self.standing_order {
            StandingOrder::Hold | StandingOrder::Sleep => self.standing_order,
            _ => match self.waiting() {
                Some((WaitingActivity::Awake, _)) | None => StandingOrder::None,
                Some((WaitingActivity::Hold, _)) => StandingOrder::Hold,
                Some((activity, _)) => StandingOrder::Waiting {
                    activity,
                    operation: None,
                },
            },
        }
    }

    /// An explicit unit order resumes attention without changing rest or allowances.
    pub(crate) fn resume_attention(&mut self) {
        self.standing_order = StandingOrder::None;
    }

    /// Preserve a resting legacy unit's eligibility before a non-movement order.
    pub(crate) fn preserve_legacy_recovery_eligibility(&mut self) {
        if self.activity == UnitActivity::Idle {
            self.recovery_eligible.get_or_insert(true);
        }
    }

    pub(crate) fn mark_activity(&mut self) {
        self.resume_attention();
        if self.activity == UnitActivity::Idle {
            self.activity = UnitActivity::Active;
        }
        self.fortified = false;
        self.fortified_turns = 0;
    }

    pub(crate) fn mark_attack(&mut self) {
        self.mark_activity();
        self.activity = UnitActivity::Attacked;
        self.upgrade_finished_moves = false;
    }

    /// Set an explicit new activation allowance. Costs change only the remainder.
    pub(crate) fn reset_movement(&mut self, allowance: crate::MovementPoints) {
        self.movement = allowance;
        self.movement_start = Some(allowance);
    }

    pub(crate) fn has_full_movement(&self, fallback: crate::MovementPoints) -> bool {
        !self.movement.is_empty() && self.movement == self.movement_start.unwrap_or(fallback)
    }
}
pub use crate::trade::TradeRoute;
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Relationship {
    pub at_war: bool,
    pub open_borders: bool,
    pub alliance: bool,
    pub friendship: bool,
    pub grievances: i32,
    pub peace_until: u32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Diplomacy {
    pub relations: BTreeMap<u64, Relationship>,
}
impl Diplomacy {
    pub fn key(a: PlayerId, b: PlayerId) -> u64 {
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        (u64::from(a.0) << 32) | u64::from(b.0)
    }
    pub fn relation(&self, a: PlayerId, b: PlayerId) -> Option<&Relationship> {
        self.relations.get(&Self::key(a, b))
    }
    pub fn relation_mut(&mut self, a: PlayerId, b: PlayerId) -> &mut Relationship {
        self.relations.entry(Self::key(a, b)).or_default()
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Religion {
    pub founder: PlayerId,
    pub name: String,
    pub beliefs: crate::religion::BeliefSet,
    pub holy_city: Option<CityId>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct World {
    pub camps: BTreeMap<PlotId, crate::npc::Camp>,
    pub era: Era,
    #[serde(default, skip_serializing_if = "crate::setup::StartEra::is_ancient")]
    pub start_era: crate::setup::StartEra,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<crate::setup::DifficultySettings>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub king_builder_grants: BTreeMap<PlayerId, crate::setup::BuilderGrant>,
    pub wonders: BTreeMap<WonderKind, CityId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pillaged_wonders: BTreeSet<WonderKind>,
    #[serde(default)]
    pub wonder_sites: BTreeMap<PlotId, WonderSite>,
    pub religions: Store<ReligionId, Religion>,
    pub climate: i32,
    pub co2: i32,
    pub winner: Option<Victory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domination: Option<crate::systems::DominationState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub religious_victory: Option<crate::systems::ReligiousVictoryState>,
    /// Legacy Diplomatic Victory cache migrated into the ordered stock requirements.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diplomatic_victory: Option<crate::systems::DiplomaticVictoryState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock_activation_victory: Option<crate::systems::StockActivationVictoryState>,
    /// First absolute round without player decisions due to the match limit.
    /// Zero represents No Turn Limit in snapshots.
    pub turn_limit: u32,
    #[serde(default, skip_serializing_if = "VictoryConditions::all_enabled")]
    pub victory_conditions: VictoryConditions,
}

impl World {
    pub fn operational_wonder(&self, kind: &str) -> Option<CityId> {
        self.wonders
            .get(kind)
            .copied()
            .filter(|_| !self.pillaged_wonders.contains(kind))
    }

    pub fn operational_wonders(&self) -> impl Iterator<Item = (&WonderKind, &CityId)> {
        self.wonders
            .iter()
            .filter(|(kind, _)| !self.pillaged_wonders.contains(*kind))
    }

    pub fn finite_turn_limit(&self) -> Option<NonZeroU32> {
        NonZeroU32::new(self.turn_limit)
    }

    pub fn turn_limit_reached(&self, turn: u32) -> bool {
        self.finite_turn_limit()
            .is_some_and(|limit| turn >= limit.get())
    }

    pub(crate) fn turn_limit_reached_without_score(&self, turn: u32) -> bool {
        self.turn_limit_reached(turn) && !self.victory_conditions.is_enabled(VictoryKind::Score)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum VictoryKind {
    Domination,
    Science,
    Culture,
    Religion,
    Diplomacy,
    Score,
}

impl VictoryKind {
    pub const ALL: [Self; 6] = [
        Self::Domination,
        Self::Science,
        Self::Culture,
        Self::Religion,
        Self::Diplomacy,
        Self::Score,
    ];
}

/// The enabled victory conditions for a match. The default enables all six.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VictoryConditions(BTreeSet<VictoryKind>);

impl Default for VictoryConditions {
    fn default() -> Self {
        Self::from_enabled(VictoryKind::ALL)
    }
}

impl VictoryConditions {
    pub fn from_enabled(kinds: impl IntoIterator<Item = VictoryKind>) -> Self {
        Self(kinds.into_iter().collect())
    }

    pub fn is_enabled(&self, kind: VictoryKind) -> bool {
        self.0.contains(&kind)
    }

    pub(crate) fn disable(&mut self, kind: VictoryKind) {
        self.0.remove(&kind);
    }

    pub fn all_enabled(&self) -> bool {
        self.0.len() == VictoryKind::ALL.len()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Victory {
    pub player: PlayerId,
    pub kind: VictoryKind,
    pub turn: u32,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    Decisions,
    WorldCongress(crate::congress::VotingSession),
    Finished,
}

pub(crate) const fn default_teams_share_visibility() -> bool {
    true
}

pub(crate) const fn team_visibility_enabled(enabled: &bool) -> bool {
    *enabled
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Game {
    /// Required authoritative setup facts; loading never regenerates these.
    pub research_layout: crate::research::layout::Layout,
    #[serde(default)]
    pub map_size: MapSize,
    #[serde(default)]
    pub max_religions: Option<u32>,
    #[serde(default)]
    pub flow: crate::engine::Flow,
    pub schema_version: u32,
    pub ruleset_id: String,
    pub seed: u64,
    /// Explicit Map Random Seed recorded at setup. The live stream is `rng.map`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_seed: Option<u64>,
    /// The stock Teams Share Visibility option.
    #[serde(
        default = "default_teams_share_visibility",
        skip_serializing_if = "team_visibility_enabled"
    )]
    pub teams_share_visibility: bool,
    pub turn: u32,
    pub active_player: PlayerId,
    pub phase: Phase,
    pub players: Store<PlayerId, Player>,
    pub cities: Store<CityId, City>,
    pub districts: Store<DistrictId, District>,
    pub units: UnitStore,
    pub board: Board,
    pub diplomacy: Diplomacy,
    pub trade_routes: Store<TradeRouteId, TradeRoute>,
    pub world: World,
    pub rng: RngStreams,
    pub systems: crate::systems::SystemsState,
}

impl Game {
    pub(crate) fn bind_civilization_and_leader_types(&mut self, rules: &Ruleset) {
        for (_, player) in self.players.iter_mut() {
            rules.civilizations.bind_kind(&mut player.civilization);
            rules.leaders.bind_kind(&mut player.leader);
        }
    }

    pub(crate) fn bind_policy_types(&mut self, rules: &Ruleset) {
        for (_, player) in self.players.iter_mut() {
            player.policies.bind(&rules.policies);
        }
    }

    pub(crate) fn bind_building_types(&mut self, rules: &Ruleset) -> Arc<BuildingNames> {
        let names = match &self.systems.building_names {
            Some(names) if names.matches(rules) => Arc::clone(names),
            _ => {
                let names = BuildingNames::new(rules);
                self.systems.building_names = Some(Arc::clone(&names));
                names
            }
        };
        for (_, district) in self.districts.iter_mut() {
            district.buildings.bind(&names);
        }
        for (_, city) in self.cities.iter_mut() {
            for item in city.production_orders_mut() {
                item.bind_building_kind(Some(&names));
            }
        }
        names
    }

    pub(crate) fn building_kind_for_key(&self, key: &str) -> BuildingKind {
        self.systems
            .building_names
            .as_ref()
            .and_then(|names| names.resolve(key).map(|id| names.kind(id)))
            .unwrap_or_else(|| key.into())
    }

    pub(crate) fn unbind_building_types(&mut self) {
        self.systems.building_names = None;
        for (_, district) in self.districts.iter_mut() {
            district.buildings.unbind();
        }
        for (_, city) in self.cities.iter_mut() {
            for item in city.production_orders_mut() {
                if let Production::Building(kind) = item {
                    kind.unbind();
                }
            }
        }
    }

    pub(crate) fn bind_district_types(&mut self, rules: &Ruleset) -> Arc<DistrictTypeNames> {
        let names = match &self.systems.district_types {
            Some(names) if names.matches(rules) => Arc::clone(names),
            _ => {
                let names = DistrictTypeNames::new(rules);
                self.systems.district_types = Some(Arc::clone(&names));
                names
            }
        };
        for (_, district) in self.districts.iter_mut() {
            district.kind.bind(&names);
        }
        for (_, city) in self.cities.iter_mut() {
            for item in city.production_orders_mut() {
                item.bind_district_kind(Some(&names));
            }
        }
        names
    }

    pub(crate) fn district_kind_for_key(&self, key: &str) -> DistrictKind {
        self.systems
            .district_types
            .as_ref()
            .and_then(|names| names.resolve(key).map(|id| names.kind(id)))
            .unwrap_or_else(|| key.into())
    }

    pub(crate) fn unbind_district_types(&mut self) {
        self.systems.district_types = None;
        for (_, district) in self.districts.iter_mut() {
            district.kind.unbind();
        }
        for (_, city) in self.cities.iter_mut() {
            for item in city.production_orders_mut() {
                if let Production::District { kind, .. } = item {
                    kind.unbind();
                }
            }
        }
    }

    pub(crate) fn insert_district(&mut self, mut district: District) -> DistrictId {
        self.bind_district_kind(&mut district.kind);
        if let Some(names) = &self.systems.building_names {
            district.buildings.bind(names);
        }
        let owner = self.cities.get(district.city).map(|city| city.owner);
        self.ensure_stock_district_slots();
        let id = self.districts.insert(district);
        if let (Some(owner), Some(slots)) = (owner, &mut self.systems.district_owner_slots) {
            slots
                .entry(owner)
                .or_default()
                .insert(DistrictSlotSite::District(id));
        }
        id
    }

    pub(crate) fn bind_district_kind(&self, kind: &mut DistrictKind) {
        if let Some(names) = &self.systems.district_types {
            kind.bind(names);
        }
    }

    pub(crate) fn bind_wonder_types(&mut self, rules: &Ruleset) {
        let names = match &self.systems.wonder_types {
            Some(names) if names.matches(rules) => Arc::clone(names),
            _ => {
                let names = WonderTypeNames::new(rules);
                self.systems.wonder_types = Some(Arc::clone(&names));
                names
            }
        };
        for kind in self.plot_wonders_mut() {
            kind.bind(&names);
        }
        self.bind_wonder_records(&names);
    }

    // Placement and observation retain the installed identities of live and remembered plots.
    pub(crate) fn ensure_wonder_types(&mut self, rules: &Ruleset) {
        let Some(names) = self
            .systems
            .wonder_types
            .as_ref()
            .filter(|names| names.matches(rules))
            .cloned()
        else {
            self.bind_wonder_types(rules);
            return;
        };
        self.bind_wonder_records(&names);
    }

    fn bind_wonder_records(&mut self, names: &Arc<WonderTypeNames>) {
        for site in self.world.wonder_sites.values_mut() {
            site.kind.bind(names);
        }
        if self
            .world
            .wonders
            .keys()
            .any(|kind| !kind.is_bound_to(names))
        {
            self.world.wonders = std::mem::take(&mut self.world.wonders)
                .into_iter()
                .map(|(mut kind, city)| {
                    kind.bind(names);
                    (kind, city)
                })
                .collect();
        }
        if self
            .world
            .pillaged_wonders
            .iter()
            .any(|kind| !kind.is_bound_to(names))
        {
            self.world.pillaged_wonders = std::mem::take(&mut self.world.pillaged_wonders)
                .into_iter()
                .map(|mut kind| {
                    kind.bind(names);
                    kind
                })
                .collect();
        }
        for (_, city) in self.cities.iter_mut() {
            for item in city.production_orders_mut() {
                item.bind_wonder_kind(Some(names));
            }
        }
    }

    pub(crate) fn unbind_wonder_types(&mut self) {
        self.systems.wonder_types = None;
        for kind in self.plot_wonders_mut() {
            kind.unbind();
        }
        for site in self.world.wonder_sites.values_mut() {
            site.kind.unbind();
        }
        self.world.wonders = std::mem::take(&mut self.world.wonders)
            .into_iter()
            .map(|(mut kind, city)| {
                kind.unbind();
                (kind, city)
            })
            .collect();
        self.world.pillaged_wonders = std::mem::take(&mut self.world.pillaged_wonders)
            .into_iter()
            .map(|mut kind| {
                kind.unbind();
                kind
            })
            .collect();
        for (_, city) in self.cities.iter_mut() {
            for item in city.production_orders_mut() {
                if let Production::Wonder { kind, .. } = item {
                    kind.unbind();
                }
            }
        }
    }

    fn plot_wonders_mut(&mut self) -> impl Iterator<Item = &mut WonderKind> {
        self.board
            .plots
            .iter_mut()
            .chain(
                self.players
                    .iter_mut()
                    .flat_map(|(_, player)| player.known_plots.values_mut()),
            )
            .filter_map(|tile| tile.wonder.as_mut())
    }

    pub(crate) fn bind_unit_types(&mut self, rules: &Ruleset) -> Arc<UnitTypeNames> {
        let names = self.units.bind_types(rules);
        for (_, city) in self.cities.iter_mut() {
            for item in city.production_orders_mut() {
                item.bind_unit_kind(&self.units);
            }
        }
        names
    }

    pub(crate) fn bind_government_types(&mut self, rules: &Ruleset) {
        let names = self
            .systems
            .government_names
            .get_or_insert_with(|| GovernmentNames::new(rules));
        if !names.matches(rules) {
            *names = GovernmentNames::new(rules);
        }
        for (_, player) in self.players.iter_mut() {
            player.bind_government_types(names);
        }
    }

    pub(crate) fn bind_project_types(&mut self, rules: &Ruleset) -> Arc<ProjectNames> {
        let names = match &self.systems.project_names {
            Some(names) if names.matches(rules) => Arc::clone(names),
            _ => {
                let names = ProjectNames::new(rules);
                self.systems.project_names = Some(Arc::clone(&names));
                names
            }
        };
        for (_, city) in self.cities.iter_mut() {
            city.completed_projects = std::mem::take(&mut city.completed_projects)
                .into_iter()
                .map(|(mut kind, count)| {
                    kind.bind(&names);
                    (kind, count)
                })
                .collect();
        }
        self.bind_project_orders(&names);
        names
    }

    pub(crate) fn ensure_project_types(&mut self, rules: &Ruleset) -> Arc<ProjectNames> {
        let Some(names) = self
            .systems
            .project_names
            .as_ref()
            .filter(|names| names.matches(rules))
            .cloned()
        else {
            return self.bind_project_types(rules);
        };
        self.bind_project_orders(&names);
        names
    }

    fn bind_project_orders(&mut self, names: &Arc<ProjectNames>) {
        for (_, city) in self.cities.iter_mut() {
            for item in city.production_orders_mut() {
                item.bind_project_kind(Some(names));
            }
        }
    }

    pub(crate) fn bind_improvement_types(&mut self, rules: &Ruleset) {
        let names = self
            .systems
            .improvement_types
            .as_ref()
            .filter(|names| names.matches(rules))
            .map_or_else(|| ImprovementTypeNames::new(rules), Arc::clone);
        for improvement in self.improvements_mut() {
            improvement.kind.bind(&names);
        }
        self.systems.improvement_types = Some(names);
    }

    pub(crate) fn ensure_improvement_types(&mut self, rules: &Ruleset) {
        if !self
            .systems
            .improvement_types
            .as_ref()
            .is_some_and(|names| names.matches(rules))
        {
            self.bind_improvement_types(rules);
        }
    }

    pub(crate) fn unbind_improvement_types(&mut self) {
        self.systems.improvement_types = None;
        for improvement in self.improvements_mut() {
            improvement.kind.unbind();
        }
    }

    pub(crate) fn improvement_kind_for_key(&self, key: &str) -> ImprovementKind {
        self.systems
            .improvement_types
            .as_ref()
            .and_then(|names| names.resolve(key).map(|id| names.kind(id)))
            .unwrap_or_else(|| key.into())
    }

    fn improvements_mut(&mut self) -> impl Iterator<Item = &mut Improvement> {
        self.board
            .plots
            .iter_mut()
            .chain(
                self.players
                    .iter_mut()
                    .flat_map(|(_, player)| player.known_plots.values_mut()),
            )
            .filter_map(|tile| tile.improvement.as_mut())
    }

    fn resource_names(&self, rules: &Ruleset) -> Option<&Arc<ResourceTypeNames>> {
        self.players
            .iter()
            .find_map(|(_, player)| player.resources.names())
            .filter(|names| names.matches(rules))
    }

    pub(crate) fn bind_resource_types(&mut self, rules: &Ruleset) -> Arc<ResourceTypeNames> {
        let names = self
            .resource_names(rules)
            .map_or_else(|| ResourceTypeNames::new(rules), Arc::clone);
        for tile in &mut self.board.plots {
            if let Some(resource) = &mut tile.resource {
                resource.bind(&names);
            }
        }
        for (_, player) in self.players.iter_mut() {
            for tile in player.known_plots.values_mut() {
                if let Some(resource) = &mut tile.resource {
                    resource.bind(&names);
                }
            }
        }
        self.bind_resource_balances(&names);
        names
    }

    pub(crate) fn ensure_resource_types(&mut self, rules: &Ruleset) -> Arc<ResourceTypeNames> {
        let Some(names) = self.resource_names(rules).cloned() else {
            return self.bind_resource_types(rules);
        };
        self.bind_resource_balances(&names);
        names
    }

    pub(crate) fn bind_resource_balances(&mut self, names: &Arc<ResourceTypeNames>) {
        for (_, player) in self.players.iter_mut() {
            player.resources.bind(names);
            player.reserved_resources.bind(names);
        }
        for grants in self
            .systems
            .culture
            .people_effects
            .resource_income
            .values_mut()
        {
            grants.bind(names);
        }
    }
}

#[cfg(test)]
mod building_inventory_tests {
    use super::*;
    use crate::rules::BuildingDef;

    fn catalog(keys: &[&str]) -> Arc<BuildingNames> {
        let mut rules = Ruleset::default();
        for key in keys {
            rules
                .buildings
                .insert((*key).into(), BuildingDef::default());
        }
        BuildingNames::new(&rules)
    }

    #[test]
    fn sparse_building_inventory_keeps_status_order_and_snapshot_bytes() {
        use BuildingStatus::{Intact, Pillaged};

        let names = catalog(&["armory", "factory", "monument", "palace"]);
        let mut buildings = BuildingInventory::default();
        assert!(buildings.is_empty());
        assert!(!buildings.pillage_all());
        buildings.bind(&names);
        assert!(buildings.is_empty());
        assert!(!buildings.pillage_all());
        assert_eq!(serde_json::to_vec(&buildings).unwrap(), b"{}");

        buildings.extend(["palace".into(), "armory".into()]);
        buildings.set_pillaged("factory", true);
        buildings.set_pillaged("armory", true);
        buildings.install("armory".into());

        assert_eq!(
            buildings.status_kind(&names.kind(names.resolve("armory").unwrap())),
            Some(Pillaged)
        );
        assert_eq!(
            buildings.status_kind(&names.kind(names.resolve("palace").unwrap())),
            Some(Intact)
        );
        assert_eq!(
            buildings.status_kind(&names.kind(names.resolve("factory").unwrap())),
            None
        );
        assert_eq!(
            buildings
                .installed()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["armory", "palace"]
        );
        assert_eq!(
            buildings.pillaged().map(String::as_str).collect::<Vec<_>>(),
            ["armory"]
        );
        assert_eq!(
            buildings
                .unpillaged()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["palace"]
        );

        let expected = br#"{"armory":"Pillaged","palace":"Intact"}"#;
        assert_eq!(serde_json::to_vec(&buildings).unwrap(), expected);
        let mut loaded: BuildingInventory = serde_json::from_slice(expected).unwrap();
        assert_eq!(
            loaded.status_kind(&names.kind(names.resolve("armory").unwrap())),
            Some(Pillaged)
        );
        loaded.bind(&names);
        assert_eq!(serde_json::to_vec(&loaded).unwrap(), expected);

        assert!(loaded.pillage_all());
        assert!(!loaded.pillage_all());
        loaded.rekey(&BTreeMap::from([("armory".into(), "monument".into())]));
        assert_eq!(
            loaded.status_kind(&names.kind(names.resolve("monument").unwrap())),
            Some(Pillaged)
        );
        assert!(!loaded.is_installed("armory"));
        loaded.remove("palace");
        loaded.set_pillaged("monument", false);
        assert!(loaded.is_unpillaged("monument"));
        assert_eq!(
            loaded.installed().map(String::as_str).collect::<Vec<_>>(),
            ["monument"]
        );

        loaded.install_kind(&"unknown".into());
        assert_eq!(loaded.status("unknown"), Some(Intact));
        assert_eq!(
            loaded.status_kind(&names.kind(names.resolve("monument").unwrap())),
            Some(Intact)
        );
        loaded.remove("unknown");
        loaded.bind(&names);
        assert!(matches!(loaded.0, InstalledBuildings::Bound { .. }));
    }

    #[test]
    fn building_inventory_resolves_foreign_ordinals_by_key() {
        use BuildingStatus::Pillaged;

        let original = catalog(&["armory", "factory", "palace"]);
        let shifted = catalog(&["abbey", "armory", "factory", "palace"]);
        let armory = original.resolve("armory").unwrap();
        let shifted_armory = shifted.resolve("armory").unwrap();
        assert_ne!(armory, shifted_armory);
        assert_eq!(armory, shifted.resolve("abbey").unwrap());

        let mut buildings = BuildingInventory::from(["armory".into(), "palace".into()]);
        buildings.set_pillaged("armory", true);
        buildings.bind(&original);
        assert_eq!(
            buildings.status_kind(&shifted.kind(shifted_armory)),
            Some(Pillaged)
        );
        assert_eq!(
            buildings.status_kind(&shifted.kind(shifted.resolve("abbey").unwrap())),
            None
        );

        let snapshot = serde_json::to_vec(&buildings).unwrap();
        buildings.bind(&shifted);
        assert_eq!(
            buildings.status_kind(&shifted.kind(shifted_armory)),
            Some(Pillaged)
        );
        assert_eq!(
            buildings.status_kind(&original.kind(armory)),
            Some(Pillaged)
        );
        assert_eq!(serde_json::to_vec(&buildings).unwrap(), snapshot);
        buildings.install_kind(&original.kind(original.resolve("factory").unwrap()));
        assert!(buildings.is_unpillaged("factory"));
        buildings.remove("factory");

        let without_armory = catalog(&["factory", "palace"]);
        buildings.bind(&without_armory);
        assert!(matches!(buildings.0, InstalledBuildings::Named(_)));
        assert_eq!(
            buildings.status_kind(&original.kind(armory)),
            Some(Pillaged)
        );
        assert_eq!(serde_json::to_vec(&buildings).unwrap(), snapshot);
    }
}

#[cfg(test)]
mod plot_entry_tests {
    use super::{PlotId, Unit, UnitId, UnitStore};

    fn resident(plot: PlotId) -> Unit {
        Unit {
            plot,
            ..Unit::default()
        }
    }

    #[test]
    fn plot_entries_follow_real_relocations_and_survive_serialization() {
        let home = PlotId(1);
        let other = PlotId(2);
        let mut units = UnitStore::new();
        let first = units.insert(resident(home));
        let second = units.insert(resident(home));
        assert_eq!(units.ids_at_plot_in_entry_order(home), vec![first, second]);

        units.relocate(first, other).unwrap();
        assert_eq!(units.ids_at_plot_in_entry_order(home), vec![second]);
        assert_eq!(units.ids_at_plot_in_entry_order(other), vec![first]);
        units.relocate(first, home).unwrap();
        units.relocate(second, home).unwrap().hp = 50;
        assert_eq!(units.ids_at_plot_in_entry_order(home), vec![second, first]);

        let newest = units.insert(resident(home));
        units.remove(newest).unwrap();
        let last_plot_entry = units.last_plot_entry;
        let snapshot = serde_json::to_string(&units).unwrap();
        let wire: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(
            wire["slots"],
            serde_json::json!([units.get(first), units.get(second), null])
        );
        assert_eq!(
            wire["plot_entries"],
            serde_json::json!({
                "0": {"plot": 1, "order": 4},
                "1": {"plot": 1, "order": 2},
            })
        );
        assert_eq!(wire["last_plot_entry"], 5);
        let mut resumed: UnitStore = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(resumed.last_plot_entry, last_plot_entry);
        assert_eq!(
            resumed.ids_at_plot_in_entry_order(home),
            vec![second, first]
        );
        assert_eq!(resumed.get(second).unwrap().hp, 50);
        assert!(!resumed.contains(newest));

        let replacement = resumed.insert(resident(home));
        assert!(replacement > newest);
        assert_eq!(resumed.last_plot_entry, last_plot_entry + 1);
        assert_eq!(
            resumed.ids_at_plot_in_entry_order(home),
            vec![second, first, replacement]
        );
    }

    #[test]
    fn plot_entries_accept_legacy_slots_and_raw_fixture_placements() {
        let home = PlotId(1);
        let other = PlotId(2);
        let legacy = serde_json::json!({"slots": [resident(home), resident(home)]});
        let mut units: UnitStore = serde_json::from_value(legacy).unwrap();
        let first = UnitId(0);
        let second = UnitId(1);
        let third = units.insert(resident(other));
        let fourth = units.insert(resident(home));
        units.get_mut(third).unwrap().plot = home;
        assert_eq!(
            units.ids_at_plot_in_entry_order(home),
            vec![first, second, third, fourth]
        );
        assert!(units.ids_at_plot_in_entry_order(other).is_empty());

        units.relocate(first, other).unwrap();
        units.relocate(first, home).unwrap();
        assert_eq!(
            units.ids_at_plot_in_entry_order(home),
            vec![second, third, fourth, first]
        );
        let value = serde_json::to_value(&units).unwrap();
        assert_eq!(value["slots"][0]["plot"], home.0);
        let resumed: UnitStore = serde_json::from_value(value).unwrap();
        assert_eq!(
            resumed.ids_at_plot_in_entry_order(home),
            vec![second, third, fourth, first]
        );
    }

    #[test]
    fn plot_entries_migrate_inline_stamps() {
        let home = PlotId(1);
        let mut returning = serde_json::to_value(resident(home)).unwrap();
        returning["plot_entry"] = serde_json::json!({"plot": 1, "order": 4});
        let mut waiting = serde_json::to_value(resident(home)).unwrap();
        waiting["plot_entry"] = serde_json::json!({"plot": 1, "order": 2});
        let inline = serde_json::json!({
            "slots": [returning, null, waiting],
            "last_plot_entry": 5,
        });
        let mut resumed: UnitStore = serde_json::from_value(inline).unwrap();
        assert_eq!(
            resumed.ids_at_plot_in_entry_order(home),
            vec![UnitId(2), UnitId(0)]
        );
        let migrated = serde_json::to_value(&resumed).unwrap();
        assert_eq!(
            migrated["slots"],
            serde_json::json!([resident(home), null, resident(home)])
        );
        assert_eq!(migrated["plot_entries"]["0"]["order"], 4);
        assert_eq!(migrated["plot_entries"]["2"]["order"], 2);
        assert_eq!(resumed.insert(resident(home)), UnitId(3));
        assert_eq!(resumed.last_plot_entry, 6);
    }

    #[test]
    fn plot_entries_reject_invalid_serialized_orders() {
        let mut units = UnitStore::new();
        units.insert(resident(PlotId(1)));
        units.insert(resident(PlotId(2)));
        let removed = units.insert(resident(PlotId(2)));
        units.remove(removed).unwrap();
        let valid = serde_json::to_value(units).unwrap();
        for order in [0, 2, 4] {
            let mut invalid = valid.clone();
            invalid["plot_entries"]["0"]["order"] = order.into();
            assert!(serde_json::from_value::<UnitStore>(invalid).is_err());
        }
        for missing in ["2", "3"] {
            let mut invalid = valid.clone();
            invalid["plot_entries"][missing] = serde_json::json!({"plot": 2, "order": 3});
            assert!(serde_json::from_value::<UnitStore>(invalid).is_err());
        }
        let mut invalid = valid.clone();
        invalid["slots"][0]["plot_entry"] = serde_json::json!({"plot": 2, "order": 1});
        assert!(serde_json::from_value::<UnitStore>(invalid).is_err());
        let mut invalid = valid.clone();
        invalid["last_plot_entry"] = u64::MAX.into();
        assert!(serde_json::from_value::<UnitStore>(invalid).is_err());

        let duplicate_key = format!(
            r#"{{"slots":{},"last_plot_entry":3,"plot_entries":{{"0":{{"plot":1,"order":1}},"0":{{"plot":1,"order":3}}}}}}"#,
            valid["slots"],
        );
        assert!(
            serde_json::from_str::<UnitStore>(&duplicate_key)
                .unwrap_err()
                .to_string()
                .contains("duplicate plot entry for occupant")
        );
    }
}

#[cfg(test)]
mod owner_unit_roster_tests {
    use super::{HeldUnitFacts, PlayerId, Unit, UnitStore};

    fn resident(owner: PlayerId) -> Unit {
        Unit {
            owner,
            ..Unit::default()
        }
    }

    #[test]
    fn owner_unit_slots_reuse_in_release_order_and_transfer_between_rosters() {
        let (first_owner, second_owner) = (PlayerId(0), PlayerId(1));
        let mut units = UnitStore::new();
        let first = units.insert(resident(first_owner));
        let second = units.insert(resident(first_owner));
        let third = units.insert(resident(first_owner));
        let other = units.insert(resident(second_owner));
        units.remove(second).unwrap();
        units.remove(first).unwrap();
        let snapshot = serde_json::to_value(&units).unwrap();
        let mut units: UnitStore = serde_json::from_value(snapshot).unwrap();
        let replacement = units.insert(resident(first_owner));
        assert!(replacement > other);
        assert_eq!(
            units
                .ids_for_owner_in_slot_order(first_owner)
                .collect::<Vec<_>>(),
            [replacement, third],
        );
        units.transfer_owner(other, first_owner, None).unwrap();
        assert_eq!(
            units
                .ids_for_owner_in_slot_order(first_owner)
                .collect::<Vec<_>>(),
            [replacement, other, third],
        );
        assert!(
            units
                .ids_for_owner_in_slot_order(second_owner)
                .next()
                .is_none()
        );
        assert_eq!(units.get(other).unwrap().owner, first_owner);
        assert!(units.owner_rosters_valid(|_| true));
    }

    #[test]
    fn owner_unit_slots_migrate_absent_metadata_and_reject_mismatched_membership() {
        let (first_owner, second_owner) = (PlayerId(0), PlayerId(1));
        let mut units = UnitStore::new();
        let first = units.insert(resident(first_owner));
        let other = units.insert(resident(second_owner));
        let last = units.insert(resident(first_owner));
        let mut legacy = serde_json::to_value(&units).unwrap();
        legacy.as_object_mut().unwrap().remove("owner_rosters");
        let mut resumed: UnitStore = serde_json::from_value(legacy).unwrap();
        assert_eq!(
            resumed
                .ids_for_owner_in_slot_order(first_owner)
                .collect::<Vec<_>>(),
            [first, last],
        );
        let expected = serde_json::to_value(&resumed).unwrap();
        resumed.restore_legacy_detached_units([]);
        assert_eq!(serde_json::to_value(&resumed).unwrap(), expected);
        let mut malformed = expected;
        malformed["owner_rosters"]["0"]["slots"][0] = serde_json::json!(other);
        assert!(serde_json::from_value::<UnitStore>(malformed).is_err());
    }

    #[test]
    fn delayed_owner_slots_hold_units_until_ascending_cleanup() {
        let (owner, recipient) = (PlayerId(0), PlayerId(1));
        let mut units = UnitStore::new();
        let first = units.insert(resident(owner));
        let second = units.insert(Unit {
            kind: "spy".into(),
            ..resident(owner)
        });
        let third = units.insert(resident(owner));
        let facts = HeldUnitFacts {
            resource_exempt: true,
            ..Default::default()
        };
        units
            .remove_with_delayed_owner_slot(
                second,
                HeldUnitFacts {
                    spy_acquired_promotions: 2,
                    ..facts
                },
            )
            .unwrap();
        units.remove_with_delayed_owner_slot(first, facts).unwrap();
        units.transfer_owner(third, recipient, Some(facts)).unwrap();
        let replacement = units.insert(resident(owner));
        assert!(!units.contains(first));
        assert_eq!(
            units.ids_for_owner_in_slot_order(owner).collect::<Vec<_>>(),
            [replacement],
        );
        assert_eq!(
            units
                .ids_for_owner_in_slot_order(recipient)
                .collect::<Vec<_>>(),
            [third],
        );
        let snapshot = serde_json::to_value(&units).unwrap();
        let mut units: UnitStore = serde_json::from_value(snapshot).unwrap();
        assert_eq!(
            units
                .units_for_owner_in_slot_order_including_held(owner)
                .map(|(id, unit, held)| (
                    id,
                    unit.owner,
                    held.is_some_and(|facts| facts.resource_exempt),
                    held.map_or(0, |facts| facts.spy_acquired_promotions),
                ))
                .collect::<Vec<_>>(),
            [
                (first, owner, true, 0),
                (second, owner, true, 2),
                (third, owner, true, 0),
                (replacement, owner, false, 0)
            ],
        );
        let mut close = units.begin_owner_unit_close(recipient);
        assert_eq!(close.next_live(&units), Some(third));
        assert_eq!(close.next_live(&units), None);
        close.finish(&mut units);
        assert_eq!(
            units
                .units_for_owner_in_slot_order_including_held(owner)
                .count(),
            4
        );
        let mut close = units.begin_owner_unit_close(owner);
        assert_eq!(close.next_live(&units), Some(replacement));
        assert_eq!(close.next_live(&units), None);
        close.finish(&mut units);
        let reused_last = units.insert(resident(owner));
        let reused_second = units.insert(resident(owner));
        assert_eq!(
            units.ids_for_owner_in_slot_order(owner).collect::<Vec<_>>(),
            [reused_second, reused_last, replacement],
        );
        assert!(units.owner_rosters_valid(|_| true));
    }
}

#[cfg(test)]
mod activity_tests {
    use super::{Unit, UnitActivity};
    use crate::MovementPoints;
    #[test]
    fn allowance_resets_are_not_activity_resets() {
        let mut unit = Unit::default();
        unit.reset_movement(MovementPoints::from_whole(4));
        assert_eq!(unit.activity, UnitActivity::Idle);
        unit.fortified = true;
        unit.fortified_turns = 2;
        unit.mark_activity();
        unit.reset_movement(MovementPoints::from_whole(4));
        assert_eq!(unit.activity, UnitActivity::Active);
        assert!(!unit.fortified);
        assert_eq!(unit.fortified_turns, 0);
        unit.mark_attack();
        unit.mark_activity();
        unit.reset_movement(MovementPoints::from_whole(4));
        assert_eq!(unit.activity, UnitActivity::Attacked);
    }
}
