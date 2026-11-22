//! Deterministic approximate setup. Map generation uses the map RNG; Future
//! research layouts use gameplay RNG after existing setup generation.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroU32;

pub(crate) mod game_difficulty;
mod game_speed;
mod map_options;
mod map_profiles;
mod resource_options;
pub(crate) mod start_era;
mod start_positions;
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
    /// Game Random Seed. Also initializes the map stream when `map_seed` is absent.
    pub seed: u64,
    /// Map Random Seed. Overrides the seed used to initialize the map stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map_seed: Option<u64>,
    pub width: u32,
    pub height: u32,
    pub major_players: u32,
    pub city_states: u32,
    /// City-State Picker keys. A supplied pool caps the city-state count at its size.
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
    /// A positive custom limit. Zero selects the Game Speed limit unless `no_turn_limit` is set.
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
    diplomacy::{CityStateDefinition, city_state_definition},
    hex::Board,
    ids::*,
    model::*,
    rng::{Rng, RngStreams},
    rules::Ruleset,
    store::Store,
};

fn pick_city_states(
    keys: &[String],
    requested: u32,
    map: &Rng,
) -> Result<Vec<&'static CityStateDefinition>, String> {
    let mut definitions = BTreeMap::new();
    for key in keys {
        let definition =
            city_state_definition(key).ok_or_else(|| format!("unknown city-state key {key:?}"))?;
        if definitions.insert(definition.key, definition).is_some() {
            return Err(format!("duplicate city-state key {key:?}"));
        }
    }
    let mut pool: Vec<_> = definitions.into_values().collect();
    let count = (requested as usize).min(pool.len());
    // Derive a setup stream so choosing identities does not shift map generation.
    let mut picker = Rng::new(map.state ^ u64::from_be_bytes(*b"citystat"));
    for index in 0..count {
        let offset = picker.below((pool.len() - index) as u32).unwrap() as usize;
        pool.swap(index, index + offset);
    }
    pool.truncate(count);
    Ok(pool)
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
            && game
                .cities
                .iter()
                .all(|(_, c)| board.distance(p, c.plot).unwrap() >= 4)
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
                    let class = rules.units[&game.units.get(id).unwrap().kind].class;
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
                let unit = game.units.get_mut(id).unwrap();
                unit.plot = plot;
                unit.embarked = true;
            }
        }
    }
}

pub fn new_game(rules: &Ruleset, config: GameConfig) -> Result<Game, String> {
    let roster: Vec<_> = rules
        .civilizations
        .iter()
        .take(config.major_players as usize)
        .map(|(key, def)| crate::civilization::CivilizationSelection {
            civilization: key.clone(),
            leader: def.default_leader.clone(),
        })
        .collect();
    new_game_with_roster(rules, config, &roster)
}

fn floodplain_rank(seed: u64, plot: PlotId) -> u64 {
    crate::rng::mix_u64(seed ^ 0x9d6c_10b7_fe90_5a3d ^ u64::from(plot.0))
}

fn seed_start_rivers(board: &mut Board, major_starts: &[PlotId], seed: u64) -> BTreeSet<PlotId> {
    let geometry = board.geometry();
    let mut start_banks = BTreeSet::new();
    for &start in major_starts {
        // Three edges meeting at a vertex give two first-ring banks with
        // two sides on the same river. A deposit can occupy one bank without
        // precluding a Dam on the other.
        let hex = geometry.hex(start).unwrap();
        let best = (0..6)
            .filter_map(|side| {
                let bank = geometry.id_at(hex.neighbor(side))?;
                let other = geometry.id_at(hex.neighbor(side + 1))?;
                Some((bank, other))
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
            board.set_river(start, bank, true);
            board.set_river(bank, other, true);
            board.set_river(start, other, true);
            start_banks.extend([bank, other]);
        }
    }
    start_banks
}

fn seed_floodplains(game: &mut Game, starts: &[PlotId], start_banks: &BTreeSet<PlotId>) {
    let seed = game.map_seed.unwrap_or(game.seed);
    let eligible = |game: &Game, plot: PlotId| {
        let tile = game.board.get(plot).unwrap();
        !tile.hills
            && matches!(
                tile.terrain,
                Terrain::Grassland | Terrain::Plains | Terrain::Desert
            )
            && tile.feature.is_none()
            && tile.resource.is_none()
            && tile.city.is_none()
            && tile.district.is_none()
            && tile.improvement.is_none()
            && tile.wonder.is_none()
            && !starts.contains(&plot)
            && !game.world.camps.contains_key(&plot)
            && !game.systems.npc.villages.contains(&plot)
            && crate::geography::natural_wonder_at(game, plot).is_none()
    };
    let banks: BTreeSet<_> = game
        .board
        .river_edges
        .iter()
        .flat_map(|&(a, b)| [a, b])
        .collect();
    for plot in banks {
        if (start_banks.contains(&plot) || floodplain_rank(seed, plot).is_multiple_of(2))
            && eligible(game, plot)
        {
            game.board.get_mut(plot).unwrap().feature = Some(Feature::Floodplains);
        }
    }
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
    for selection in roster {
        crate::civilization::validate_selection(rules, selection)?;
    }
    let mut rng = RngStreams::with_map_seed(config.seed, config.map_seed);
    let city_states = config
        .city_state_pool
        .as_deref()
        .map(|keys| pick_city_states(keys, config.city_states, &rng.map))
        .transpose()?;
    if let Some(picked) = &city_states {
        config.city_states = picked.len() as u32;
    }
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
    let opening_turn = config.start_era.opening_turn(config.game_speed);
    let turn_limit = match config.turn_limit_mode()? {
        TurnLimitMode::ByGameSpeed => config.game_speed.default_turn_limit(),
        TurnLimitMode::Custom(limit)
            if !config.start_era.is_ancient() && limit.get() <= opening_turn =>
        {
            return Err(format!(
                "custom turn limit must be after the start era's opening turn ({opening_turn})"
            ));
        }
        TurnLimitMode::Custom(limit) => limit.get(),
        TurnLimitMode::NoTurnLimit => {
            config.victory_conditions.disable(VictoryKind::Score);
            0
        }
    };
    rules.units.get("settler").ok_or("rules missing settler")?;
    let warrior = rules.units.get("warrior").ok_or("rules missing warrior")?;
    if config.monopolies_and_corporations {
        for (defined, name) in [
            (rules.improvements.contains_key("industry"), "Industry"),
            (
                rules.improvements.contains_key("corporation"),
                "Corporation",
            ),
            (
                rules.projects.contains_key("create_product"),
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
    let wrap_x = !inland_sea && config.map_profile != MapProfile::TiltedAxis;
    let mut board = Board::new(config.width, config.height, wrap_x, Plot::default());
    let mask = map_profiles::generate_land_mask(
        &board,
        &mut rng.map,
        config.map_profile,
        config.sea_level,
    );
    let snow_line = map_options::generate_terrain(&mut board, &mask, &config, &mut rng.map);
    let mut resources = resource_options::ResourceDistribution::new(config.resources, &rng.map);
    let projection =
        map_options::LatitudeProjection::new(config.map_profile, board.width, board.height);
    for id in board.ids().collect::<Vec<_>>() {
        if board.get(id).unwrap().terrain == Terrain::Ocean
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
        if crate::query::is_passable_land(board.get(id).unwrap()) && rng.map.below(100).unwrap() < 9
        {
            let neighbors = board.neighbors(id);
            if let Some(n) = rng.map.below(neighbors.len() as u32) {
                board.set_river(id, neighbors[n as usize], true);
            }
        }
        // Independent map profile: ordinary reefs on 12% of coast plots within
        // 55 degrees of the equator. Generated before resource eligibility checks.
        let tile = board.get(id).unwrap();
        if tile.terrain == Terrain::Coast
            && tile.feature.is_none()
            && projection.reef_latitude(id) <= 61
            && rng.map.below(100).unwrap() < 12
        {
            let plot = board.get_mut(id).unwrap();
            plot.hills = false;
            plot.feature = Some(Feature::Reef);
        }
        resources.place(board.get_mut(id).unwrap(), rules, &mut rng.map);
    }
    let mut starts: Vec<PlotId> = Vec::new();
    let offset = rng.map.below(area).unwrap();
    let preserve_coastline = config.map_profile != MapProfile::Continents;
    let mainland = (config.map_profile == MapProfile::Terra)
        .then(|| map_profiles::largest_landmass(&board, &mask));
    for player_index in 0..count {
        let eligible_land = if player_index < config.major_players {
            mainland.as_deref()
        } else {
            None
        };
        let mut best = None;
        for i in 0..area {
            let p = PlotId((i + offset) % area);
            if eligible_land.is_some_and(|land| !land[p.0 as usize]) || starts.contains(&p) {
                continue;
            }
            let t = board.get(p).unwrap();
            if !matches!(t.terrain, Terrain::Grassland | Terrain::Plains) {
                continue;
            }
            let distance = starts
                .iter()
                .map(|s| board.distance(*s, p).unwrap())
                .min()
                .unwrap_or(999);
            if distance < 4 {
                continue;
            }
            let neighbors = board.neighbors(p);
            // First-ring balancing must preserve water channels on profiles with a fixed coastline.
            if preserve_coastline && neighbors.iter().any(|n| !mask[n.0 as usize]) {
                continue;
            }
            let fertile = neighbors
                .iter()
                .filter(|n| crate::query::is_passable_land(board.get(**n).unwrap()))
                .count() as u32;
            let score = distance * 10 + fertile;
            if best.is_none_or(|(_, s)| score > s) {
                best = Some((p, score));
            }
        }
        let p = best
            .ok_or(if eligible_land.is_some() {
                "unable to place separated Terra major starts on the largest landmass. Try a larger map, fewer major players, or a different seed."
            } else if preserve_coastline {
                "unable to place separated starts with all-land first rings for this map profile. Try a larger map, fewer players, or a different seed."
            } else {
                "unable to place separated starts; use a larger map or different seed"
            })?
            .0;
        // Explicit start balancing: a compact fertile patch guarantees workable early cities.
        for n in std::iter::once(p).chain(board.neighbors(p)) {
            let t = board.get_mut(n).unwrap();
            t.terrain = Terrain::Grassland;
            t.hills = false;
            t.feature = None;
            if t.resource
                .as_ref()
                .is_some_and(|k| rules.resources.get(k).is_none_or(|r| !r.can_generate_on(t)))
            {
                t.resource = None;
            }
        }
        if let Some(n) = board.neighbors(p).first().copied() {
            board.set_river(p, n, true);
        }
        starts.push(p);
    }
    crate::cliffs::generate(&mut board, &mut rng.map);
    let major_starts = &starts[..config.major_players as usize];
    // Start Position can raise hills based on deposits. Install river geometry
    // on the balanced rings before that enrichment and later site placement.
    let start_banks = seed_start_rivers(
        &mut board,
        major_starts,
        config.map_seed.unwrap_or(config.seed),
    );
    config.start_position.enrich(
        &mut board,
        rules,
        major_starts,
        resources.start_deposit_limit(),
    );
    if config.max_religions == Some(0) {
        return Err("religion limit must be positive".into());
    }
    let mut game = Game {
        research_layout: Default::default(),
        map_size: config.map_size,
        max_religions: config.max_religions,
        flow: crate::engine::Flow::default(),
        schema_version: crate::engine::SNAPSHOT_VERSION,
        ruleset_id: rules.id.clone(),
        seed: config.seed,
        map_seed: config.map_seed,
        turn: opening_turn,
        active_player: PlayerId(0),
        phase: Phase::Decisions,
        players: Store::new(),
        cities: Store::new(),
        districts: Store::new(),
        units: Store::new(),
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
    };
    // Preserve the existing Standard snapshot value (zero means 100%).
    if config.game_speed != GameSpeed::Standard {
        game.systems.environment.speed_percent = config.game_speed.percent();
    }
    game.systems.environment.disaster_intensity = config.disaster_intensity;
    if !config.start_era.is_ancient() {
        game.systems.environment.world_era_started = opening_turn;
    }
    game.systems.culture.corporations.enabled = config.monopolies_and_corporations;
    for (i, start) in starts.iter().enumerate() {
        let (name, civilization, leader, kind) = if let Some(selection) = roster.get(i) {
            (
                rules.civilizations[&selection.civilization].name.clone(),
                selection.civilization.clone(),
                selection.leader.clone(),
                PlayerKind::Major,
            )
        } else {
            let index = i - roster.len();
            let (name, civilization) = match &city_states {
                Some(picked) => (picked[index].name.into(), picked[index].key.into()),
                None => (format!("City State {}", index + 1), "city_state".into()),
            };
            (name, civilization, String::new(), PlayerKind::CityState)
        };
        let owner = game.players.insert(Player {
            name,
            civilization,
            leader,
            kind,
            alive: true,
            gold: 1000,
            government: "chiefdom".into(),
            government_history: crate::government::initial_history("chiefdom"),
            last_adopted_government_by_tier: crate::government::initial_tier_history(
                rules, "chiefdom",
            ),
            ..Player::default()
        });
        if kind == PlayerKind::Major {
            if game_difficulty::opponent_level(&game, owner) == Some(GameDifficulty::King) {
                let (builder, def) = start_era::resolve_roster_unit(
                    rules,
                    game.players.get(owner).unwrap(),
                    "builder",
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
                    .get(key)
                    .ok_or("missing civilization starting technology")?
                    .era;
                let player = game.players.get_mut(owner).unwrap();
                player.technologies.insert(key.into());
                player.era = player.era.max(era);
            }
            if !config.start_era.is_ancient() {
                start_era::initialize_major(rules, &mut game, owner, *start, &starts)?;
                continue;
            }
            let boosts = crate::civilization::complete::starting_technology_boosts(
                rules,
                game.players.get(owner).unwrap(),
            );
            for &key in boosts {
                crate::research::grant_boost(
                    rules,
                    &mut game,
                    owner,
                    key,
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
            for base in ["settler", "warrior"] {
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
                crate::lifecycle::insert_unit(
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
            }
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
                kind: "city_center".into(),
                plot: *start,
                ..District::default()
            };
            if difficulty.is_some_and(|settings| settings.level.city_state_walls()) {
                center.buildings.install("ancient_walls".into());
            }
            let district = game.districts.insert(center);
            game.cities.get_mut(city).unwrap().districts.push(district);
            let t = game.board.get_mut(*start).unwrap();
            t.city = Some(city);
            t.district = Some(district);
            crate::capital::city_founded(&mut game, owner, city);
            crate::lifecycle::insert_unit(
                &mut game,
                Unit {
                    owner,
                    kind: "warrior".into(),
                    plot: *start,
                    hp: 100,
                    movement: crate::MovementPoints::from_whole(warrior.movement),
                    attacks_remaining: 1,
                    ..Unit::default()
                },
            );
        }
    }
    if config.barbarians {
        game.players.insert(Player {
            name: "Barbarians".into(),
            government_history: Default::default(),
            last_adopted_government_by_tier: Default::default(),
            government_phase: crate::government::GovernmentPhase::Stable,
            free_configuration: false,
            civilization: "barbarian".into(),
            kind: PlayerKind::Barbarian,
            alive: true,
            ..Player::default()
        });
    }
    // Natural lake wonders can replace land with Coast, so reserve the balanced
    // center and first ring until automatic geography placement has finished.
    let mut wonder_reservations: BTreeSet<_> = starts
        .iter()
        .flat_map(|&start| std::iter::once(start).chain(game.board.neighbors(start)))
        .collect();
    if !config.start_era.is_ancient() || difficulty.is_some() {
        wonder_reservations.extend(game.units.iter().map(|(_, u)| u.plot));
    }
    if inland_sea || lakes || seven_seas {
        // Keep the land perimeter intact when placing natural lake wonders.
        let (width, height) = (game.board.width, game.board.height);
        wonder_reservations.extend(game.board.ids().filter(|p| {
            let (col, row) = (p.0 % width, p.0 / width);
            row == 0 || row == height - 1 || inland_sea && (col == 0 || col == width - 1)
        }));
    }
    crate::geography::initialize_preserving(
        rules,
        &mut game,
        &wonder_reservations,
        natural_wonders.as_ref(),
    );
    crate::environment::prepare_volcano_mountains(&mut game, &wonder_reservations);
    crate::npc::seed_map(
        rules,
        &mut game,
        &starts,
        config.major_players as usize,
        config.tribal_villages,
    );
    seed_floodplains(&mut game, &starts, &start_banks);
    place_ocean_starts(rules, &mut game, &starts, mainland.as_deref());
    map_options::place_polar_sea_ice(&mut game, config.map_profile, snow_line);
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
    crate::culture::initialize_people_races(&mut game);
    crate::vegetation::initialize(&mut game);
    if config.map_profile == MapProfile::Primordial {
        crate::environment::init_game_with_hazard_density(
            &mut game,
            crate::environment::InitialHazardDensity::Elevated,
        );
    } else {
        crate::environment::init_game(&mut game);
    }
    crate::diplomacy::ensure_city_states(&mut game);
    game.research_layout = crate::research::layout::generate(rules, &mut game.rng.gameplay)?;
    crate::district_pricing::initialize(rules, &mut game);
    crate::engine::initialize_first_activation(rules, &mut game);
    Ok(game)
}

#[cfg(test)]
mod ocean_tests {
    use super::*;
    use crate::civilization::CivilizationSelection;

    #[test]
    fn unavailable_or_landlocked_ocean_keeps_the_land_start() {
        let rules = Ruleset::stock();
        let roster = [CivilizationSelection {
            civilization: "maori".into(),
            leader: "kupe".into(),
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
            civilization: "maori".into(),
            leader: "kupe".into(),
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
