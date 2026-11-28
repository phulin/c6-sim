use c6_sim::research::membership::TechnologyId;
#[path = "support/fortified_sites.rs"]
mod fortified_sites;

use c6_sim::model::UnitKind;
use std::sync::Arc;

use c6_sim::action_space::resolves;
use c6_sim::{
    Command, Simulator,
    capital::CapitalIdentity,
    engine::{AttackMode, AttackTarget, Error, Report, transfer_city},
    ids::{PlayerId, PlotId},
    model::{
        Game, OriginalVegetation, Phase, PlayerKind, Religion, Terrain, VictoryConditions,
        VictoryKind,
    },
    religion,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::{self, CaptureDisposition, SystemCommand},
    tactics,
    visibility::refresh_visibility,
};

fn free_cities(game: &Game) -> PlayerId {
    game.players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0
}

fn end_turn(sim: &mut Simulator, actor: PlayerId) {
    for _ in 0..16 {
        let view = sim.player_view().unwrap();
        if view.obligations().is_empty() {
            sim.execute(actor, Command::EndTurn).unwrap();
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
            .unwrap();
        sim.execute(actor, command).unwrap();
    }
    panic!("mandatory choices failed to make progress");
}

fn found_capital(sim: &mut Simulator, actor: PlayerId) -> Report {
    let settler = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&unit| sim.game.units.get(unit).unwrap().kind == UnitKind::Settler)
        .unwrap();
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Capital".into(),
        },
    )
    .unwrap()
}

#[test]
fn first_founding_triggers_domination_only_when_it_changes_the_requirement() {
    let rules = Arc::new(Ruleset::stock());
    let actor = PlayerId(0);
    for (city_states, free_cities_alive) in [(0, true), (0, false), (1, false)] {
        let mut game = new_game(
            &rules,
            GameConfig {
                width: 24,
                height: 16,
                major_players: 1,
                city_states,
                barbarians: false,
                turn_limit: 2,
                victory_conditions: VictoryConditions::from_enabled([
                    VictoryKind::Domination,
                    VictoryKind::Score,
                ]),
                ..GameConfig::default()
            },
        )
        .unwrap();
        let free = free_cities(&game);
        // A dormant faction models the legacy roster for the single-team shortcut.
        let faction = game.players.get_mut(free).unwrap();
        assert!(faction.alive);
        if !free_cities_alive {
            faction.alive = false;
            game.world.domination = None;
        }
        let shortcut_satisfied = city_states == 0 && !free_cities_alive;
        let sim = Simulator::new(Arc::clone(&rules), game).unwrap();
        assert_eq!(sim.game.phase, Phase::Decisions);
        assert_eq!(
            systems::victories(&sim.rules, &sim.game).len(),
            usize::from(shortcut_satisfied)
        );

        let snapshot = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
        let report = found_capital(&mut sim, actor);
        assert_eq!(sim.game.turn, 1);
        if shortcut_satisfied {
            assert_eq!(report.next_player, Some(actor));
            end_turn(&mut sim, actor);
            assert_eq!(sim.game.phase, Phase::Decisions);
            assert!(sim.game.world.winner.is_none());
            end_turn(&mut sim, actor);
            let winner = sim.game.world.winner.as_ref().unwrap();
            assert_eq!(
                (winner.player, winner.kind, winner.turn),
                (actor, VictoryKind::Score, 3)
            );
        } else {
            assert!(sim.game.players.iter().any(|(_, player)| {
                player.alive
                    && matches!(player.kind, PlayerKind::CityState | PlayerKind::FreeCities)
            }));
            assert_eq!(report.next_player, None);
            let winner = sim.game.world.winner.as_ref().unwrap();
            assert_eq!(
                (winner.player, winner.kind, winner.turn),
                (actor, VictoryKind::Domination, 1)
            );
        }
    }
}

#[test]
fn transfer_retests_while_the_city_still_counts_for_its_previous_holder() {
    let rules = Arc::new(Ruleset::stock());
    let [a, b, city_state] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 1,
            barbarians: false,
            victory_conditions: VictoryConditions::from_enabled([VictoryKind::Domination]),
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    found_capital(&mut sim, a);
    end_turn(&mut sim, a);
    found_capital(&mut sim, b);
    assert!(systems::victories(&sim.rules, &sim.game).is_empty());

    // The newly authored team qualifies before the transfer. The simulator's
    // stored requirement last ran before the team was assigned.
    for actor in [a, b] {
        sim.game.players.get_mut(actor).unwrap().team = Some(19);
    }
    assert_eq!(systems::victories(&sim.rules, &sim.game)[0].player, a);
    let capital = sim.game.players.get(a).unwrap().capital.unwrap();
    transfer_city(&sim.rules, &mut sim.game, capital, city_state).unwrap();
    assert!(systems::victories(&sim.rules, &sim.game).is_empty());
    sim.execute(
        b,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
    let winner = sim.game.world.winner.unwrap();
    assert_eq!(
        (winner.player, winner.kind, winner.turn),
        (a, VictoryKind::Domination, 1)
    );
}

#[test]
fn removing_the_last_major_rival_checks_the_all_living_team_shortcut() {
    let rules = Arc::new(Ruleset::stock());
    let [survivor, rival] = [PlayerId(0), PlayerId(1)];
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            victory_conditions: VictoryConditions::from_enabled([VictoryKind::Domination]),
            ..GameConfig::default()
        },
    )
    .unwrap();
    let free = free_cities(&game);
    for free_cities_alive in [true, false] {
        let mut game = game.clone();
        let faction = game.players.get_mut(free).unwrap();
        assert!(faction.alive);
        if !free_cities_alive {
            faction.alive = false;
        }
        let mut sim = Simulator::new(rules.clone(), game).unwrap();
        end_turn(&mut sim, survivor);
        let roster = sim.game.players.get(rival).unwrap().units.clone();
        let (&last, others) = roster.split_last().unwrap();
        for &unit in others {
            sim.execute(rival, Command::DisbandUnit { unit }).unwrap();
        }
        let report = sim
            .execute(rival, Command::DisbandUnit { unit: last })
            .unwrap();
        assert!(!sim.game.players.get(rival).unwrap().alive);
        assert_eq!(report.round, 1);
        if free_cities_alive {
            assert_eq!(report.next_player, Some(free));
            assert!(sim.game.world.winner.is_none());
            assert!(systems::victories(&sim.rules, &sim.game).is_empty());
            let report = sim.execute(free, Command::EndTurn).unwrap();
            assert_eq!((report.round, report.next_player), (2, Some(survivor)));
            assert!(sim.game.world.winner.is_none());
        } else {
            let winner = sim.game.world.winner.as_ref().unwrap();
            assert_eq!(
                (winner.player, winner.kind, winner.turn),
                (survivor, VictoryKind::Domination, 1)
            );
            assert_eq!(sim.game.active_player, survivor);
        }
        let snapshot = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
        assert_eq!(restored.snapshot_json().unwrap(), snapshot);
    }
}

#[test]
fn final_capital_capture_wins_on_the_current_turn_after_an_unfounded_rival_is_eliminated() {
    let [unfounded, conqueror, rival] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            natural_wonder_pool: Some(vec![]),
            turn_limit: 3,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let setup = [
        (unfounded, 100, 132),
        (conqueror, 110, 99),
        (rival, 300, 308),
    ];
    let attack_plot = PlotId(299);
    sim.game.board.cliff_edges.clear();
    for (_, player) in sim.game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for plot in setup
        .into_iter()
        .flat_map(|(_, settler, warrior)| [PlotId(settler), PlotId(warrior)])
        .chain([attack_plot])
    {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.hills = false;
    }
    let starting_units = setup.map(|(actor, settler_plot, warrior_plot)| {
        let units = sim.game.players.get(actor).unwrap().units.clone();
        let [settler, warrior] = [true, false].map(|can_found| {
            units
                .iter()
                .copied()
                .find(|&unit| {
                    let kind = &sim.game.units.get(unit).unwrap().kind;
                    sim.rules.units[*kind].can_found == can_found
                })
                .unwrap()
        });
        sim.game.units.get_mut(settler).unwrap().plot = PlotId(settler_plot);
        sim.game.units.get_mut(warrior).unwrap().plot = PlotId(warrior_plot);
        (settler, warrior)
    });
    let [
        (lost_settler, last_warrior),
        (own_settler, attacker),
        (rival_settler, _),
    ] = starting_units;
    sim.game.diplomacy.relation_mut(conqueror, unfounded).at_war = true;
    sim.game.diplomacy.relation_mut(conqueror, rival).at_war = true;
    refresh_visibility(&sim.rules, &mut sim.game);

    sim.execute(unfounded, Command::DisbandUnit { unit: last_warrior })
        .unwrap();
    end_turn(&mut sim, unfounded);
    sim.execute(
        conqueror,
        Command::FoundCity {
            settler: own_settler,
            name: "Conqueror Capital".into(),
        },
    )
    .unwrap();
    sim.execute(
        conqueror,
        Command::System(SystemCommand::Tactics(tactics::Command::CaptureCivilian {
            unit: attacker,
            target: lost_settler,
        })),
    )
    .unwrap();
    assert!(!sim.game.units.contains(lost_settler));
    assert!(
        sim.game
            .units
            .iter()
            .any(|(_, unit)| { unit.owner == conqueror && unit.kind == UnitKind::Settler })
    );
    let eliminated = sim.game.players.get(unfounded).unwrap();
    assert!(!eliminated.alive);
    assert!(eliminated.capital_identity.is_none());
    assert!(!sim.game.units.contains(last_warrior));
    assert_eq!(sim.game.turn, 1);
    assert_eq!(sim.game.active_player, conqueror);
    end_turn(&mut sim, conqueror);

    sim.execute(
        rival,
        Command::FoundCity {
            settler: rival_settler,
            name: "Rival Capital".into(),
        },
    )
    .unwrap();
    let rival_capital = sim.game.players.get(rival).unwrap().capital.unwrap();
    end_turn(&mut sim, rival);
    sim.execute(free_cities(&sim.game), Command::EndTurn)
        .unwrap();

    assert_eq!(sim.game.active_player, conqueror);
    assert_eq!(sim.game.phase, Phase::Decisions);
    assert!(sim.game.world.winner.is_none());
    assert!(systems::victories(&sim.rules, &sim.game).is_empty());

    sim.game.units.get_mut(attacker).unwrap().plot = attack_plot;
    sim.game.cities.get_mut(rival_capital).unwrap().hp = 1;
    refresh_visibility(&sim.rules, &mut sim.game);
    let attack_turn = sim.game.turn;
    let report = sim
        .execute(
            conqueror,
            Command::Attack {
                mode: AttackMode::Melee,
                attacker,
                target: AttackTarget::City(rival_capital),
            },
        )
        .unwrap();
    assert!(!sim.game.players.get(rival).unwrap().alive);
    assert_eq!(sim.game.cities.get(rival_capital).unwrap().owner, conqueror);
    assert_eq!(sim.game.phase, Phase::Finished);
    let victory = sim.game.world.winner.as_ref().unwrap();
    assert_eq!(
        (victory.player, victory.kind, victory.turn),
        (conqueror, VictoryKind::Domination, attack_turn),
    );
    assert_eq!(report.round, attack_turn);
    assert_eq!(report.next_player, None);
    assert!(attack_turn < sim.game.world.turn_limit);
    assert!(matches!(sim.player_view(), Err(Error::GameOver)));

    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
    assert_eq!(
        restored.validate(
            conqueror,
            &Command::System(SystemCommand::ResolveCapturedCity {
                city: rival_capital,
                disposition: CaptureDisposition::Keep,
            }),
        ),
        Err(Error::GameOver),
    );
}

#[test]
fn capturing_a_converted_city_can_win_for_the_defender_when_follower_count_changes() {
    let [conqueror, founder] = [PlayerId(0), PlayerId(1)];
    for population in [3, 4] {
        let (mut sim, _, target, _, _) = fortified_sites::fixture();
        sim.game.world.victory_conditions =
            VictoryConditions::from_enabled([VictoryKind::Religion]);
        let faith = sim.game.world.religions.insert(Religion {
            founder,
            ..Religion::default()
        });
        sim.game.players.get_mut(founder).unwrap().religion = Some(faith);
        let converted_conqueror_city =
            fortified_sites::city(&mut sim.game, conqueror.0, PlotId(131));
        sim.game.cities.get_mut(target).unwrap().population = population;
        for city in [target, converted_conqueror_city] {
            let city = sim.game.cities.get_mut(city).unwrap();
            city.religious_pressure.insert(faith, 10_000);
            religion::recompute_followers(city);
        }
        assert!(systems::victories(&sim.rules, &sim.game).is_empty());

        let target_city = sim.game.cities.get_mut(target).unwrap();
        target_city.hp = 1;
        let from = sim.game.board.neighbors(target_city.plot)[0];
        let attacker = fortified_sites::unit(&mut sim, conqueror.0, UnitKind::Warrior, from);
        fortified_sites::activate(&mut sim, conqueror);
        let capture_turn = sim.game.turn;
        let report = sim
            .execute(
                conqueror,
                fortified_sites::attack(attacker, AttackTarget::City(target), AttackMode::Melee),
            )
            .unwrap();
        assert_eq!(sim.game.cities.get(target).unwrap().owner, conqueror);
        assert_eq!(
            sim.game.cities.get(target).unwrap().religious_pressure[&faith],
            10_000
        );
        assert_eq!(
            sim.game.systems.religion.secular_pressure[&target],
            50 * population as i32
        );
        assert!(sim.game.players.get(founder).unwrap().alive);
        assert!(sim.game.systems.pending_captures.contains_key(&target));
        assert_eq!(systems::victories(&sim.rules, &sim.game)[0].player, founder);
        if population == 4 {
            assert_eq!(report.next_player, None);
            assert_eq!(sim.game.phase, Phase::Finished);
            let victory = sim.game.world.winner.as_ref().unwrap();
            assert_eq!(
                (victory.player, victory.kind, victory.turn),
                (founder, VictoryKind::Religion, capture_turn),
            );
        } else {
            assert_eq!(report.next_player, Some(conqueror));
            assert!(sim.game.world.winner.is_none());
        }
    }
}

#[test]
fn razing_an_unconverted_city_leaves_the_stock_religious_requirement_cached() {
    let [conqueror, founder] = [PlayerId(0), PlayerId(1)];
    let (mut sim, own, target, _, _) = fortified_sites::fixture();
    sim.game.world.victory_conditions = VictoryConditions::from_enabled([VictoryKind::Religion]);
    let faith = sim.game.world.religions.insert(Religion {
        founder,
        ..Religion::default()
    });
    sim.game.players.get_mut(founder).unwrap().religion = Some(faith);
    let own_city = sim.game.cities.get_mut(own).unwrap();
    own_city.religious_pressure.insert(faith, 10_000);
    religion::recompute_followers(own_city);

    let target_city = sim.game.cities.get_mut(target).unwrap();
    target_city.hp = 1;
    let from = sim.game.board.neighbors(target_city.plot)[0];
    let attacker = fortified_sites::unit(&mut sim, conqueror.0, UnitKind::Warrior, from);
    fortified_sites::activate(&mut sim, conqueror);
    let report = sim
        .execute(
            conqueror,
            fortified_sites::attack(attacker, AttackTarget::City(target), AttackMode::Melee),
        )
        .unwrap();
    assert_eq!(report.next_player, Some(conqueror));
    assert!(systems::victories(&sim.rules, &sim.game).is_empty());
    let report = sim
        .execute(
            conqueror,
            Command::System(SystemCommand::ResolveCapturedCity {
                city: target,
                disposition: CaptureDisposition::Raze,
            }),
        )
        .unwrap();
    assert_eq!(report.next_player, Some(conqueror));
    assert_eq!(systems::victories(&sim.rules, &sim.game)[0].player, founder);
    assert!(sim.game.world.winner.is_none());
}

#[test]
fn first_stock_callback_wins_even_if_a_later_candidate_has_a_lower_player_id() {
    let [defender, conqueror] = [PlayerId(0), PlayerId(1)];
    let founder = defender;
    let (mut sim, target, own, _, _) = fortified_sites::fixture();
    let village = PlotId(32);
    sim.game.systems.npc.villages.clear();
    c6_sim::npc::place_village(&mut sim.game, village).unwrap();
    let survivor = fortified_sites::city(&mut sim.game, defender.0, PlotId(131));
    for (actor, city) in [(defender, target), (conqueror, own)] {
        let player = sim.game.players.get_mut(actor).unwrap();
        player.capital = Some(city);
        player.capital_identity = Some(CapitalIdentity {
            first_founded_plot: sim.game.cities.get(city).unwrap().plot,
            domination_city: city,
        });
    }
    let faith = sim.game.world.religions.insert(Religion {
        founder,
        holy_city: Some(survivor),
        ..Default::default()
    });
    sim.game.players.get_mut(founder).unwrap().religion = Some(faith);
    // The conqueror's two cities are tied before capturing the converted capital.
    for id in [target, own, survivor] {
        let city = sim.game.cities.get_mut(id).unwrap();
        city.religious_pressure.insert(faith, 10_000);
        religion::recompute_followers(city);
    }
    let target_city = sim.game.cities.get_mut(target).unwrap();
    target_city.hp = 1;
    let from = sim.game.board.neighbors(target_city.plot)[0];
    let attacker = fortified_sites::unit(&mut sim, conqueror.0, UnitKind::Warrior, from);
    fortified_sites::activate(&mut sim, conqueror);
    assert!(systems::victories(&sim.rules, &sim.game).is_empty());
    let report = sim
        .execute(
            conqueror,
            fortified_sites::attack(attacker, AttackTarget::City(target), AttackMode::Melee),
        )
        .unwrap();
    assert_eq!(sim.game.board.get(village).unwrap().owner, Some(conqueror));
    assert!(!sim.game.systems.npc.villages.contains(&village));
    assert!(sim.game.systems.pending_captures.contains_key(&target));
    assert_eq!(report.next_player, None);
    let discovered = systems::victories(&sim.rules, &sim.game);
    assert_eq!(discovered.len(), 2);
    let winner = sim.game.world.winner.unwrap();
    assert_eq!(
        (discovered[0].player, discovered[0].kind),
        (defender, VictoryKind::Religion)
    );
    assert_eq!(
        (winner.player, winner.kind, winner.turn),
        (conqueror, VictoryKind::Domination, report.round)
    );
}
