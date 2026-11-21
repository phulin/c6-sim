//! Synthetic scaling probe, not a full-game benchmark.
//! cargo run --release --example query_bench -- 200
use c6_sim::{
    action_space::ActionFamily,
    content::stock_ruleset,
    engine::Simulator,
    model::{PlayerKind, Unit},
    setup::{GameConfig, new_game},
    tactics,
    visibility::{observe, observe_with_rules, refresh_visibility},
};
use std::{hint::black_box, sync::Arc, time::Instant};

fn micros(iterations: u32, mut operation: impl FnMut()) -> f64 {
    for _ in 0..3 {
        operation();
    }
    let started = Instant::now();
    for _ in 0..iterations {
        operation();
    }
    started.elapsed().as_secs_f64() * 1e6 / f64::from(iterations)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let iterations = std::env::args()
        .nth(1)
        .map(|v| v.parse::<u32>())
        .transpose()?
        .unwrap_or(200)
        .max(1);
    let hostile = std::env::args().any(|arg| arg == "--hostile");
    let rules = Arc::new(stock_ruleset());
    println!(
        "width,height,added_units,total_units,known_tiles,legal_commands,decision_us,observe_us,refresh_us,snapshot_us{}",
        if hostile {
            ",attack_targets,tactics_us"
        } else {
            ""
        }
    );
    for (width, height) in [(24, 16), (48, 32)] {
        for added in [0, 64, 256] {
            let mut game = new_game(
                &rules,
                GameConfig {
                    seed: 42,
                    width,
                    height,
                    major_players: 2,
                    city_states: 2,
                    barbarians: true,
                    turn_limit: 150,
                    ..GameConfig::default()
                },
            )?;
            let players: Vec<_> = game.players.ids().collect();
            if hostile {
                let actor = game.active_player;
                let rival = game
                    .players
                    .iter()
                    .find(|(id, p)| *id != actor && p.kind == PlayerKind::Major)
                    .unwrap()
                    .0;
                game.diplomacy.relation_mut(actor, rival).at_war = true;
                game.players.get_mut(actor).unwrap().met.insert(rival);
                game.players.get_mut(rival).unwrap().met.insert(actor);
            }
            // Deliberately synthetic dense armies: occupancy/terrain are not gameplay fixtures.
            // Every player knows the entire board to expose candidate and snapshot scaling.
            for n in 0..added {
                let owner = players[n % players.len()];
                let plot = c6_sim::ids::PlotId((n * 7 % game.board.plots.len()) as u32);
                let id = game.units.insert(Unit {
                    owner,
                    kind: "warrior".into(),
                    plot,
                    hp: 100,
                    movement: c6_sim::MovementPoints::from_whole(2),
                    attacks_remaining: u32::from(hostile),
                    ..Unit::default()
                });
                game.players.get_mut(owner).unwrap().units.push(id);
            }
            refresh_visibility(&rules, &mut game);
            for (_, player) in game.players.iter_mut() {
                player.visible = game.board.ids().collect();
                player.known_plots = game
                    .board
                    .ids()
                    .map(|id| (id, game.board.get(id).unwrap().clone()))
                    .collect();
                player.discovered = player.visible.clone();
            }
            let mut sim = Simulator {
                rules: rules.clone(),
                game,
            };
            let actor = sim.game.active_player;
            let rng = sim.game.rng.clone();
            let legal = sim.decision().legal_commands.len();
            let decision = micros(iterations, || {
                black_box(sim.decision());
            });
            let attack = if hostile {
                let o = observe_with_rules(&rules, &sim.game, actor).unwrap();
                let targets = tactics::action_options(&rules, &o)
                    .iter()
                    .filter_map(|f| match &f.choices {
                        ActionFamily::Attack(a) => Some(a.targets.len()),
                        _ => None,
                    })
                    .sum::<usize>();
                let time = micros(iterations, || {
                    black_box(tactics::action_options(&rules, &o));
                });
                format!(",{targets},{time:.3}")
            } else {
                String::new()
            };
            let observation = micros(iterations, || {
                black_box(observe(&sim.rules, &sim.game, actor).unwrap());
            });
            let snapshot = micros(iterations.min(20), || {
                black_box(sim.snapshot_json().unwrap());
            });
            // Refresh changes derived visibility; measure after the immutable all-visible queries.
            let refresh = micros(iterations, || refresh_visibility(&rules, &mut sim.game));
            assert_eq!(rng, sim.game.rng, "queries/visibility must not consume RNG");
            println!(
                "{width},{height},{added},{},{},{legal},{decision:.3},{observation:.3},{refresh:.3},{snapshot:.3}{attack}",
                sim.game.units.len(),
                sim.game.players.get(actor).unwrap().known_plots.len()
            );
        }
    }
    Ok(())
}
