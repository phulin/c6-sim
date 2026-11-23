use c6_sim::action_space::resolves;
use c6_sim::{
    engine::{Command, Production, Simulator},
    model::Phase,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

fn simulator(seed: u64, limit: u32) -> Simulator {
    let rules = Arc::new(c6_sim::content::stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            seed,
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 1,
            barbarians: true,
            turn_limit: limit,
            ..GameConfig::default()
        },
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}
fn submit(sim: &mut Simulator, command: Command) {
    sim.execute(sim.game.active_player, command).unwrap();
}
fn satisfy_choices(sim: &mut Simulator) {
    for _ in 0..32 {
        let view = sim.player_view().unwrap();
        if view.obligations().is_empty() {
            return;
        }
        let command = view
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|command| {
                view.obligations()
                    .iter()
                    .any(|need| resolves(need, command))
            })
            .expect("mandatory obligation has a legal answer");
        submit(sim, command);
    }
    panic!("mandatory choices failed to make progress");
}

#[test]
fn founding_production_research_and_builder_lifecycle() {
    let mut sim = simulator(1, 100);
    let actor = sim.game.active_player;
    let settler = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == "settler")
        .unwrap()
        .0;
    submit(
        &mut sim,
        Command::FoundCity {
            settler,
            name: "Test Capital".into(),
        },
    );
    assert!(!sim.game.units.contains(settler));
    let city = sim.game.players.get(actor).unwrap().capital.unwrap();
    submit(
        &mut sim,
        Command::SetProduction {
            city,
            production: Production::Unit("builder".into()),
        },
    );
    submit(
        &mut sim,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    );
    submit(
        &mut sim,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    );
    // Exercise upkeep until the city trains a Builder and Pottery completes.
    for _ in 0..200 {
        if sim
            .game
            .players
            .get(actor)
            .unwrap()
            .technologies
            .contains("pottery")
            && sim
                .game
                .units
                .iter()
                .any(|(_, u)| u.owner == actor && u.kind == "builder")
        {
            break;
        }
        satisfy_choices(&mut sim);
        submit(&mut sim, Command::EndTurn);
    }
    assert!(
        sim.game
            .players
            .get(actor)
            .unwrap()
            .technologies
            .contains("pottery")
    );
    let builder = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == "builder")
        .expect("production completes builder")
        .0;
    // An explicit fixture isolates last-charge removal and membership cleanup.
    while sim.game.active_player != actor {
        satisfy_choices(&mut sim);
        submit(&mut sim, Command::EndTurn);
    }
    satisfy_choices(&mut sim);
    let plot = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| sim.game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    let unit = sim.game.units.get_mut(builder).unwrap();
    unit.plot = plot;
    unit.charges = 1;
    unit.movement = c6_sim::MovementPoints::from_whole(2);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.terrain = c6_sim::model::Terrain::Grassland;
    tile.hills = false;
    tile.improvement = None;
    submit(
        &mut sim,
        Command::ImproveTile {
            builder,
            plot,
            improvement: "farm".into(),
        },
    );
    assert!(!sim.game.units.contains(builder));
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .units
            .contains(&builder)
    );
    assert_eq!(
        sim.game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .kind,
        "farm"
    );
}

#[test]
fn explicit_command_replay_matches_across_every_snapshot_boundary() {
    let mut live = simulator(2, 12);
    for _ in 0..100 {
        if live.game.phase == Phase::Finished {
            break;
        }
        let view = live.player_view().unwrap();
        let commands = view.action_space().unwrap().representative_commands();
        let c = commands
            .iter()
            .find(|c| matches!(c, Command::FoundCity { .. }))
            .or_else(|| {
                commands
                    .iter()
                    .find(|c| view.obligations().iter().any(|need| resolves(need, c)))
            })
            .or_else(|| commands.iter().find(|c| matches!(c, Command::EndTurn)))
            .unwrap()
            .clone();
        let mut resumed =
            Simulator::from_snapshot_json(live.rules.clone(), &live.snapshot_json().unwrap())
                .unwrap();
        submit(&mut live, c.clone());
        submit(&mut resumed, c);
        assert_eq!(
            live.snapshot_json().unwrap(),
            resumed.snapshot_json().unwrap()
        );
    }
}

fn check_seeded_match_activation_resume(seed: u64) {
    let mut uninterrupted = simulator(seed, 8);
    let mut resumed = Simulator::from_snapshot_json(
        uninterrupted.rules.clone(),
        &uninterrupted.snapshot_json().unwrap(),
    )
    .unwrap();
    let first = c6_sim::policy::run_self_play(&mut uninterrupted).unwrap();
    let second = c6_sim::policy::run_self_play(&mut resumed).unwrap();
    assert!(first.finished && second.finished);
    assert!(first.actions > 0);
    assert!(first.turn <= 9);
    assert!(uninterrupted.game.world.winner.is_some());
    assert_eq!(
        uninterrupted.snapshot_json().unwrap(),
        resumed.snapshot_json().unwrap()
    );
}

#[test]
fn seeded_match_activation_resume_seed_1() {
    check_seeded_match_activation_resume(1);
}

#[test]
fn seeded_match_activation_resume_seed_2() {
    check_seeded_match_activation_resume(2);
}

#[test]
fn seeded_match_activation_resume_seed_3() {
    check_seeded_match_activation_resume(3);
}

#[test]
fn melee_capture_updates_city_ownership_and_capital_references() {
    use c6_sim::{engine::AttackTarget, ids::PlayerId};
    let mut sim = simulator(3, 30);
    let attacker_owner = sim.game.active_player;
    let defender_owner = PlayerId(1);
    // Found both capitals using the command boundary, with no policy decisions hidden in upkeep.
    for owner in [attacker_owner, defender_owner] {
        sim.game.active_player = owner;
        let settler = sim
            .game
            .units
            .iter()
            .find(|(_, u)| u.owner == owner && u.kind == "settler")
            .unwrap()
            .0;
        submit(
            &mut sim,
            Command::FoundCity {
                settler,
                name: format!("Capital {}", owner.0),
            },
        );
    }
    let city = sim
        .game
        .players
        .get(defender_owner)
        .unwrap()
        .capital
        .unwrap();
    let center = sim.game.cities.get(city).unwrap().plot;
    let attacker = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == attacker_owner && u.kind == "warrior")
        .unwrap()
        .0;
    let neighbor = sim.game.board.neighbors(center)[0];
    sim.game.board.get_mut(neighbor).unwrap().terrain = c6_sim::model::Terrain::Grassland;
    let unit = sim.game.units.get_mut(attacker).unwrap();
    unit.plot = neighbor;
    unit.movement = c6_sim::MovementPoints::from_whole(2);
    unit.hp = 100;
    sim.game.cities.get_mut(city).unwrap().hp = 1;
    sim.game.cities.get_mut(city).unwrap().outer_defense.damage = 100;
    sim.game
        .diplomacy
        .relation_mut(attacker_owner, defender_owner)
        .at_war = true;
    sim.game.active_player = attacker_owner;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let before = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    let command = Command::Attack {
        mode: c6_sim::engine::AttackMode::Melee,
        attacker,
        target: AttackTarget::City(city),
    };
    submit(&mut sim, command.clone());
    submit(&mut resumed, command);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        resumed.snapshot_json().unwrap()
    );
    assert_eq!(sim.game.cities.get(city).unwrap().owner, attacker_owner);
    assert!(
        sim.game
            .players
            .get(attacker_owner)
            .unwrap()
            .cities
            .contains(&city)
    );
    let defender = sim.game.players.get(defender_owner).unwrap();
    assert!(!defender.cities.contains(&city));
    assert!(
        defender
            .capital
            .is_none_or(|id| defender.cities.contains(&id))
    );
    assert!(!defender.alive);
    assert!(defender.units.is_empty());
    for p in &sim.game.cities.get(city).unwrap().territory {
        assert_eq!(sim.game.board.get(*p).unwrap().owner, Some(attacker_owner));
    }
}
