//! Admission/discovery regressions for this independent approximate simulator.
use c6_sim::{
    action_space::{ActionFamily, Availability},
    air,
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    rules::{Ruleset, UnitClass},
    setup::{GameConfig, new_game},
    tactics, visibility,
};
use std::sync::Arc;
fn fixture() -> (Ruleset, Game) {
    let mut rules = Ruleset::stock();
    air::install_rules(&mut rules);
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography.unit_gifts.clear();
    game.systems.geography.fjord_visits.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.visible
            .extend((0..game.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut game.board.plots {
        p.terrain = Terrain::Grassland;
        p.feature = None;
        p.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        p.hills = false;
        p.owner = None;
    }
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (rules, game)
}
fn unit(rules: &Ruleset, game: &mut Game, owner: u32, kind: &str, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(rules.units[kind].movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players
        .get_mut(PlayerId(owner))
        .unwrap()
        .units
        .push(id);
    id
}

fn arena(kind: &str, distance: u32) -> (Simulator, UnitId, UnitId) {
    let (rules, mut game) = fixture();
    for (_, p) in game.players.iter_mut() {
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
    }
    let from = PlotId(0);
    let to = game
        .board
        .ids()
        .find(|&p| game.board.distance(from, p) == Some(distance))
        .unwrap();
    let a = unit(&rules, &mut game, 0, kind, from);
    let b = unit(&rules, &mut game, 1, "warrior", to);
    // Siege starts at its full budget, including the serialized activation baseline.
    let movement = game.units.get(a).unwrap().movement;
    game.units.get_mut(a).unwrap().movement_start = Some(movement);
    for (_, p) in game.players.iter_mut() {
        p.discovered = p.visible.clone();
        p.known_plots = game
            .board
            .plots
            .iter()
            .enumerate()
            .map(|(i, t)| (PlotId(i as u32), t.clone()))
            .collect();
    }
    (
        Simulator {
            rules: Arc::new(rules),
            game,
        },
        a,
        b,
    )
}
fn attacks(s: &Simulator) -> Vec<(Availability, Command)> {
    let o = visibility::observe_with_rules(&s.rules, &s.game, PlayerId(0)).unwrap();
    observed_attacks(&s.rules, &o)
}
fn observed_attacks(rules: &Ruleset, o: &visibility::Observation) -> Vec<(Availability, Command)> {
    tactics::action_options(rules, o)
        .into_iter()
        .flat_map(|f| {
            if let ActionFamily::Attack(a) = f.choices {
                a.targets
                    .into_iter()
                    .map(|target| {
                        (
                            f.availability.clone(),
                            Command::Attack {
                                attacker: a.attacker,
                                target,
                                mode: a.mode,
                            },
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            }
        })
        .collect()
}
fn command(a: UnitId, b: UnitId, mode: AttackMode) -> Command {
    Command::Attack {
        attacker: a,
        target: AttackTarget::Unit(b),
        mode,
    }
}
#[test]
fn confirmed_sight_candidates_validate_and_execute_on_equivalent_states() {
    for (kind, distance, mode) in [
        ("warrior", 1, AttackMode::Melee),
        ("archer", 2, AttackMode::Ranged),
        ("catapult", 2, AttackMode::Bombard),
        ("immortal", 1, AttackMode::Melee),
        ("immortal", 1, AttackMode::Ranged),
    ] {
        let (s, a, b) = arena(kind, distance);
        let expected = command(a, b, mode);
        let offered = attacks(&s);
        assert!(
            offered.iter().any(|(availability, c)| !matches!(
                availability,
                Availability::Unconfirmed { .. }
            ) && c == &expected),
            "{kind}: {offered:?}"
        );
        let before = serde_json::to_vec(&s.game).unwrap();
        for (availability, c) in offered {
            if matches!(availability, Availability::Unconfirmed { .. }) {
                continue;
            }
            let mut equivalent = Simulator {
                rules: s.rules.clone(),
                game: serde_json::from_slice(&before).unwrap(),
            };
            equivalent.validate(PlayerId(0), &c).unwrap();
            assert_eq!(before, serde_json::to_vec(&equivalent.game).unwrap());
            equivalent.execute(PlayerId(0), c).unwrap();
        }
    }
}
#[test]
fn category_and_initiator_gates_are_shared() {
    for kind in ["builder", "missionary", "battering_ram"] {
        let (mut s, a, b) = arena("warrior", 1);
        s.game.units.get_mut(b).unwrap().kind = kind.into();
        // A same-plot defender protects the support target.
        if kind == "battering_ram" {
            let at = s.game.units.get(b).unwrap().plot;
            unit(&s.rules, &mut s.game, 1, "warrior", at);
        }
        let c = command(a, b, AttackMode::Melee);
        assert!(
            !attacks(&s).iter().any(|(_, offered)| offered == &c),
            "{kind}"
        );
        assert!(s.validate(PlayerId(0), &c).is_err());
    }
    // Custom definitions with a military strength/mode still cannot initiate
    // ordinary combat from Support, Civilian or Religious classes.
    for class in [
        UnitClass::Support,
        UnitClass::Civilian,
        UnitClass::Religious,
    ] {
        let (mut s, a, b) = arena("warrior", 1);
        Arc::make_mut(&mut s.rules)
            .units
            .get_mut("warrior")
            .unwrap()
            .class = class;
        let c = command(a, b, AttackMode::Melee);
        assert!(!attacks(&s).iter().any(|(_, offered)| offered == &c));
        assert!(s.validate(PlayerId(0), &c).is_err());
    }
}
#[test]
fn hidden_changes_do_not_change_actor_attack_facts_or_consume_rng() {
    let (mut s, _, b) = arena("archer", 2);
    let hidden = s
        .game
        .board
        .ids()
        .find(|&p| s.game.board.distance(PlotId(0), p).is_some_and(|n| n > 5))
        .unwrap();
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&hidden);
    let before_rng = s.game.rng.clone();
    let before = attacks(&s);
    s.game.board.get_mut(hidden).unwrap().terrain = Terrain::Mountain;
    s.game
        .units
        .get_mut(b)
        .unwrap()
        .promotions
        .insert("tortoise".into());
    s.game.units.get_mut(b).unwrap().movement = c6_sim::MovementPoints::ZERO;
    let after = attacks(&s);
    assert_eq!(before, after);
    assert_eq!(before_rng, s.game.rng);
}

#[test]
fn stale_ranged_sight_stays_unconfirmed_and_hidden_obstructions_do_not_filter_it() {
    let (mut s, a, b) = arena("archer", 2);
    let from = s.game.units.get(a).unwrap().plot;
    let to = s.game.units.get(b).unwrap().plot;
    s.game.players.get_mut(PlayerId(0)).unwrap().visible = [from, to].into();
    let c = command(a, b, AttackMode::Ranged);
    let before = attacks(&s);
    assert!(before.iter().any(|(availability, offered)| {
        offered == &c && matches!(availability, Availability::Unconfirmed { .. })
    }));
    assert!(s.validate(PlayerId(0), &c).is_err());
    for mid in s.game.board.neighbors(from) {
        if s.game.board.distance(mid, to) == Some(1) {
            s.game.board.get_mut(mid).unwrap().terrain = Terrain::Mountain;
        }
    }
    assert_eq!(before, attacks(&s));
}

#[test]
fn robot_bridge_arrival_matches_authoritative_nonembarking_surface() {
    let (mut s, a, b) = arena("giant_death_robot", 1);
    let center = PlotId(s.game.board.width * 3 + 3);
    let from = s
        .game
        .board
        .id_at(s.game.board.hex(center).unwrap().neighbor(1))
        .unwrap();
    s.game.units.get_mut(a).unwrap().plot = from;
    s.game.units.get_mut(b).unwrap().plot = center;
    let city = s.game.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(5),
        ..Default::default()
    });
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .cities
        .push(city);
    let kind = "golden_gate_bridge".to_string();
    s.game.world.wonders.insert(kind.clone(), city);
    s.game.world.wonder_sites.insert(
        center,
        WonderSite {
            city,
            kind: kind.clone(),
            layout: WonderLayout::Bridge { axis: 0 },
            status: c6_sim::production::ConstructionStatus::Complete,
            admitted_feature: None,
        },
    );
    s.game.board.get_mut(center).unwrap().terrain = Terrain::Coast;
    s.game.board.get_mut(center).unwrap().wonder = Some(kind);
    for (_, player) in s.game.players.iter_mut() {
        player
            .known_plots
            .insert(center, s.game.board.get(center).unwrap().clone());
    }
    assert!(c6_sim::bridges::deck(&s.rules, &s.game, center));
    assert!(!c6_sim::bridges::land_edge(&s.rules, &s.game, from, center));
    let c = command(a, b, AttackMode::Melee);
    assert!(attacks(&s).iter().any(|(availability, offered)| {
        offered == &c && !matches!(availability, Availability::Unconfirmed { .. })
    }));
    s.validate(PlayerId(0), &c).unwrap();
    s.execute(PlayerId(0), c).unwrap();
}

#[test]
fn exhausted_friendly_and_distant_targets_are_rejected_without_state_changes() {
    for case in ["exhausted", "friendly", "distant", "zero_strength"] {
        let (mut s, a, b) = arena("archer", 2);
        match case {
            "exhausted" => s.game.units.get_mut(a).unwrap().attacks_remaining = 0,
            "friendly" => {
                s.game
                    .diplomacy
                    .relation_mut(PlayerId(0), PlayerId(1))
                    .at_war = false
            }
            "distant" => {
                let from = s.game.units.get(a).unwrap().plot;
                let far = s
                    .game
                    .board
                    .ids()
                    .find(|&p| s.game.board.distance(from, p) == Some(4))
                    .unwrap();
                s.game.units.get_mut(b).unwrap().plot = far;
            }
            "zero_strength" => {
                Arc::make_mut(&mut s.rules)
                    .units
                    .get_mut("archer")
                    .unwrap()
                    .ranged = 0
            }
            _ => unreachable!(),
        }
        let before = serde_json::to_vec(&s.game).unwrap();
        let c = command(a, b, AttackMode::Ranged);
        assert!(
            !attacks(&s).iter().any(|(_, offered)| offered == &c),
            "{case}"
        );
        assert!(s.validate(PlayerId(0), &c).is_err(), "{case}");
        assert_eq!(before, serde_json::to_vec(&s.game).unwrap(), "{case}");
    }
}

#[test]
fn sparse_melee_observations_keep_unknown_entry_conditional() {
    let (mut s, a, b) = arena("warrior", 1);
    let target = s.game.units.get(b).unwrap().plot;
    let c = command(a, b, AttackMode::Melee);
    let complete = visibility::observe_with_rules(&s.rules, &s.game, PlayerId(0)).unwrap();
    let offered = |o: &visibility::Observation| {
        tactics::action_options(&s.rules, o)
            .into_iter()
            .find_map(|f| {
                if let ActionFamily::Attack(options) = f.choices
                    && options.attacker == a
                    && options.mode == AttackMode::Melee
                    && options.targets.contains(&AttackTarget::Unit(b))
                {
                    Some(f.availability)
                } else {
                    None
                }
            })
    };
    for missing in ["tile", "capabilities", "both"] {
        let mut sparse = complete.clone();
        if missing != "capabilities" {
            sparse.known_tiles.remove(&target);
        }
        if missing != "tile" {
            sparse.unit_movement.remove(&a);
        }
        assert!(
            matches!(offered(&sparse), Some(Availability::Conditional { .. })),
            "{missing}"
        );
    }
    let mut known_blocked = complete.clone();
    known_blocked.known_tiles.get_mut(&target).unwrap().terrain = Terrain::Mountain;
    assert_eq!(offered(&known_blocked), None);
    // A conditional proposal does not bypass authoritative terrain admission.
    s.validate(PlayerId(0), &c).unwrap();
    s.game.board.get_mut(target).unwrap().terrain = Terrain::Mountain;
    let before = serde_json::to_vec(&s.game).unwrap();
    assert!(s.execute(PlayerId(0), c).is_err());
    assert_eq!(before, serde_json::to_vec(&s.game).unwrap());
}

#[test]
fn dense_import_preserves_wrapped_targets_input_order_and_custom_range() {
    let (s, a, _) = arena("immortal", 1);
    let mut sparse = visibility::observe_with_rules(&s.rules, &s.game, PlayerId(0)).unwrap();
    sparse.width = 2;
    sparse.height = 8;
    sparse.wrap_x = true;
    sparse.visible = (0..15).map(PlotId).collect();
    sparse.known_tiles = (0..16)
        .map(|i| (PlotId(i), s.game.board.get(PlotId(i)).unwrap().clone()))
        .collect();
    sparse.owned_unit_stats.get_mut(&a).unwrap().range = 2;
    let enemy = |plot| visibility::UnitView {
        owner: PlayerId(1),
        kind: "warrior".into(),
        plot: PlotId(plot),
        hp: 100,
        embarked: false,
        patrolling: false,
        grounded_at_airfield: false,
        owned: None,
    };
    sparse.units.retain(|(id, _)| *id == a);
    sparse.units.extend([
        (UnitId(8), enemy(2)),
        (UnitId(3), enemy(1)),
        (UnitId(8), enemy(2)),
    ]);
    sparse.cities = [(CityId(7), PlotId(3)), (CityId(2), PlotId(0))]
        .into_iter()
        .map(|(id, plot)| {
            (
                id,
                visibility::CityView {
                    owner: PlayerId(1),
                    founder: PlayerId(1),
                    name: String::new(),
                    plot,
                    population: 1,
                    hp: 100,
                    walls: 0,
                    capital: false,
                    protected_capital: false,
                    owned: None,
                },
            )
        })
        .collect();
    sparse.domains.tactics.as_mut().unwrap().fortified_sites =
        [(DistrictId(9), PlotId(0)), (DistrictId(4), PlotId(3))]
            .into_iter()
            .map(|(id, plot)| {
                (
                    id,
                    c6_sim::fortifications::FortifiedSiteView {
                        city: CityId(7),
                        owner: PlayerId(1),
                        plot,
                        inner_hp: 100,
                        capacity: 0,
                        remaining: 0,
                        completed: true,
                        owned: None,
                    },
                )
            })
            .collect();

    let mut dense = sparse.clone();
    let distant = (20..80).rev().map(UnitId).collect::<Vec<_>>();
    dense
        .units
        .extend(distant.iter().map(|&id| (id, enemy(14))));
    dense
        .units
        .extend([(UnitId(80), enemy(15)), (UnitId(81), enemy(16))]);

    let expected = observed_attacks(&s.rules, &sparse);
    assert_eq!(observed_attacks(&s.rules, &dense), expected);
    let melee = expected
        .iter()
        .filter_map(|(_, command)| match command {
            Command::Attack {
                mode: AttackMode::Melee,
                target,
                ..
            } => Some(*target),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        melee,
        [
            AttackTarget::Unit(UnitId(8)),
            AttackTarget::Unit(UnitId(3)),
            AttackTarget::Unit(UnitId(8)),
            AttackTarget::City(CityId(7)),
            AttackTarget::City(CityId(2)),
            AttackTarget::District(DistrictId(4)),
            AttackTarget::District(DistrictId(9)),
        ]
    );

    let mut unclear = dense.clone();
    unclear.visible.remove(&PlotId(2));
    unclear.visible.remove(&PlotId(3));
    unclear.units.push((UnitId(82), enemy(4)));
    assert!(
        observed_attacks(&s.rules, &unclear)
            .iter()
            .any(|(availability, offered)| {
                matches!(availability, Availability::Unconfirmed { .. })
                    && offered == &command(a, UnitId(82), AttackMode::Ranged)
            })
    );

    dense.owned_unit_stats.get_mut(&a).unwrap().range = u32::MAX;
    let ranged = observed_attacks(&s.rules, &dense)
        .into_iter()
        .filter_map(|(_, command)| match command {
            Command::Attack {
                mode: AttackMode::Ranged,
                target: AttackTarget::Unit(id),
                ..
            } => Some(id),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        ranged,
        [vec![UnitId(8), UnitId(3), UnitId(8)], distant].concat()
    );
}
