use c6_sim::{
    engine::{AttackTarget, Command, Decision, Obligation},
    ids::{CityId, PlayerId, UnitId},
    model::{Player, PlayerKind, Production, Unit},
    policy::{NpcPolicy, Policy, RandomPolicy},
    visibility::{Observation, UnitView},
};
use std::collections::{BTreeMap, BTreeSet};
fn observation(kind: PlayerKind) -> Observation {
    Observation {
        founding: Default::default(),
        domains: Default::default(),
        construction: None,
        owned_districts: Default::default(),
        known_players: Default::default(),
        known_cliff_edges: Default::default(),
        cliff_harbors: Default::default(),
        known_river_edges: Default::default(),
        unit_movement: Default::default(),
        zone_of_control_facts: Default::default(),
        embark_facilities: Default::default(),
        movement_cost_profiles: Default::default(),
        owned_unit_stats: Default::default(),
        upgrade_facts: Default::default(),
        worker: None,
        harvest_work: None,
        pending_obligations: Default::default(),
        congress_ballots: Default::default(),
        action_choices: None,
        geography: Default::default(),
        air: Default::default(),
        city_economy: Default::default(),
        espionage: Default::default(),
        player_id: PlayerId(0),
        player: Player {
            kind,
            ..Player::default()
        },
        expedition_speed: None,
        expedition_destination_hundredths: None,
        turn: 1,
        victory_conditions: Default::default(),
        difficulty: None,
        game_speed_percent: None,
        turn_limit: None,
        width: 12,
        height: 8,
        wrap_x: true,
        known_tiles: BTreeMap::new(),
        visible: BTreeSet::new(),
        cities: vec![],
        units: vec![],
        great_person_occupants: vec![],
    }
}
fn refresh(d: &mut Decision) {
    d.action_space = Default::default();
    d.action_space
        .extend_finite(d.legal_commands.clone(), &d.mandatory);
}
fn decision(commands: Vec<Command>) -> Decision {
    let mut d = Decision {
        player: PlayerId(0),
        turn: 1,
        mandatory: vec![],
        legal_commands: commands,
        action_space: Default::default(),
    };
    refresh(&mut d);
    d
}
#[test]
fn random_is_seeded_legal_and_explicitly_ends() {
    let o = observation(PlayerKind::Major);
    let d = decision(vec![
        Command::MoveUnit {
            unit: UnitId(1),
            to: c6_sim::ids::PlotId(3),
        },
        Command::FortifyUnit { unit: UnitId(1) },
        Command::EndTurn,
    ]);
    let mut a = RandomPolicy::with_budget(19, 2);
    let mut b = RandomPolicy::with_budget(19, 2);
    for _ in 0..3 {
        let chosen = a.choose(&o, &d).unwrap();
        assert_eq!(Some(chosen.clone()), b.choose(&o, &d));
        assert!(d.legal_commands.contains(&chosen));
    }
    assert_eq!(a.choose(&o, &d), Some(Command::EndTurn));
}
#[test]
fn mandatory_choices_precede_budget_and_end_turn() {
    let o = observation(PlayerKind::Major);
    let mut p = RandomPolicy::with_budget(0, 1);
    let mut d = decision(vec![
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
        Command::EndTurn,
    ]);
    d.mandatory = vec![Obligation::Research];
    refresh(&mut d);
    for _ in 0..3 {
        assert!(matches!(
            p.choose(&o, &d),
            Some(Command::ChooseResearch { .. })
        ));
    }
    d.mandatory.clear();
    refresh(&mut d);
    assert_eq!(p.choose(&o, &d), Some(Command::EndTurn));
}
#[test]
fn settling_is_not_diluted_by_movement_count() {
    let o = observation(PlayerKind::Major);
    let mut p = RandomPolicy::new(8);
    let found = Command::FoundCity {
        settler: UnitId(0),
        name: "Capital".into(),
    };
    let d = decision(vec![
        Command::EndTurn,
        Command::MoveUnit {
            unit: UnitId(0),
            to: c6_sim::ids::PlotId(4),
        },
        found.clone(),
    ]);
    assert_eq!(p.choose(&o, &d), Some(found));
}
#[test]
fn npc_attacks_visible_vulnerable_enemy() {
    let mut o = observation(PlayerKind::Barbarian);
    for (id, hp) in [(1, 90), (2, 15)] {
        o.units.push((
            UnitId(id),
            UnitView::from_unit(
                &Unit {
                    owner: PlayerId(1),
                    hp,
                    ..Unit::default()
                },
                o.player_id,
            ),
        ));
    }
    let strong = Command::Attack {
        mode: c6_sim::engine::AttackMode::Melee,
        attacker: UnitId(0),
        target: AttackTarget::Unit(UnitId(1)),
    };
    let weak = Command::Attack {
        mode: c6_sim::engine::AttackMode::Melee,
        attacker: UnitId(0),
        target: AttackTarget::Unit(UnitId(2)),
    };
    let d = decision(vec![strong, weak.clone(), Command::EndTurn]);
    assert_eq!(NpcPolicy::new(1).choose(&o, &d), Some(weak));
}
#[test]
fn city_state_develops_instead_of_expanding() {
    let o = observation(PlayerKind::CityState);
    let build = Command::SetProduction {
        city: CityId(0),
        production: Production::Building("monument".into()),
    };
    let mut d = decision(vec![
        Command::SetProduction {
            city: CityId(0),
            production: Production::Unit("settler".into()),
        },
        build.clone(),
        Command::EndTurn,
    ]);
    d.mandatory = vec![Obligation::Production(CityId(0))];
    refresh(&mut d);
    assert_eq!(NpcPolicy::new(12).choose(&o, &d), Some(build));
}
#[test]
fn policy_selection_only_mutates_its_private_rng() {
    let o = observation(PlayerKind::Major);
    let before = serde_json::to_string(&o).unwrap();
    let d = decision(vec![Command::EndTurn]);
    let mut p = RandomPolicy::new(1);
    p.choose(&o, &d);
    assert_eq!(before, serde_json::to_string(&o).unwrap());
}

#[test]
fn city_state_does_not_conquer_other_cities() {
    let o = observation(PlayerKind::CityState);
    let d = decision(vec![
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker: UnitId(0),
            target: AttackTarget::City(CityId(1)),
        },
        Command::EndTurn,
    ]);
    assert_eq!(NpcPolicy::new(12).choose(&o, &d), Some(Command::EndTurn));
}
#[test]
fn barbarian_raider_approaches_observed_enemy() {
    use c6_sim::ids::PlotId;
    let mut o = observation(PlayerKind::Barbarian);
    o.wrap_x = false;
    o.units = vec![
        (
            UnitId(0),
            Unit {
                owner: PlayerId(0),
                kind: "warrior".into(),
                plot: PlotId(25),
                ..Unit::default()
            },
        ),
        (
            UnitId(1),
            Unit {
                owner: PlayerId(1),
                plot: PlotId(29),
                ..Unit::default()
            },
        ),
    ]
    .into_iter()
    .map(|(id, u)| (id, UnitView::from_unit(&u, o.player_id)))
    .collect();
    let approach = Command::MoveUnit {
        unit: UnitId(0),
        to: PlotId(26),
    };
    let d = decision(vec![
        Command::MoveUnit {
            unit: UnitId(0),
            to: PlotId(24),
        },
        approach.clone(),
        Command::EndTurn,
    ]);
    assert_eq!(NpcPolicy::new(1).choose(&o, &d), Some(approach));
}
