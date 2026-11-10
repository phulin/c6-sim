//! Deterministic approximate world generation. Only the map RNG stream is consumed.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameConfig {
    #[serde(default)]
    pub map_size: crate::model::MapSize,
    #[serde(default)]
    pub max_religions: Option<u32>,
    pub seed: u64,
    pub width: u32,
    pub height: u32,
    pub major_players: u32,
    pub city_states: u32,
    pub barbarians: bool,
    pub turn_limit: u32,
}
impl Default for GameConfig {
    fn default() -> Self {
        Self {
            map_size: crate::model::MapSize::Standard,
            max_religions: None,
            seed: 1,
            width: 36,
            height: 24,
            major_players: 4,
            city_states: 3,
            barbarians: true,
            turn_limit: 500,
        }
    }
}

fn land_mask(width: u32, height: u32, rng: &mut crate::rng::Rng) -> Vec<bool> {
    let mut land: Vec<bool> = (0..width * height)
        .map(|_| rng.below(100).unwrap() < 57)
        .collect();
    // Smooth nearby samples to form coherent continents rather than independent tiles.
    for _ in 0..3 {
        let old = land.clone();
        for y in 0..height {
            for x in 0..width {
                let mut count = 0;
                let mut samples = 0;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx >= 0 && ny >= 0 && nx < width as i32 && ny < height as i32 {
                            samples += 1;
                            count += i32::from(old[(ny as u32 * width + nx as u32) as usize]);
                        }
                    }
                }
                land[(y * width + x) as usize] = count * 2 >= samples;
            }
        }
    }
    land
}

use crate::{hex::Board, ids::*, model::*, rng::RngStreams, rules::Ruleset, store::Store};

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

/// Explicit roster order is player order. Identities may repeat for mirror matches.
/// Default setup chooses distinct catalog identities in stable key order.
pub fn new_game_with_roster(
    rules: &Ruleset,
    config: GameConfig,
    roster: &[crate::civilization::CivilizationSelection],
) -> Result<Game, String> {
    if roster.len() != config.major_players as usize {
        return Err("roster must have one selection per major player".into());
    }
    for selection in roster {
        crate::civilization::validate_selection(rules, selection)?;
    }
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
        || config.turn_limit == 0
    {
        return Err("map requires dimensions >=8, <=1,000,000 plots, 1..64 players, 25 plots/player, and positive turn limit".into());
    }
    rules.units.get("settler").ok_or("rules missing settler")?;
    let warrior = rules.units.get("warrior").ok_or("rules missing warrior")?;
    let mut rng = RngStreams::new(config.seed);
    let mask = land_mask(config.width, config.height, &mut rng.map);
    let mut board = Board::new(config.width, config.height, true, Plot::default());
    for id in board.ids().collect::<Vec<_>>() {
        let row = id.0 / config.width;
        let latitude = (2 * i64::from(row) - i64::from(config.height - 1)).unsigned_abs() * 100
            / u64::from(config.height);
        let roll = rng.map.below(100).unwrap();
        let terrain = if !mask[id.0 as usize] {
            Terrain::Ocean
        } else if latitude > 88 {
            Terrain::Snow
        } else if latitude > 68 {
            Terrain::Tundra
        } else if roll < 18 {
            Terrain::Desert
        } else if roll < 58 {
            Terrain::Plains
        } else {
            Terrain::Grassland
        };
        let plot = board.get_mut(id).unwrap();
        plot.terrain = terrain;
        if !matches!(terrain, Terrain::Ocean | Terrain::Snow) {
            plot.hills = rng.map.below(100).unwrap() < 23;
            if rng.map.below(100).unwrap() < 6 {
                plot.terrain = Terrain::Mountain;
                plot.hills = false;
            } else if rng.map.below(100).unwrap() < 22 {
                plot.feature = match terrain {
                    Terrain::Grassland | Terrain::Plains => Some(if latitude < 35 {
                        Feature::Rainforest
                    } else {
                        Feature::Woods
                    }),
                    Terrain::Tundra => Some(Feature::Woods),
                    _ => None,
                };
            }
        }
    }
    for id in board.ids().collect::<Vec<_>>() {
        if board.get(id).unwrap().terrain == Terrain::Ocean
            && board.neighbors(id).iter().any(|n| {
                !matches!(
                    board.get(*n).unwrap().terrain,
                    Terrain::Ocean | Terrain::Coast
                )
            })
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
        let terrain = board.get(id).unwrap().terrain;
        if terrain != Terrain::Mountain && rng.map.below(100).unwrap() < 19 {
            let options: Vec<_> = rules
                .resources
                .iter()
                .filter(|(_, r)| r.valid_terrains.contains(&terrain))
                .map(|(k, _)| k.clone())
                .collect();
            if let Some(n) = rng.map.below(options.len() as u32) {
                board.get_mut(id).unwrap().resource = Some(options[n as usize].clone());
            }
        }
    }
    let mut starts: Vec<PlotId> = Vec::new();
    let offset = rng.map.below(area).unwrap();
    for _ in 0..count {
        let mut best = None;
        for i in 0..area {
            let p = PlotId((i + offset) % area);
            if starts.contains(&p) {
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
            let fertile = board
                .neighbors(p)
                .iter()
                .filter(|n| crate::query::is_passable_land(board.get(**n).unwrap()))
                .count() as u32;
            let score = distance * 10 + fertile;
            if best.is_none_or(|(_, s)| score > s) {
                best = Some((p, score));
            }
        }
        let p = best
            .ok_or("unable to place separated starts; use a larger map or different seed")?
            .0;
        // Explicit start balancing: a compact fertile patch guarantees workable early cities.
        for n in std::iter::once(p).chain(board.neighbors(p)) {
            let t = board.get_mut(n).unwrap();
            t.terrain = Terrain::Grassland;
            t.hills = false;
            t.feature = None;
            if t.resource.as_ref().is_some_and(|k| {
                rules
                    .resources
                    .get(k)
                    .is_none_or(|r| !r.valid_terrains.contains(&Terrain::Grassland))
            }) {
                t.resource = None;
            }
        }
        if let Some(n) = board.neighbors(p).first().copied() {
            board.set_river(p, n, true);
        }
        starts.push(p);
    }
    if config.max_religions == Some(0) {
        return Err("religion limit must be positive".into());
    }
    let mut game = Game {
        map_size: config.map_size,
        max_religions: config.max_religions,
        flow: crate::engine::Flow::default(),
        schema_version: crate::engine::SNAPSHOT_VERSION,
        ruleset_id: rules.id.clone(),
        seed: config.seed,
        turn: 1,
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
            turn_limit: config.turn_limit,
            ..World::default()
        },
        rng,
        systems: Default::default(),
    };
    for (i, start) in starts.iter().enumerate() {
        let major = (i as u32) < config.major_players;
        let owner = game.players.insert(Player {
            name: if major {
                rules.civilizations[&roster[i].civilization].name.clone()
            } else {
                format!("City State {}", i + 1 - config.major_players as usize)
            },
            civilization: if major {
                roster[i].civilization.clone()
            } else {
                "city_state".into()
            },
            leader: if major {
                roster[i].leader.clone()
            } else {
                String::new()
            },
            kind: if major {
                PlayerKind::Major
            } else {
                PlayerKind::CityState
            },
            alive: true,
            gold: 1000,
            government: "chiefdom".into(),
            ..Player::default()
        });
        if major {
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
            let boosts = crate::civilization::complete::starting_technology_boosts(
                rules,
                game.players.get(owner).unwrap(),
            );
            for &key in boosts {
                if !rules.technologies.contains_key(key) {
                    return Err("missing civilization starting boost".into());
                }
                game.players
                    .get_mut(owner)
                    .unwrap()
                    .boosted_techs
                    .insert(key.into());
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
                let id = game.units.insert(Unit {
                    owner,
                    kind: kind.into(),
                    plot: *start,
                    hp: 100,
                    movement: def.movement,
                    attacks_remaining: 1,
                    charges,
                    ..Unit::default()
                });
                game.players.get_mut(owner).unwrap().units.push(id);
            }
        } else {
            let territory = std::iter::once(*start)
                .chain(game.board.neighbors(*start))
                .collect();
            let city = game.cities.insert(City {
                owner,
                founder: owner,
                name: format!("City State {}", i + 1 - config.major_players as usize),
                plot: *start,
                population: 1,
                territory,
                hp: 200,
                loyalty: 100,
                capital: true,
                founded_turn: 1,
                ..City::default()
            });
            let district = game.districts.insert(District {
                city,
                kind: "city_center".into(),
                plot: *start,
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(district);
            for p in game.cities.get(city).unwrap().territory.clone() {
                game.board.get_mut(p).unwrap().owner = Some(owner);
            }
            let t = game.board.get_mut(*start).unwrap();
            t.city = Some(city);
            t.district = Some(district);
            let player = game.players.get_mut(owner).unwrap();
            player.cities.push(city);
            player.capital = Some(city);
            let id = game.units.insert(Unit {
                owner,
                kind: "warrior".into(),
                plot: *start,
                hp: 100,
                movement: warrior.movement,
                attacks_remaining: 1,
                ..Unit::default()
            });
            game.players.get_mut(owner).unwrap().units.push(id);
        }
    }
    if config.barbarians {
        let owner = game.players.insert(Player {
            name: "Barbarians".into(),
            civilization: "barbarian".into(),
            kind: PlayerKind::Barbarian,
            alive: true,
            ..Player::default()
        });
        let mut camps = Vec::new();
        for p in game.board.ids().collect::<Vec<_>>() {
            if camps.len() >= (config.major_players as usize).max(1) {
                break;
            }
            if crate::query::is_passable_land(game.board.get(p).unwrap())
                && starts
                    .iter()
                    .all(|s| game.board.distance(*s, p).unwrap() >= 5)
                && camps
                    .iter()
                    .all(|s| game.board.distance(*s, p).unwrap() >= 6)
            {
                game.board.get_mut(p).unwrap().improvement = Some(Improvement {
                    kind: "barbarian_camp".into(),
                    pillaged: false,
                });
                game.world.camps.insert(p, 5);
                let id = game.units.insert(Unit {
                    owner,
                    kind: "warrior".into(),
                    plot: p,
                    hp: 100,
                    movement: warrior.movement,
                    attacks_remaining: 1,
                    ..Unit::default()
                });
                game.players.get_mut(owner).unwrap().units.push(id);
                camps.push(p);
            }
        }
    }
    let movement: Vec<_> = game
        .units
        .iter()
        .filter_map(|(id, _)| {
            crate::query::unit_stats(rules, &game, id).map(|stats| (id, stats.movement))
        })
        .collect();
    for (id, allowance) in movement {
        game.units.get_mut(id).unwrap().movement = allowance;
    }
    game.systems.culture.initial_major_count = Some(config.major_players);
    crate::culture::initialize_people_races(&mut game);
    crate::geography::initialize(rules, &mut game);
    crate::environment::init_game(&mut game);
    crate::diplomacy::ensure_city_states(&mut game);
    crate::engine::initialize_first_activation(rules, &mut game);
    Ok(game)
}
