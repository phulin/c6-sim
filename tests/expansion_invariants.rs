//! Independent integration checks: immutable queries, legal commands, snapshots and rejections.
use c6_sim::model::CivilizationKind;
use c6_sim::model::ImprovementKind;
use c6_sim::religion::BeliefId;
use c6_sim::research::membership::TechnologyId;
use c6_sim::model::UnitKind;
use c6_sim::{
    action_space::Availability,
    civilization::CivilizationSelection,
    content::stock_ruleset,
    engine::{Command, Error, Simulator},
    ids::PlayerId,
    model::{Phase, PlayerKind},
    policy::{NpcPolicy, Policy, RandomPolicy, run_self_play},
    setup::{GameConfig, new_game_with_roster},
};
use std::{collections::BTreeMap, sync::Arc};

fn game(seed: u64, civilizations: &[CivilizationKind], turns: u32) -> Simulator {
    let rules = Arc::new(stock_ruleset());
    let roster: Vec<_> = civilizations
        .iter()
        .map(|key| CivilizationSelection {
            civilization: *key,
            leader: rules.civilizations[*key].default_leader.unwrap(),
        })
        .collect();
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            seed,
            width: 16,
            height: 12,
            major_players: roster.len() as u32,
            city_states: 1,
            barbarians: true,
            turn_limit: turns,
            ..GameConfig::default()
        },
        &roster,
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn check_command_trajectory(seed: u64, civs: [CivilizationKind; 2]) {
    let mut sim = game(seed, &civs, 7);
    let mut policies: BTreeMap<PlayerId, Box<dyn Policy>> = BTreeMap::new();
    let mut actions = 0;
    while sim.game.phase != Phase::Finished {
        // Compare all authoritative state, including every RNG stream. Rules are immutable.
        let before = serde_json::to_vec(&sim.game).unwrap();
        let view = sim.player_view().unwrap();
        let actor = view.player();
        let space = view.action_space().unwrap();
        assert_eq!(view.obligations(), space.obligations.as_slice());
        if let Some(entities) = view.entity_knowledge() {
            assert!(
                entities
                    .units
                    .current_entries()
                    .all(|(_, unit)| { unit.owner != actor && view.is_visible(unit.plot) })
            );
            assert!(
                entities
                    .cities
                    .current_entries()
                    .all(|(_, city)| { city.owner != actor && view.is_visible(city.plot) })
            );
        }
        for command in space.representative_commands() {
            if space.availability(&command) == Some(&Availability::Known) {
                sim.validate(actor, &command)
                    .unwrap_or_else(|error| panic!("Known action {command:?} rejects: {error}"));
            }
        }
        let kind = view.kind();
        let policy = policies.entry(actor).or_insert_with(|| {
            if kind == PlayerKind::Major {
                Box::new(RandomPolicy::with_budget(seed, 8))
            } else {
                Box::new(NpcPolicy::new(seed))
            }
        });
        let command = policy.choose_view(&view).unwrap().expect("policy stalled");
        assert!(space.contains(&command));
        assert_eq!(
            before,
            serde_json::to_vec(&sim.game).unwrap(),
            "queries mutated state/RNG"
        );
        sim.execute(actor, command).unwrap();
        actions += 1;
        if actions % 17 == 0 {
            let snapshot = sim.snapshot_json().unwrap();
            let resumed = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
            assert_eq!(snapshot, resumed.snapshot_json().unwrap());
            assert_eq!(
                sim.player_view()
                    .and_then(|view| view.action_space())
                    .map(|space| space.representative_commands()),
                resumed
                    .player_view()
                    .and_then(|view| view.action_space())
                    .map(|space| space.representative_commands())
            );
        }
        assert!(actions < 10000, "trajectory stalled");
    }
    assert!(sim.game.cities.len() >= 2);
    assert!(sim.game.turn >= 7 || sim.game.world.winner.is_some());
    assert!(matches!(sim.player_view(), Err(Error::GameOver)));
}

#[test]
fn command_trajectory_rome_china_seed_7() {
    check_command_trajectory(7, [CivilizationKind::Rome, CivilizationKind::China]);
}

#[test]
fn command_trajectory_egypt_greece_seed_29() {
    check_command_trajectory(29, [CivilizationKind::Egypt, CivilizationKind::Greece]);
}

#[test]
fn rejected_expanded_commands_leave_complete_state_unchanged() {
    use c6_sim::{
        environment::{Command as Environment, Dedication},
        religion::Command as Religion,
        systems::SystemCommand,
    };
    let mut sim = game(10, &[CivilizationKind::Rome, CivilizationKind::China], 5);
    let actor = sim.game.active_player;
    let bad = [
        Command::System(SystemCommand::Religion(Religion::SelectPantheon {
            belief: BeliefId::WorkEthic,
        })),
        Command::System(SystemCommand::Environment(Environment::ChooseDedication {
            dedication: Dedication::Monumentality,
        })),
        Command::ChooseResearch {
            technology: TechnologyId::FutureTech,
        },
    ];
    for command in bad {
        let before = sim.snapshot_json().unwrap();
        assert!(sim.execute(actor, command).is_err());
        assert_eq!(before, sim.snapshot_json().unwrap());
    }
}

fn check_selected_civilization_match(seed: u64, civs: [CivilizationKind; 2]) {
    let mut first = game(seed, &civs, 12);
    let mut second = game(seed, &civs, 12);
    let a = run_self_play(&mut first).unwrap();
    let b = run_self_play(&mut second).unwrap();
    assert!(a.finished && b.finished);
    assert!(a.actions > 12);
    assert_eq!(
        first.snapshot_json().unwrap(),
        second.snapshot_json().unwrap()
    );
    assert_eq!(
        first
            .game
            .players
            .get(PlayerId(0))
            .unwrap()
            .major_civilization(),
        Some(civs[0])
    );
}

#[test]
fn selected_civilization_match_rome_china_seed_11() {
    check_selected_civilization_match(11, [CivilizationKind::Rome, CivilizationKind::China]);
}

#[test]
fn selected_civilization_match_egypt_greece_seed_31() {
    check_selected_civilization_match(31, [CivilizationKind::Egypt, CivilizationKind::Greece]);
}

#[test]
fn religion_era_and_tactical_choices_survive_snapshot_and_match_continuation() {
    use c6_sim::{
        environment::{Command as Environment, Dedication},
        model::Improvement,
        religion::Command as Religion,
        systems::SystemCommand,
        tactics::{Command as Tactics, PillageTarget},
    };
    let mut sim = game(91, &[CivilizationKind::Rome, CivilizationKind::China], 8);
    let actor = sim.game.active_player;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert_class(c6_sim::culture::Class::Writer, 100000);
    sim.game
        .systems
        .culture
        .people_effects
        .races
        .get_mut(&c6_sim::culture::Class::Writer)
        .unwrap()
        .reservation = Some(actor);
    let pass = Command::System(SystemCommand::Culture(c6_sim::culture::Command::Pass {
        class: c6_sim::culture::Class::Writer,
    }));
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&pass)
    );
    sim.execute(actor, pass).unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .met
        .insert(PlayerId(1));
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .met
        .insert(actor);
    let offer = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|c| {
            matches!(
                c,
                Command::System(SystemCommand::Diplomacy(
                    c6_sim::diplomacy::Command::Propose { .. }
                ))
            )
        })
        .expect("met players can propose a treaty");
    sim.execute(actor, offer).unwrap();
    assert_eq!(sim.game.systems.diplomacy.offers.len(), 1);
    sim.game.players.get_mut(actor).unwrap().faith = 2500.into();
    sim.game.world.era = c6_sim::model::Era::Classical;
    sim.game
        .systems
        .environment
        .eras
        .get_mut(&actor)
        .unwrap()
        .pending_dedication = true;
    sim.game
        .systems
        .environment
        .eras
        .get_mut(&actor)
        .unwrap()
        .remaining_dedications = 1;
    for command in [
        Command::System(SystemCommand::Religion(Religion::SelectPantheon {
            belief: BeliefId::DivineSpark,
        })),
        Command::System(SystemCommand::Environment(Environment::ChooseDedication {
            dedication: Dedication::FreeInquiry,
        })),
    ] {
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&command),
            "missing command: {command:?}"
        );
        sim.execute(actor, command).unwrap();
    }
    let warrior = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == UnitKind::Warrior)
        .map(|(id, _)| id)
        .unwrap();
    let plot = sim.game.units.get(warrior).unwrap().plot;
    let enemy = PlayerId(1);
    sim.game.board.get_mut(plot).unwrap().owner = Some(enemy);
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
        pillaged: false,
    });
    sim.game.diplomacy.relation_mut(actor, enemy).at_war = true;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let gold = sim.game.players.get(actor).unwrap().gold.cents();
    let streams = serde_json::to_string(&sim.game.rng).unwrap();
    let command = Command::System(SystemCommand::Tactics(Tactics::Pillage {
        unit: warrior,
        target: PillageTarget::Improvement,
    }));
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command),
        "missing command: {command:?}"
    );
    sim.execute(actor, command.clone()).unwrap();
    assert!(
        sim.game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
    assert!(sim.game.players.get(actor).unwrap().gold.cents() > gold);
    assert_eq!(streams, serde_json::to_string(&sim.game.rng).unwrap());
    let snapshot = sim.snapshot_json().unwrap();
    assert!(
        sim.execute(actor, command).is_err(),
        "cannot pillage an already pillaged mine"
    );
    assert_eq!(snapshot, sim.snapshot_json().unwrap());
    let mut resumed = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(
        resumed.game.players.get(actor).unwrap().pantheon,
        Some(BeliefId::DivineSpark)
    );
    assert!(!resumed.game.systems.environment.eras[&actor].pending_dedication);
    assert!(!resumed.game.systems.culture.passed[&actor].is_empty());
    assert_eq!(resumed.game.systems.diplomacy.offers.len(), 1);
    assert!(!resumed.game.systems.diplomacy.offers[0].resolved);
    assert!(run_self_play(&mut sim).unwrap().finished);
    assert!(run_self_play(&mut resumed).unwrap().finished);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        resumed.snapshot_json().unwrap()
    );
}
