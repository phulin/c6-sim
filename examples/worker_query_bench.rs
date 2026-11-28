//! Synthetic worker-query scaling probe for the approximate simulator.
//! `cargo run --release --example worker_query_bench -- 100`
//!
//! Starts from stock generation and a legally executed city founding. The controlled
//! fixture then grants every technology/civic and claims/cleans unprotected land
//! within three hexes of that city (excluding water, mountains and natural wonders). Charged Builders occupy distinct owned plots;
//! this is query workload construction, not a reachable economic playthrough or
//! a full-turn benchmark. It covers ordinary land improvement choices, not every
//! worker action, water placement, Ski Resorts or Seasteads.
use c6_sim::model::UnitKind;
use c6_sim::{
    content::stock_ruleset,
    engine::{Command, Simulator},
    ids::PlotId,
    model::{Feature, Game, OriginalVegetation, Terrain, Unit, VegetationKind},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility::refresh_visibility,
};
use std::{collections::BTreeSet, hint::black_box, sync::Arc, time::Instant};

fn micros(iterations: u32, mut operation: impl FnMut()) -> f64 {
    for _ in 0..3 {
        operation();
    }
    let start = Instant::now();
    for _ in 0..iterations {
        operation();
    }
    start.elapsed().as_secs_f64() * 1e6 / f64::from(iterations)
}

fn base_fixture(rules: Arc<Ruleset>) -> Result<(Game, Vec<PlotId>), Box<dyn std::error::Error>> {
    // Pick a stock inland start with enough unprotected radius-three sites. No
    // units are teleported, and protected/generated geography is left intact.
    for seed in 42..142 {
        let game = new_game(
            &rules,
            GameConfig {
                seed,
                width: 32,
                height: 24,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )?;
        let mut sim = Simulator::new(rules.clone(), game)?;
        let actor = sim.game.active_player;
        let settler = sim
            .game
            .units
            .iter()
            .find_map(|(id, unit)| {
                (unit.owner == actor && unit.kind == UnitKind::Settler).then_some(id)
            })
            .ok_or("stock actor has no settler")?;
        let center = sim.game.units.get(settler).unwrap().plot;
        let sites: Vec<_> = sim
            .game
            .board
            .ids()
            .filter(|&plot| {
                let tile = sim.game.board.get(plot).unwrap();
                plot != center
                    && sim
                        .game
                        .board
                        .distance(center, plot)
                        .is_some_and(|d| d <= 3)
                    && tile.owner.is_none()
                    && tile.city.is_none()
                    && tile.district.is_none()
                    && tile.wonder.is_none()
                    && c6_sim::geography::natural_wonder_at(&sim.game, plot).is_none()
                    && !matches!(
                        tile.terrain,
                        Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                    )
                    && !sim.game.units.iter().any(|(_, unit)| unit.plot == plot)
            })
            .collect();
        if sites.len() < 24 {
            continue;
        }
        sim.execute(
            actor,
            Command::FoundCity {
                settler,
                name: "Query fixture".into(),
            },
        )?;
        let city = sim
            .game
            .players
            .get(actor)
            .unwrap()
            .capital
            .ok_or("no capital after founding")?;
        // These controlled sites change hills, so discard their incident physical
        // cliffs and remembered edge facts. Preserve stock edges elsewhere.
        sim.game
            .board
            .cliff_edges
            .retain(|&(a, b)| !sites.contains(&a) && !sites.contains(&b));
        for (_, player) in sim.game.players.iter_mut() {
            player
                .known_cliff_edges
                .retain(|&(a, b), _| !sites.contains(&a) && !sites.contains(&b));
        }
        for (index, &plot) in sites.iter().enumerate() {
            let tile = sim.game.board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Grassland;
            tile.hills = index % 3 == 1;
            tile.feature = (index % 3 == 2).then_some(Feature::Woods);
            // The synthetic forest workload starts with intact original Woods;
            // other prepared sites explicitly start without original vegetation.
            tile.original_vegetation = if tile.feature.is_some() {
                OriginalVegetation::Intact(VegetationKind::Woods)
            } else {
                OriginalVegetation::Absent
            };
            tile.resource = None;
            tile.improvement = None;
            tile.route_pillaged = false;
            tile.owner = Some(actor);
            sim.game
                .cities
                .get_mut(city)
                .unwrap()
                .territory
                .insert(plot);
        }
        let player = sim.game.players.get_mut(actor).unwrap();
        player.technologies = rules
            .technologies
            .keys()
            .filter_map(|key| key.technology())
            .collect();
        player.civics = rules.civics.keys().filter_map(|key| key.civic()).collect();
        player.research = Default::default();
        player.civic_research = Default::default();
        // Complete the actor's stock political configuration before timing worker queries.
        // This deterministic external selection consumes no policy/map/gameplay RNG draw.
        let policies = sim
            .player_view()?
            .policy_loadout_options()?
            .and_then(|options| options.first_change())
            .ok_or("no complete stock configuration for worker fixture")?;
        sim.execute(actor, Command::SetPolicies { policies })?;
        refresh_visibility(&rules, &mut sim.game);
        // Structural validation also checks the manually prepared terrain,
        // territory, membership, research and generated geography references.
        let validated = Simulator::new(rules, sim.game)?;
        return Ok((validated.game, sites));
    }
    Err("no stock start with 24 unprotected sites".into())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let iterations = std::env::args()
        .nth(1)
        .map(|arg| arg.parse::<u32>())
        .transpose()?
        .unwrap_or(100);
    if iterations == 0 {
        return Err("iterations must be positive".into());
    }
    let rules = Arc::new(stock_ruleset());
    let (base, sites) = base_fixture(rules.clone())?;
    println!(
        "builders,total_units,builders_with_choices,legal_workchoices,iterations,action_space_us,worker_options_us,validate_us"
    );
    for builders in [0, 8, 24] {
        let mut game = base.clone(); // Setup only; no whole-Game clone in timing loops.
        let actor = game.active_player;
        let mut builder_ids = Vec::with_capacity(builders);
        for &plot in sites.iter().take(builders) {
            let unit = game.units.insert(Unit {
                owner: actor,
                kind: UnitKind::Builder,
                plot,
                hp: 100,
                movement: c6_sim::MovementPoints::from_whole(2),
                charges: 3,
                ..Unit::default()
            });
            game.players.get_mut(actor).unwrap().units.push(unit);
            builder_ids.push(unit);
        }
        refresh_visibility(&rules, &mut game);
        let sim = Simulator::new(rules.clone(), game)?;
        let before_game = serde_json::to_vec(&sim.game)?;
        let before_snapshot = sim.snapshot_json()?;
        let before_rng = sim.game.rng.clone();
        let view = sim.player_view()?;
        let commands = view.action_space()?.representative_commands();
        let worker_options = || {
            builder_ids
                .iter()
                .flat_map(|&builder| view.worker_options(builder))
                .collect::<Vec<_>>()
        };
        let work: Vec<_> = commands
            .iter()
            .filter(|command| matches!(command, Command::ImproveTile { .. }))
            .collect();
        let eligible: BTreeSet<_> = work
            .iter()
            .filter_map(|command| match command {
                Command::ImproveTile { builder, .. } => Some(*builder),
                _ => None,
            })
            .collect();
        assert_eq!(
            eligible.len(),
            builders,
            "each charged Builder must have legal construction choices"
        );
        for command in &work {
            sim.validate(actor, command)?;
        }
        let local_options = worker_options();
        let local_improvements = local_options
            .iter()
            .filter(|command| matches!(command, Command::ImproveTile { .. }))
            .collect::<Vec<_>>();
        assert_eq!(work, local_improvements);
        let commands_json = serde_json::to_vec(&commands)?;
        let action_space_us = micros(iterations, || {
            black_box(sim.player_view().unwrap().action_space().unwrap());
        });
        let worker_options_us = micros(iterations, || {
            black_box(worker_options());
        });
        let validate_us = if let Some(command) = work.first() {
            format!(
                "{:.3}",
                micros(iterations, || {
                    black_box(sim.validate(actor, black_box(command))).unwrap();
                })
            )
        } else {
            "NA".into() // The zero-Builder baseline has no legitimate work command.
        };
        assert_eq!(before_rng, sim.game.rng, "queries changed RNG");
        assert_eq!(
            before_game,
            serde_json::to_vec(&sim.game)?,
            "queries changed Game"
        );
        assert_eq!(
            before_snapshot,
            sim.snapshot_json()?,
            "queries changed snapshot"
        );
        assert_eq!(
            commands_json,
            serde_json::to_vec(&sim.player_view()?.action_space()?.representative_commands())?,
            "queries changed legal choices"
        );
        assert_eq!(local_options, worker_options(), "worker options changed");
        println!(
            "{builders},{},{},{},{iterations},{action_space_us:.3},{worker_options_us:.3},{validate_us}",
            sim.game.units.len(),
            eligible.len(),
            work.len()
        );
    }
    Ok(())
}
