use super::*;
use crate::{
    MovementPoints, Simulator,
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{City, StandingOrder, Unit},
    npc::{CampUnit, Role},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::{PendingCapture, SystemCommand},
    tactics::{EscortMembership, UnitTactics},
};
use std::sync::Arc;

fn fixture() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            seed: 49,
            major_players: 2,
            city_states: 1,
            barbarians: true,
            ..Default::default()
        },
    )
    .unwrap();
    Simulator { rules, game }
}

fn actor_of(sim: &Simulator, kind: PlayerKind) -> PlayerId {
    sim.game
        .players
        .iter()
        .find(|(_, player)| player.kind == kind)
        .unwrap()
        .0
}

fn authored_city(sim: &mut Simulator, owner: PlayerId, plot: PlotId) -> CityId {
    let id = sim.game.cities.insert(City {
        owner,
        founder: owner,
        name: "Test City".into(),
        hp: 200,
        population: 1,
        plot,
        territory: [plot].into_iter().collect(),
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().cities.push(id);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.city = Some(id);
    tile.owner = Some(owner);
    id
}

fn budgeted(seed: u64, view: &PlayerView<'_>) -> NpcPolicy {
    let mut policy = NpcPolicy::new(seed);
    policy.activation.begin(view.turn(), view.player());
    for _ in 0..policy.activation.budget {
        policy.activation.record(&Command::EndTurn);
    }
    policy
}

fn assert_same_state(legacy: &NpcPolicy, borrowed: &NpcPolicy) {
    assert_eq!(borrowed.rng, legacy.rng);
    assert_eq!(borrowed.activation.current, legacy.activation.current);
    assert_eq!(borrowed.activation.count, legacy.activation.count);
    assert_eq!(borrowed.activation.used, legacy.activation.used);
}

#[test]
fn budgeted_stock_npcs_bypass_the_export_and_draw_once_for_end_turn() {
    let mut sim = fixture();
    let barbarian = actor_of(&sim, PlayerKind::Barbarian);
    let city_state = actor_of(&sim, PlayerKind::CityState);
    for (actor, kind) in [
        (barbarian, PlayerKind::Barbarian),
        (city_state, PlayerKind::CityState),
        (city_state, PlayerKind::FreeCities),
    ] {
        sim.game.active_player = actor;
        sim.game.players.get_mut(actor).unwrap().kind = kind;
        let view = sim.player_view().unwrap();
        assert!(view.obligations().is_empty());
        let frame = sim.decision_frame().unwrap();
        let mut legacy = budgeted(7, &view);
        let mut stock = super::super::StockPolicy::Npc(budgeted(7, &view));
        let mut once = Rng::new(7);
        once.below(1).unwrap();
        assert_eq!(legacy.choose_frame(&frame), Some(Command::EndTurn));
        assert_eq!(
            stock
                .choose_view(&view, |_| panic!("budgeted NPC built a frame"))
                .unwrap(),
            Some(Command::EndTurn)
        );
        let super::super::StockPolicy::Npc(borrowed) = stock else {
            unreachable!();
        };
        assert_same_state(&legacy, &borrowed);
        assert_eq!(borrowed.rng, once);
        assert_eq!(borrowed.activation.count, borrowed.activation.budget + 1);
    }
}

#[test]
fn budgeted_end_turn_matches_denied_authored_transfer_preflight() {
    let mut sim = fixture();
    sim.game.active_player = actor_of(&sim, PlayerKind::Barbarian);
    let city = authored_city(&mut sim, PlayerId(0), PlotId(0));
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(DistrictId(u32::MAX));
    let view = sim.player_view().unwrap();
    assert!(view.obligations().is_empty());
    assert!(!view.can_end_turn());
    let frame = sim.decision_frame().unwrap();
    assert!(!frame.action_space().contains(&Command::EndTurn));
    let mut legacy = budgeted(3, &view);
    let mut borrowed = budgeted(3, &view);
    assert_eq!(legacy.choose_frame(&frame), None);
    assert_eq!(
        borrowed
            .choose_stock_view(&view, || panic!("denied End Turn built a frame"))
            .unwrap(),
        None
    );
    assert_same_state(&legacy, &borrowed);
    assert_eq!(borrowed.rng, Rng::new(3));
}

#[test]
fn captured_city_ties_match_export_order_even_after_budget_is_used() {
    let mut sim = fixture();
    let actor = actor_of(&sim, PlayerKind::CityState);
    sim.game.active_player = actor;
    for plot in [PlotId(5), PlotId(8)] {
        let city = authored_city(&mut sim, actor, plot);
        sim.game.systems.pending_captures.insert(
            city,
            PendingCapture {
                captor: actor,
                previous_owner: PlayerId(0),
            },
        );
    }
    let view = sim.player_view().unwrap();
    let frame = sim.decision_frame().unwrap();
    let expected = frame.action_space().representative_commands();
    assert!(expected.len() > 1);
    assert!(expected.iter().all(|c| matches!(
        c,
        Command::System(SystemCommand::ResolveCapturedCity { .. })
    )));
    assert_eq!(view.captured_city_options(), Some(expected));
    for seed in 0..16 {
        let mut legacy = budgeted(seed, &view);
        let mut borrowed = budgeted(seed, &view);
        assert_eq!(
            borrowed
                .choose_stock_view(&view, || panic!("captured-city choice built a frame"))
                .unwrap(),
            legacy.choose_frame(&frame),
        );
        assert_same_state(&legacy, &borrowed);
    }

    // Authored captures with no surviving owned city still block every family.
    sim.game.cities = Default::default();
    sim.game.players.get_mut(actor).unwrap().cities.clear();
    let view = sim.player_view().unwrap();
    let frame = sim.decision_frame().unwrap();
    let mut legacy = budgeted(9, &view);
    let mut borrowed = budgeted(9, &view);
    assert_eq!(legacy.choose_frame(&frame), None);
    assert_eq!(
        borrowed
            .choose_stock_view(&view, || panic!("empty capture list built a frame"))
            .unwrap(),
        None
    );
    assert_same_state(&legacy, &borrowed);
}

#[test]
fn research_and_civic_ties_match_export_order_and_activation() {
    let sim = fixture();
    let view = sim.player_view().unwrap();
    let frame = sim.decision_frame().unwrap();
    assert_eq!(
        view.obligations(),
        [Obligation::Research, Obligation::Civic]
    );
    let choices: Vec<_> = frame
        .action_space()
        .representative_commands()
        .into_iter()
        .filter(|c| view.obligations().iter().any(|o| o.resolves(c)))
        .collect();
    let sample = NpcPolicy::new(0);
    assert_eq!(sample.borrowed_choices(&view), Some(choices));
    for seed in 0..16 {
        let mut legacy = NpcPolicy::new(seed);
        let mut borrowed = NpcPolicy::new(seed);
        assert_eq!(
            borrowed.choose_view(&view).unwrap(),
            legacy.choose_frame(&frame)
        );
        assert_same_state(&legacy, &borrowed);
    }
}

#[test]
fn shared_scoring_and_readiness_use_own_missions_and_current_sightings() {
    let mut sim = fixture();
    let actor = actor_of(&sim, PlayerKind::Barbarian);
    let rival = PlayerId(0);
    sim.game.active_player = actor;
    sim.game.units = Default::default();
    sim.game.systems.tactics.units.clear();
    sim.game.systems.npc.units.clear();
    sim.game.systems.npc.captives.clear();
    for (_, player) in sim.game.players.iter_mut() {
        player.units.clear();
    }
    let add = |sim: &mut Simulator, owner, plot, kind: &str, hp| {
        let unit = sim.game.units.insert(Unit {
            owner,
            kind: kind.into(),
            plot,
            hp,
            movement: MovementPoints::ONE,
            ..Default::default()
        });
        sim.game.players.get_mut(owner).unwrap().units.push(unit);
        unit
    };
    let source = PlotId(sim.game.board.width + 1);
    let to = sim.game.board.neighbors(source)[0];
    let raider = add(&mut sim, actor, source, "warrior", 100);
    let captive = add(&mut sim, actor, source, "builder", 100);
    let rival_unit = add(&mut sim, rival, to, "warrior", 13);
    let hidden_spy = add(&mut sim, rival, to, "spy", 25);
    sim.game.systems.tactics.units.insert(
        raider,
        UnitTactics {
            escort: Some(EscortMembership::Anchor {
                companions: vec![captive],
            }),
            ..Default::default()
        },
    );
    sim.game.systems.tactics.units.insert(
        captive,
        UnitTactics {
            escort: Some(EscortMembership::Companion { anchor: raider }),
            ..Default::default()
        },
    );
    sim.game.systems.npc.units.insert(
        raider,
        CampUnit {
            home: source,
            role: Role::Raider {
                target: Some(crate::npc::RaidTarget {
                    city: CityId(0),
                    plot: to,
                }),
            },
        },
    );
    sim.game.systems.npc.units.insert(
        rival_unit,
        CampUnit {
            home: source,
            role: Role::Guardian,
        },
    );
    sim.game
        .systems
        .tactics
        .civilian_origins
        .insert(captive, rival);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    let observation = view.export().unwrap();
    let borrowed = view.npc_policy_facts();
    let legacy = PolicyFacts::Observed(&observation);
    assert!(borrowed.mission(rival_unit).is_none());
    assert!(matches!(
        borrowed.mission(captive),
        Some(UnitMission::Captive { outpost: None })
    ));
    assert_eq!(
        borrowed.attack_target_hp(AttackTarget::Unit(rival_unit)),
        Some(13)
    );
    assert_eq!(
        borrowed.attack_target_hp(AttackTarget::Unit(hidden_spy)),
        None
    );
    let commands = [
        Command::MoveUnit { unit: raider, to },
        Command::MoveUnit { unit: captive, to },
        Command::Attack {
            attacker: raider,
            target: AttackTarget::Unit(rival_unit),
            mode: crate::engine::AttackMode::Melee,
        },
    ];
    for (command, score) in commands.iter().zip([4600, -9000, 8987]) {
        let routes = ScoutRoutes::default();
        assert_eq!(NpcPolicy::score(&legacy, command, &routes), score);
        assert_eq!(NpcPolicy::score(&borrowed, command, &routes), score);
        assert!(!npc_unit_ready(&legacy, command));
        assert!(!npc_unit_ready(&borrowed, command));
    }

    sim.game.systems.tactics.civilian_origins.clear();
    let view = sim.player_view().unwrap();
    assert!(npc_unit_ready(&view.npc_policy_facts(), &commands[0]));
    sim.game.units.get_mut(captive).unwrap().standing_order = StandingOrder::Sleep;
    let view = sim.player_view().unwrap();
    assert!(!npc_unit_ready(&view.npc_policy_facts(), &commands[0]));
}

#[test]
fn published_stationary_defense_preserves_selectable_strike_ties() {
    use crate::{model::District, tactics::Command as Tactical};

    let mut sim = fixture();
    let actor = actor_of(&sim, PlayerKind::CityState);
    let rival = PlayerId(0);
    sim.game.active_player = actor;
    sim.game.board.plots.fill(Default::default());
    sim.game.board.cliff_edges.clear();
    sim.game.board.river_edges.clear();
    sim.game.world.wonder_sites.clear();
    sim.game.world.camps.clear();
    sim.game.systems.geography = Default::default();
    sim.game.units = Default::default();
    sim.game.cities = Default::default();
    sim.game.districts = Default::default();
    sim.game.systems.npc.units.clear();
    sim.game.systems.tactics.units.clear();
    for (_, player) in sim.game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.known_plots.clear();
        player.visible.clear();
        player.discovered.clear();
    }
    sim.game.diplomacy.relation_mut(actor, rival).at_war = true;
    let center = PlotId(3 * sim.game.board.width + 3);
    let neighbors = sim.game.board.neighbors(center);
    let city = authored_city(&mut sim, actor, center);
    for (plot, kind, buildings, fortification) in [
        (
            center,
            "city_center",
            ["ancient_walls".to_string()].into_iter().collect(),
            None,
        ),
        (
            neighbors[0],
            "encampment",
            Default::default(),
            Some(Default::default()),
        ),
    ] {
        let district = sim.game.districts.insert(District {
            city,
            plot,
            kind: kind.into(),
            buildings,
            fortification,
            ..Default::default()
        });
        let state = sim.game.cities.get_mut(city).unwrap();
        state.districts.push(district);
        state.territory.insert(plot);
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.district = Some(district);
        tile.owner = Some(actor);
    }
    fn add_warrior(sim: &mut Simulator, owner: PlayerId, plot: PlotId) -> UnitId {
        let id = sim.game.units.insert(Unit {
            owner,
            plot,
            kind: "warrior".into(),
            hp: 100,
            movement: MovementPoints::ONE,
            ..Default::default()
        });
        sim.game.players.get_mut(owner).unwrap().units.push(id);
        id
    }
    let garrison = add_warrior(&mut sim, actor, center);
    add_warrior(&mut sim, rival, neighbors[1]);
    add_warrior(&mut sim, rival, neighbors[2]);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let is_defensive = |c: &Command| {
        matches!(
            c,
            Command::System(SystemCommand::Tactics(
                Tactical::CityRangedAttack { .. } | Tactical::DistrictRangedAttack { .. }
            ))
        )
    };
    let before: Vec<_> = sim
        .decision_frame()
        .unwrap()
        .action_space()
        .representative_commands()
        .into_iter()
        .filter(is_defensive)
        .collect();
    let board = &sim.game.board;
    let distant: Vec<_> = (0..board.width * board.height)
        .map(PlotId)
        .filter(|&plot| {
            board
                .distance(center, plot)
                .is_some_and(|distance| distance > 8)
        })
        .take(96)
        .collect();
    assert_eq!(distant.len(), 96);
    for plot in distant {
        add_warrior(&mut sim, rival, plot);
    }

    sim.game.units.get_mut(garrison).unwrap().standing_order = StandingOrder::Fortify;
    {
        let view = sim.player_view().unwrap();
        assert!(selectable_defensive_strikes(&view).next().is_some());
        assert!(NpcPolicy::new(0).borrowed_choices(&view).is_none());
    }
    sim.game.units.get_mut(garrison).unwrap().standing_order = StandingOrder::None;

    let mut session = sim.decision_session();
    assert!(!session.player_view().unwrap().has_published_sightings());
    session
        .execute(actor, Command::FortifyUnit { unit: garrison })
        .unwrap();
    let frame = session.decision_frame().unwrap();
    let expected: Vec<_> = frame
        .action_space()
        .representative_commands()
        .into_iter()
        .filter(is_defensive)
        .collect();
    assert_eq!(expected, before);
    assert!(matches!(
        expected.first(),
        Some(Command::System(SystemCommand::Tactics(
            Tactical::DistrictRangedAttack { .. }
        )))
    ));
    assert!(matches!(
        expected.last(),
        Some(Command::System(SystemCommand::Tactics(
            Tactical::CityRangedAttack { .. }
        )))
    ));
    {
        let view = session.player_view().unwrap();
        assert!(view.has_published_sightings());
        for seed in 0..16 {
            let mut legacy = NpcPolicy::new(seed);
            let mut borrowed = NpcPolicy::new(seed);
            assert_eq!(borrowed.borrowed_choices(&view), Some(expected.clone()));
            assert_eq!(
                borrowed
                    .choose_stock_view(&view, || panic!("stationary defense built a frame"))
                    .unwrap(),
                legacy.choose_frame(&frame),
            );
            assert_same_state(&legacy, &borrowed);
        }
        let mut used = NpcPolicy::new(1);
        used.activation.begin(view.turn(), view.player());
        for command in &expected {
            used.activation.record(command);
        }
        assert!(used.borrowed_choices(&view).is_none());
        used.activation.current = Some((view.turn().saturating_sub(1), view.player()));
        assert_eq!(used.borrowed_choices(&view), Some(expected));
    }

    session
        .execute(actor, Command::WakeUnit { unit: garrison })
        .unwrap();
    let view = session.player_view().unwrap();
    assert!(selectable_defensive_strikes(&view).next().is_some());
    assert!(NpcPolicy::new(0).borrowed_choices(&view).is_none());
    drop(session);
    let view = sim.player_view().unwrap();
    assert!(!view.has_published_sightings());
}
