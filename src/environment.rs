//! Public-documentation-inspired, approximate Gathering Storm environment and ages.
use crate::model::DistrictKind;
use crate::{
    geography,
    ids::*,
    model::*,
    modifier::{
        COAL_PLANT_ADJACENCY, Operation, RecipientCondition, RecipientKind, Rule, Value,
        operating_building_adjacency_yields,
    },
    ordinary_content::is_lake,
    query,
    rng::mix_u64,
    rules::{BuildingDef, Ruleset},
    yields::Yields,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
mod disasters;
pub use disasters::*;
mod ages;
mod carbon;
mod coastal_units;
mod deforestation;
mod disaster_damage;
mod forest_fires;
mod meteors;
mod power;
mod reactors;
mod river_floods;
mod scheduler;
mod storm_effects;
mod storm_tracks;
mod volcano_names;
mod volcanoes;
pub use ages::*;
pub use carbon::{
    CarbonLedger, CarbonRoundSample, carbon_round_sample, cumulative_carbon_footprint,
    world_carbon_footprint,
};
pub(crate) use carbon::{
    CarbonUsage, is_carbon_fuel, record_carbon_payment, record_carbon_use, sample_carbon_round,
};
pub(crate) use deforestation::record_removed_feature;
pub use meteors::has_meteor_site;
pub(crate) use meteors::{collect_meteor_site, collect_meteor_site_on_entry};
pub use power::*;
use river_floods::{apply_river_flood_fertility, apply_scheduled_river_flood};
use scheduler::{SelectedEvent, draw_world_event};
pub use storm_tracks::{CitizenName, StormEndpoint, StormTrack};
use volcanoes::volcanic_footprint;
pub use volcanoes::{VolcanoActivity, VolcanoSite, volcano_activity};
pub(crate) use volcanoes::{discover_volcano, pending_volcanoes};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Age {
    Dark,
    #[default]
    Normal,
    Golden,
    Heroic,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Dedication {
    FreeInquiry,
    PenBrushVoice,
    Monumentality,
    Exodus,
    HicSuntDracones,
    ReformTheCoinage,
    HeartbeatOfSteam,
    ToArms,
    BodyguardOfLies,
    WishYouWereHere,
    SkyAndStars,
    AutomatonWarfare,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    ChooseDedication { dedication: Dedication },
    ClaimUnitReward { kind: String, plot: PlotId },
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlayerEra {
    pub age: Age,
    pub start_score: i32,
    pub dark_threshold: i32,
    pub golden_threshold: i32,
    pub pending_dedication: bool,
    pub dedication: Option<Dedication>,
    pub dedications: BTreeSet<Dedication>,
    pub remaining_dedications: u8,
    pub milestones: BTreeSet<String>,
    #[serde(default)]
    pub golden_ages: u32,
    #[serde(default)]
    pub dark_ages: u32,
}

fn era_score_thresholds(era: Era, speed: u32, cities: usize, history: &PlayerEra) -> (i32, i32) {
    let percent = match speed {
        50 => 80,
        67 => 90,
        150 => 110,
        300 => 120,
        _ => 100,
    };
    let ancient_shift = if era == Era::Ancient { -3 } else { 0 };
    let city_shift = i64::from(i32::try_from(cities).unwrap_or(i32::MAX));
    let history_shift = 5 * (i64::from(history.golden_ages) - i64::from(history.dark_ages));
    let shift = ancient_shift + city_shift + history_shift;
    let threshold = |base: i64| (base * percent / 100 + shift).clamp(0, i64::from(i32::MAX)) as i32;
    (threshold(14), threshold(28))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HazardMetadata {
    pub lowland: Option<u8>,
    pub volcano: bool,
    #[serde(default)]
    pub volcanic_soil: bool,
    pub fertility: Yields,
    /// Actual yields granted by floods, volcanoes and storms that climate can erode.
    #[serde(
        default,
        rename = "weather_fertility",
        skip_serializing_if = "yields_are_zero"
    )]
    pub desertifiable_fertility: Yields,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub river_floods: u32,
    pub drought_until: u32,
    #[serde(default)]
    pub fire_until: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fire_regrowth_until: u32,
    #[serde(default)]
    pub fallout_until: u32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub meteor_site: bool,
    pub flooded: bool,
    pub submerged: bool,
}
impl HazardMetadata {
    pub(crate) fn coastal_flooded(&self) -> bool {
        self.flooded && !self.submerged
    }

    fn drought_active(&self, turn: u32) -> bool {
        self.drought_until > turn
    }
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn yields_are_zero(value: &Yields) -> bool {
    *value == Yields::ZERO
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Power {
    pub demand: u32,
    pub supplied: u32,
}
impl Power {
    pub fn is_powered(&self) -> bool {
        self.supplied >= self.demand
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisasterKind {
    Flood,
    Drought,
    Storm,
    Volcano,
    ForestFire,
    Blizzard,
    Sandstorm,
    Tornado,
    Hurricane,
    NuclearAccident,
    MeteorShower,
}

#[derive(Clone, Copy)]
struct DisasterOccurrence {
    kind: DisasterKind,
    epicenter: PlotId,
    severity: u32,
    river: Option<RiverId>,
}

impl DisasterOccurrence {
    fn new(kind: DisasterKind, epicenter: PlotId, severity: u32) -> Self {
        Self {
            kind,
            epicenter,
            severity,
            river: None,
        }
    }

    fn record(self, game: &mut Game, affected: Vec<PlotId>) {
        game.systems.environment.events.push(Event::Disaster {
            turn: game.turn,
            kind: self.kind,
            epicenter: self.epicenter,
            severity: self.severity,
            affected,
            river: self.river,
        });
    }
}

const STORM_LIFETIME: u32 = 3;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    Disaster {
        turn: u32,
        kind: DisasterKind,
        epicenter: PlotId,
        severity: u32,
        affected: Vec<PlotId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        river: Option<RiverId>,
    },
    /// A scheduled moving storm that could find no eligible origin.
    StormWithoutOrigin {
        turn: u32,
        end_turn: u32,
        kind: DisasterKind,
        severity: u32,
    },
    SeaRise {
        turn: u32,
        phase: u8,
        affected: Vec<PlotId>,
    },
    EraChanged {
        turn: u32,
        era: Era,
    },
    HistoricMoment {
        player: PlayerId,
        moment: HistoricMoment,
        points: i32,
    },
    EraScore {
        player: PlayerId,
        points: i32,
        reason: String,
    },
    /// A scheduled Major Drought or Withering Drought with no eligible origin.
    DroughtWithoutOrigin {
        turn: u32,
        severity: u32,
    },
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Authored weather and active weather loaded from older saves.
    pub weather: Vec<ActiveWeather>,
    /// Scheduled moving storms in creation order, including completed tracks.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub storm_tracks: Vec<StormTrack>,
    /// Per-player source-0 citizen name usage in definition order.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub citizen_name_usage: BTreeMap<PlayerId, Vec<u32>>,
    #[serde(skip_serializing_if = "DisasterIntensity::is_moderate")]
    pub disaster_intensity: DisasterIntensity,
    pub next_moment_event: u64,
    pub pending_unit_rewards: BTreeMap<PlayerId, Vec<String>>,
    pub co2_per_point: i32,
    pub power_dispatch: BTreeMap<PlayerId, PowerDispatch>,
    pub reactor_age: BTreeMap<DistrictId, u32>,
    pub historic_moments: BTreeMap<PlayerId, BTreeSet<String>>,
    pub world_firsts: BTreeSet<String>,
    /// 100 is Standard. This independent timing/threshold scale is public.
    pub speed_percent: u32,
    pub hazards: BTreeMap<PlotId, HazardMetadata>,
    /// Cumulative flood events for each Floodplains tile's first mapped river.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub river_flood_history: Option<BTreeMap<PlotId, u32>>,
    /// Cumulative resolved flood events for each explicit river.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explicit_river_flood_history: Option<BTreeMap<RiverId, u32>>,
    /// Ordinary volcanoes in map registration order. Absent in older saves.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volcano_sites: Option<Vec<VolcanoSite>>,
    /// Authored and legacy exclusive activity end turns.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub volcano_active_until: BTreeMap<PlotId, u32>,
    /// Last erupting turn for each scheduled eruption, keyed by its source.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub volcano_erupting_through: BTreeMap<PlotId, u32>,
    pub emissions: BTreeMap<PlayerId, i32>,
    #[serde(skip_serializing_if = "CarbonLedger::is_empty")]
    pub carbon: CarbonLedger,
    pub eras: BTreeMap<PlayerId, PlayerEra>,
    pub events: Vec<Event>,
    pub climate_phase: u8,
    /// Last global turn that sampled the stock climate target.
    #[serde(skip_serializing_if = "Option::is_none")]
    last_climate_update: Option<u32>,
    #[serde(skip_serializing_if = "deforestation::Deforestation::is_empty")]
    deforestation: deforestation::Deforestation,
    /// Future thaw dates for temporary Ice. Permanent Ice has no entry.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub ice_melt_phases: BTreeMap<PlotId, u8>,
    /// A generated map can have only permanent Ice and an empty schedule.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    ice_melt_schedule_initialized: bool,
    pub world_era_started: u32,
    /// The round at which the current World Era's announced countdown ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world_era_transition_turn: Option<u32>,
}

fn hazard_hash(seed: u64, id: PlotId) -> u64 {
    seed.wrapping_add(u64::from(id.0).wrapping_mul(0x9e3779b97f4a7c15))
}

fn protected_volcano_plots(game: &Game) -> BTreeSet<PlotId> {
    game.units
        .iter()
        .map(|(_, unit)| unit.plot)
        .chain(game.world.camps.keys().copied())
        .chain(game.world.wonder_sites.keys().copied())
        .chain(game.systems.npc.villages.iter().copied())
        .chain(
            game.systems
                .geography
                .wonders
                .values()
                .flat_map(|wonder| wonder.tiles.iter().copied()),
        )
        .collect()
}

fn bare_volcano_plot(plot: &Plot) -> bool {
    plot.feature.is_none()
        && plot.resource.is_none()
        && plot.city.is_none()
        && plot.district.is_none()
        && plot.improvement.is_none()
        && plot.wonder.is_none()
        && !plot.road.exists()
}

/// Give mountainless generated continents an inland candidate where terrain can safely change.
pub(crate) fn prepare_volcano_mountains(game: &mut Game, reserved: &BTreeSet<PlotId>) {
    let seed = game.map_seed.unwrap_or(game.seed);
    let protected = protected_volcano_plots(game);
    let mut existing = BTreeSet::new();
    let mut candidates = BTreeMap::<_, Vec<_>>::new();
    for (&id, &continent) in &game.systems.geography.continents {
        if existing.contains(&continent) {
            continue;
        }
        let plot = game.board.get(id).unwrap();
        let bare = !protected.contains(&id) && bare_volcano_plot(plot);
        if geography::volcano_profile(game, id).is_some()
            || bare && plot.terrain == Terrain::Mountain
        {
            existing.insert(continent);
            candidates.remove(&continent);
        } else if bare
            && query::is_passable_land(plot)
            && plot.owner.is_none()
            && !plot.river
            && !reserved.contains(&id)
        {
            candidates
                .entry(continent)
                .or_default()
                .push((!plot.hills, hazard_hash(seed, id), id));
        }
    }
    for (_, mut sites) in candidates {
        sites.sort_unstable();
        let candidate = sites.into_iter().find(|&(_, _, id)| {
            // An intact passable ring preserves land routes around the new mountain
            // and keeps every shoreline landing and cliff edge intact.
            let neighbors = game.board.neighbors(id);
            neighbors.len() == 6
                && neighbors.iter().all(|&neighbor| {
                    query::is_passable_land(game.board.get(neighbor).unwrap())
                        && geography::passable(game, neighbor)
                })
        });
        if let Some((_, _, id)) = candidate {
            let plot = game.board.get_mut(id).unwrap();
            plot.terrain = Terrain::Mountain;
            plot.hills = false;
        }
    }
}

/// Initialize fresh-game hazards from the map seed without consuming any random stream.
pub fn init_game(game: &mut Game) {
    init_game_with_hazard_density(game, InitialHazardDensity::Standard);
}

#[derive(Clone, Copy)]
pub(crate) enum InitialHazardDensity {
    Standard,
    Elevated,
}

pub(crate) fn init_game_with_hazard_density(game: &mut Game, density: InitialHazardDensity) {
    initialize_hazards(game, density, None, None);
}

pub(crate) fn init_game_with_generated_hazards(
    game: &mut Game,
    volcanoes: Vec<PlotId>,
    coastal_lowlands: Option<&BTreeMap<PlotId, u8>>,
) {
    initialize_hazards(
        game,
        InitialHazardDensity::Standard,
        Some(volcanoes),
        coastal_lowlands,
    );
}

fn initialize_hazards(
    game: &mut Game,
    density: InitialHazardDensity,
    volcanoes: Option<Vec<PlotId>>,
    coastal_lowlands: Option<&BTreeMap<PlotId, u8>>,
) {
    game.systems
        .environment
        .deforestation
        .save_initial_features(&game.board.plots);
    const LOWLAND_RANK_SALT: u64 = 0x0eca_5dbd_33f7_ae19;
    const LOWLAND_ELEVATION_SALT: u64 = 0xbf12_e7b4_38cd_3b5f;
    const EXTRA_VOLCANO_SALT: u64 = 0x66eb_9b21_858a_93c7;
    let coastal_lowland_percent = match density {
        InitialHazardDensity::Standard => 45,
        InitialHazardDensity::Elevated => 65,
    };
    let mut hazards = BTreeMap::new();
    let seed = game.map_seed.unwrap_or(game.seed);
    let stock_wonder_tiles: BTreeSet<_> = if game.ruleset_id == crate::content::STOCK_RULESET_ID {
        game.systems
            .geography
            .wonders
            .values()
            .flat_map(|wonder| wonder.tiles.iter().copied())
            .collect()
    } else {
        BTreeSet::new()
    };
    let use_generated_volcanoes = volcanoes.is_some();
    let protected = (!use_generated_volcanoes).then(|| protected_volcano_plots(game));
    let mut volcano_sites: Vec<_> = volcanoes
        .unwrap_or_default()
        .into_iter()
        .map(VolcanoSite::new)
        .collect();
    let registered_volcanoes: BTreeSet<_> = volcano_sites.iter().map(|site| site.plot).collect();
    let mut volcanic_continents = BTreeSet::new();
    let mut mountain_candidates = BTreeMap::new();
    let mut coastal_candidates = Vec::new();
    for id in game.board.ids() {
        let p = game.board.get(id).unwrap();
        let hash = hazard_hash(seed, id);
        let mountain = protected.as_ref().is_some_and(|protected| {
            p.terrain == Terrain::Mountain && !protected.contains(&id) && bare_volcano_plot(p)
        });
        let ordinary_volcano = mountain
            && (hash.is_multiple_of(11)
                || matches!(density, InitialHazardDensity::Elevated)
                    && mix_u64(hash ^ EXTRA_VOLCANO_SALT).is_multiple_of(4));
        if ordinary_volcano {
            volcano_sites.push(VolcanoSite::new(id));
        }
        let volcano = ordinary_volcano
            || registered_volcanoes.contains(&id)
            || geography::volcano_profile(game, id).is_some();
        if !use_generated_volcanoes && let Some(continent) = geography::continent(game, id) {
            if volcano {
                volcanic_continents.insert(continent);
            } else if mountain {
                let candidate = (hash, id);
                let best = mountain_candidates.entry(continent).or_insert(candidate);
                *best = (*best).min(candidate);
            }
        }
        if coastal_lowlands.is_none()
            && query::is_passable_land(p)
            && !p.hills
            && !stock_wonder_tiles.contains(&id)
            && game
                .board
                .neighbors(id)
                .into_iter()
                .any(|n| query::is_water(game.board.get(n).unwrap()) && !is_lake(game, n))
        {
            coastal_candidates.push((mix_u64(hash ^ LOWLAND_RANK_SALT), id));
        }
        hazards.insert(
            id,
            HazardMetadata {
                lowland: coastal_lowlands.and_then(|marks| marks.get(&id).copied()),
                volcano,
                ..Default::default()
            },
        );
    }
    // Round the map-wide quota to the nearest plot, with half rounded up.
    let lowland_count = (coastal_candidates.len() as u64 * coastal_lowland_percent + 50) / 100;
    coastal_candidates.sort_unstable();
    for (_, id) in coastal_candidates.into_iter().take(lowland_count as usize) {
        let elevation = mix_u64(hazard_hash(seed, id) ^ LOWLAND_ELEVATION_SALT) % 3 + 1;
        hazards.get_mut(&id).unwrap().lowland = Some(elevation as u8);
    }
    for (continent, (_, id)) in mountain_candidates {
        if !volcanic_continents.contains(&continent) {
            hazards.get_mut(&id).unwrap().volcano = true;
            volcano_sites.push(VolcanoSite::new(id));
        }
    }
    game.systems.environment.hazards = hazards;
    game.systems.environment.volcano_sites = Some(volcano_sites);
    game.systems.environment.volcano_active_until.clear();
    game.systems.environment.volcano_erupting_through.clear();
    // Custom dimensions use nearest stock map area; explicit setup may override.
    let area = game.board.width * game.board.height;
    game.systems.environment.co2_per_point = [
        (1144u32, 250_000),
        (2376, 500_000),
        (3404, 750_000),
        (4536, 1_000_000),
        (5760, 1_250_000),
        (6996, 1_500_000),
    ]
    .into_iter()
    .min_by_key(|(size, _)| size.abs_diff(area))
    .unwrap()
    .1;
    let speed = speed_percent(game);
    for (id, p) in game.players.iter() {
        if p.kind == PlayerKind::Major {
            let mut progress = PlayerEra {
                start_score: p.era_score,
                ..Default::default()
            };
            (progress.dark_threshold, progress.golden_threshold) =
                era_score_thresholds(game.world.era, speed, p.cities.len(), &progress);
            game.systems.environment.eras.insert(id, progress);
        }
    }
}
fn buildings(game: &Game, city: CityId) -> impl Iterator<Item = &str> {
    game.districts
        .iter()
        .filter(move |(_, d)| d.city == city && crate::production::district_operational(d))
        .flat_map(|(_, d)| d.operating_buildings().map(String::as_str))
}

fn city_districts<'a>(
    game: &'a Game,
    id: CityId,
    city: &'a City,
) -> impl Iterator<Item = &'a District> {
    city.districts
        .iter()
        .filter_map(|&id| game.districts.get(id))
        .filter(move |district| district.city == id)
}
/// Historical load and yield defaults for older rulesets. Installed definitions
/// can override these values. Use `power_breakdown` for current city Power.
pub fn power_building(key: &str) -> (u32, Yields) {
    match key {
        "electronics_factory" => (
            2,
            Yields {
                production: 500,
                ..Yields::ZERO
            },
        ),
        "factory" => (
            2,
            Yields {
                production: 300,
                ..Yields::ZERO
            },
        ),
        "airport" => (
            3,
            Yields {
                production: 200,
                ..Yields::ZERO
            },
        ),
        "film_studio" => (
            3,
            Yields {
                culture: 400,
                ..Yields::ZERO
            },
        ),
        "research_lab" => (
            3,
            Yields {
                science: 500,
                ..Yields::ZERO
            },
        ),
        "broadcast_center" => (
            3,
            Yields {
                culture: 400,
                ..Yields::ZERO
            },
        ),
        "stock_exchange" => (
            3,
            Yields {
                gold: 700,
                ..Yields::ZERO
            },
        ),
        "food_market" => (
            1,
            Yields {
                food: 200,
                ..Yields::ZERO
            },
        ),
        "shopping_mall" => (
            1,
            Yields {
                gold: 200,
                ..Yields::ZERO
            },
        ),
        "stadium" | "aquatic_center" => (2, Yields::ZERO),
        _ => (0, Yields::ZERO),
    }
}

fn building_power_load(rules: &Ruleset, key: &str) -> u32 {
    rules
        .buildings
        .get(key)
        .and_then(|building| building.power_load)
        .unwrap_or_else(|| power_building(key).0)
}

fn powered_building_yields(key: &str, definition: Option<&BuildingDef>) -> Yields {
    if let Some(definition) = definition {
        let declared = definition
            .modifier_rules
            .iter()
            .filter_map(Rule::local_powered_building_yields)
            .reduce(|a, b| a + b);
        if let Some(yields) = declared {
            return yields;
        }
        if definition.power_load.is_some() {
            return Yields::ZERO;
        }
    }
    power_building(key).1
}

fn english_powered_yield(value: i32, england: bool) -> i32 {
    if england && value > 0 {
        value.saturating_add(400)
    } else {
        value
    }
}

pub fn city_yield_adjustment(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let power = ActorPowerLookup::new(rules, game, c.owner);
    city_yield_adjustment_with_power(rules, game, city, c, &power)
}

pub(crate) fn city_yield_adjustment_with_power(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    c: &City,
    power: &ActorPowerLookup<'_>,
) -> Yields {
    let powered = std::cell::LazyCell::new(|| power.is_powered(city));
    let england = std::cell::LazyCell::new(|| {
        game.players
            .get(c.owner)
            .is_some_and(|p| p.civilization == "england")
    });
    let mut result = Yields::ZERO;
    let mut adjacency_bonus = Yields::ZERO;
    let mut local_coal_production = 0i32;
    let mut electronics_factory = false;
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    for district in city_districts(game, city, c) {
        let adjacency = std::cell::LazyCell::new(|| {
            query::district_adjacency(rules, game, district.plot, district.kind)
        });
        for building in power::power_buildings(district, stock) {
            electronics_factory |= building == "electronics_factory";
            let definition = rules.buildings.get(building);
            // A pillaged district supplies zero adjacency to its buildings.
            if !district.pillaged
                && let Some(definition) = definition
            {
                let bonus = operating_building_adjacency_yields(
                    building,
                    &definition.modifier_rules,
                    || *adjacency,
                );
                adjacency_bonus += bonus;
                if building == "coal_power_plant" {
                    local_coal_production = local_coal_production.saturating_add(bonus.production);
                }
            }
            let mut extra = powered_building_yields(building, definition);
            if extra == Yields::ZERO || !*powered {
                continue;
            }
            for value in [
                &mut extra.food,
                &mut extra.production,
                &mut extra.gold,
                &mut extra.science,
                &mut extra.culture,
                &mut extra.faith,
            ] {
                *value = english_powered_yield(*value, *england);
            }
            if let Some(definition) = definition {
                let family = rules
                    .unique_content
                    .get(definition.district.as_str())
                    .and_then(|content| content.replaces.as_deref())
                    .and_then(DistrictKind::from_key)
                    .unwrap_or(definition.district);
                extra = query::apply_yield_percent(
                    extra,
                    crate::ordinary_content::building_yield_percent(rules, game, city, family),
                );
            }
            result += extra;
        }
    }
    if electronics_factory
        && game
            .players
            .get(c.owner)
            .is_some_and(|p| p.technologies.contains("electricity"))
    {
        result.culture += 400;
    }
    result += power::regional_yields_with_power(rules, game, city, c, power, local_coal_production);
    result += adjacency_bonus;
    result += ages::dedication_district_yields(rules, game, c);
    result
}
fn great_bath_faith(game: &Game, plot: PlotId) -> i32 {
    if game.board.get(plot).is_some_and(floodplain)
        && game
            .world
            .operational_wonder("great_bath")
            .and_then(|city| game.cities.get(city))
            .is_some_and(|c| c.territory.contains(&plot))
    {
        let count = if let Some(river) = game.board.first_floodplain_river(plot) {
            river_flood_count(game, river)
        } else {
            game.systems
                .environment
                .river_flood_history
                .as_ref()
                .and_then(|history| history.get(&plot))
                .copied()
                .unwrap_or_default()
        };
        return i32::try_from(count).unwrap_or(i32::MAX).saturating_mul(100);
    }
    0
}

/// Player-facing hazard details for a plot whose visibility has been checked.
pub(crate) fn observed_hazard(game: &Game, plot: PlotId) -> Option<HazardMetadata> {
    let hazard = game.systems.environment.hazards.get(&plot);
    let faith = great_bath_faith(game, plot);
    if hazard.is_none() && faith == 0 {
        return None;
    }
    let mut hazard = hazard.cloned().unwrap_or_default();
    if hazard.coastal_flooded() {
        hazard.flooded = flood_at(game, plot);
    }
    hazard.desertifiable_fertility = Yields::ZERO;
    hazard.fertility.faith = hazard.fertility.faith.saturating_add(faith);
    hazard.river_floods = 0;
    Some(hazard)
}

pub fn plot_yield_adjustment(game: &Game, plot: PlotId) -> Yields {
    let faith = great_bath_faith(game, plot);
    let Some(h) = game.systems.environment.hazards.get(&plot) else {
        return Yields {
            faith,
            ..Yields::ZERO
        };
    };
    let mut y = h.fertility;
    y.faith = y.faith.saturating_add(faith);
    if h.drought_active(game.turn) && !drought_food_protected(game, plot) {
        y.food -= 100;
    }
    if h.fire_until > game.turn || h.fallout_until > game.turn || flood_at(game, plot) {
        y.food -= 200;
        y.production -= 100;
    }
    y
}
pub(crate) struct Plan<'r> {
    actor: PlayerId,
    decision: Decision<'r>,
}

enum Decision<'r> {
    Dedication {
        dedication: Dedication,
        baseline: Vec<String>,
    },
    Reward(ages::UnitRewardClaim<'r>),
}

fn living_major(game: &Game, actor: PlayerId) -> Result<&Player, String> {
    game.players
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
        .ok_or_else(|| "living major required".into())
}

pub(crate) fn dedication_family(
    era: &PlayerEra,
    available: &[Dedication],
) -> Option<crate::action_space::Family> {
    use crate::{
        action_space::{ActionFamily, Availability, Family},
        engine::Obligation,
    };
    if !era.pending_dedication {
        return None;
    }
    let choices: Vec<_> = available
        .iter()
        .filter(|d| !era.dedications.contains(d))
        .map(|&dedication| Command::ChooseDedication { dedication })
        .collect();
    (!choices.is_empty()).then_some(Family {
        availability: Availability::Known,
        resolves: vec![Obligation::Dedication],
        choices: ActionFamily::Environment(choices),
    })
}

pub(crate) fn player_dedication_family(
    game: &Game,
    actor: PlayerId,
) -> Option<crate::action_space::Family> {
    dedication_family(
        game.systems.environment.eras.get(&actor)?,
        ages::dedication_choices(game.world.era),
    )
}

pub(crate) fn validate_dedication(
    game: &Game,
    actor: PlayerId,
    dedication: Dedication,
) -> Result<(), String> {
    let era = game
        .systems
        .environment
        .eras
        .get(&actor)
        .filter(|era| era.pending_dedication)
        .ok_or("no pending dedication")?;
    if !ages::dedication_choices(game.world.era).contains(&dedication) {
        return Err("dedication unavailable in this world era".into());
    }
    if era.dedications.contains(&dedication) {
        return Err("dedication already chosen".into());
    }
    Ok(())
}

pub fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    living_major(game, actor)?;
    match cmd {
        Command::ChooseDedication { dedication } => validate_dedication(game, actor, *dedication),
        Command::ClaimUnitReward { kind, plot } => {
            ages::UnitRewardClaim::prepare(rules, game, actor, kind, *plot).map(|_| ())
        }
    }
}

pub(crate) fn prepare<'r>(
    rules: &'r Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<Plan<'r>, String> {
    let player = living_major(game, actor)?;
    let decision = match *cmd {
        Command::ChooseDedication { dedication } => {
            validate_dedication(game, actor, dedication)?;
            Decision::Dedication {
                dedication,
                baseline: dedication_baseline(game, actor, player),
            }
        }
        Command::ClaimUnitReward { ref kind, plot } => Decision::Reward(
            ages::UnitRewardClaim::prepare(rules, game, actor, kind, plot)?,
        ),
    };
    Ok(Plan { actor, decision })
}

fn dedication_baseline(game: &Game, actor: PlayerId, player: &Player) -> Vec<String> {
    let mut baseline = Vec::new();
    for t in player.boosted_techs.iter() {
        baseline.push(format!("eureka:{t}"));
    }
    for t in player.boosted_civics.iter() {
        baseline.push(format!("inspiration:{t}"));
    }
    for (id, d) in game
        .districts
        .iter()
        .filter(|(_, d)| game.cities.get(d.city).is_some_and(|c| c.owner == actor))
    {
        baseline.push(format!("dedication-district:{}", id.0));
        for b in d.buildings.unpillaged() {
            baseline.push(format!("science-building:{}:{b}", id.0));
            baseline.push(format!("greatwork-building:{}:{b}", id.0));
            baseline.push(format!("industrial-building:{}:{b}", id.0));
            baseline.push(format!("aerodrome-building:{}:{b}", id.0));
        }
    }
    baseline
}

impl Plan<'_> {
    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self { actor, decision } = self;
        match decision {
            Decision::Dedication {
                dedication,
                baseline,
            } => {
                let era = game
                    .systems
                    .environment
                    .eras
                    .get_mut(&actor)
                    .expect("prepared dedication must have a player era");
                era.milestones.extend(baseline);
                era.dedication = Some(dedication);
                era.dedications.insert(dedication);
                era.remaining_dedications = era.remaining_dedications.saturating_sub(1);
                era.pending_dedication = era.remaining_dedications > 0;
                dedication_chosen(rules, game, actor, dedication);
                vec!["dedication chosen".into()]
            }
            Decision::Reward(reward) => reward.apply(game, actor),
        }
    }
}

pub fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, cmd: Command) -> Vec<String> {
    match prepare(rules, game, actor, &cmd) {
        Ok(plan) => plan.apply(rules, game),
        Err(error) => vec![format!("rejected environment command: {error}")],
    }
}
pub fn award_era_score(game: &mut Game, actor: PlayerId, points: i32, reason: &str) {
    let taj = points >= 2
        && game
            .world
            .operational_wonder("taj_mahal")
            .and_then(|city| game.cities.get(city))
            .is_some_and(|c| c.owner == actor);
    let points = points + i32::from(taj);
    if let Some(p) = game.players.get_mut(actor) {
        p.era_score = p.era_score.saturating_add(points);
    }
    game.systems.environment.events.push(Event::EraScore {
        player: actor,
        points,
        reason: reason.into(),
    });
}
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    if power_dispatch_due(game, actor) {
        forest_fires::settle_units(rules, game, actor);
        let cities = game.players.get(actor).unwrap().cities.clone();
        for city in cities {
            refresh_city_power(rules, game, city);
        }
        settle_activation_power(rules, game, actor);
        settle_dedication(rules, game, actor);
    }
    vec![]
}

fn power_dispatch_due(game: &Game, actor: PlayerId) -> bool {
    game.players.contains(actor)
        && game
            .systems
            .environment
            .power_dispatch
            .get(&actor)
            .is_none_or(|dispatch| dispatch.turn != game.turn)
}

pub(crate) fn settle_activation_power(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    if !power_dispatch_due(game, actor) {
        return;
    }
    if let Some(city) = settle_power(rules, game, actor) {
        historic_moment(game, actor, HistoricMoment::PowerConnected { city });
    }
}

pub(crate) fn settle_end_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    forest_fires::settle_units(rules, game, actor);
    settle_dedication(rules, game, actor);
}

fn settle_dedication(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let mut milestones = Vec::new();
    let dedication = game
        .systems
        .environment
        .eras
        .get(&actor)
        .filter(|e| {
            matches!(e.age, Age::Normal | Age::Dark)
                || game
                    .players
                    .get(actor)
                    .is_some_and(|p| p.civilization == "georgia")
        })
        .and_then(|e| e.dedication);
    if let Some(p) = game.players.get(actor) {
        if dedication == Some(Dedication::FreeInquiry) {
            for t in p.boosted_techs.iter() {
                milestones.push((format!("eureka:{t}"), 1));
            }
        }
        if dedication == Some(Dedication::PenBrushVoice) {
            for t in p.boosted_civics.iter() {
                milestones.push((format!("inspiration:{t}"), 1));
            }
        }
        for &city in &p.cities {
            for (id, d) in game.districts.iter().filter(|(_, d)| d.city == city) {
                if dedication == Some(Dedication::Monumentality)
                    && rules.districts.get(d.kind).is_some_and(|def| def.specialty)
                {
                    milestones.push((format!("dedication-district:{}", id.0), 1));
                }
                if dedication == Some(Dedication::HeartbeatOfSteam) {
                    for b in d.buildings.unpillaged() {
                        if rules
                            .buildings
                            .get(b)
                            .and_then(|def| def.requirements.technology.as_ref())
                            .and_then(|t| rules.technologies.get(t))
                            .is_some_and(|t| t.era >= Era::Industrial)
                        {
                            milestones.push((format!("industrial-building:{}:{b}", id.0), 2));
                        }
                    }
                }
                if dedication == Some(Dedication::SkyAndStars) && d.kind == DistrictKind::Aerodrome
                {
                    for b in d.buildings.unpillaged() {
                        milestones.push((format!("aerodrome-building:{}:{b}", id.0), 1));
                    }
                }
                if dedication == Some(Dedication::PenBrushVoice) {
                    for b in d.buildings.unpillaged() {
                        if matches!(
                            b.as_str(),
                            "amphitheater"
                                | "art_museum"
                                | "archaeological_museum"
                                | "broadcast_center"
                                | "palace"
                        ) {
                            milestones.push((format!("greatwork-building:{}:{b}", id.0), 1));
                        }
                    }
                }
                if dedication == Some(Dedication::FreeInquiry) {
                    for b in d.buildings.unpillaged() {
                        if rules
                            .buildings
                            .get(b)
                            .is_some_and(|def| def.yields.science > 0)
                        {
                            milestones.push((format!("science-building:{}:{b}", id.0), 1));
                        }
                    }
                }
            }
        }
    }
    if golden_dedication(game, actor, Dedication::Exodus) {
        crate::culture::earn_person_points(rules, game, actor, crate::culture::Class::Prophet, 400);
    }
    for (key, points) in milestones {
        if game
            .systems
            .environment
            .eras
            .entry(actor)
            .or_default()
            .milestones
            .insert(key.clone())
        {
            award_era_score(game, actor, points, &key);
        }
    }
}

/// Deterministic damage once an event has been selected. This helper consumes no RNG.
/// Scenarios can also place a scripted accident on a tile without a reactor.
pub fn resolve_disaster(
    rules: &Ruleset,
    game: &mut Game,
    kind: DisasterKind,
    epicenter: PlotId,
    severity: u32,
) {
    if game.board.get(epicenter).is_none() {
        return;
    }
    let severity = severity.clamp(1, 3);
    if kind == DisasterKind::Flood {
        let river = game.board.first_floodplain_river(epicenter);
        resolve_selected_river_flood(rules, game, epicenter, severity, river, false);
        return;
    }
    if kind == DisasterKind::NuclearAccident {
        reactors::resolve_authored_accident(rules, game, epicenter, severity);
        return;
    }
    if kind == DisasterKind::Drought {
        resolve_drought(game, epicenter, severity, false);
        return;
    }
    if kind == DisasterKind::ForestFire {
        forest_fires::resolve(rules, game, epicenter, severity);
        return;
    }
    if kind == DisasterKind::MeteorShower {
        meteors::resolve(game, epicenter, severity);
        return;
    }
    let affected = if let Some(storm) = kind.storm_profile(severity) {
        storm.footprint(game, epicenter)
    } else if kind == DisasterKind::Volcano {
        volcanic_footprint(game, epicenter, severity)
    } else {
        disaster_footprint(game, kind, epicenter)
    };
    resolve_disaster_footprint(
        rules,
        game,
        DisasterOccurrence::new(kind, epicenter, severity),
        affected,
        (false, false),
    );
}

/// Resolve a particular river's flood. Returns false if the epicenter is ineligible for that river.
pub fn resolve_river_flood(
    rules: &Ruleset,
    game: &mut Game,
    river: RiverId,
    epicenter: PlotId,
    severity: u32,
) -> bool {
    resolve_selected_river_flood(
        rules,
        game,
        epicenter,
        severity.clamp(1, 3),
        Some(river),
        false,
    )
}

fn resolve_selected_river_flood(
    rules: &Ruleset,
    game: &mut Game,
    epicenter: PlotId,
    severity: u32,
    river: Option<RiverId>,
    scheduled: bool,
) -> bool {
    let Some(flood) = river_flood(game, epicenter, severity, river) else {
        return false;
    };
    if flood.affected.is_empty() {
        return false;
    }
    record_river_flood(game, river, flood.floodplains);
    let occurrence = DisasterOccurrence {
        kind: DisasterKind::Flood,
        epicenter,
        severity,
        river,
    };
    if scheduled && rules.id == crate::content::STOCK_RULESET_ID {
        apply_scheduled_river_flood(rules, game, occurrence, &flood.affected, flood.protection);
        occurrence.record(game, flood.affected);
    } else {
        resolve_disaster_footprint(rules, game, occurrence, flood.affected, flood.protection);
    }
    true
}

fn resolve_disaster_footprint(
    rules: &Ruleset,
    game: &mut Game,
    occurrence: DisasterOccurrence,
    affected: Vec<PlotId>,
    protection: (bool, bool),
) {
    apply_disaster_footprint(rules, game, occurrence, &affected, protection);
    occurrence.record(game, affected);
}

fn apply_disaster_footprint(
    rules: &Ruleset,
    game: &mut Game,
    occurrence: DisasterOccurrence,
    affected: &[PlotId],
    (dam_protected, bath_protected): (bool, bool),
) {
    let DisasterOccurrence {
        kind,
        epicenter,
        severity,
        ..
    } = occurrence;
    let climate_phase = game.systems.environment.climate_phase;
    let volcano_profile = (kind == DisasterKind::Volcano)
        .then(|| crate::geography::volcano_profile(game, epicenter))
        .flatten();
    let storm = kind.storm_profile(severity);
    let storm_seed = storm.map(|_| storm_step_seed(game, epicenter));
    let storm_event = kind == DisasterKind::Storm || storm.is_some();
    let desertification = (climate_phase >= 5 && storm_event)
        .then(|| Desertification::new(game, epicenter, climate_phase));
    let mut victims = BTreeSet::new();
    let mut cities_hit = BTreeSet::new();
    for &id in affected {
        let owning_city = game
            .cities
            .iter()
            .find(|(_, c)| c.territory.contains(&id))
            .map(|(cid, _)| cid);
        let egypt = kind == DisasterKind::Flood
            && game
                .board
                .get(id)
                .and_then(|p| p.owner)
                .and_then(|owner| game.players.get(owner))
                .is_some_and(|p| p.civilization == "egypt");
        let protected = egypt || dam_protected || bath_protected;
        let infrastructure_immune = protected
            || owning_city
                .is_some_and(|cid| crate::diplomacy::environmental_damage_immune(game, cid));
        let tile = game.board.get(id).unwrap();
        let plot_owner = tile.owner;
        let power_city = (tile.district.is_some() || plot_has_renewable_improvement(game, id))
            .then_some(owning_city)
            .flatten();
        let storm_impact = storm
            .zip(storm_seed)
            .map(|(storm, seed)| storm.authored_impact(kind, tile, seed, id));
        let volcanic_destruction =
            !infrastructure_immune && kind == DisasterKind::Volcano && severity == 3;
        let ruin_improvement = volcanic_destruction
            || storm_impact
                .as_ref()
                .is_some_and(|impact| impact.destroy_improvement);
        let district_damage = !infrastructure_immune
            && volcano_profile.is_none_or(|v| v.district_damage)
            && storm_impact
                .as_ref()
                .is_none_or(|impact| impact.pillage_district);
        let unit_damage_base = storm.map_or(severity as i32 * 20, |storm| {
            storm.unit_damage(kind, query::is_water(tile))
        });
        let plot_civilization = plot_owner
            .and_then(|p| game.players.get(p))
            .map(|p| p.civilization.as_str())
            .unwrap_or("")
            .to_owned();
        let unit_damage: BTreeMap<UnitId, i32> = game
            .units
            .iter()
            .filter(|(uid, u)| u.plot == id && !crate::espionage::is_covert_unit(game, *uid))
            .map(|(uid, u)| {
                let player = game.players.get(u.owner);
                let immune = player.is_some_and(|p| {
                    kind == DisasterKind::Blizzard && p.civilization == "russia"
                        || matches!(kind, DisasterKind::Hurricane | DisasterKind::Storm)
                            && p.civilization == "japan"
                            && p.leader == "hojo_tokimune"
                });
                let doubled = plot_owner.is_some_and(|owner| {
                    owner != u.owner && crate::systems::is_at_war(game, u.owner, owner)
                }) && (kind == DisasterKind::Blizzard
                    && plot_civilization == "russia"
                    || matches!(kind, DisasterKind::Hurricane | DisasterKind::Storm)
                        && plot_civilization == "japan");
                (
                    uid,
                    if immune {
                        0
                    } else {
                        unit_damage_base * if doubled { 2 } else { 1 }
                    },
                )
            })
            .collect();
        if district_damage
            && let Some(did) = game.board.get(id).and_then(|p| p.district)
            && game
                .districts
                .get(did)
                .is_some_and(crate::production::district_operational)
        {
            crate::religion::on_natural_disaster_district_pillaged(game, did);
        }
        let improvement_hit = storm_impact
            .as_ref()
            .is_none_or(|impact| impact.pillage_improvement);
        if !infrastructure_immune
            && improvement_hit
            && damage_improvement(game, id, ruin_improvement)
        {
            victims.extend(plot_owner);
        }
        let p = game.board.get_mut(id).unwrap();
        if !infrastructure_immune && improvement_hit && p.road.exists() {
            p.route_pillaged = true;
        }
        if kind == DisasterKind::Flood
            && !infrastructure_immune
            && p.city.is_none()
            && let Some(owner) = p.owner
            && let Some(district) = p.district.and_then(|did| game.districts.get_mut(did))
            && pillage_flood_building(rules, district)
        {
            victims.insert(owner);
        }
        if district_damage
            && let Some(district) = p.district
            && game
                .districts
                .get(district)
                .is_some_and(crate::production::district_completed)
        {
            let buildings_pillaged = storm.is_some() && pillage_buildings(rules, game, district);
            let d = game.districts.get_mut(district).unwrap();
            if (!d.pillaged || buildings_pillaged)
                && let Some(city) = game.cities.get(d.city)
            {
                victims.insert(city.owner);
            }
            d.set_pillaged(true);
        }
        let p = game.board.get_mut(id).unwrap();
        let state = &mut game.systems.environment;
        if volcanic_destruction && p.feature != Some(Feature::Floodplains) {
            let owner = crate::vegetation::replace_feature(
                p,
                None,
                &game.players,
                &mut game.systems.diplomacy,
            );
            state
                .deforestation
                .record_removed_feature(&game.players, owner);
        }
        let h = state.hazards.entry(id).or_default();
        if kind == DisasterKind::Volcano {
            h.volcanic_soil = true;
        }
        if volcanic_destruction {
            h.fire_until = 0;
            h.fire_regrowth_until = 0;
        }
        if let Some(desertification) = desertification
            && !query::is_water(p)
        {
            desertification.apply(h, id);
        }
        match kind {
            DisasterKind::Flood => {
                apply_river_flood_fertility(
                    h,
                    climate_phase,
                    severity,
                    dam_protected || bath_protected,
                );
            }
            DisasterKind::Volcano => {
                let food = volcano_profile.map_or(100, |v| v.fertility_food);
                let production = volcano_profile.map_or(100, |v| v.fertility_production);
                credit_desertifiable_fertility(h, food, production);
            }
            _ if storm_event && climate_phase < 4 => {
                let (food, production) =
                    storm_impact.map_or((100, 0), |impact| (impact.food, impact.production));
                credit_desertifiable_fertility(h, food, production);
            }
            _ => (),
        }
        if !protected
            && storm.is_none_or(|profile| profile.severe)
            && let Some(cid) = p.city
            && cities_hit.insert(cid)
            && let Some(city) = game.cities.get_mut(cid)
        {
            let before = (city.hp, city.population, city.food);
            city.hp = (city.hp - severity as i32 * 15).max(1);
            if severity >= 2 {
                city.population = city
                    .population
                    .saturating_sub(volcano_profile.map_or(1, |v| v.population_loss))
                    .max(1);
            }
            if storm.is_none() {
                city.food = city.food.halved();
            }
            if city.hp < before.0 || city.population < before.1 || city.food < before.2 {
                victims.insert(city.owner);
            }
            if crate::city_economy::uses_stored_workforce(rules) {
                crate::city_economy::population_changed(rules, game, cid, before.1);
            }
        }
        for (uid, u) in game
            .units
            .iter_mut()
            .filter(|(_, u)| !protected && u.plot == id)
        {
            let damage = unit_damage.get(&uid).copied().unwrap_or(0);
            if u.hp > 0 && damage > 0 {
                victims.insert(u.owner);
                u.recovery_eligible = Some(false);
            }
            u.hp -= damage;
        }
        if let Some(city) = power_city {
            refresh_city_free_power(rules, game, city);
        }
    }
    let dead: Vec<_> = game
        .units
        .iter()
        .filter_map(|(id, u)| (u.hp <= 0).then_some(id))
        .collect();
    for unit in dead {
        crate::lifecycle::remove_unit(rules, game, unit);
    }
    for victim in victims {
        crate::congress::disaster(game, victim);
    }
}
pub(crate) fn set_generated_ice_melt_phases(game: &mut Game, mut phases: BTreeMap<PlotId, u8>) {
    phases.retain(|&plot, _| {
        game.board
            .get(plot)
            .is_some_and(|tile| tile.feature == Some(Feature::Ice))
    });
    let state = &mut game.systems.environment;
    state.ice_melt_phases = phases;
    state.ice_melt_schedule_initialized = true;
}

fn plan_ice_melt(game: &mut Game) {
    const ICE_MELT_SALT: u64 = 0xc07a_441d_c41e_28db;
    const CUMULATIVE_MELT_PERCENT: [usize; 7] = [10, 20, 30, 40, 55, 70, 85];
    let seed = game.map_seed.unwrap_or(game.seed);
    let ice = |plot| game.board.get(plot).unwrap().feature == Some(Feature::Ice);
    let mut ranked: Vec<_> = game
        .board
        .ids()
        .filter(|&plot| ice(plot))
        .map(|plot| {
            let neighbors = game
                .board
                .neighbors(plot)
                .into_iter()
                .filter(|&p| ice(p))
                .count();
            (
                neighbors,
                mix_u64(hazard_hash(seed, plot) ^ ICE_MELT_SALT),
                plot,
            )
        })
        .collect();
    // Start with the exposed edges of the ice field, breaking ties by map seed.
    ranked.sort_unstable();
    let mut start = 0;
    let melt_phases = &mut game.systems.environment.ice_melt_phases;
    for (i, percent) in CUMULATIVE_MELT_PERCENT.into_iter().enumerate() {
        let end = ranked.len() * percent / 100;
        melt_phases.extend(
            ranked[start..end]
                .iter()
                .map(|&(_, _, plot)| (plot, i as u8 + 1)),
        );
        start = end;
    }
}

fn melt_ice(game: &mut Game, phase: u8) {
    let state = &mut game.systems.environment;
    state.ice_melt_phases.retain(|&plot, &mut melt_phase| {
        if melt_phase <= phase {
            let tile = game.board.get_mut(plot).unwrap();
            let owner = crate::vegetation::replace_feature(
                tile,
                None,
                &game.players,
                &mut game.systems.diplomacy,
            );
            state
                .deforestation
                .record_removed_feature(&game.players, owner);
            false
        } else {
            true
        }
    });
}

fn sea_rise(rules: &Ruleset, game: &mut Game, phase: u8) {
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let transitions: Vec<_> = game
        .systems
        .environment
        .hazards
        .iter()
        .filter_map(|(&plot, hazard)| {
            let level = hazard.lowland?;
            let flood = flood_phase(level);
            let submerge = submerge_phase(level);
            let tile = game.board.get(plot).unwrap();
            if stock {
                if tile.city.is_some() || (phase != flood && phase != submerge) {
                    return None;
                }
            } else if hazard.submerged || phase < flood {
                return None;
            }
            Some((plot, phase >= submerge && tile.city.is_none()))
        })
        .collect();
    let mut affected = Vec::new();
    let mut areas = coastal_units::Areas::default();
    for (plot, submerges) in transitions {
        let tile = game.board.get(plot).unwrap();
        let owning_city = if stock {
            game.cities
                .iter()
                .find(|(_, city)| {
                    city.territory.contains(&plot)
                        && tile.owner.is_none_or(|owner| owner == city.owner)
                })
                .map(|(id, _)| id)
        } else {
            None
        };
        let protected = if stock {
            (!submerges || tile.owner.is_some())
                && owning_city.is_some_and(|city| has_installed_flood_barrier(game, city))
        } else {
            game.cities.iter().any(|(city, state)| {
                state.territory.contains(&plot)
                    && buildings(game, city).any(|b| b == "flood_barrier")
            })
        };
        if protected {
            if !stock {
                game.systems
                    .environment
                    .hazards
                    .get_mut(&plot)
                    .unwrap()
                    .flooded = false;
            }
            continue;
        }

        let changes_free_power =
            tile.district.is_some() || plot_has_renewable_improvement(game, plot);
        if !stock || !submerges {
            flood_coastal_plot(rules, game, plot, stock, owning_city);
        }
        if submerges {
            submerge_coastal_plot(rules, game, plot, stock, &mut areas);
        }
        crate::resources::note_luxury_plot_change(game, plot);
        if changes_free_power {
            refresh_plot_free_power(rules, game, plot);
        }
        affected.push(plot);
    }
    crate::cliffs::reconcile(&mut game.board);
    game.systems.environment.events.push(Event::SeaRise {
        turn: game.turn,
        phase,
        affected,
    });
}

fn has_installed_flood_barrier(game: &Game, city: CityId) -> bool {
    let city_state = game.cities.get(city).unwrap();
    city_districts(game, city, city_state).any(|district| {
        crate::production::district_completed(district)
            && district.buildings.is_installed("flood_barrier")
    })
}

fn flood_coastal_plot(
    rules: &Ruleset,
    game: &mut Game,
    plot: PlotId,
    stock: bool,
    owning_city: Option<CityId>,
) {
    game.systems
        .environment
        .hazards
        .get_mut(&plot)
        .unwrap()
        .flooded = true;
    let tile = game.board.get_mut(plot).unwrap();
    tile.route_pillaged = tile.road.exists();
    if stock
        && (tile.owner.is_none()
            || owning_city
                .is_some_and(|city| crate::diplomacy::environmental_damage_immune(game, city)))
    {
        return;
    }
    let tile = game.board.get_mut(plot).unwrap();
    let tunnel = stock && crate::movement::portals::source_active(tile);
    if let Some(improvement) = &mut tile.improvement {
        if !tunnel {
            improvement.pillaged = true;
        }
        if stock {
            return;
        }
    }
    let Some(district) = tile.district.filter(|&id| {
        game.districts
            .get(id)
            .is_some_and(crate::production::district_completed)
    }) else {
        return;
    };
    crate::religion::on_natural_disaster_district_pillaged(game, district);
    if stock {
        pillage_buildings(rules, game, district);
    }
    game.districts.get_mut(district).unwrap().set_pillaged(true);
}

fn submerge_coastal_plot(
    rules: &Ruleset,
    game: &mut Game,
    plot: PlotId,
    stock: bool,
    areas: &mut coastal_units::Areas,
) {
    let state = &mut game.systems.environment;
    let hazard = state.hazards.get_mut(&plot).unwrap();
    hazard.submerged = true;
    if stock {
        hazard.flooded = false;
    }
    hazard.fertility = Yields::ZERO;
    hazard.desertifiable_fertility = Yields::ZERO;
    hazard.river_floods = 0;
    if let Some(history) = &mut state.river_flood_history {
        history.remove(&plot);
    }
    hazard.volcanic_soil = false;
    hazard.drought_until = 0;
    hazard.fire_until = 0;
    hazard.fire_regrowth_until = 0;
    hazard.meteor_site = false;

    if stock && hazard.volcano {
        hazard.volcano = false;
        state.volcano_active_until.remove(&plot);
        if let Some(sites) = &mut state.volcano_sites {
            sites.retain(|site| site.plot != plot);
        }
    }

    let active_spies = if stock {
        coastal_units::active_spies(game, plot)
    } else {
        Vec::new()
    };
    crate::movement::portals::detach(rules, game, plot);
    let improvement = game.remove_improvement(plot);
    let district = game.board.get(plot).unwrap().district;

    if !stock {
        convert_coastal_terrain(rules, game, plot, false);
    }
    if !stock || improvement.is_none() {
        if let Some(district) = district {
            crate::lifecycle::remove_district(rules, game, district);
        }
        crate::bridges::before_removal(rules, game, plot);
        if stock
            && let Some(wonder) = game.board.get(plot).and_then(|tile| tile.wonder.clone())
            && let Some(&city) = game.world.wonders.get(&wonder)
        {
            crate::culture::on_wonder_removed(game, city, &wonder);
        }
        crate::production::wonder_site_removed(rules, game, plot);
    }

    crate::movement::portals::remove_entrance(game, plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.road = crate::RouteTier::None;
    tile.route_pillaged = false;
    if stock {
        for spy in active_spies {
            crate::espionage::abort_submerged_operation(rules, game, spy, plot);
        }
        coastal_units::relocate(rules, game, plot, areas);
        areas.record_conversion(game, plot);
    } else {
        crate::culture::embark_people_at(game, plot);
    }

    if stock {
        remove_submerged_natural_wonder(game, plot, areas);
        convert_coastal_terrain(rules, game, plot, true);
    }
    crate::npc::remove_camp(game, plot);
    game.systems.npc.villages.remove(&plot);
    crate::culture::exhaust_site(game, plot);
}

fn remove_submerged_natural_wonder(
    game: &mut Game,
    plot: PlotId,
    areas: &mut coastal_units::Areas,
) {
    let Some((id, kind)) = geography::natural_wonder_at(game, plot) else {
        return;
    };
    let footprint = &game.systems.geography.wonders[&id].tiles;
    for &member in footprint {
        areas.record_conversion(game, member);
    }
    if geography::VolcanoProfile::for_wonder(kind).is_some() {
        let environment = &mut game.systems.environment;
        for member in footprint {
            if let Some(hazard) = environment.hazards.get_mut(member) {
                hazard.volcano = false;
            }
            environment.volcano_active_until.remove(member);
        }
        if let Some(sites) = &mut environment.volcano_sites {
            sites.retain(|site| !footprint.contains(&site.plot));
        }
    }
    geography::remove_wonder(game, id);
}

fn convert_coastal_terrain(rules: &Ruleset, game: &mut Game, plot: PlotId, stock: bool) {
    game.board.clear_native_river_flags_at(plot);
    let tile = game.board.get_mut(plot).unwrap();
    let owner =
        crate::vegetation::replace_feature(tile, None, &game.players, &mut game.systems.diplomacy);
    game.systems
        .environment
        .deforestation
        .record_removed_feature(&game.players, owner);
    tile.terrain = Terrain::Coast;
    if stock {
        tile.hills = false;
    }
    let resource = tile.resource.take();
    if stock && let Some(resource) = resource {
        restore_submerged_resource(rules, game, plot, resource);
    }
}

fn restore_submerged_resource(
    rules: &Ruleset,
    game: &mut Game,
    plot: PlotId,
    resource: ResourceKind,
) {
    let tile = game.board.get(plot).unwrap();
    let sea_resource = matches!(
        resource.as_str(),
        "amber" | "crabs" | "fish" | "oil" | "pearls" | "turtles" | "whales"
    );
    if !sea_resource
        || !rules
            .resources
            .get(resource.as_str())
            .is_some_and(|def| def.can_generate_on(tile))
    {
        return;
    }
    let valid = match resource.as_str() {
        "amber" => game.board.neighbors(plot).into_iter().any(|neighbor| {
            game.board
                .get(neighbor)
                .is_some_and(|tile| !query::is_water(tile))
        }),
        "whales" => !geography::is_lake(game, plot),
        _ => true,
    };
    if valid {
        game.board.get_mut(plot).unwrap().resource = Some(resource);
    }
}
const ERAS: [Era; 9] = [
    Era::Ancient,
    Era::Classical,
    Era::Medieval,
    Era::Renaissance,
    Era::Industrial,
    Era::Modern,
    Era::Atomic,
    Era::Information,
    Era::Future,
];

fn living_majors(game: &Game) -> impl Iterator<Item = (PlayerId, &Player)> {
    game.players
        .iter()
        .filter(|(_, player)| player.alive && player.kind == PlayerKind::Major)
}

const WORLD_ERA_COUNTDOWN_ROUNDS: u32 = 10;

pub(crate) fn world_era_rounds_remaining(game: &Game) -> Option<u32> {
    game.systems
        .environment
        .world_era_transition_turn
        .map(|turn| turn.saturating_sub(game.turn))
        .filter(|remaining| (1..=WORLD_ERA_COUNTDOWN_ROUNDS).contains(remaining))
}

fn world_era_window(game: &Game) -> RangeInclusive<u32> {
    let started = game.systems.environment.world_era_started;
    let speed = speed_percent(game);
    let scaled = |standard: u32| standard.saturating_mul(speed) / 100;
    started.saturating_add(scaled(40))..=started.saturating_add(scaled(60))
}

fn world_era_ready(game: &Game, next: Era) -> bool {
    let mut total = 0usize;
    let mut advanced = 0;
    for (_, player) in living_majors(game) {
        total += 1;
        advanced += usize::from(player.era >= next);
    }
    total != 0 && advanced >= total.div_ceil(2)
}

fn update_world_era_countdown(game: &mut Game) -> Option<Era> {
    let current = ERAS.iter().position(|&era| era == game.world.era)?;
    let &next = ERAS.get(current + 1)?;
    let transition_turn = match game.systems.environment.world_era_transition_turn {
        Some(turn) => turn,
        None => {
            let window = world_era_window(game);
            let proposed = game.turn.saturating_add(WORLD_ERA_COUNTDOWN_ROUNDS);
            let turn = if proposed >= *window.end() {
                *window.end()
            } else if proposed >= *window.start() && world_era_ready(game, next) {
                proposed
            } else {
                return None;
            };
            game.systems.environment.world_era_transition_turn = Some(turn);
            turn
        }
    };
    (game.turn >= transition_turn).then_some(next)
}

/// Settle the environment for standalone callers, including authored ongoing effects.
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let sea_level = settle_round_climate(game);
    settle_round_random_events(rules, game, sea_level);
    settle_round_world_era(rules, game);
    crate::resources::reconcile_luxury_amenities(rules, game);
    vec![]
}

pub(crate) fn settle_round_climate(game: &mut Game) -> Option<u8> {
    sample_carbon_round(game);
    if carbon::authored_world_carbon(game).is_some() {
        return None;
    }
    if game.turn < scheduler::disaster_opening_turn(game)
        || game.systems.environment.last_climate_update == Some(game.turn)
    {
        return None;
    }
    game.systems.environment.last_climate_update = Some(game.turn);
    deforestation::update(game);
    let applied = game.systems.environment.climate_phase;
    (climate_phase_for_emissions(game) > applied).then_some(applied + 1)
}

fn apply_climate_phase(rules: &Ruleset, game: &mut Game, phase: u8) {
    let current = game.systems.environment.climate_phase;
    if current == 0 && !game.systems.environment.ice_melt_schedule_initialized {
        plan_ice_melt(game);
    }
    melt_ice(game, phase);
    for level in current + 1..=phase {
        sea_rise(rules, game, level);
    }
    game.systems.environment.climate_phase = phase;
    game.world.climate = i32::from(phase);
}

pub(crate) fn settle_round_world_era(rules: &Ruleset, game: &mut Game) {
    if let Some(era) = update_world_era_countdown(game) {
        let majors: Vec<_> = living_majors(game).map(|(id, _)| id).collect();
        let speed = speed_percent(game);
        game.world.era = era;
        game.systems.environment.world_era_started = game.turn;
        game.systems.environment.world_era_transition_turn = None;
        for id in majors {
            let player = game.players.get(id).unwrap();
            let score = player.era_score;
            let cities = player.cities.len();
            let e = game.systems.environment.eras.entry(id).or_default();
            let earned = score.saturating_sub(e.start_score);
            let golden = earned >= e.golden_threshold;
            e.age = if golden {
                if e.age == Age::Dark {
                    Age::Heroic
                } else {
                    Age::Golden
                }
            } else if earned < e.dark_threshold {
                Age::Dark
            } else {
                Age::Normal
            };
            if matches!(e.age, Age::Golden | Age::Heroic) {
                e.golden_ages = e.golden_ages.saturating_add(1);
            }
            if e.age == Age::Dark {
                e.dark_ages = e.dark_ages.saturating_add(1);
            }
            e.start_score = score;
            (e.dark_threshold, e.golden_threshold) = era_score_thresholds(era, speed, cities, e);
            e.pending_dedication = true;
            e.remaining_dedications = if e.age == Age::Heroic { 3 } else { 1 };
            e.dedication = None;
            e.dedications.clear();
            if !crate::government::uses_stock_access(rules) {
                crate::government::open_configuration(game, id);
            }
            crate::engine::emit_game_event(
                game,
                crate::engine::GameEvent::EraChanged { actor: id, era },
            );
        }
        game.systems.environment.events.push(Event::EraChanged {
            turn: game.turn,
            era,
        });
        crate::diplomacy::on_quest_world_era_changed(rules, game);
    }
}

pub(crate) fn settle_round_random_events(rules: &Ruleset, game: &mut Game, sea_level: Option<u8>) {
    // Legacy authored CO₂ amounts may explicitly set several phases at once.
    if carbon::authored_world_carbon(game).is_some() {
        let phase = climate_phase_for_emissions(game);
        if phase > game.systems.environment.climate_phase {
            apply_climate_phase(rules, game, phase);
        }
    }
    advance_weather(rules, game);
    match draw_world_event(game, sea_level) {
        Some(SelectedEvent::SeaLevel(phase)) => apply_climate_phase(rules, game, phase),
        Some(SelectedEvent::Disaster(occurrence)) => {
            apply_scheduled_disaster(rules, game, occurrence)
        }
        Some(SelectedEvent::StormWithoutOrigin { kind, severity }) => {
            game.systems
                .environment
                .events
                .push(Event::StormWithoutOrigin {
                    turn: game.turn,
                    end_turn: game.turn.saturating_add(STORM_LIFETIME),
                    kind,
                    severity,
                });
        }
        Some(SelectedEvent::DroughtWithoutOrigin { severity }) => {
            game.systems
                .environment
                .events
                .push(Event::DroughtWithoutOrigin {
                    turn: game.turn,
                    severity,
                });
        }
        None => {}
    }
    reactors::advance_reactors(game);
}

fn apply_scheduled_disaster(rules: &Ruleset, game: &mut Game, occurrence: DisasterOccurrence) {
    let DisasterOccurrence {
        kind,
        epicenter: plot,
        severity,
        river,
    } = occurrence;
    if kind == DisasterKind::Flood {
        if !resolve_selected_river_flood(rules, game, plot, severity, river, true)
            && let Some(river) = river
        {
            // A scheduled flood still enters the river's history if its stored
            // origin no longer supports physical flood effects.
            record_river_flood(game, Some(river), Vec::new());
            game.systems.environment.events.push(Event::Disaster {
                turn: game.turn,
                kind,
                epicenter: plot,
                severity,
                affected: Vec::new(),
                river: Some(river),
            });
        }
    } else if kind == DisasterKind::Drought {
        resolve_drought(game, plot, severity, true);
    } else if kind == DisasterKind::NuclearAccident {
        reactors::resolve_scheduled_accident(rules, game, occurrence);
    } else if kind == DisasterKind::Volcano {
        volcanoes::resolve_scheduled_eruption(rules, game, occurrence);
    } else if let Some(profile) = kind.storm_profile(severity) {
        storm_tracks::begin(rules, game, occurrence, profile);
    } else {
        resolve_disaster(rules, game, kind, plot, severity);
    }
}
pub fn validate_state(_rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (id, h) in &game.systems.environment.hazards {
        let Some(tile) = game.board.get(*id) else {
            return Err("invalid environment hazard metadata".into());
        };
        if h.lowland.is_some_and(|n| !(1..=3).contains(&n)) {
            return Err("invalid environment hazard metadata".into());
        }
        if !forest_fires::valid_deadlines(game.turn, tile, h) {
            return Err("forest fire deadline does not match tile state".into());
        }
        if h.meteor_site && (h.submerged || !query::is_passable_land(tile)) {
            return Err("Meteor Site must be on unsubmerged passable land".into());
        }
    }
    let state = &game.systems.environment;
    if state
        .river_flood_history
        .iter()
        .flatten()
        .any(|(&plot, &count)| game.board.get(plot).is_none() || count == 0)
    {
        return Err("invalid river flood history".into());
    }
    if state
        .explicit_river_flood_history
        .iter()
        .flatten()
        .any(|(&river, &count)| game.board.river_floodplains(river).is_none() || count == 0)
        || state.events.iter().any(|event| {
            matches!(event, Event::Disaster { kind, river: Some(river), .. }
                if *kind != DisasterKind::Flood || game.board.river_floodplains(*river).is_none())
        })
    {
        return Err("invalid explicit river flood history".into());
    }
    if state.events.iter().any(|event| {
        matches!(*event, Event::StormWithoutOrigin { turn, end_turn, kind, severity }
            if turn > game.turn
                || end_turn != turn.saturating_add(STORM_LIFETIME)
                || !matches!(severity, 1 | 3)
                || kind.storm_profile(severity).is_none())
    }) {
        return Err("invalid storm history without origin".into());
    }
    if state.events.iter().any(|event| {
        matches!(*event, Event::DroughtWithoutOrigin { turn, severity }
            if turn > game.turn || !matches!(severity, 1 | 3))
    }) {
        return Err("invalid drought history without origin".into());
    }
    storm_tracks::validate(game)?;
    if state
        .eras
        .values()
        .any(|era| era.dark_threshold < 0 || era.golden_threshold < era.dark_threshold)
    {
        return Err("invalid Era Score thresholds".into());
    }
    if state
        .volcano_active_until
        .iter()
        .any(|(&id, &until)| until == 0 || !volcanoes::ordinary_volcano(game, id))
    {
        return Err("invalid volcano activity metadata".into());
    }
    volcanoes::validate_sites(game)?;
    if game.board.ids().any(|id| {
        game.board
            .get(id)
            .unwrap()
            .feature
            .is_some_and(Feature::is_fire_affected)
            && !state.hazards.contains_key(&id)
    }) {
        return Err("forest fire tile is missing hazard metadata".into());
    }
    validate_dispatches(game)?;
    carbon::validate_carbon(game)?;
    state.deforestation.validate(game)?;
    if state.speed_percent > 1000
        || state.co2_per_point < 0
        || state.weather.iter().any(|w| {
            game.board.get(w.plot).is_none()
                || w.remaining >= STORM_LIFETIME
                || w.direction >= 6
                || !(1..=3).contains(&w.severity)
                || w.kind == DisasterKind::MeteorShower
        })
    {
        return Err("invalid environment simulation parameters".into());
    }
    if state.pending_unit_rewards.iter().any(|(actor, rewards)| {
        game.players.get(*actor).is_none() || rewards.iter().any(|k| k != "giant_death_robot")
    }) {
        return Err("invalid pending environment reward".into());
    }
    if state.climate_phase > 7
        || state
            .last_climate_update
            .is_some_and(|turn| turn > game.turn)
    {
        return Err("invalid climate phase".into());
    }
    if state.ice_melt_phases.iter().any(|(&plot, &phase)| {
        (state.climate_phase == 0 && !state.ice_melt_schedule_initialized)
            || phase <= state.climate_phase
            || phase > 7
            || game
                .board
                .get(plot)
                .is_none_or(|tile| tile.feature != Some(Feature::Ice))
    }) {
        return Err("invalid sea ice melt phase".into());
    }
    if let Some(turn) = state.world_era_transition_turn {
        let window = world_era_window(game);
        // Keep the dates of transitions scheduled by older saves.
        let max_remaining = WORLD_ERA_COUNTDOWN_ROUNDS.max(10 * speed_percent(game) / 100);
        if game.world.era == Era::Future
            || !window.contains(&turn)
            || !(1..=max_remaining).contains(&turn.saturating_sub(game.turn))
        {
            return Err("invalid World Era countdown".into());
        }
    }
    Ok(())
}

/// Add missing public-content infrastructure. Existing catalog entries retain their yields.
pub fn install_rules(rules: &mut Ruleset) {
    use crate::rules::{BuildingDef, ImprovementDef, Requirements};
    let req = |tech: &str| Requirements {
        technology: Some(tech.into()),
        ..Default::default()
    };
    for (key, name, district, cost, tech, prior, yields) in [
        (
            "oil_power_plant",
            "Oil Power Plant",
            DistrictKind::IndustrialZone,
            360,
            "electricity",
            Some("factory"),
            Yields {
                production: 300,
                ..Yields::ZERO
            },
        ),
        (
            "flood_barrier",
            "Flood Barrier",
            DistrictKind::CityCenter,
            80,
            "computers",
            None,
            Yields::ZERO,
        ),
    ] {
        rules.buildings.entry(key.into()).or_insert(BuildingDef {
            name: name.into(),
            district,
            cost: cost * 100,
            gold_cost: cost * 400,
            prerequisite_building: prior.map(str::to_owned),
            requirements: req(tech),
            yields,
            ..Default::default()
        });
    }
    if let Some(d) = rules.buildings.get_mut("flood_barrier") {
        d.gold_cost = 0;
        d.maintenance = 100;
    }
    rules
        .buildings
        .entry("hydroelectric_dam".into())
        .or_insert(BuildingDef {
            name: "Hydroelectric Dam".into(),
            district: DistrictKind::Dam,
            cost: 44000,
            gold_cost: 176000,
            maintenance: 100,
            requirements: req("electricity"),
            ..Default::default()
        });
    if let Some(d) = rules.buildings.get_mut("coal_power_plant") {
        d.yields = Yields::ZERO;
        if !d
            .modifier_rules
            .iter()
            .any(Rule::uses_district_adjacency_copy)
        {
            d.modifier_rules.push(Rule {
                recipient: RecipientKind::City,
                conditions: vec![RecipientCondition::SameCity],
                operations: vec![Operation::Add(Value::DistrictAdjacencyYieldCopy(
                    COAL_PLANT_ADJACENCY,
                ))],
            });
        }
    }
    if let Some(d) = rules.buildings.get_mut("nuclear_power_plant") {
        d.yields = Yields {
            production: 400,
            science: 300,
            ..Yields::ZERO
        };
    }
    for (key, name, cost, tech) in [
        (
            "recommission_nuclear_reactor",
            "Recommission Nuclear Reactor",
            400,
            "nuclear_fission",
        ),
        (
            "convert_to_coal_power",
            "Convert to Coal Power",
            300,
            "industrialization",
        ),
        (
            "convert_to_oil_power",
            "Convert to Oil Power",
            300,
            "electricity",
        ),
        (
            "convert_to_nuclear_power",
            "Convert to Nuclear Power",
            300,
            "nuclear_fission",
        ),
    ] {
        rules
            .projects
            .entry(key.into())
            .or_insert(crate::rules::ProjectDef {
                name: name.into(),
                cost: cost * 100,
                district: Some(DistrictKind::IndustrialZone),
                requirements: req(tech),
                ..Default::default()
            });
    }
    rules
        .projects
        .entry("carbon_recapture".into())
        .or_insert(crate::rules::ProjectDef {
            name: "Carbon Recapture".into(),
            cost: 40000,
            district: Some(DistrictKind::IndustrialZone),
            requirements: Requirements {
                civic: Some("global_warming_mitigation".into()),
                ..Default::default()
            },
            ..Default::default()
        });
    for (key, name, tech, terrains, hills) in [
        (
            "solar_farm",
            "Solar Farm",
            "satellites",
            vec![Terrain::Grassland, Terrain::Plains, Terrain::Desert],
            false,
        ),
        (
            "wind_farm",
            "Wind Farm",
            "composites",
            vec![
                Terrain::Grassland,
                Terrain::Plains,
                Terrain::Desert,
                Terrain::Tundra,
            ],
            true,
        ),
        (
            "offshore_wind_farm",
            "Offshore Wind Farm",
            "composites",
            vec![Terrain::Coast],
            false,
        ),
        (
            "geothermal_plant",
            "Geothermal Plant",
            "synthetic_materials",
            vec![
                Terrain::Grassland,
                Terrain::Plains,
                Terrain::Desert,
                Terrain::Tundra,
            ],
            false,
        ),
    ] {
        rules
            .improvements
            .entry(key.into())
            .or_insert(ImprovementDef {
                tourism: 0,
                adjacency_effects: Vec::new(),
                forbidden_features: Vec::new(),
                work_target: Default::default(),
                disallow_adjacent_same_kind: false,
                can_pillage: true,
                can_remove: true,
                workable: true,
                name: name.into(),
                yields: Yields {
                    production: 100,
                    ..Yields::ZERO
                },
                valid_terrains: terrains,
                requires_hills: hills,
                requirements: req(tech),
                ..Default::default()
            });
    }
}

pub fn golden_dedication(game: &Game, actor: PlayerId, dedication: Dedication) -> bool {
    game.systems.environment.eras.get(&actor).is_some_and(|e| {
        matches!(e.age, Age::Golden | Age::Heroic) && e.dedications.contains(&dedication)
    })
}
pub fn unit_movement_bonus(game: &Game, actor: PlayerId, kind: &str) -> i32 {
    if (kind == "builder" && golden_dedication(game, actor, Dedication::Monumentality))
        || (matches!(kind, "missionary" | "apostle" | "inquisitor" | "guru")
            && golden_dedication(game, actor, Dedication::Exodus))
    {
        2
    } else {
        0
    }
}
pub fn unit_charge_bonus(game: &Game, actor: PlayerId, kind: &str) -> u32 {
    if matches!(kind, "missionary" | "apostle" | "inquisitor" | "guru")
        && golden_dedication(game, actor, Dedication::Exodus)
    {
        2
    } else {
        0
    }
}
pub fn purchase_cost(
    game: &Game,
    actor: PlayerId,
    unit: &crate::rules::UnitDef,
    faith: bool,
) -> Option<i32> {
    let monument = golden_dedication(game, actor, Dedication::Monumentality);
    let civilian = unit.class == crate::rules::UnitClass::Civilian;
    let base = if faith {
        if unit.faith_cost > 0 {
            unit.faith_cost
        } else if monument && civilian {
            unit.cost * 2
        } else {
            return None;
        }
    } else {
        unit.gold_cost
    };
    if base <= 0 {
        return None;
    }
    Some(if monument && (unit.can_found || unit.can_improve) {
        base * 70 / 100
    } else {
        base
    })
}

pub fn religion_converted(game: &mut Game, actor: PlayerId, city: CityId) {
    let georgia = game
        .players
        .get(actor)
        .is_some_and(|p| p.civilization == "georgia");
    let e = game.systems.environment.eras.entry(actor).or_default();
    let first = e.milestones.insert(format!("converted:{}", city.0));
    let eligible = (matches!(e.age, Age::Normal | Age::Dark) || georgia)
        && e.dedications.contains(&Dedication::Exodus);
    if first && eligible {
        award_era_score(game, actor, 2, "first religious conversion");
    }
}

pub fn improvement_allowed(game: &Game, plot: PlotId, kind: &str) -> bool {
    game.board
        .get(plot)
        .is_some_and(|tile| crate::engine::workers::environment_placement(tile, kind))
}
pub fn research_boost_bonus(game: &Game, actor: PlayerId, civic: bool) -> i32 {
    if golden_dedication(
        game,
        actor,
        if civic {
            Dedication::PenBrushVoice
        } else {
            Dedication::FreeInquiry
        },
    ) {
        10
    } else {
        0
    }
}

pub fn city_amenities(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    crate::modifier::powered_building_amenities(rules, game, city)
}
