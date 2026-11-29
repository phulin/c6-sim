//! Deterministic approximate setup. City-State selection and Future Era research
//! use gameplay RNG before map generation uses the separate map stream.
use crate::model::ImprovementKind;
#[cfg(test)]
use crate::model::LeaderKind;
use crate::model::{CivilizationKind, DistrictKind, PlayerCivilization};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU32;

pub(crate) mod game_difficulty;
mod game_speed;
mod map_options;
mod map_profiles;
mod placement_rank;
mod resource_options;
pub(crate) mod start_era;
mod start_positions;
mod stock_tribal_villages;
pub use crate::environment::DisasterIntensity;
pub use game_difficulty::{BuilderGrant, DifficultySettings, GameDifficulty};
pub use game_speed::GameSpeed;
pub use map_options::{Rainfall, Temperature, WorldAge};
pub use map_profiles::{MapProfile, SeaLevel};
pub use resource_options::Resources;
pub use start_era::StartEra;
pub use start_positions::StartPosition;

/// The Turn Limit option selected for a new game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TurnLimitMode {
    #[default]
    ByGameSpeed,
    /// Number of rounds to play from the starting era's opening turn.
    Custom(NonZeroU32),
    NoTurnLimit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameConfig {
    #[serde(default)]
    pub map_size: crate::model::MapSize,
    #[serde(default)]
    pub map_profile: MapProfile,
    #[serde(default, skip_serializing_if = "WorldAge::is_standard")]
    pub world_age: WorldAge,
    #[serde(default, skip_serializing_if = "Temperature::is_standard")]
    pub temperature: Temperature,
    #[serde(default, skip_serializing_if = "Rainfall::is_standard")]
    pub rainfall: Rainfall,
    #[serde(default, skip_serializing_if = "SeaLevel::is_standard")]
    pub sea_level: SeaLevel,
    #[serde(default, skip_serializing_if = "Resources::is_standard")]
    pub resources: Resources,
    #[serde(default, skip_serializing_if = "StartPosition::is_standard")]
    pub start_position: StartPosition,
    #[serde(default, skip_serializing_if = "GameSpeed::is_standard")]
    pub game_speed: GameSpeed,
    #[serde(default, skip_serializing_if = "StartEra::is_ancient")]
    pub start_era: StartEra,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<GameDifficulty>,
    /// Major player ID in roster order. Defaults to the first major.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty_human: Option<PlayerId>,
    #[serde(default, skip_serializing_if = "DisasterIntensity::is_moderate")]
    pub disaster_intensity: DisasterIntensity,
    #[serde(default)]
    pub max_religions: Option<u32>,
    /// Game Random Seed. Gameplay uses the low 32 bits, including an explicit zero.
    /// The full value initializes the map stream when `map_seed` is absent.
    pub seed: u64,
    /// Map Random Seed. Overrides the seed used to initialize the map stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_seed: Option<u64>,
    pub width: u32,
    pub height: u32,
    pub major_players: u32,
    /// Team IDs in major roster order. Omitting the array or an individual
    /// team ID allows stock setup to allocate a separate team for that seat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub major_teams: Option<Vec<Option<u32>>>,
    /// The stock Teams Share Visibility option.
    #[serde(
        default = "default_teams_share_visibility",
        skip_serializing_if = "team_visibility_enabled"
    )]
    pub teams_share_visibility: bool,
    pub city_states: u32,
    /// Eligible City-State Picker keys. An omitted pool uses the stock Gathering Storm roster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub city_state_pool: Option<Vec<String>>,
    /// Natural Wonder Picker keys. An omitted pool uses the full catalog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub natural_wonder_pool: Option<Vec<String>>,
    pub barbarians: bool,
    #[serde(default = "default_tribal_villages")]
    pub tribal_villages: bool,
    #[serde(default)]
    pub monopolies_and_corporations: bool,
    /// Number of rounds from the opening turn. Zero selects the Game Speed limit unless
    /// `no_turn_limit` is set.
    #[serde(default)]
    pub turn_limit: u32,
    /// Selects No Turn Limit. Requires `turn_limit` to be zero.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_turn_limit: bool,
    #[serde(default, skip_serializing_if = "VictoryConditions::all_enabled")]
    pub victory_conditions: VictoryConditions,
}
const fn default_tribal_villages() -> bool {
    true
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            map_size: crate::model::MapSize::Standard,
            map_profile: MapProfile::default(),
            world_age: WorldAge::default(),
            temperature: Temperature::default(),
            rainfall: Rainfall::default(),
            sea_level: SeaLevel::default(),
            resources: Resources::default(),
            start_position: StartPosition::default(),
            game_speed: GameSpeed::default(),
            start_era: StartEra::default(),
            difficulty: None,
            difficulty_human: None,
            disaster_intensity: DisasterIntensity::default(),
            max_religions: None,
            seed: 1,
            map_seed: None,
            width: 36,
            height: 24,
            major_players: 4,
            major_teams: None,
            teams_share_visibility: default_teams_share_visibility(),
            city_states: 3,
            city_state_pool: None,
            natural_wonder_pool: None,
            barbarians: true,
            tribal_villages: default_tribal_villages(),
            monopolies_and_corporations: false,
            turn_limit: 0,
            no_turn_limit: false,
            victory_conditions: VictoryConditions::default(),
        }
    }
}

impl GameConfig {
    pub fn turn_limit_mode(&self) -> Result<TurnLimitMode, &'static str> {
        match (NonZeroU32::new(self.turn_limit), self.no_turn_limit) {
            (None, false) => Ok(TurnLimitMode::ByGameSpeed),
            (Some(limit), false) => Ok(TurnLimitMode::Custom(limit)),
            (None, true) => Ok(TurnLimitMode::NoTurnLimit),
            (Some(_), true) => Err("custom turn limit conflicts with No Turn Limit"),
        }
    }

    pub fn set_turn_limit_mode(&mut self, mode: TurnLimitMode) {
        self.turn_limit = match mode {
            TurnLimitMode::Custom(limit) => limit.get(),
            TurnLimitMode::ByGameSpeed | TurnLimitMode::NoTurnLimit => 0,
        };
        self.no_turn_limit = mode == TurnLimitMode::NoTurnLimit;
    }
}

use crate::{
    diplomacy::{
        CITY_STATE_ROSTER, CityStateDefinition, CityStateIdentity, STOCK_CITY_STATES,
        city_state_definition,
    },
    environment::RiverNetwork,
    hex::{Board, RiverEdge, river_edge},
    ids::*,
    model::*,
    rng::{Rng, RngStreams},
    rules::Ruleset,
    store::Store,
};

fn pick_city_states(
    keys: Option<&[String]>,
    requested: u32,
    rng: &mut Rng,
) -> Result<Vec<&'static CityStateDefinition>, String> {
    let mut eligible = BTreeSet::new();
    if let Some(keys) = keys {
        for key in keys {
            let identity = CityStateIdentity::from_key(key)
                .ok_or_else(|| format!("unknown city-state key {key:?}"))?;
            if !eligible.insert(identity) {
                return Err(format!("duplicate city-state key {key:?}"));
            }
        }
    }

    let mut definitions: Vec<_> = STOCK_CITY_STATES
        .iter()
        .copied()
        .filter(|identity| keys.is_none() || eligible.remove(identity))
        .map(city_state_definition)
        .collect();
    definitions.extend(
        CITY_STATE_ROSTER
            .iter()
            .filter(|definition| eligible.contains(&definition.identity)),
    );

    // The first resolution pass precedes slot allocation. Dependent count
    // resolution then seats players from a fresh permutation of the same pool.
    shuffle_city_states(&mut definitions.clone(), rng);
    if requested == 0 {
        return Ok(Vec::new());
    }
    shuffle_city_states(&mut definitions, rng);
    definitions.truncate(requested as usize);
    Ok(definitions)
}

fn shuffle_city_states(pool: &mut [&CityStateDefinition], rng: &mut Rng) {
    for index in 0..pool.len() {
        let offset = rng.below((pool.len() - index) as u32).unwrap() as usize;
        pool.swap(index, index + offset);
    }
}

fn place_ocean_starts(
    rules: &Ruleset,
    game: &mut Game,
    land_starts: &[PlotId],
    mainland: Option<&[bool]>,
) {
    use crate::civilization::traits::{Trait, has};
    let ocean_players: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major && has(rules, p, Trait::Kupe))
        .map(|(id, p)| (land_starts[id.0 as usize], p.units.clone()))
        .collect();
    if ocean_players.is_empty() {
        return;
    }
    let city_sites: Vec<_> = game
        .cities
        .iter()
        .map(|(_, city)| city.plot)
        .chain(
            game.players
                .iter()
                .filter(|(_, p)| p.kind == PlayerKind::CityState && p.cities.is_empty())
                .map(|(id, _)| land_starts[id.0 as usize]),
        )
        .collect();

    let blocked: BTreeSet<_> = game
        .units
        .iter()
        .map(|(_, u)| u.plot)
        .chain(game.world.camps.keys().copied())
        .chain(game.systems.npc.villages.iter().copied())
        .chain(
            game.systems
                .geography
                .wonders
                .values()
                .flat_map(|w| w.tiles.iter().copied()),
        )
        .collect();
    let board = &game.board;
    let open = |p| board.get(p).unwrap().owner.is_none() && !blocked.contains(&p);
    // Flood seaward from valid landing plots. An isolated Ocean tile surrounded
    // by mountains, foreign territory or blocked water cannot strand a Settler.
    let mut steps = vec![u32::MAX; board.plots.len()];
    let mut frontier = VecDeque::new();
    for p in board.ids().filter(|&p| open(p)) {
        if mainland.is_none_or(|land| land[p.0 as usize])
            && crate::query::is_passable_land(board.get(p).unwrap())
            && city_sites
                .iter()
                .all(|&start| board.distance(p, start).unwrap() >= 4)
        {
            steps[p.0 as usize] = 0;
            frontier.push_back(p);
        }
    }
    while let Some(p) = frontier.pop_front() {
        for n in board.neighbors(p) {
            if steps[n.0 as usize] == u32::MAX
                && !board.has_cliff(p, n)
                && crate::query::is_navigable_water(board.get(n).unwrap())
                && open(n)
            {
                steps[n.0 as usize] = steps[p.0 as usize] + 1;
                frontier.push_back(n);
            }
        }
    }

    let mut ocean_starts = Vec::new();
    for (anchor, units) in ocean_players {
        if !units.iter().all(|&id| {
            crate::query::movement_capabilities(rules, game, id).is_some_and(|cap| {
                cap.domain == crate::rules::Domain::Land && cap.can_embark && cap.can_enter_ocean
            })
        }) {
            continue;
        }
        let start = board
            .ids()
            .filter(|&p| {
                steps[p.0 as usize] != u32::MAX
                    && board.get(p).unwrap().terrain == Terrain::Ocean
                    && land_starts
                        .iter()
                        .chain(&ocean_starts)
                        .all(|&s| s == anchor || board.distance(p, s).unwrap() >= 4)
                    && game.units.iter().all(|(id, unit)| {
                        units.contains(&id) || board.distance(p, unit.plot).unwrap() >= 4
                    })
            })
            // Prefer a short voyage, with the land anchor breaking ties to
            // keep starts distributed by the existing map placement.
            .min_by_key(|&p| {
                (
                    steps[p.0 as usize].abs_diff(3),
                    board.distance(anchor, p),
                    p,
                )
            });
        if let Some(start) = start {
            let mut deployment = Vec::new();
            if game.world.start_era.is_ancient() && units.len() == 2 {
                deployment.extend(units.iter().map(|&id| (id, start)));
            } else {
                let mut plots: Vec<_> = board
                    .ids()
                    .filter_map(|p| {
                        let distance = board.distance(start, p)?;
                        (distance <= 2
                            && steps[p.0 as usize] != u32::MAX
                            && board.get(p)?.terrain == Terrain::Ocean
                            && ocean_starts
                                .iter()
                                .all(|&other| board.distance(p, other).unwrap() >= 4))
                        .then_some((distance, p))
                    })
                    .collect();
                plots.sort_unstable();
                let mut occupied = BTreeSet::new();
                for id in units {
                    let class = rules.units[game.units.get(id).unwrap().kind].class;
                    let layer = crate::query::stacking_layer(class);
                    if let Some(&(_, plot)) =
                        plots.iter().find(|&&(_, p)| occupied.insert((p, layer)))
                    {
                        deployment.push((id, plot));
                    } else {
                        deployment.clear();
                        break;
                    }
                }
            }
            if deployment.is_empty() {
                continue;
            }
            ocean_starts.push(start);
            for (id, plot) in deployment {
                game.units.relocate(id, plot).unwrap().embarked = true;
            }
        }
    }
}

pub fn new_game(rules: &Ruleset, config: GameConfig) -> Result<Game, String> {
    let roster: Vec<_> = rules
        .civilizations
        .iter()
        .take(config.major_players as usize)
        .map(|(key, def)| {
            Ok(crate::civilization::CivilizationSelection {
                civilization: key,
                leader: def
                    .default_leader
                    .ok_or_else(|| format!("missing default leader for {key}"))?,
            })
        })
        .collect::<Result<_, String>>()?;
    new_game_with_roster(rules, config, &roster)
}

fn floodplain_rank(seed: u64, plot: PlotId) -> u64 {
    crate::rng::mix_u64(seed ^ 0x9d6c_10b7_fe90_5a3d ^ u64::from(plot.0))
}

fn seed_river_edge(board: &mut Board, edges: &mut Vec<RiverEdge>, a: PlotId, b: PlotId) {
    let edge = river_edge(a, b);
    if !board.river_edges.contains(&edge) && board.set_river(a, b, true) {
        edges.push(edge);
    }
}

fn seed_start_rivers(
    board: &mut Board,
    edges: &mut Vec<RiverEdge>,
    starts: &[PlotId],
    major_count: usize,
    seed: u64,
) -> BTreeSet<PlotId> {
    let geometry = board.geometry();
    let mut start_banks = BTreeSet::new();
    for &start in starts {
        if let Some(bank) = board
            .neighbors(start)
            .into_iter()
            .find(|&p| crate::query::is_passable_land(board.get(p).unwrap()))
        {
            seed_river_edge(board, edges, start, bank);
        }
    }
    for &start in &starts[..major_count] {
        // Three edges meeting at a vertex give two first-ring banks with
        // two sides on the same river. A deposit can occupy one bank without
        // precluding a Dam on the other.
        let hex = geometry.hex(start).unwrap();
        let best = (0..6)
            .filter_map(|side| {
                let bank = geometry.id_at(hex.neighbor(side))?;
                let other = geometry.id_at(hex.neighbor(side + 1))?;
                (crate::query::is_passable_land(board.get(bank)?)
                    && crate::query::is_passable_land(board.get(other)?))
                .then_some((bank, other))
            })
            .min_by_key(|&(bank, other)| {
                let missing = u8::from(!board.is_river_crossing(start, bank))
                    + u8::from(!board.is_river_crossing(bank, other))
                    + u8::from(!board.is_river_crossing(start, other));
                (
                    missing,
                    floodplain_rank(seed, bank),
                    floodplain_rank(seed, other),
                    bank,
                    other,
                )
            });
        if let Some((bank, other)) = best {
            seed_river_edge(board, edges, start, bank);
            seed_river_edge(board, edges, bank, other);
            seed_river_edge(board, edges, start, other);
            start_banks.extend([bank, other]);
        }
    }
    start_banks
}

fn floodplain_terrain(tile: &Plot) -> bool {
    !tile.hills
        && matches!(
            tile.terrain,
            Terrain::Grassland | Terrain::Plains | Terrain::Desert
        )
        && tile.feature.is_none()
        && tile.resource.is_none()
}

fn register_generated_rivers(
    board: &mut Board,
    network: &RiverNetwork,
    edges: &[RiverEdge],
) -> BTreeMap<RiverEdge, RiverId> {
    let components: BTreeMap<_, _> = network
        .components()
        .flat_map(|(component, river)| river.edges.iter().map(move |&edge| (edge, component)))
        .collect();
    let mut ids = BTreeMap::new();
    let mut next = 0..;
    // The first generated edge in each final component determines creation order.
    for &(a, b) in edges {
        let id = *ids.entry(components[&(a, b)]).or_insert_with(|| {
            let id = RiverId(next.next().unwrap());
            assert!(board.register_river(id));
            id
        });
        assert!(board.set_river_id(a, b, id));
    }
    ids
}

fn seed_floodplains(
    game: &mut Game,
    starts: &[PlotId],
    start_banks: &BTreeSet<PlotId>,
    edges: &[RiverEdge],
) {
    let network = RiverNetwork::for_board(&game.board);
    let ids = register_generated_rivers(&mut game.board, &network, edges);
    let banks = edges.iter().flat_map(|&(a, b)| [a, b]).map(|plot| {
        // Preserve the most-sides rule used by Dam placement on inferred Rivers.
        let (component, _) = network.river_at(plot).unwrap();
        (plot, ids[&component])
    });
    place_opening_floodplains(game, starts, start_banks, banks);
}

fn place_opening_floodplains(
    game: &mut Game,
    starts: &[PlotId],
    start_banks: &BTreeSet<PlotId>,
    banks: impl IntoIterator<Item = (PlotId, RiverId)>,
) {
    let seed = game.map_seed.unwrap_or(game.seed);
    let eligible = |game: &Game, plot: PlotId| {
        let tile = game.board.get(plot).unwrap();
        floodplain_terrain(tile)
            && tile.city.is_none()
            && tile.district.is_none()
            && tile.improvement.is_none()
            && tile.wonder.is_none()
            && !starts.contains(&plot)
            && !game.world.camps.contains_key(&plot)
            && !game.systems.npc.villages.contains(&plot)
            && crate::geography::natural_wonder_at(game, plot).is_none()
    };
    let mut seen = BTreeSet::new();
    let mut floodplains = BTreeMap::<RiverId, Vec<PlotId>>::new();
    for (plot, river) in banks.into_iter().filter(|&(plot, _)| seen.insert(plot)) {
        if (start_banks.contains(&plot) || floodplain_rank(seed, plot).is_multiple_of(2))
            && eligible(game, plot)
        {
            game.board.get_mut(plot).unwrap().feature = Some(Feature::Floodplains);
            floodplains.entry(river).or_default().push(plot);
        }
    }
    for (river, plots) in floodplains {
        assert!(game.board.set_river_floodplains(river, plots));
    }
}

pub(crate) fn city_states_start_with_settler(_rules: &Ruleset, era: StartEra) -> bool {
    era.is_ancient()
}

/// Explicit roster order is player order. Identities may repeat for mirror matches.
/// Default setup chooses distinct catalog identities in stable key order.
pub fn new_game_with_roster(
    rules: &Ruleset,
    mut config: GameConfig,
    roster: &[crate::civilization::CivilizationSelection],
) -> Result<Game, String> {
    let inland_sea = config.map_profile == MapProfile::InlandSea;
    let lakes = config.map_profile == MapProfile::Lakes;
    let seven_seas = config.map_profile == MapProfile::SevenSeas;
    if inland_sea && config.sea_level != SeaLevel::Standard {
        return Err("Inland Sea requires Standard Sea Level".into());
    }
    if roster.len() != config.major_players as usize {
        return Err("roster must have one selection per major player".into());
    }
    if config
        .major_teams
        .as_ref()
        .is_some_and(|teams| teams.len() != roster.len())
    {
        return Err("team assignments must have one entry per major player".into());
    }
    for selection in roster {
        crate::civilization::validate_selection(rules, selection)?;
    }
    let mut rng = RngStreams::with_map_seed(config.seed, config.map_seed);
    let city_states = pick_city_states(
        config.city_state_pool.as_deref(),
        config.city_states,
        &mut rng.gameplay,
    )?;
    config.city_states = city_states.len() as u32;
    let natural_wonders = config
        .natural_wonder_pool
        .as_deref()
        .map(crate::geography::resolve_wonder_pool)
        .transpose()?;
    let count = config
        .major_players
        .checked_add(config.city_states)
        .ok_or("too many players")?;
    let area = config
        .width
        .checked_mul(config.height)
        .ok_or("map too large")?;
    if config.width < 8
        || config.height < 8
        || area > 1_000_000
        || config.major_players == 0
        || count > 64
        || count.saturating_mul(25) > area
    {
        return Err(
            "map requires dimensions >=8, <=1,000,000 plots, 1..64 players, and 25 plots/player"
                .into(),
        );
    }
    let difficulty = game_difficulty::resolve(&config)?;
    game_difficulty::validate_catalog(rules, &config, difficulty)?;
    let starting_civic = if config.start_era.is_ancient() {
        Some(
            rules
                .civics
                .get_key_value(&crate::research::ResearchKey::Civic(
                    crate::research::membership::CivicId::CodeOfLaws,
                ))
                .ok_or("Ancient Era setup requires Code of Laws")?
                .0,
        )
    } else {
        None
    };
    let opening_turn = config.start_era.opening_turn(config.game_speed);
    let turn_limit = match config.turn_limit_mode()? {
        TurnLimitMode::ByGameSpeed => config.game_speed.default_turn_limit() + 1,
        TurnLimitMode::Custom(limit) => opening_turn
            .checked_add(limit.get())
            .ok_or("custom turn limit exceeds the supported turn number")?,
        TurnLimitMode::NoTurnLimit => {
            config.victory_conditions.disable(VictoryKind::Score);
            0
        }
    };
    rules
        .units
        .get(UnitKind::Settler)
        .ok_or("rules missing settler")?;
    rules
        .units
        .get(UnitKind::Warrior)
        .ok_or("rules missing warrior")?;
    if config.monopolies_and_corporations {
        for (defined, name) in [
            (
                rules.improvements.contains_key(ImprovementKind::Industry),
                "Industry",
            ),
            (
                rules
                    .improvements
                    .contains_key(ImprovementKind::Corporation),
                "Corporation",
            ),
            (
                rules.projects.contains_key(ProjectKind::CreateProduct),
                "Create New Product",
            ),
        ] {
            if !defined {
                return Err(format!(
                    "Monopolies and Corporations requires {name} in the ruleset"
                ));
            }
        }
    }
    let research_layout = crate::research::layout::generate(rules, &mut rng.gameplay)?;
    let wrap_x = !inland_sea && config.map_profile != MapProfile::TiltedAxis;
    let mut board = Board::new(config.width, config.height, wrap_x, Plot::default());

    let mut map_rand = Rng::stock_gameplay(config.map_seed.unwrap_or(config.seed));
    let stock_map = map_profiles::generate_stock_map_with_resources(
        &mut board,
        &config,
        natural_wonders.as_ref(),
        &mut map_rand,
    );
    let has_stock_coast = stock_map.is_some();
    let has_stock_resources = stock_map.as_ref().is_some_and(|(_, placed)| *placed);
    let (mask, snow_line, continent_stamps, volcanoes, stock_geography) =
        if let Some((stock_map, _)) = stock_map {
            let snow_line = stock_map.geography.is_none().then(|| {
                map_options::place_vegetation_on_stock_terrain(
                    &mut board,
                    &config,
                    stock_map.temperature,
                    &mut rng.map,
                )
            });
            (
                stock_map.land,
                snow_line,
                Some(stock_map.continent_stamps),
                Some(stock_map.volcanoes),
                stock_map.geography,
            )
        } else {
            let mask = map_profiles::generate_land_mask(&board, &mut rng.map, &config);
            let snow_line = map_options::generate_terrain(&mut board, &mask, &config, &mut rng.map);
            (mask, Some(snow_line), None, None, None)
        };
    let has_stock_geography = stock_geography.is_some();
    let (ice_melt_phases, generated_wonders, coastal_lowlands, map_regions) = stock_geography
        .map(|geography| {
            (
                Some(geography.ice_melt_phases),
                geography.natural_wonders,
                geography.coastal_lowlands,
                geography.map_regions,
            )
        })
        .unwrap_or_default();
    let has_generated_wonders = generated_wonders.is_some();
    let empty_wonders = crate::geography::NaturalWonderMap::default();
    let wonders_on_map = generated_wonders.as_ref().unwrap_or(&empty_wonders);
    let mut approximate_resources =
        resource_options::ResourceDistribution::new(config.resources, &rng.map);
    let projection =
        map_options::LatitudeProjection::new(config.map_profile, board.width, board.height);
    let mut river_edges = Vec::new();
    for id in board.ids().collect::<Vec<_>>() {
        if !has_stock_coast
            && board.get(id).unwrap().terrain == Terrain::Ocean
            && (lakes
                || board.neighbors(id).iter().any(|n| {
                    !matches!(
                        board.get(*n).unwrap().terrain,
                        Terrain::Ocean | Terrain::Coast
                    )
                }))
        {
            board.get_mut(id).unwrap().terrain = Terrain::Coast;
        }
        if !has_stock_geography
            && crate::query::is_passable_land(board.get(id).unwrap())
            && rng.map.below(100).unwrap() < 9
        {
            let neighbors = board.neighbors(id);
            if let Some(n) = rng.map.below(neighbors.len() as u32) {
                seed_river_edge(&mut board, &mut river_edges, id, neighbors[n as usize]);
            }
        }
        // Independent map profile: ordinary reefs on 12% of coast plots within
        // 55 degrees of the equator. Generated before resource eligibility checks.
        let tile = board.get(id).unwrap();
        if !has_stock_geography
            && tile.terrain == Terrain::Coast
            && tile.feature.is_none()
            && projection.reef_latitude(id) <= 61
            && rng.map.below(100).unwrap() < 12
        {
            let plot = board.get_mut(id).unwrap();
            plot.hills = false;
            plot.feature = Some(Feature::Reef);
        }
        if !has_stock_resources
            && crate::geography::wonder_allows_generated_resource(wonders_on_map, &board, id)
        {
            approximate_resources.place(board.get_mut(id).unwrap(), rules, &mut rng.map);
        }
    }
    let mainland = (config.map_profile == MapProfile::Terra)
        .then(|| map_profiles::largest_landmass(&board, &mask));
    let mut preferences: Vec<_> = roster
        .iter()
        .enumerate()
        .map(|(index, selection)| {
            let units = if config.start_era.is_ancient() {
                difficulty
                    .filter(|d| d.human_player.0 as usize != index)
                    .and_then(|d| d.level.additional_ancient_roster())
                    .unwrap_or_default()
            } else {
                config.start_era.starting_roster()
            };
            let player = Player {
                kind: PlayerKind::Major,
                civilization: Some(PlayerCivilization::Major(selection.civilization)),
                leader: Some(selection.leader),
                ..Player::default()
            };
            let civilization = &rules.civilizations[selection.civilization];
            Ok(start_positions::StartPreference {
                biases: &civilization.start_biases,
                legacy_bias: civilization.start_bias.as_ref(),
                opening_plots: start_era::opening_plot_count(rules, &player, units)?,
            })
        })
        .collect::<Result<_, String>>()?;
    let city_states_start_with_settler = city_states_start_with_settler(rules, config.start_era);
    let mut city_state_roster = game_difficulty::city_state_roster(config.start_era, difficulty);
    if city_states_start_with_settler {
        city_state_roster.units.insert(0, (UnitKind::Settler, 1));
    }
    if config.city_states > 0
        && city_state_roster.founding_trader
        && !rules.units.contains_key(UnitKind::Trader)
    {
        return Err("this Start Era requires a Trader for City-States".into());
    }
    for definition in &city_states {
        let identity = definition.identity;
        let player = Player {
            kind: PlayerKind::CityState,
            civilization: Some(PlayerCivilization::CityState(identity)),
            ..Player::default()
        };
        preferences.push(start_positions::StartPreference {
            biases: start_positions::city_state_biases(identity),
            opening_plots: start_era::opening_plot_count(rules, &player, &city_state_roster.units)?,
            ..Default::default()
        });
    }
    let ordinary_stock_land_starts = has_stock_resources
        && config.start_era.is_ancient()
        && roster.iter().all(|selection| {
            use crate::civilization::traits::{Trait, has};
            let player = Player {
                civilization: Some(PlayerCivilization::Major(selection.civilization)),
                leader: Some(selection.leader),
                ..Player::default()
            };
            !has(rules, &player, Trait::Kupe)
        });
    let stock_duel_starts = if ordinary_stock_land_starts
        && matches!(
            config.start_position,
            StartPosition::Standard | StartPosition::Balanced
        )
        && config.map_profile == MapProfile::Pangaea
        && config.map_size == MapSize::Duel
        && roster.len() == 2
        && city_states.is_empty()
    {
        start_positions::choose_stock_duel_land_starts(
            &mut board,
            rules,
            wonders_on_map,
            continent_stamps.as_deref().unwrap(),
            &preferences,
            config.start_position,
            &mut map_rand,
        )
    } else {
        None
    };
    let has_stock_duel_starts = stock_duel_starts.is_some();
    // The geographic name reservations used by this opening are available
    // for the supported Duel Pangaea roster.
    let replay_stock_opening = has_stock_duel_starts
        && roster.iter().all(|selection| {
            matches!(
                selection.civilization,
                CivilizationKind::America | CivilizationKind::Japan
            )
        });
    let stock_continents_starts = if ordinary_stock_land_starts
        && config.start_position.is_standard()
        && config.map_profile == MapProfile::Continents
        && config.map_size == MapSize::Standard
    {
        let (major_preferences, city_state_preferences) = preferences.split_at(roster.len());
        let city_state_preferences: Vec<_> = city_states
            .iter()
            .zip(city_state_preferences)
            .map(
                |(definition, preference)| start_positions::CityStateStartPreference {
                    identity: definition.identity,
                    opening_plots: preference.opening_plots,
                },
            )
            .collect();
        start_positions::choose_stock_continents_land_starts(
            &mut board,
            rules,
            wonders_on_map,
            continent_stamps.as_deref().unwrap(),
            volcanoes.as_deref().unwrap(),
            major_preferences,
            &city_state_preferences,
            &mut map_rand,
        )
    } else {
        None
    };
    let has_stock_starts = has_stock_duel_starts || stock_continents_starts.is_some();
    let stock_starts = stock_duel_starts.or_else(|| {
        stock_continents_starts.map(|mut starts| {
            starts.major_starts.extend(starts.city_state_starts);
            starts.major_starts
        })
    });
    let (starts, stock_villages) = if let Some(starts) = stock_starts {
        let villages = if config.tribal_villages {
            stock_tribal_villages::place(
                &board,
                wonders_on_map,
                volcanoes.as_deref().unwrap(),
                &starts,
                &mut map_rand,
            )
        } else {
            Vec::new()
        };
        rng.map = map_rand;
        (starts, villages)
    } else {
        let starts = start_positions::choose_land_starts(
            &board,
            &preferences,
            roster.len(),
            mainland.as_deref(),
            rng.map.below(area).unwrap(),
            config.map_seed.unwrap_or(config.seed),
            generated_wonders
                .as_ref()
                .map(|wonders| (wonders, config.start_position)),
        )?;
        start_positions::balance_land_starts(&mut board, rules, &starts, wonders_on_map);
        (starts, Vec::new())
    };
    let start_banks = if has_stock_geography {
        BTreeSet::new()
    } else {
        crate::cliffs::generate(&mut board, &mut rng.map);
        seed_start_rivers(
            &mut board,
            &mut river_edges,
            &starts,
            roster.len(),
            config.map_seed.unwrap_or(config.seed),
        )
    };
    if config.max_religions == Some(0) {
        return Err("religion limit must be positive".into());
    }
    let mut game = Game {
        research_layout,
        map_size: config.map_size,
        max_religions: config.max_religions,
        flow: crate::engine::Flow::default(),
        schema_version: crate::engine::SNAPSHOT_VERSION,
        seed: config.seed,
        map_seed: config.map_seed,
        teams_share_visibility: config.teams_share_visibility,
        turn: opening_turn,
        active_player: PlayerId(0),
        phase: Phase::Decisions,
        players: Store::new(),
        cities: Store::new(),
        districts: Store::new(),
        units: { crate::model::UnitStore::new_stock() },
        board,
        diplomacy: Diplomacy::default(),
        trade_routes: Store::new(),
        world: World {
            era: config.start_era.era(),
            start_era: config.start_era,
            difficulty,
            turn_limit,
            victory_conditions: config.victory_conditions,
            ..World::default()
        },
        rng,
        systems: Default::default(),
        bookkeeping: Default::default(),
    };
    if let Some(wonders) = generated_wonders {
        game.systems.geography.wonders = wonders;
    }
    game.systems.geography.map_regions = map_regions;
    for plot in stock_villages {
        crate::npc::place_village(&mut game, plot)?;
    }
    crate::research::initialize_graphs(rules, &mut game);
    // Preserve the existing Standard snapshot value (zero means 100%).
    if config.game_speed != GameSpeed::Standard {
        game.systems.environment.speed_percent = config.game_speed.percent();
    }
    game.systems.environment.disaster_intensity = config.disaster_intensity;
    game.systems.environment.world_era_started = opening_turn;
    game.systems.culture.corporations.enabled = config.monopolies_and_corporations;
    let mut opening_placements = Vec::new();
    for (i, start) in starts.iter().enumerate() {
        let (name, civilization, leader, kind) = if let Some(selection) = roster.get(i) {
            (
                rules.civilizations[selection.civilization].name.clone(),
                PlayerCivilization::Major(selection.civilization),
                Some(selection.leader),
                PlayerKind::Major,
            )
        } else {
            let definition = city_states[i - roster.len()];
            (
                definition.name.into(),
                PlayerCivilization::CityState(definition.identity),
                None,
                PlayerKind::CityState,
            )
        };

        let starting_gold = { config.start_era.starting_gold(rules, config.game_speed) };
        let starting_faith = { config.start_era.starting_faith(rules, config.game_speed) };
        let owner = game.players.insert(Player {
            name,
            civilization: Some(civilization),
            leader,
            kind,
            team: config
                .major_teams
                .as_ref()
                .and_then(|teams| teams.get(i).copied().flatten()),
            alive: true,
            gold: { crate::model::Treasury::from_stock_q8(starting_gold * 256) },
            faith: (starting_faith * 100).into(),
            government: Some(crate::model::GovernmentKind::Chiefdom),
            governor_titles_spent: (kind == PlayerKind::Major).then_some(0),
            government_history: crate::government::initial_history(Some(
                crate::model::GovernmentKind::Chiefdom,
            )),
            last_adopted_government_by_tier: crate::government::initial_tier_history(
                rules,
                Some(crate::model::GovernmentKind::Chiefdom),
            ),
            ..Player::default()
        });
        {
            game.systems
                .culture
                .people_effects
                .starting_plots
                .insert(owner, *start);
        }
        let (melee, ranged) = config
            .start_era
            .starting_combat_history(kind == PlayerKind::CityState);
        game.systems.tactics.strongest_melee.insert(owner, melee);
        if ranged > 0 {
            game.systems.tactics.strongest_ranged.insert(owner, ranged);
        }
        if kind == PlayerKind::Major {
            if game_difficulty::opponent_level(&game, owner) == Some(GameDifficulty::King) {
                let (builder, def) = start_era::resolve_roster_unit(
                    rules,
                    game.players.get(owner).unwrap(),
                    UnitKind::Builder,
                )?;
                if !def.can_improve {
                    return Err(format!(
                        "Game Difficulty requires a Builder, but {builder} cannot improve tiles"
                    ));
                }
            }
            // These are initial conditions, not completed-research events.
            let initial = crate::civilization::complete::starting_technologies(
                rules,
                game.players.get(owner).unwrap(),
            );
            for &key in initial {
                let era = rules
                    .technologies
                    .get(&key.into())
                    .ok_or("missing civilization starting technology")?
                    .era;
                let player = game.players.get_mut(owner).unwrap();
                player.technologies.insert(key);
                player.era = player.era.max(era);
            }
            if !config.start_era.is_ancient() {
                start_era::initialize_major(rules, &mut game, owner, *start, &starts)?;
                continue;
            }
            game.players.get_mut(owner).unwrap().civic_research.selected = starting_civic.copied();
            let boosts = crate::civilization::complete::starting_technology_boosts(
                rules,
                game.players.get(owner).unwrap(),
            );
            for &key in boosts {
                crate::research::grant_boost(
                    rules,
                    &mut game,
                    owner,
                    &key.into(),
                    crate::research::ResearchKind::Technology,
                )?;
            }
            if let Some(level) = game_difficulty::opponent_level(&game, owner) {
                game_difficulty::grant_opening_boosts(rules, &mut game, owner, level)?;
                if let Some(units) = level.additional_ancient_roster() {
                    start_era::place_roster(
                        rules, &mut game, owner, *start, &starts, units, false,
                    )?;
                    continue;
                }
            }
            for base in [UnitKind::Settler, UnitKind::Warrior] {
                let player = game.players.get(owner).unwrap();
                let kind = crate::civilization::replacement_for(
                    rules,
                    player,
                    crate::civilization::ContentKind::Unit,
                    base,
                );
                let def = rules
                    .units
                    .get(kind)
                    .ok_or("rules missing starting replacement unit")?;
                let charges = def
                    .charges
                    .saturating_add(crate::civilization::unit_charge_bonus(rules, player, kind));
                let deploy_on_alternate = base == UnitKind::Warrior
                    && def.domain == crate::rules::Domain::Land
                    && !crate::civilization::traits::has(
                        rules,
                        player,
                        crate::civilization::traits::Trait::Kupe,
                    );
                let unit = crate::lifecycle::insert_unit(
                    &mut game,
                    Unit {
                        owner,
                        kind: kind.into(),
                        plot: *start,
                        hp: 100,
                        movement: crate::MovementPoints::from_whole(def.movement),
                        attacks_remaining: 1,
                        charges,
                        ..Unit::default()
                    },
                );
                if replay_stock_opening {
                    opening_placements.push((unit, *start));
                }
                if deploy_on_alternate {
                    let alternate = start_era::starting_warrior_plot(rules, &game, unit);
                    game.units.relocate(unit, alternate);
                    if replay_stock_opening && alternate != *start {
                        opening_placements.push((unit, alternate));
                    }
                }
            }
        } else if city_states_start_with_settler {
            start_era::place_roster(
                rules,
                &mut game,
                owner,
                *start,
                &starts,
                &city_state_roster.units,
                false,
            )?;
        } else {
            let territory = std::iter::once(*start)
                .chain(game.board.neighbors(*start))
                .collect();
            let name = game.players.get(owner).unwrap().name.clone();
            let city = crate::lifecycle::insert_city(
                &mut game,
                City {
                    owner,
                    founder: owner,
                    name,
                    plot: *start,
                    population: 1,
                    territory,
                    hp: 200,
                    loyalty: 100,
                    founded_turn: opening_turn,
                    ..City::default()
                },
            );
            let mut center = District {
                city,
                kind: DistrictKind::CityCenter,
                plot: *start,
                ..District::default()
            };
            if difficulty.is_some_and(|settings| settings.level.city_state_walls()) {
                center
                    .buildings
                    .install(crate::model::BuildingKind::AncientWalls);
            }
            let district = game.insert_district(center);
            game.cities.get_mut(city).unwrap().districts.push(district);
            let t = game.board.get_mut(*start).unwrap();
            t.city = Some(city);
            t.district = Some(district);
            crate::capital::city_founded(&mut game, owner, city);
            start_era::place_roster(
                rules,
                &mut game,
                owner,
                *start,
                &starts,
                &city_state_roster.units,
                false,
            )?;
            if city_state_roster.founding_trader {
                crate::ordinary_content::grant_units(
                    rules,
                    &mut game,
                    owner,
                    city,
                    UnitKind::Trader,
                    1,
                );
            }
        }
    }
    {
        game.players.insert(crate::lifecycle::free_cities_player());
    }
    if config.barbarians {
        game.players.insert(Player {
            name: "Barbarians".into(),
            government_history: Default::default(),
            last_adopted_government_by_tier: Default::default(),
            government_phase: crate::government::GovernmentPhase::Stable,
            free_configuration: false,
            civilization: Some(PlayerCivilization::Barbarian),
            kind: PlayerKind::Barbarian,
            alive: true,
            ..Player::default()
        });
    }
    {
        let configured_teams: BTreeSet<_> =
            game.players.iter().filter_map(|(_, p)| p.team).collect();
        let mut unused = (0..=u32::MAX).filter(|id| !configured_teams.contains(id));
        for (_, player) in game.players.iter_mut() {
            if player.team.is_none() {
                player.team = unused.next();
            }
        }
    }
    crate::diplomacy::first_impressions::initialize(&mut game);
    crate::diplomacy::agendas::initialize(&mut game);
    // Natural lake wonders can replace land with Coast, so reserve the balanced
    // center and first ring until automatic geography placement has finished.
    let mut wonder_reservations: BTreeSet<_> = starts
        .iter()
        .flat_map(|&start| std::iter::once(start).chain(game.board.neighbors(start)))
        .collect();
    wonder_reservations.extend(game.units.iter().map(|(_, u)| u.plot));
    if inland_sea || lakes || seven_seas {
        // Keep the land perimeter intact when placing natural lake wonders.
        let (width, height) = (game.board.width, game.board.height);
        wonder_reservations.extend(game.board.ids().filter(|p| {
            let (col, row) = (p.0 % width, p.0 / width);
            row == 0 || row == height - 1 || inland_sea && (col == 0 || col == width - 1)
        }));
    }
    if let Some(volcanoes) = &volcanoes {
        wonder_reservations.extend(volcanoes.iter().copied());
    }
    let no_additional_wonders = BTreeSet::new();
    let wonder_pool = if has_generated_wonders {
        Some(&no_additional_wonders)
    } else {
        natural_wonders.as_ref()
    };
    crate::geography::initialize_with_continent_stamps(
        rules,
        &mut game,
        &wonder_reservations,
        wonder_pool,
        continent_stamps,
    );
    if volcanoes.is_none() {
        crate::environment::prepare_volcano_mountains(&mut game, &wonder_reservations);
    }
    if config.tribal_villages && !has_stock_starts {
        crate::npc::seed_villages(&mut game, &starts, config.major_players as usize);
    }
    if !has_stock_geography {
        seed_floodplains(&mut game, &starts, &start_banks, &river_edges);
    }
    if !has_stock_starts {
        let wonders_on_map = if has_generated_wonders {
            &game.systems.geography.wonders
        } else {
            &empty_wonders
        };
        config.start_position.enrich(
            &mut game.board,
            rules,
            &starts[..roster.len()],
            approximate_resources.start_deposit_limit(),
            wonders_on_map,
        );
    }
    if let Some(snow_line) = snow_line {
        map_options::place_polar_sea_ice(&mut game, config.map_profile, snow_line);
    }
    place_ocean_starts(rules, &mut game, &starts, mainland.as_deref());
    let movement: Vec<_> = game
        .units
        .iter()
        .filter_map(|(id, _)| {
            crate::query::unit_stats(rules, &game, id).map(|stats| (id, stats.movement))
        })
        .collect();
    for (id, allowance) in movement {
        game.units.get_mut(id).unwrap().reset_movement(allowance);
    }
    game.systems.culture.initial_major_count = Some(config.major_players);
    game.systems.culture.visiting_tourists_by_origin = Some(BTreeMap::new());
    crate::vegetation::initialize(&mut game);
    if let Some(volcanoes) = volcanoes {
        crate::environment::init_game_with_generated_hazards(
            &mut game,
            volcanoes,
            coastal_lowlands.as_ref(),
        );
    } else if config.map_profile == MapProfile::Primordial {
        crate::environment::init_game_with_hazard_density(
            &mut game,
            crate::environment::InitialHazardDensity::Elevated,
        );
    } else {
        crate::environment::init_game(&mut game);
    }
    if let Some(phases) = ice_melt_phases {
        crate::environment::set_generated_ice_melt_phases(&mut game, phases);
    }
    crate::diplomacy::ensure_city_states(&mut game);
    {
        // The first stock outposts are placed during the Barbarians' activation.
        game.systems.npc.spawn_new_camps = crate::npc::barbarian(&game).is_some();
    }
    crate::district_pricing::initialize(rules, &mut game);
    crate::culture::initialize_stock_archaeology(rules, &mut game);
    crate::systems::initialize_domination(&mut game);
    crate::systems::initialize_religious_victory(&mut game);
    let shared_team_sight = game.teams_share_visibility
        && game.players.get(PlayerId(0)).and_then(|p| p.team)
            == game.players.get(PlayerId(1)).and_then(|p| p.team);
    if replay_stock_opening
        && !shared_team_sight
        && game
            .units
            .iter()
            .all(|(id, _)| opening_placements.iter().any(|&(placed, _)| placed == id))
    {
        crate::geography::terrain_territories::initialize(&mut game);
        crate::geography::initialize_water_territories(&mut game);
        crate::visibility::discover_opening_geography(rules, &mut game, &opening_placements);
    }
    crate::engine::initialize_first_activation(rules, &mut game);
    game.rebuild_bookkeeping();
    Ok(game)
}

#[cfg(test)]
mod river_tests {
    use super::*;
    use crate::{Command, Simulator, hex::Hex};

    #[test]
    fn generated_registration_uses_component_creation_order_without_drawing() {
        let mut game = new_game(&Ruleset::stock(), GameConfig::default()).unwrap();
        game.board = Board::new(5, 5, false, Plot::default());
        game.systems.geography.river_names.clear();
        game.systems.geography.wonders.clear();
        game.world.camps.clear();
        game.systems.npc.villages.clear();
        let center = Hex { q: 1, r: 2 };
        let bank = game.board.id_at(center).unwrap();
        let [alone, left, right] =
            [3, 0, 1].map(|side| game.board.id_at(center.neighbor(side)).unwrap());
        let mut edges = Vec::new();
        for other in [alone, left, right] {
            seed_river_edge(&mut game.board, &mut edges, bank, other);
        }
        let initial_rng = game.rng.clone();
        seed_floodplains(
            &mut game,
            &[],
            &BTreeSet::from([bank, alone, left, right]),
            &edges,
        );
        assert_eq!(game.rng, initial_rng);
        assert!(game.systems.geography.river_names.is_empty());
        assert_eq!(game.board.river_id(bank, alone), Some(RiverId(0)));
        assert_eq!(game.board.river_id(bank, left), Some(RiverId(1)));
        assert_eq!(game.board.river_id(bank, right), Some(RiverId(1)));
        assert_eq!(game.board.river_ids_at(bank), [RiverId(0), RiverId(1)]);
        assert_eq!(game.board.first_floodplain_river(bank), Some(RiverId(1)));
    }

    #[test]
    fn generated_start_has_named_river_identities_and_a_mapped_dam_site_after_reload() {
        let rules = std::sync::Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                seed: 2,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let actor = game.active_player;
        let settler = game
            .players
            .get(actor)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|&unit| game.units.get(unit).unwrap().kind == UnitKind::Settler)
            .unwrap();
        let start = game.units.get(settler).unwrap().plot;
        assert!(!game.systems.geography.river_names.is_empty());
        for &(a, b) in &game.board.river_edges {
            let river = game.board.river_id(a, b).unwrap();
            assert!(game.board.river_ids_at(a).contains(&river));
            assert!(game.board.river_ids_at(b).contains(&river));
        }
        for plot in game
            .board
            .ids()
            .filter(|&id| game.board.get(id).unwrap().feature == Some(Feature::Floodplains))
        {
            let river = game.board.first_floodplain_river(plot).unwrap();
            assert!(game.board.river_ids_at(plot).contains(&river));
        }

        let sim = Simulator::new(rules.clone(), game).unwrap();
        let names: Vec<_> = sim
            .player_view()
            .unwrap()
            .known_stock_river_names_at(start)
            .collect();
        assert!(!names.is_empty());
        let saved = sim.snapshot_json().unwrap();
        let mut loaded = Simulator::from_snapshot_json(rules.clone(), &saved).unwrap();
        assert_eq!(loaded.snapshot_json().unwrap(), saved);
        assert_eq!(
            loaded
                .player_view()
                .unwrap()
                .known_stock_river_names_at(start)
                .collect::<Vec<_>>(),
            names
        );
        loaded
            .execute(
                actor,
                Command::FoundCity {
                    settler,
                    name: "River City".into(),
                },
            )
            .unwrap();
        let player = loaded.game.players.get_mut(actor).unwrap();
        player
            .technologies
            .insert(crate::research::membership::TechnologyId::Buttress);
        let city = player.capital.unwrap();
        assert!(loaded.game.board.neighbors(start).into_iter().any(|plot| {
            loaded.game.board.first_floodplain_river(plot).is_some()
                && crate::query::can_place_district(
                    &rules,
                    &loaded.game,
                    city,
                    plot,
                    DistrictKind::Dam,
                )
                .is_ok()
        }));
    }
}

#[cfg(test)]
mod city_state_picker_tests {
    use super::*;

    #[test]
    fn stock_resolution_first_pass_shuffles_even_without_seats() {
        let mut pool: Vec<_> = STOCK_CITY_STATES
            .iter()
            .copied()
            .map(city_state_definition)
            .collect();
        let mut rng = Rng::stock_gameplay(591_941);
        shuffle_city_states(&mut pool, &mut rng);
        assert_eq!(rng.state, 899_892_879);
        assert_eq!(
            pool[..3]
                .iter()
                .map(|entry| entry.identity)
                .collect::<Vec<_>>(),
            [
                CityStateIdentity::Anshan,
                CityStateIdentity::Cardiff,
                CityStateIdentity::Fez
            ]
        );
    }
}

#[cfg(test)]
mod ocean_tests {
    use super::*;
    use crate::civilization::CivilizationSelection;

    #[test]
    fn unavailable_or_landlocked_ocean_keeps_the_land_start() {
        let rules = Ruleset::stock();
        let roster = [CivilizationSelection {
            civilization: CivilizationKind::Maori,
            leader: LeaderKind::Kupe,
        }];
        let game = new_game_with_roster(
            &rules,
            GameConfig {
                major_players: 1,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
            &roster,
        )
        .unwrap();
        for terrain in [Terrain::Grassland, Terrain::Ocean, Terrain::Mountain] {
            let mut custom = game.clone();
            custom.board = Board::new(
                12,
                12,
                true,
                Plot {
                    terrain,
                    ..Plot::default()
                },
            );
            let anchor = PlotId(0);
            custom.board.get_mut(anchor).unwrap().terrain = Terrain::Grassland;
            // One valid Ocean tile behind an impassable mountain ring.
            if terrain == Terrain::Mountain {
                custom.board.get_mut(PlotId(65)).unwrap().terrain = Terrain::Ocean;
            }
            custom.systems.geography.wonders.clear();
            custom.world.camps.clear();
            custom.systems.npc.villages.clear();
            for (_, unit) in custom.units.iter_mut() {
                unit.plot = anchor;
                unit.embarked = false;
            }
            // On an all-water map the only land is the occupied anchor, so it
            // cannot provide an unoccupied legal destination for the voyage.
            let before = serde_json::to_string(&custom).unwrap();
            place_ocean_starts(&rules, &mut custom, &[anchor], None);
            assert_eq!(serde_json::to_string(&custom).unwrap(), before);
        }
    }
    #[test]
    fn kupe_ocean_placement_requires_a_cliff_accessible_landing() {
        let rules = Ruleset::stock();
        let roster = [CivilizationSelection {
            civilization: CivilizationKind::Maori,
            leader: LeaderKind::Kupe,
        }];
        let mut game = new_game_with_roster(
            &rules,
            GameConfig {
                major_players: 1,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
            &roster,
        )
        .unwrap();
        game.board = Board::new(
            12,
            12,
            true,
            Plot {
                terrain: Terrain::Ocean,
                ..Default::default()
            },
        );
        let anchor = PlotId(0);
        let island = PlotId(65);
        game.board.get_mut(anchor).unwrap().terrain = Terrain::Grassland;
        *game.board.get_mut(island).unwrap() = Plot {
            hills: true,
            ..Default::default()
        };
        for next in game.board.neighbors(island) {
            game.board.get_mut(next).unwrap().terrain = Terrain::Coast;
            assert!(game.board.set_cliff(island, next, true));
        }
        game.systems.geography.wonders.clear();
        game.world.camps.clear();
        game.systems.npc.villages.clear();
        for (_, u) in game.units.iter_mut() {
            u.plot = anchor;
            u.embarked = false;
        }
        let rng = game.rng.clone();
        place_ocean_starts(&rules, &mut game, &[anchor], None);
        assert!(
            game.units
                .iter()
                .all(|(_, u)| u.plot == anchor && !u.embarked)
        );
        let exit = game.board.neighbors(island)[0];
        game.board.set_cliff(island, exit, false);
        place_ocean_starts(&rules, &mut game, &[anchor], None);
        assert!(
            game.units
                .iter()
                .all(|(_, u)| u.embarked
                    && game.board.get(u.plot).unwrap().terrain == Terrain::Ocean)
        );
        assert_eq!(game.rng, rng);
    }
}
