use crate::{
    hex::Board, ids::*, modifier::Modifier, rng::RngStreams, store::Store, yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub type Key = String;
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
    pub road: u8,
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
    pub science_progress: i32,
    pub culture_progress: i32,
    pub researching: Option<Key>,
    pub civic: Option<Key>,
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
    pub science_victory_steps: u32,
    pub tourism: i32,
    pub visiting_tourists: u32,
    pub domestic_tourists: u32,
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
    pub production_progress: i32,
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
    pub capital: bool,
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
    Unit(Key),
    Building(Key),
    District { kind: Key, plot: PlotId },
    Wonder { kind: Key, plot: PlotId },
    Project(Key),
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct District {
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
    pub movement: i32,
    pub attacks_remaining: u32,
    pub experience: u32,
    pub promotions: BTreeSet<Key>,
    pub charges: u32,
    pub fortified: bool,
    pub asleep: bool,
    pub religion: Option<ReligionId>,
    pub religious_strength: i32,
    pub embarked: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TradeRoute {
    pub owner: PlayerId,
    pub origin: CityId,
    pub destination: CityId,
    pub remaining_turns: u32,
    pub yields: Yields,
}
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
    pub deals: Vec<Deal>,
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
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Deal {
    pub from: PlayerId,
    pub to: PlayerId,
    pub gold_per_turn: i32,
    pub remaining_turns: u32,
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
    pub camps: BTreeMap<PlotId, u32>,
    pub era: Era,
    pub wonders: BTreeMap<Key, CityId>,
    pub religions: Store<ReligionId, Religion>,
    pub great_people_claimed: BTreeSet<Key>,
    pub congress: Option<Congress>,
    pub climate: i32,
    pub co2: i32,
    pub winner: Option<Victory>,
    pub turn_limit: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Congress {
    pub session: u32,
    pub resolution: Key,
    pub votes: BTreeMap<PlayerId, i32>,
    pub deadline_turn: u32,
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
