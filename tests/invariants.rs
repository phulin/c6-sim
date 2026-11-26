//! Cross-module invariants over real command execution, rather than formula copies.
use c6_sim::action_space::resolves;
use c6_sim::{
    engine::{Command, Error, Simulator},
    ids::*,
    model::*,
    setup::{GameConfig, new_game},
};
use std::{collections::BTreeSet, sync::Arc};

fn simulator(seed: u64) -> Simulator {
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
            turn_limit: 12,
            ..GameConfig::default()
        },
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn check(game: &Game) {
    assert!(game.players.contains(game.active_player));
    for (owner, player) in game.players.iter() {
        let cities: BTreeSet<_> = player.cities.iter().copied().collect();
        let units: BTreeSet<_> = player.units.iter().copied().collect();
        assert_eq!(
            cities.len(),
            player.cities.len(),
            "duplicate city membership"
        );
        assert_eq!(units.len(), player.units.len(), "duplicate unit membership");
        assert_eq!(
            cities,
            game.cities
                .iter()
                .filter(|(_, c)| c.owner == owner)
                .map(|(id, _)| id)
                .collect()
        );
        assert_eq!(
            units,
            game.units
                .iter()
                .filter(|(_, u)| u.owner == owner)
                .map(|(id, _)| id)
                .collect()
        );
        if let Some(capital) = player.capital {
            assert!(cities.contains(&capital));
        }
        assert!(player.visible.is_subset(&player.discovered));
        assert!(
            player
                .visible
                .iter()
                .all(|id| game.board.get(*id).is_some())
        );
    }
    for (id, city) in game.cities.iter() {
        assert!(game.players.contains(city.owner));
        let center = game.board.get(city.plot).unwrap();
        assert_eq!(center.city, Some(id));
        assert_eq!(center.owner, Some(city.owner));
        assert!(city.population > 0);
        assert!(city.worked_plots.is_subset(&city.territory));
        assert!(city.worked_plots.len() <= city.population as usize);
        let listed: BTreeSet<_> = city.districts.iter().copied().collect();
        assert_eq!(listed.len(), city.districts.len());
        assert_eq!(
            listed,
            game.districts
                .iter()
                .filter(|(_, d)| d.city == id)
                .map(|(id, _)| id)
                .collect()
        );
        for p in &city.territory {
            assert_eq!(game.board.get(*p).unwrap().owner, Some(city.owner));
        }
    }
    for (id, district) in game.districts.iter() {
        assert!(game.cities.contains(district.city));
        assert_eq!(game.board.get(district.plot).unwrap().district, Some(id));
    }
    for (id, unit) in game.units.iter() {
        assert!(game.players.get(unit.owner).unwrap().units.contains(&id));
        assert!(game.board.get(unit.plot).is_some());
        assert!(unit.hp > 0 && unit.hp <= 100);
    }
    for p in game.board.ids() {
        let tile = game.board.get(p).unwrap();
        if let Some(city) = tile.city {
            assert_eq!(game.cities.get(city).unwrap().plot, p);
        }
        if let Some(district) = tile.district {
            assert_eq!(game.districts.get(district).unwrap().plot, p);
        }
        if let Some(owner) = tile.owner {
            assert!(game.players.contains(owner));
        }
    }
}

#[test]
fn rejected_commands_leave_all_state_and_rng_unchanged() {
    let mut sim = simulator(1);
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .unwrap();
    sim.execute(
        actor,
        Command::FoundCity {
            settler: found.settler,
            name: found.suggested_name,
        },
    )
    .unwrap();
    let before = sim.snapshot_json().unwrap();
    assert!(matches!(
        sim.execute(actor, Command::EndTurn),
        Err(Error::Invalid(message)) if message == "mandatory decisions remain"
    ));
    assert_eq!(sim.snapshot_json().unwrap(), before);

    for command in [
        Command::MoveUnit {
            unit: UnitId(u32::MAX),
            to: PlotId(0),
        },
        Command::ChooseResearch {
            technology: "does_not_exist".into(),
        },
        // Ambiguous legacy decisions must reject rather than choose policies for callers.
        Command::System(c6_sim::systems::SystemCommand::FoundReligion {
            city: CityId(0),
            name: "Unchosen beliefs".into(),
        }),
        Command::System(c6_sim::systems::SystemCommand::RecruitGreatPerson),
        Command::System(c6_sim::systems::SystemCommand::AppointGovernor { city: CityId(0) }),
        Command::System(c6_sim::systems::SystemCommand::CongressVote {
            candidate: actor,
            votes: 1,
        }),
    ] {
        let requires_explicit_choice = matches!(
            &command,
            Command::System(
                c6_sim::systems::SystemCommand::FoundReligion { .. }
                    | c6_sim::systems::SystemCommand::RecruitGreatPerson
                    | c6_sim::systems::SystemCommand::AppointGovernor { .. }
                    | c6_sim::systems::SystemCommand::CongressVote { .. }
            )
        );
        let error = sim.execute(actor, command).unwrap_err();
        if requires_explicit_choice {
            assert!(
                matches!(error, Error::Invalid(ref message) if message.contains("explicit")),
                "expected explicit-choice rejection, got {error}"
            );
        }
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }
    assert!(sim.execute(PlayerId(u32::MAX), Command::EndTurn).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn every_enumerated_command_executes_from_its_origin_state() {
    let mut sim = simulator(2);
    let mut actors = BTreeSet::new();
    for step in 0..35 {
        check(&sim.game);
        let snapshot = sim.snapshot_json().unwrap();
        // Admit each origin through the real snapshot boundary once. Every command
        // then gets its own complete Game clone, avoiding repeated JSON parsing
        // and ruleset hashing for identical origins.
        let origin = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        let view = sim.player_view().unwrap();
        let actor = view.player();
        let commands = view.action_space().unwrap().representative_commands();
        actors.insert(actor);
        assert!(!commands.is_empty(), "no commands at step {step}");
        for command in &commands {
            let mut branch = Simulator {
                rules: origin.rules.clone(),
                game: origin.game.clone(),
            };
            branch
                .execute(actor, command.clone())
                .unwrap_or_else(|e| panic!("enumerated {command:?}: {e}"));
            check(&branch.game);
        }
        let command = commands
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
        sim.execute(actor, command).unwrap();
        if sim.game.phase == Phase::Finished {
            break;
        }
    }
    assert!(sim.game.turn > 1, "traversal must exercise upkeep");
    assert!(
        actors.len() >= 3,
        "traversal must include an NPC activation"
    );
}

#[test]
fn player_view_and_queries_are_pure_and_hide_undiscovered_state() {
    let sim = simulator(3);
    let before = sim.snapshot_json().unwrap();
    let view = sim.player_view().unwrap();
    let actor = view.player();
    let knowledge = view.entity_knowledge().unwrap();
    assert!(
        knowledge
            .units
            .current_entries()
            .all(|(_, unit)| view.is_visible(unit.plot))
    );
    assert!(
        knowledge
            .cities
            .current_entries()
            .all(|(_, city)| view.is_visible(city.plot))
    );
    let actor_state = sim.game.players.get(actor).unwrap();
    assert!(
        view.known_plots()
            .all(|(plot, _)| actor_state.discovered.contains(&plot))
    );
    let hidden = sim
        .game
        .board
        .ids()
        .find(|plot| !actor_state.discovered.contains(plot))
        .unwrap();
    let mut alternate = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    let tile = alternate.game.board.get_mut(hidden).unwrap();
    tile.resource = Some("secret_resource".into());
    tile.terrain = Terrain::Mountain;
    let hidden_unit = alternate
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner != actor && !view.is_visible(unit.plot))
        .map(|(id, _)| id)
        .unwrap();
    alternate.game.units.get_mut(hidden_unit).unwrap().hp = 1;
    let alternate_view = alternate.player_view().unwrap();
    assert!(view.known_plot(hidden).is_none());
    assert!(alternate_view.known_plot(hidden).is_none());
    assert!(knowledge.units.current(hidden_unit).is_none());
    assert_eq!(view.entity_knowledge(), alternate_view.entity_knowledge());
    assert!(view.known_plots().eq(alternate_view.known_plots()));
    for (city, _) in sim.game.cities.iter() {
        c6_sim::query::housing(&sim.rules, &sim.game, city);
        c6_sim::query::amenities(&sim.rules, &sim.game, city);
        c6_sim::query::workable_plots(&sim.game, city);
    }
    for command in sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
    {
        match command {
            Command::Attack {
                target: c6_sim::engine::AttackTarget::Unit(id),
                ..
            } => assert!(view.owned_unit(id).is_some() || knowledge.units.current(id).is_some()),
            Command::Attack {
                target: c6_sim::engine::AttackTarget::City(id),
                ..
            } => assert!(view.owned_city(id).is_some() || knowledge.cities.current(id).is_some()),
            _ => {}
        }
    }
    assert_eq!(before, sim.snapshot_json().unwrap());
}
