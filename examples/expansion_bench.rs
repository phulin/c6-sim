//! Expanded-catalog synthetic query probe; not a legal late-game or native benchmark.
//! cargo run --release --example expansion_bench -- 200
use c6_sim::model::CivilizationKind;
use c6_sim::model::UnitKind;
use c6_sim::{
    civilization::CivilizationSelection,
    content::stock_ruleset,
    engine::{Command, Simulator},
    model::Unit,
    setup::{GameConfig, new_game_with_roster},
    visibility::refresh_visibility,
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
    let rules = Arc::new(stock_ruleset());
    let roster: Vec<_> = [
        CivilizationKind::Rome,
        CivilizationKind::Russia,
        CivilizationKind::Korea,
        CivilizationKind::Japan,
    ]
    .into_iter()
    .map(|key| CivilizationSelection {
        civilization: key,
        leader: rules.civilizations[key].default_leader.unwrap(),
    })
    .collect();
    println!(
        "width,height,added_units,total_units,representative_commands,representative_commands_us,known_plots_us,action_space_us,power_preview_us,refresh_us,snapshot_us,clean_reload_us"
    );
    for (width, height) in [(24, 16), (36, 24)] {
        for added in [0, 128] {
            let game = new_game_with_roster(
                &rules,
                GameConfig {
                    seed: 42,
                    width,
                    height,
                    major_players: 4,
                    city_states: 2,
                    barbarians: true,
                    turn_limit: 150,
                    ..GameConfig::default()
                },
                &roster,
            )?;
            let mut sim = Simulator::new(rules.clone(), game)?;
            // A real founding command gives the queried actor city production candidates.
            let founding = sim
                .player_view()?
                .founding_options()
                .next()
                .ok_or("setup actor has no legal founding command")?;
            sim.execute(
                sim.game.active_player,
                Command::FoundCity {
                    settler: founding.settler,
                    name: founding.suggested_name,
                },
            )?;
            // Reload only the genuine setup fixture, before synthetic stress mutations.
            let clean = sim.snapshot_json()?;
            let reloaded = Simulator::from_snapshot_json(rules.clone(), &clean)?;
            assert_eq!(clean, reloaded.snapshot_json()?);
            let reload = micros(iterations.min(20), || {
                black_box(Simulator::from_snapshot_json(rules.clone(), &clean).unwrap());
            });
            let players: Vec<_> = sim.game.players.ids().collect();
            // Deliberately overlapping or unsuitable plots; this is query scaling data.
            for n in 0..added {
                let owner = players[n % players.len()];
                let id = sim.game.units.insert(Unit {
                    owner,
                    kind: UnitKind::Warrior,
                    plot: c6_sim::ids::PlotId((n * 7 % sim.game.board.plots.len()) as u32),
                    hp: 100,
                    movement: c6_sim::MovementPoints::from_whole(2),
                    ..Unit::default()
                });
                sim.game.players.get_mut(owner).unwrap().units.push(id);
            }
            refresh_visibility(&rules, &mut sim.game);
            for (_, player) in sim.game.players.iter_mut() {
                player.visible = sim.game.board.ids().collect();
                player.known_plots = sim
                    .game
                    .board
                    .ids()
                    .map(|id| (id, sim.game.board.get(id).unwrap().clone()))
                    .collect();
                player.discovered = (*player.visible).clone();
            }
            let actor = sim.game.active_player;
            let before = sim.snapshot_json()?;
            let rng = sim.game.rng.clone();
            let representative_count = sim
                .player_view()?
                .action_space()?
                .representative_commands()
                .len();
            let representatives = micros(iterations, || {
                let actions = sim.player_view().unwrap().action_space().unwrap();
                let commands = actions.representative_commands();
                black_box((actions, commands));
            });
            let view = sim.player_view()?;
            let known_plots = micros(iterations, || {
                for entry in view.known_plots() {
                    black_box(entry);
                }
            });
            let action_space = micros(iterations, || {
                black_box(sim.player_view().unwrap().action_space().unwrap());
            });
            let power = micros(iterations, || {
                black_box(c6_sim::environment::preview_power(&rules, &sim.game, actor));
            });
            let snapshot = micros(iterations.min(20), || {
                black_box(sim.snapshot_json().unwrap());
            });
            assert_eq!(before, sim.snapshot_json()?, "pure queries changed state");
            // Visibility changes derived knowledge; keep it after the pure-query assertion.
            let refresh = micros(iterations, || refresh_visibility(&rules, &mut sim.game));
            assert_eq!(rng, sim.game.rng, "queries/visibility consumed RNG");
            println!(
                "{width},{height},{added},{},{representative_count},{representatives:.3},{known_plots:.3},{action_space:.3},{power:.3},{refresh:.3},{snapshot:.3},{reload:.3}",
                sim.game.units.len()
            );
        }
    }
    Ok(())
}
