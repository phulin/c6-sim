use crate::research::membership::{CivicId, ResearchMembership, TechnologyId};
pub use crate::rules::{
    BuildingKind, CivilizationKind, GovernmentKind, InstalledPolicies, LeaderKind, PolicyKind,
    ProjectKind, compiled_districts::DistrictKind, compiled_improvements::ImprovementKind,
    compiled_resources::ResourceKind, compiled_units::UnitKind, compiled_wonders::WonderKind,
};
use crate::{
    hex::{Board, HexGeometry},
    ids::*,
    modifier::{Modifier, YieldChannel},
    resources::ResourceBalances,
    rng::RngStreams,
    rules::{PolicySlot, Ruleset},
    store::Store,
};
use serde::{Deserialize, Serialize, ser::SerializeMap};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

pub(crate) mod bookkeeping;
mod district_slots;
pub(crate) use district_slots::{DistrictOwnerSlots, DistrictSlotSite};
pub(crate) mod improvement_ownership;
mod known_plots;
mod owner_unit_ids;
#[cfg(test)]
mod owner_unit_kind_counts;
mod plot_entries;
pub(crate) use plot_entries::MainPlotOccupant;
mod shared;
mod sight_membership;
mod treasury;
pub(crate) use unit_plot_roster::UnitPlotRoster;
mod unit_plot_roster;
pub use improvement_ownership::ImprovementOwnership;
pub use known_plots::{KnownPlotEntry, KnownPlotIter, KnownPlots, RememberedPlotMap};
use owner_unit_ids::{StockOwnerUnitId, StockOwnerUnitIds};
pub use shared::Shared;
pub use sight_membership::SightMembership;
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
    /// Whether activation charges recurring Gold upkeep and checks for bankruptcy.
    pub const fn uses_gold_budget(self) -> bool {
        !matches!(self, Self::Barbarian)
    }
}
/// Identity carried by a player seat. Stock civilization definitions apply to major identities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerCivilization {
    Major(CivilizationKind),
    CityState(crate::diplomacy::CityStateIdentity),
    RandomCityState,
    Barbarian,
}

impl PlayerCivilization {
    pub fn key(&self) -> &str {
        match self {
            Self::Major(kind) => kind.as_str(),
            Self::CityState(identity) => identity.key(),
            Self::RandomCityState => "city_state",
            Self::Barbarian => "barbarian",
        }
    }
}

impl Player {
    pub fn major_civilization(&self) -> Option<CivilizationKind> {
        match self.civilization {
            Some(PlayerCivilization::Major(kind)) => Some(kind),
            _ => None,
        }
    }

    /// Signed stock available for new commitments and other spending.
    pub fn available_resource(&self, resource: ResourceKind) -> i32 {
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
    #[serde(with = "crate::rules::compiled_civilizations::optional_player_civilization_key")]
    pub civilization: Option<PlayerCivilization>,
    #[serde(with = "crate::rules::compiled_civilizations::optional_leader_key")]
    pub leader: Option<LeaderKind>,
    pub kind: PlayerKind,
    /// Explicit team identity. Unassigned players are independent.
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
    #[serde(with = "crate::rules::compiled_governments::optional_government_key")]
    pub government: Option<GovernmentKind>,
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
    pub known_plots: KnownPlots,
    pub discovered: SightMembership,
    pub visible: Shared<SightMembership>,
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
    pub pantheon: Option<crate::religion::BeliefId>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub district_adjacency_modifiers: Vec<crate::modifier::recipient::DistrictAdjacencyAdjustment>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Governor {
    #[serde(with = "crate::diplomacy::governor_key")]
    pub kind: crate::diplomacy::GovernorKind,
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
    /// Missing in saves from before majority settlement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub religion_status: Option<CityReligionStatus>,
    #[serde(default, with = "crate::diplomacy::optional_governor_key")]
    pub governor: Option<crate::diplomacy::GovernorKind>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub district_adjacency_modifiers: Vec<crate::modifier::recipient::DistrictAdjacencyAdjustment>,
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
    pub fn new(kind: UnitKind, formation: UnitFormation) -> Self {
        Self { kind, formation }
    }
}
impl From<UnitKind> for UnitOrder {
    fn from(kind: UnitKind) -> Self {
        Self::new(kind, UnitFormation::Single)
    }
}
impl From<&UnitOrder> for UnitOrder {
    fn from(order: &UnitOrder) -> Self {
        order.clone()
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

    pub fn building_operational(&self, key: BuildingKind) -> bool {
        crate::production::district_operational(self) && self.buildings.is_unpillaged(key)
    }

    pub fn operating_buildings(&self) -> impl Iterator<Item = BuildingKind> {
        crate::production::district_operational(self)
            .then(|| self.buildings.unpillaged())
            .into_iter()
            .flatten()
    }

    /// Installed buildings that supply their own information and modifiers.
    pub(crate) fn intact_buildings(&self) -> impl Iterator<Item = BuildingKind> {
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

const _: () = assert!(BuildingKind::ALL.len() <= u128::BITS as usize);

impl BuildingKind {
    pub(crate) const fn membership_bit(self) -> u128 {
        1 << self.index()
    }

    pub(crate) fn in_membership_mask(mut mask: u128) -> impl Iterator<Item = Self> {
        std::iter::from_fn(move || {
            if mask == 0 {
                return None;
            }
            let kind = Self::ALL[mask.trailing_zeros() as usize];
            mask &= mask - 1;
            Some(kind)
        })
    }
}

/// The district owns all installed buildings in content-key order.
/// Exact installed and intact membership, with repair metadata for damaged buildings.
#[derive(Clone, Debug, Default)]
pub struct BuildingInventory {
    installed: u128,
    intact: u128,
    repair_baselines: BTreeMap<BuildingKind, u32>,
}

impl Serialize for BuildingInventory {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut entries = serializer.serialize_map(Some(self.installed.count_ones() as usize))?;
        for kind in self.installed() {
            entries.serialize_entry(&kind, &self.entry(kind))?;
        }
        entries.end()
    }
}

impl<'de> Deserialize<'de> for BuildingInventory {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entries = BTreeMap::<BuildingKind, BuildingEntry>::deserialize(deserializer)?;
        let mut inventory = Self::default();
        for (kind, entry) in entries {
            inventory.write_entry(kind, entry);
        }
        Ok(inventory)
    }
}

impl BuildingInventory {
    pub fn status(&self, kind: BuildingKind) -> Option<BuildingStatus> {
        self.is_installed(kind).then(|| self.installed_status(kind))
    }

    fn installed_status(&self, kind: BuildingKind) -> BuildingStatus {
        if self.is_unpillaged(kind) {
            BuildingStatus::Intact
        } else {
            BuildingStatus::Pillaged
        }
    }

    /// Whole Production already invested at the time of damage.
    pub(crate) fn repair_baseline(&self, kind: BuildingKind) -> Option<u32> {
        self.repair_baselines.get(&kind).copied()
    }

    pub fn is_installed(&self, kind: BuildingKind) -> bool {
        self.installed & kind.membership_bit() != 0
    }

    pub fn is_unpillaged(&self, kind: BuildingKind) -> bool {
        self.intact & kind.membership_bit() != 0
    }

    pub fn is_pillaged(&self, kind: BuildingKind) -> bool {
        self.installed & !self.intact & kind.membership_bit() != 0
    }

    pub fn is_empty(&self) -> bool {
        self.installed == 0
    }

    pub(crate) fn membership_mask(&self, include_pillaged: bool) -> u128 {
        if include_pillaged {
            self.installed
        } else {
            self.intact
        }
    }

    pub fn installed(&self) -> impl Iterator<Item = BuildingKind> + '_ {
        BuildingKind::in_membership_mask(self.installed)
    }

    pub fn unpillaged(&self) -> impl Iterator<Item = BuildingKind> + '_ {
        BuildingKind::in_membership_mask(self.intact)
    }

    pub fn pillaged(&self) -> impl Iterator<Item = BuildingKind> + '_ {
        BuildingKind::in_membership_mask(self.installed & !self.intact)
    }

    fn entry(&self, kind: BuildingKind) -> BuildingEntry {
        if let Some(repair_baseline) = self.repair_baseline(kind) {
            BuildingEntry::Damaged { repair_baseline }
        } else {
            BuildingEntry::Status(self.installed_status(kind))
        }
    }

    fn write_entry(&mut self, kind: BuildingKind, entry: BuildingEntry) {
        let bit = kind.membership_bit();
        self.installed |= bit;
        self.intact &= !bit;
        match entry {
            BuildingEntry::Status(status) => {
                self.repair_baselines.remove(&kind);
                if status == BuildingStatus::Intact {
                    self.intact |= bit;
                }
            }
            BuildingEntry::Damaged { repair_baseline } => {
                self.repair_baselines.insert(kind, repair_baseline);
            }
        }
    }

    pub fn install(&mut self, kind: BuildingKind) {
        let bit = kind.membership_bit();
        self.intact |= bit & !self.installed;
        self.installed |= bit;
    }

    /// Ownership conversion preserves the installed damage status.
    pub(crate) fn rekey(&mut self, kinds: &BTreeMap<BuildingKind, BuildingKind>) {
        let previous = std::mem::take(self);
        for kind in previous.installed() {
            let replacement = kinds.get(&kind).copied().unwrap_or(kind);
            self.write_entry(replacement, previous.entry(kind));
        }
    }

    pub fn remove(&mut self, kind: BuildingKind) {
        let bit = kind.membership_bit();
        self.installed &= !bit;
        self.intact &= !bit;
        self.repair_baselines.remove(&kind);
    }

    pub fn set_pillaged(&mut self, kind: BuildingKind, pillaged: bool) {
        if self.is_installed(kind) && self.is_pillaged(kind) != pillaged {
            self.write_entry(
                kind,
                BuildingEntry::Status(if pillaged {
                    BuildingStatus::Pillaged
                } else {
                    BuildingStatus::Intact
                }),
            );
        }
    }

    pub(crate) fn set_repair_baseline(&mut self, kind: BuildingKind, repair_baseline: u32) {
        if self.is_installed(kind) {
            self.write_entry(kind, BuildingEntry::Damaged { repair_baseline });
        }
    }

    pub fn pillage_all(&mut self) -> bool {
        std::mem::take(&mut self.intact) != 0
    }
}

impl Extend<BuildingKind> for BuildingInventory {
    fn extend<I: IntoIterator<Item = BuildingKind>>(&mut self, iter: I) {
        for kind in iter {
            self.install(kind);
        }
    }
}

impl FromIterator<BuildingKind> for BuildingInventory {
    fn from_iter<I: IntoIterator<Item = BuildingKind>>(iter: I) -> Self {
        let mut inventory = Self::default();
        inventory.extend(iter);
        inventory
    }
}

impl<const N: usize> From<[BuildingKind; N]> for BuildingInventory {
    fn from(kinds: [BuildingKind; N]) -> Self {
        kinds.into_iter().collect()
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
    pub(crate) fn eligible_for(self, key: UnitKind, definition: &crate::rules::UnitDef) -> bool {
        use crate::rules::UnitClass::*;
        use PermanentUnitAbility::*;

        let class = definition.class;
        // The Keshig shares the Ranged promotion class, but has its own stock ability tags.
        let keshig = key == UnitKind::Keshig;
        let infantry = !keshig && matches!(class, AntiCavalry | Melee | Ranged);
        let cavalry = matches!(class, HeavyCavalry | LightCavalry);
        let siege = class == Siege;
        let recon = class == Recon;
        let aircraft = matches!(class, AirFighter | AirBomber);
        let naval_combat = matches!(class, NavalMelee | NavalRanged | NavalRaider);
        match self {
            BarracksExperience => infantry,
            BasilikoiPaidesExperience => infantry || siege || key == UnitKind::Hetairoi,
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
/// Stable unit instances with stock unit kinds.
#[derive(Clone, Debug, Default)]
pub struct UnitStore {
    store: Store<UnitId, Shared<StoredUnit>>,
    presence: bookkeeping::UnitPresence,
    last_plot_entry: u64,
    person_plot_entries: Shared<BTreeMap<u32, PlotEntry>>,
    unplaced: Shared<BTreeMap<UnitId, UnplacedUnit>>,
    owner_rosters: Shared<BTreeMap<PlayerId, Shared<OwnerUnitRoster>>>,
    /// Derived from the rosters, including held and unplaced registrations.
    registered_kinds: UnitKindPresence,
    /// Saves without this marker have unknown stock allocator histories.
    stock_owner_unit_ids: bool,
    detached_owner_units: Option<Shared<BTreeSet<UnitId>>>,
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
        target: UnitKind,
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
    #[serde(skip)]
    kind_counts: OwnerUnitKindCounts,
}

const UNIT_KINDS_PER_WORD: usize = u64::BITS as usize;

#[derive(Clone, Copy, Debug, Default)]
struct UnitKindPresence([u64; UnitKind::ALL.len().div_ceil(UNIT_KINDS_PER_WORD)]);

impl UnitKindPresence {
    fn insert(&mut self, kind: UnitKind) {
        let index = kind.index();
        self.0[index / UNIT_KINDS_PER_WORD] |= 1 << (index % UNIT_KINDS_PER_WORD);
    }

    fn remove(&mut self, kind: UnitKind) {
        let index = kind.index();
        self.0[index / UNIT_KINDS_PER_WORD] &= !(1 << (index % UNIT_KINDS_PER_WORD));
    }
}

#[derive(Clone, Debug)]
struct OwnerUnitKindCounts {
    counts: [u32; UnitKind::ALL.len()],
}

impl Default for OwnerUnitKindCounts {
    fn default() -> Self {
        Self {
            counts: [0; UnitKind::ALL.len()],
        }
    }
}

impl OwnerUnitKindCounts {
    fn register(&mut self, kind: UnitKind) {
        self.counts[kind.index()] += 1;
    }

    fn release(&mut self, kind: UnitKind) -> bool {
        let count = &mut self.counts[kind.index()];
        *count -= 1;
        *count == 0
    }

    fn get(&self, kind: UnitKind) -> u32 {
        self.counts[kind.index()]
    }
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

impl OwnerUnitSlot {
    fn held_kind(&self) -> Option<UnitKind> {
        match self {
            Self::Live(_) => None,
            Self::Held { unit, .. } => Some(unit.kind),
            Self::HeldUnplaced { unplaced, .. } => Some(unplaced.kind),
        }
    }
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
    fn insert(&mut self, id: UnitId, kind: UnitKind, track_stock_ids: bool) {
        self.kind_counts.register(kind);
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

    fn release_slot(&mut self, slot: usize, kind: UnitKind) -> bool {
        self.slots[slot] = None;
        self.released.push(slot);
        if let Some(ids) = &mut self.stock_ids {
            ids.release(slot);
        }
        self.kind_counts.release(kind)
    }

    /// Return `None` if the slot was absent, or whether this was the last release of the kind.
    fn remove(&mut self, id: UnitId, kind: UnitKind, held: Option<OwnerUnitSlot>) -> Option<bool> {
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, Some(OwnerUnitSlot::Live(unit)) if *unit == id))?;
        if held.is_some() {
            self.slots[slot] = held;
            Some(false)
        } else {
            Some(self.release_slot(slot, kind))
        }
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
        for slot in self.delayed {
            let roster = units.owner_rosters.get_mut(&self.owner).unwrap();
            let kind = roster.slots[slot]
                .as_ref()
                .and_then(OwnerUnitSlot::held_kind)
                .expect("delayed owner slot");
            if roster.release_slot(slot, kind) {
                units.clear_registered_kind_if_absent(kind);
            }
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
    #[serde(skip)]
    registered_kind: UnitKind,
}

impl StoredUnit {
    fn plot_and_kind_edit(&self) -> (PlotId, bool) {
        (self.unit.plot, self.unit.kind != self.registered_kind)
    }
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
                    .insert(id, slot.unit.kind, false);
            }
            rosters
        });
        let mut presence = bookkeeping::UnitPresence::default();
        for (id, slot) in store.iter() {
            presence.insert(id, slot.unit.plot);
        }
        let mut units = Self {
            store,
            presence,
            last_plot_entry,
            person_plot_entries: person_plot_entries.into(),
            owner_rosters: owner_rosters.into(),
            registered_kinds: UnitKindPresence::default(),
            stock_owner_unit_ids,
            detached_owner_units,
            unplaced,
        };
        if !units.owner_rosters_valid(|_| true) {
            return Err(serde::de::Error::custom("invalid owner-local unit roster"));
        }
        units.rebuild_owner_kind_counts();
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

    fn register_owner_slot(&mut self, owner: PlayerId, id: UnitId, kind: UnitKind) {
        let track_stock_ids = self.tracks_stock_owner_unit_ids();
        self.owner_rosters
            .entry(owner)
            .or_default()
            .insert(id, kind, track_stock_ids);
        self.registered_kinds.insert(kind);
    }

    /// The stock ID word for a unit's current registration when its allocator history is known.
    pub(crate) fn stock_owner_unit_id(&self, id: UnitId) -> Option<StockOwnerUnitId> {
        let owner = self.registered_owner(id)?;
        self.owner_rosters.get(&owner)?.stock_id(id)
    }

    pub fn insert(&mut self, unit: Unit) -> UnitId {
        self.sync_plot_presence();
        let plot_entry = Some(self.next_plot_entry(unit.plot));
        let plot = unit.plot;
        let owner = unit.owner;
        let kind = unit.kind;
        let id = self.store.insert(
            StoredUnit {
                unit,
                plot_entry,
                original_owner: None,
                registered_kind: kind,
            }
            .into(),
        );
        self.presence.insert(id, plot);
        self.register_owner_slot(owner, id, kind);
        id
    }

    pub(crate) fn insert_unplaced(&mut self, unit: UnplacedUnit) -> UnitId {
        let id = self.store.reserve();
        self.register_owner_slot(unit.owner, id, unit.kind);
        self.unplaced.insert(id, unit);
        id
    }

    pub(crate) fn unplaced(&self, id: UnitId) -> Option<&UnplacedUnit> {
        self.unplaced.get(&id)
    }

    /// Edit progression and readiness without changing the owner or registered kind.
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
        self.sync_plot_presence();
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
                registered_kind: registration.kind,
            }
            .into(),
        );
        self.presence.insert(id, plot);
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
        self.release_owner_slot(unit.owner, id, unit.kind, held);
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

    /// Exact registered kind, including unplaced units and unreleased delayed deaths.
    pub(crate) fn owner_unit_kind_count(&self, owner: PlayerId, kind: UnitKind) -> u32 {
        let Some(roster) = self.owner_rosters.get(&owner) else {
            return 0;
        };
        if self.presence.has_kind_edits(self) {
            // Public mutable borrows may edit a kind before the next mutable refresh.
            return self
                .owner_roster(owner)
                .filter(|(_, unit)| *unit.kind() == kind)
                .count() as u32;
        }
        roster.kind_counts.get(kind)
    }

    /// Tests whether a placed unit could have a matching kind. Roster counts
    /// include unplaced and held registrations, so a match can be conservative.
    pub(crate) fn might_have_placed_kind(&self, matches: impl Fn(UnitKind) -> bool) -> bool {
        for (word_index, mut word) in self.registered_kinds.0.into_iter().enumerate() {
            while word != 0 {
                let index = word_index * UNIT_KINDS_PER_WORD + word.trailing_zeros() as usize;
                if matches(UnitKind::ALL[index]) {
                    return true;
                }
                word &= word - 1;
            }
        }
        self.presence.has_kind_edits(self)
            || self.detached_owner_units().is_some_and(|ids| {
                ids.iter()
                    .any(|&id| self.get(id).is_some_and(|unit| matches(unit.kind)))
            })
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
                            && (facts.spy_acquired_promotions == 0
                                || unit.kind == UnitKind::Spy)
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
                if !seen.insert(id) || !self.get(id).is_some_and(|unit| unit.kind == UnitKind::Spy)
                {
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

    fn release_owner_slot(
        &mut self,
        owner: PlayerId,
        id: UnitId,
        kind: UnitKind,
        held: Option<OwnerUnitSlot>,
    ) {
        let removed = self
            .owner_rosters
            .get_mut(&owner)
            .and_then(|roster| roster.remove(id, kind, held.clone()))
            .or_else(|| {
                // Raw fixture edits can change Unit.owner without transferring the slot.
                self.owner_rosters
                    .values_mut()
                    .find_map(|roster| roster.remove(id, kind, held.clone()))
            });
        if removed == Some(true) {
            self.clear_registered_kind_if_absent(kind);
        }
    }

    fn clear_registered_kind_if_absent(&mut self, kind: UnitKind) {
        if !self
            .owner_rosters
            .values()
            .any(|roster| roster.kind_counts.get(kind) != 0)
        {
            self.registered_kinds.remove(kind);
        }
    }

    pub(crate) fn transfer_owner(
        &mut self,
        id: UnitId,
        recipient: PlayerId,
        held: Option<HeldUnitFacts>,
    ) -> Option<&mut Unit> {
        let unit = self.get(id)?;
        let (owner, plot, kind) = (unit.owner, unit.plot, unit.kind);
        if owner != recipient {
            let detached = self
                .detached_owner_units
                .as_ref()
                .is_some_and(|units| units.contains(&id));
            if !detached {
                self.sync_plot_presence();
                let stock = held.is_some();
                let held = held.map(|facts| OwnerUnitSlot::Held {
                    id,
                    unit: self.get(id).unwrap().clone().into(),
                    facts,
                });
                self.release_owner_slot(owner, id, kind, held);
                self.register_owner_slot(recipient, id, kind);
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
        let kind = unit.kind;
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
            self.sync_plot_presence();
            self.release_owner_slot(owner, id, kind, held);
        }
    }

    pub(crate) fn reattach_owner_slot(&mut self, id: UnitId) {
        if self
            .detached_owner_units
            .as_mut()
            .is_some_and(|units| units.remove(&id))
            && let Some(slot) = self.store.get(id)
        {
            let (owner, kind) = (slot.unit.owner, slot.unit.kind);
            if kind != slot.registered_kind {
                self.store.get_mut(id).unwrap().registered_kind = kind;
            }
            self.register_owner_slot(owner, id, kind);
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

    pub(crate) fn take_changes(&mut self) -> Option<Vec<UnitId>> {
        self.store.take_changes()
    }

    pub(crate) fn take_policy_changes(&mut self) -> Option<Vec<UnitId>> {
        self.store.take_secondary_changes()
    }

    pub(crate) fn stop_policy_changes(&mut self) {
        self.store.stop_secondary_changes();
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
        let previous = self.get(id)?.plot;
        if previous != plot {
            self.sync_plot_presence();
            self.presence.remove(id, previous);
            self.presence.insert(id, plot);
        }
        let entry = self.next_plot_entry(plot);
        let slot = self.store.get_mut(id).unwrap();
        slot.plot_entry = Some(entry);
        slot.unit.plot = plot;
        self.presence.record_mutable_borrow(id, plot);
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
        self.units_at(plot)
            .map(|(id, unit)| (id, unit, self.plot_entry_order(id)))
    }

    /// Placed units on a plot in stable unit ID order.
    pub fn units_at(&self, plot: PlotId) -> impl Iterator<Item = (UnitId, &Unit)> {
        self.ids_at_plot(plot)
            .iter()
            .map(|&id| (id, self.get(id).unwrap()))
    }

    pub(crate) fn ids_at_plot(&self, plot: PlotId) -> &[UnitId] {
        self.units_by_plot().get(plot).unwrap_or_default()
    }

    pub(crate) fn units_by_plot(&self) -> &UnitPlotRoster {
        self.presence.plots(self)
    }

    pub(crate) fn adjacent_occupied_mask(&self, geometry: HexGeometry, plot: PlotId) -> u8 {
        self.presence.adjacent_occupied_mask(self, geometry, plot)
    }

    fn sync_plot_presence(&mut self) {
        let store = &self.store;
        if self
            .presence
            .synchronize(|id| store.get(id).unwrap().plot_and_kind_edit())
        {
            self.rebuild_owner_kind_counts();
        }
    }

    #[cold]
    fn rebuild_owner_kind_counts(&mut self) {
        self.presence.clear_kind_edits();
        self.registered_kinds = UnitKindPresence::default();
        for roster in self.owner_rosters.values_mut() {
            let roster: &mut OwnerUnitRoster = roster;
            let mut counts = OwnerUnitKindCounts::default();
            for slot in roster.slots.iter().flatten() {
                let kind = match slot {
                    OwnerUnitSlot::Live(id) => {
                        if let Some(slot) = self.store.get(*id) {
                            let kind = slot.unit.kind;
                            if kind != slot.registered_kind {
                                self.store.get_mut(*id).unwrap().registered_kind = kind;
                            }
                            kind
                        } else {
                            self.unplaced[id].kind
                        }
                    }
                    _ => slot.held_kind().unwrap(),
                };
                counts.register(kind);
                self.registered_kinds.insert(kind);
            }
            roster.kind_counts = counts;
        }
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
        let slot = self.store.get_mut(id)?;
        self.presence.record_mutable_borrow(id, slot.unit.plot);
        Some(&mut slot.unit)
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (UnitId, &mut Unit)> {
        let presence = &mut self.presence;
        self.store.iter_mut().map(move |(id, slot)| {
            presence.record_mutable_borrow(id, slot.unit.plot);
            (id, &mut slot.unit)
        })
    }

    pub fn remove(&mut self, id: UnitId) -> Option<Unit> {
        self.sync_plot_presence();
        let unit = self.store.remove(id)?.into_inner().unit;
        self.presence.remove(id, unit.plot);
        if !self
            .detached_owner_units
            .as_mut()
            .is_some_and(|detached| detached.remove(&id))
        {
            self.release_owner_slot(unit.owner, id, unit.kind, None);
        }
        Some(unit)
    }

    pub(crate) fn remove_with_delayed_owner_slot(
        &mut self,
        id: UnitId,
        facts: HeldUnitFacts,
    ) -> Option<Shared<Unit>> {
        self.sync_plot_presence();
        let unit = Shared::from(self.store.remove(id)?.into_inner().unit);
        self.presence.remove(id, unit.plot);
        if !self
            .detached_owner_units
            .as_mut()
            .is_some_and(|detached| detached.remove(&id))
        {
            self.release_owner_slot(
                unit.owner,
                id,
                unit.kind,
                Some(OwnerUnitSlot::Held {
                    id,
                    unit: unit.clone(),
                    facts,
                }),
            );
        }
        Some(unit)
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

    pub(crate) fn can_wake(&self) -> bool {
        !self.needs_orders() && (self.is_waiting() || self.standing_order.automates_movement())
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
    pub fn operational_wonder(&self, kind: WonderKind) -> Option<CityId> {
        self.wonders
            .get(&kind)
            .copied()
            .filter(|_| !self.pillaged_wonders.contains(&kind))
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

// Generate the field-based serde functions here so the trait implementation
// can build the derived indexes after reading the same snapshot schema.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(remote = "Game")]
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
    #[doc(hidden)]
    #[serde(skip)]
    pub bookkeeping: bookkeeping::GameBookkeeping,
}

impl Serialize for Game {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Game::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Game {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut game = Game::deserialize(deserializer)?;
        game.rebuild_bookkeeping();
        Ok(game)
    }
}

impl Game {
    pub(crate) fn rebuild_bookkeeping(&mut self) {
        let plot_count = self.board.plots.len();
        for (_, player) in self.players.iter_mut() {
            player.discovered.bind(plot_count);
            if !player.visible.covers(plot_count) {
                player.visible.bind(plot_count);
            }
        }
        self.bookkeeping.sight_sites = None;
        self.bookkeeping.short_sight = None;
        bookkeeping::GameBookkeeping::rebuild(self);
        self.board.refresh_movement_edges();
        if let Some(geometry) =
            HexGeometry::new(self.board.width, self.board.height, self.board.wrap_x)
            && geometry.plot_count() == self.board.plots.len()
        {
            self.units.sync_plot_presence();
            self.units.presence.rebuild_nearby(geometry);
        }
    }

    pub(crate) fn plot_has_river(&self, plot: PlotId) -> bool {
        self.bookkeeping.plot_has_river(&self.board, plot)
    }

    pub(crate) fn city_has_installed_building(
        &self,
        rules: &Ruleset,
        city: CityId,
        kind: BuildingKind,
    ) -> bool {
        self.city_has_building(rules, city, kind, true)
    }

    pub(crate) fn city_has_operating_building(
        &self,
        rules: &Ruleset,
        city: CityId,
        kind: BuildingKind,
    ) -> bool {
        self.city_has_building(rules, city, kind, false)
    }

    fn city_has_building(
        &self,
        rules: &Ruleset,
        city: CityId,
        kind: BuildingKind,
        include_pillaged: bool,
    ) -> bool {
        let Some(city) = self.cities.get(city) else {
            return false;
        };
        if !rules.buildings.contains_key(kind) {
            return false;
        }
        let mut mask = 0;
        for district in city
            .districts
            .iter()
            .filter_map(|&id| self.districts.get(id))
        {
            if include_pillaged || crate::production::district_operational(district) {
                mask |= district.buildings.membership_mask(include_pillaged);
            }
        }
        let exact = kind.membership_bit();
        if mask & exact != 0 && crate::civilization::is_building(rules, kind, kind) {
            return true;
        }
        BuildingKind::in_membership_mask(mask & !exact).any(|actual| {
            rules
                .unique_content
                .buildings
                .get(actual)
                .is_some_and(|definition| definition.replaces.is_some())
                && crate::civilization::is_building(rules, actual, kind)
        })
    }

    pub(crate) fn operating_building_districts(
        &self,
    ) -> Option<&bookkeeping::OperatingBuildingDistricts> {
        self.bookkeeping.operating_building_districts.as_ref()
    }

    pub(crate) fn stop_operating_building_tracking(&mut self) {
        self.cities.stop_building_changes();
        self.districts.stop_building_changes();
        self.bookkeeping.operating_building_districts = None;
    }

    pub(crate) fn insert_district(&mut self, district: District) -> DistrictId {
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

}

#[cfg(test)]
mod building_inventory_tests {
    use super::*;
    use BuildingKind::{Armory, Factory, Monument, Palace};
    use BuildingStatus::{Intact, Pillaged};

    #[test]
    fn sparse_building_inventory_keeps_status_order_and_snapshot_bytes() {
        let mut buildings = BuildingInventory::default();
        assert!(buildings.is_empty());
        assert!(!buildings.pillage_all());
        assert_eq!(serde_json::to_vec(&buildings).unwrap(), b"{}");

        buildings.extend([Palace, Armory]);
        buildings.set_pillaged(Factory, true);
        buildings.set_repair_baseline(Armory, 37);
        buildings.set_pillaged(Armory, true);
        buildings.install(Armory);

        assert_eq!(buildings.status(Armory), Some(Pillaged));
        assert_eq!(buildings.status(Palace), Some(Intact));
        assert_eq!(buildings.status(Factory), None);
        assert_eq!(buildings.repair_baseline(Armory), Some(37));
        assert_eq!(buildings.installed().collect::<Vec<_>>(), [Armory, Palace]);
        assert_eq!(buildings.pillaged().collect::<Vec<_>>(), [Armory]);
        assert_eq!(buildings.unpillaged().collect::<Vec<_>>(), [Palace]);

        let wire = br#"{"armory":{"repair_baseline":37},"palace":"Intact"}"#;
        assert_eq!(serde_json::to_vec(&buildings).unwrap(), wire);
        let mut loaded: BuildingInventory = serde_json::from_slice(wire).unwrap();
        assert_eq!(serde_json::to_vec(&loaded).unwrap(), wire);
        assert!(loaded.pillage_all());
        assert!(!loaded.pillage_all());
        loaded.rekey(&BTreeMap::from([(Armory, Monument)]));
        assert_eq!(loaded.status(Monument), Some(Pillaged));
        assert_eq!(loaded.repair_baseline(Monument), Some(37));
        assert!(!loaded.is_installed(Armory));

        loaded.remove(Palace);
        loaded.set_pillaged(Monument, false);
        assert!(loaded.is_unpillaged(Monument));
        assert_eq!(loaded.repair_baseline(Monument), None);
        assert_eq!(loaded.installed().collect::<Vec<_>>(), [Monument]);

        let legacy: BuildingInventory = serde_json::from_str(r#"{"armory":"Pillaged"}"#).unwrap();
        assert!(legacy.is_pillaged(Armory));
        assert_eq!(legacy.repair_baseline(Armory), None);
        assert!(serde_json::from_str::<BuildingInventory>(r#"{"abbey":"Intact"}"#).is_err());
    }
}

#[cfg(test)]
mod plot_entry_tests {
    use super::{PlotId, Unit, UnitStore};

    fn resident(plot: PlotId) -> Unit {
        Unit {
            plot,
            ..Unit::default()
        }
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
