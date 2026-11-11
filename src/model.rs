use crate::{hex::Board, ids::*, modifier::Modifier, rng::RngStreams, store::Store};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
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
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Plot {
    pub terrain: Terrain,
    pub hills: bool,
    pub feature: Option<Feature>,
    pub resource: Option<Key>,
    pub river: bool,
    pub owner: Option<PlayerId>,
    pub city: Option<CityId>,
    pub district: Option<DistrictId>,
    pub improvement: Option<Improvement>,
    pub wonder: Option<Key>,
    pub road: crate::RouteTier,
    pub pillaged: bool,
    pub appeal: i16,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Improvement {
    pub kind: Key,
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
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Player {
    pub name: String,
    pub civilization: Key,
    pub leader: Key,
    pub kind: PlayerKind,
    pub alive: bool,
    pub gold: i32,
    pub faith: i32,
    pub research: crate::research::ResearchTrack,
    pub civic_research: crate::research::ResearchTrack,
    pub technologies: BTreeSet<Key>,
    pub civics: BTreeSet<Key>,
    pub boosted_techs: BTreeSet<Key>,
    pub boosted_civics: BTreeSet<Key>,
    pub government: Key,
    pub policies: BTreeSet<Key>,
    pub era: Era,
    pub era_score: i32,
    pub cities: Vec<CityId>,
    pub units: Vec<UnitId>,
    pub capital: Option<CityId>,
    pub capital_identity: Option<crate::capital::CapitalIdentity>,
    pub known_plots: BTreeMap<PlotId, Plot>,
    pub discovered: BTreeSet<PlotId>,
    pub visible: BTreeSet<PlotId>,
    pub met: BTreeSet<PlayerId>,
    pub resources: BTreeMap<Key, i32>,
    pub envoys: BTreeMap<PlayerId, u32>,
    pub unassigned_envoys: u32,
    pub religion: Option<ReligionId>,
    pub pantheon: Option<Key>,
    pub great_people_points: BTreeMap<Key, i32>,
    pub governors: Vec<Governor>,
    pub governor_titles: u32,
    pub diplomatic_favor: i32,
    pub diplomatic_victory_points: u32,
    pub space_race: crate::space_race::SpaceRacePhase,
    pub modifiers: Vec<Modifier>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Governor {
    pub kind: Key,
    pub city: Option<CityId>,
    pub promotions: BTreeSet<Key>,
    pub established_turn: u32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct City {
    pub owner: PlayerId,
    pub founder: PlayerId,
    pub name: String,
    pub plot: PlotId,
    pub population: u32,
    pub food: i32,
    pub focus: CitizenFocus,
    pub production: Option<Production>,
    pub production_bank: crate::production::ProductionBank,
    pub districts: Vec<DistrictId>,
    pub territory: BTreeSet<PlotId>,
    pub worked_plots: BTreeSet<PlotId>,
    pub hp: i32,
    pub walls: i32,
    pub loyalty: i32,
    pub housing_bonus: i32,
    pub amenities_bonus: i32,
    pub religion_followers: BTreeMap<ReligionId, u32>,
    pub religious_pressure: BTreeMap<ReligionId, i32>,
    pub governor: Option<Key>,
    pub occupied: bool,
    pub founded_turn: u32,
    pub completed_projects: BTreeMap<Key, u32>,
    pub modifiers: Vec<Modifier>,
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
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Production {
    Repair(crate::tactics::RepairTarget),
    Unit(Key),
    Building(Key),
    District { kind: Key, plot: PlotId },
    Wonder { kind: Key, plot: PlotId },
    Project(Key),
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct District {
    #[serde(default)]
    pub construction: crate::production::ConstructionStatus,
    #[serde(default)]
    pub construction_cost: i32,
    pub city: CityId,
    pub kind: Key,
    pub plot: PlotId,
    pub buildings: BTreeSet<Key>,
    pub pillaged: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Unit {
    pub owner: PlayerId,
    pub kind: Key,
    pub plot: PlotId,
    pub hp: i32,
    pub movement: crate::MovementPoints,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movement_start: Option<crate::MovementPoints>,
    pub attacks_remaining: u32,
    pub experience: u32,
    #[serde(default)]
    pub training_experience_percent: i32,
    pub promotions: BTreeSet<Key>,
    pub charges: u32,
    pub fortified: bool,
    #[serde(default)]
    pub fortified_turns: u8,
    pub asleep: bool,
    pub religion: Option<ReligionId>,
    pub religious_strength: i32,
    pub embarked: bool,
}
impl Unit {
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
    pub beliefs: BTreeSet<Key>,
    pub holy_city: Option<CityId>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct World {
    pub camps: BTreeMap<PlotId, crate::npc::Camp>,
    pub era: Era,
    pub wonders: BTreeMap<Key, CityId>,
    pub religions: Store<ReligionId, Religion>,
    pub climate: i32,
    pub co2: i32,
    pub winner: Option<Victory>,
    pub turn_limit: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VictoryKind {
    Domination,
    Science,
    Culture,
    Religion,
    Diplomacy,
    Score,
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
    Finished,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Game {
    #[serde(default)]
    pub map_size: MapSize,
    #[serde(default)]
    pub max_religions: Option<u32>,
    #[serde(default)]
    pub flow: crate::engine::Flow,
    pub schema_version: u32,
    pub ruleset_id: String,
    pub seed: u64,
    pub turn: u32,
    pub active_player: PlayerId,
    pub phase: Phase,
    pub players: Store<PlayerId, Player>,
    pub cities: Store<CityId, City>,
    pub districts: Store<DistrictId, District>,
    pub units: Store<UnitId, Unit>,
    pub board: Board,
    pub diplomacy: Diplomacy,
    pub trade_routes: Store<TradeRouteId, TradeRoute>,
    pub world: World,
    pub rng: RngStreams,
    pub systems: crate::systems::SystemsState,
}
