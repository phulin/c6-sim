//! End-to-end command regressions for the simulator's shared military defeat policy.
use c6_sim::{
    air,
    civilization::Ability,
    content::stock_ruleset,
    engine::{AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    tactics,
    yields::Yields,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game) {
    let mut r = stock_ruleset();
    air::install_rules(&mut r);
    for civ in r.civilizations.values_mut() {
        civ.abilities = vec![Ability::KillYields {
            per_strength: Yields {
                gold: 10000,
                ..Yields::ZERO
            },
        }];
    }
    for leader in r.leaders.values_mut() {
        leader.abilities.clear();
    }
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.units = Default::default();
    g.cities = Default::default();
    g.districts = Default::default();
    g.systems.air = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.cities.clear();
        p.visible
            .extend((0..g.board.plots.len()).map(|n| PlotId(n as u32)));
    }
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut g.board.plots {
        *p = Plot {
            terrain: Terrain::Coast,
            ..Default::default()
        };
    }
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    (r, g)
}
fn unit(g: &mut Game, owner: u32, kind: &str, plot: PlotId, hp: i32) -> UnitId {
    let id = g.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot,
        hp,
        movement: c6_sim::MovementPoints::from_whole(10),
        attacks_remaining: 1,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(owner)).unwrap().units.push(id);
    id
}
fn attack(s: &mut Simulator, a: UnitId, b: UnitId) {
    s.execute(
        PlayerId(0),
        Command::Attack {
            mode: s.rules.units[s.game.units.get(a).unwrap().kind.as_str()].attack_modes[0],
            attacker: a,
            target: AttackTarget::Unit(b),
        },
    )
    .unwrap();
}
fn scenario(defense: i32, seed: u64) -> (Simulator, UnitId, UnitId) {
    let (mut r, mut g) = fixture();
    r.units.get_mut("galley").unwrap().melee = defense;
    g.rng.gameplay = c6_sim::rng::Rng::new(seed);
    let to = g.board.neighbors(PlotId(0))[0];
    let a = unit(&mut g, 0, "sea_dog", PlotId(0), 100);
    let b = unit(&mut g, 1, "galley", to, 1);
    (
        Simulator {
            rules: Arc::new(r),
            game: g,
        },
        a,
        b,
    )
}
fn prizes(s: &Simulator, a: UnitId) -> Vec<(UnitId, &Unit)> {
    s.game
        .units
        .iter()
        .filter(|(id, u)| u.owner == PlayerId(0) && *id != a)
        .collect()
}
#[test]
fn seeded_success_failure_and_endpoint_draw_contract() {
    let mut outcomes = [false; 2];
    for seed in 0..20 {
        let (mut s, a, b) = scenario(55, seed);
        let before = s.game.rng.clone();
        let mut expected = before.clone();
        expected.gameplay.below(12);
        let capture = expected.gameplay.below(100).unwrap() < 50;
        attack(&mut s, a, b);
        assert_eq!(prizes(&s, a).len(), usize::from(capture));
        assert_eq!(s.game.rng, expected);
        assert!(!s.game.units.contains(b));
        assert!(!s.game.players.get(PlayerId(1)).unwrap().units.contains(&b));
        outcomes[usize::from(capture)] = true;
    }
    assert!(outcomes.into_iter().all(|x| x));
    for (defense, capture) in [(35, true), (75, false), (100, false)] {
        let (mut s, a, b) = scenario(defense, 1);
        let mut expected = s.game.rng.clone();
        expected.gameplay.below(12);
        attack(&mut s, a, b);
        assert_eq!(prizes(&s, a).len(), usize::from(capture));
        assert_eq!(s.game.rng, expected);
    }
}
#[test]
fn capability_transfer_formation_fresh_identity_and_rewards() {
    let (s, a, b) = scenario(20, 1);
    let mut r = (*s.rules).clone();
    let mut g = s.game;
    let reserve = unit(&mut g, 0, "galley", PlotId(100), 100);
    let custom = r.units["sea_dog"].clone();
    r.units.insert("custom_raider".into(), custom);
    g.units.get_mut(a).unwrap().kind = "custom_raider".into();
    g.units
        .get_mut(b)
        .unwrap()
        .promotions
        .insert("embolon".into());
    g.units.get_mut(b).unwrap().experience = 80;
    g.units.get_mut(b).unwrap().training_movement_bonus = 2;
    tactics::grant_formation(&r, &mut g, b, tactics::Formation::ArmyOrArmada).unwrap();
    c6_sim::engine::transfer_unit(&r, &mut g, a, PlayerId(1)).unwrap();
    c6_sim::engine::transfer_unit(&r, &mut g, a, PlayerId(0)).unwrap();
    g.units.get_mut(a).unwrap().movement = c6_sim::MovementPoints::from_whole(4);
    g.units.get_mut(a).unwrap().attacks_remaining = 1;
    let before = g.players.get(PlayerId(0)).unwrap().gold.cents();
    let plot = g.units.get(b).unwrap().plot;
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    attack(&mut s, a, b);
    let captured: Vec<_> = prizes(&s, a)
        .into_iter()
        .filter(|&(id, _)| id != reserve)
        .collect();
    assert_eq!(captured.len(), 1);
    let (id, u) = captured[0];
    assert_ne!(id, b);
    assert_eq!(u.plot, plot);
    assert_eq!(u.hp, 50);
    assert!(u.movement.is_empty());
    assert_eq!(u.attacks_remaining, 0);
    assert_eq!(u.experience, 0);
    assert!(u.promotions.is_empty());
    assert_eq!(u.training_movement_bonus, 0);
    assert_eq!(tactics::formation(&s.game, id), 3);
    assert!(!s.game.systems.tactics.units.contains_key(&b));
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().gold.cents(),
        before + 2000
    );
    assert_eq!(s.game.units.get(a).unwrap().plot, PlotId(0));
}
#[test]
fn ineligible_kills_do_not_draw_prize_rng() {
    for mode in 0..6 {
        let (s, a, b) = scenario(20, 1);
        let mut r = (*s.rules).clone();
        let mut g = s.game;
        match mode {
            0 => g.players.get_mut(PlayerId(1)).unwrap().kind = PlayerKind::Barbarian,
            1 => g.players.get_mut(PlayerId(1)).unwrap().kind = PlayerKind::CityState,
            2 => r.units.get_mut("sea_dog").unwrap().naval_prize_capture = false,
            3 => {
                g.units.get_mut(b).unwrap().kind = "warrior".into();
                g.units.get_mut(b).unwrap().embarked = true;
            }
            4 => {
                let far = g
                    .board
                    .plots
                    .iter()
                    .enumerate()
                    .find(|(n, _)| g.board.distance(PlotId(0), PlotId(*n as u32)) == Some(2))
                    .unwrap()
                    .0;
                g.units.get_mut(b).unwrap().plot = PlotId(far as u32);
            }
            _ => {
                r.units.get_mut("sea_dog").unwrap().ranged = 0;
                r.units.get_mut("sea_dog").unwrap().attack_modes =
                    vec![c6_sim::engine::AttackMode::Melee];
                g.units.get_mut(a).unwrap().hp = 1;
            }
        }
        c6_sim::visibility::refresh_visibility(&r, &mut g);
        let mut expected = g.rng.clone();
        expected.gameplay.below(12);
        if mode == 5 {
            expected.gameplay.below(12);
        }
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        attack(&mut s, a, b);
        assert_eq!(prizes(&s, a).len(), 0, "mode {mode}");
        assert_eq!(s.game.rng, expected, "mode {mode}");
    }
}
#[test]
fn defending_sea_dog_never_captures() {
    let (s, a, b) = scenario(20, 1);
    let mut r = (*s.rules).clone();
    let mut g = s.game;
    g.units.get_mut(a).unwrap().kind = "galley".into();
    g.units.get_mut(a).unwrap().hp = 1;
    g.units.get_mut(b).unwrap().kind = "sea_dog".into();
    g.units.get_mut(b).unwrap().hp = 100;
    r.units.get_mut("galley").unwrap().melee = 20;
    let mut expected = g.rng.clone();
    expected.gameplay.below(12);
    expected.gameplay.below(12);
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    attack(&mut s, a, b);
    assert!(!s.game.units.contains(a));
    assert_eq!(s.game.units.len(), 1);
    assert_eq!(s.game.rng, expected);
}
#[test]
fn snapshot_and_queries_preserve_next_capture() {
    let (mut s, a, b) = scenario(55, 8);
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let saved = serde_json::to_string(&s.game).unwrap();
    let _ = s.player_view().unwrap().attack_options(a);
    assert_eq!(serde_json::to_string(&s.game).unwrap(), saved);
    let mut resumed = Simulator {
        rules: s.rules.clone(),
        game: serde_json::from_str(&saved).unwrap(),
    };
    attack(&mut s, a, b);
    attack(&mut resumed, a, b);
    assert_eq!(
        serde_json::to_string(&s.game).unwrap(),
        serde_json::to_string(&resumed.game).unwrap()
    );
}

#[test]
fn formation_probability_ignores_promotions_and_wounded_strength() {
    let (s, a, b) = scenario(55, 4);
    let r = (*s.rules).clone();
    let mut g = s.game;
    tactics::grant_formation(&r, &mut g, a, tactics::Formation::ArmyOrArmada).unwrap();
    tactics::grant_formation(&r, &mut g, b, tactics::Formation::CorpsOrFleet).unwrap();
    g.units.get_mut(a).unwrap().hp = 20;
    g.units
        .get_mut(a)
        .unwrap()
        .promotions
        .insert("bombardment".into());
    let mut expected = g.rng.clone();
    expected.gameplay.below(12);
    let capture = expected.gameplay.below(100).unwrap() < 67;
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    attack(&mut s, a, b);
    assert_eq!(prizes(&s, a).len(), usize::from(capture));
    assert_eq!(s.game.rng, expected);
}

#[test]
fn captured_carrier_loses_original_aircraft_and_detaches_escort() {
    let (s, a, b) = scenario(20, 1);
    let mut r = (*s.rules).clone();
    let mut g = s.game;
    r.units.get_mut("aircraft_carrier").unwrap().melee = 20;
    g.units.get_mut(b).unwrap().kind = "aircraft_carrier".into();
    let plot = g.units.get(b).unwrap().plot;
    let cargo = unit(&mut g, 1, "fighter", plot, 100);
    g.systems.air.aircraft.insert(
        cargo,
        air::Aircraft {
            base: air::Base::Carrier(b),
            patrol: None,
        },
    );
    let companion = unit(&mut g, 1, "builder", plot, 100);
    g.units.get_mut(companion).unwrap().embarked = true;
    g.systems.tactics.units.entry(b).or_default().escort =
        Some(c6_sim::tactics::EscortMembership::Anchor {
            companions: vec![companion],
        });
    g.systems.tactics.units.entry(companion).or_default().escort =
        Some(c6_sim::tactics::EscortMembership::Companion { anchor: b });
    let mut s = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    attack(&mut s, a, b);
    assert_eq!(prizes(&s, a).len(), 1);
    assert!(!s.game.units.contains(cargo));
    assert!(!s.game.systems.air.aircraft.contains_key(&cargo));
    assert!(s.game.units.contains(companion));
    assert_eq!(tactics::escort(&s.game, companion), None);
    assert!(
        !s.game
            .players
            .get(PlayerId(1))
            .unwrap()
            .units
            .contains(&cargo)
    );
}

#[test]
fn free_city_prize_and_capability_serde_default() {
    let (mut s, a, b) = scenario(20, 2);
    s.game.players.get_mut(PlayerId(1)).unwrap().kind = PlayerKind::FreeCities;
    attack(&mut s, a, b);
    assert_eq!(prizes(&s, a).len(), 1);
    let mut json = serde_json::to_value(&s.rules.units["sea_dog"]).unwrap();
    json.as_object_mut().unwrap().remove("naval_prize_capture");
    let old: c6_sim::rules::UnitDef = serde_json::from_value(json).unwrap();
    assert!(!old.naval_prize_capture);
}

#[test]
fn surviving_victim_and_nonnative_naval_capability_do_not_capture() {
    for mode in 0..2 {
        let (s, a, b) = scenario(55, 3);
        let mut r = (*s.rules).clone();
        let mut g = s.game;
        if mode == 0 {
            g.units.get_mut(b).unwrap().hp = 100;
        } else {
            r.units.get_mut("sea_dog").unwrap().domain = c6_sim::rules::Domain::Land;
            let shore = g.units.get(a).unwrap().plot;
            g.board.get_mut(shore).unwrap().terrain = Terrain::Grassland;
        }
        let mut expected = g.rng.clone();
        expected.gameplay.below(12);
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        attack(&mut s, a, b);
        assert!(prizes(&s, a).is_empty());
        assert_eq!(s.game.rng, expected);
    }
}

fn military_escort(g: &mut Game, ship: UnitId) -> UnitId {
    let plot = g.units.get(ship).unwrap().plot;
    let companion = unit(g, 1, "warrior", plot, 100);
    g.units.get_mut(companion).unwrap().embarked = true;
    g.systems.tactics.units.entry(ship).or_default().escort =
        Some(c6_sim::tactics::EscortMembership::Anchor {
            companions: vec![companion],
        });
    g.systems.tactics.units.entry(companion).or_default().escort =
        Some(c6_sim::tactics::EscortMembership::Companion { anchor: ship });
    companion
}

#[test]
fn military_escort_blocks_victim_hex_and_prize_uses_first_legal_water_berth() {
    let (mut s, a, b) = scenario(20, 2);
    let victim_plot = s.game.units.get(b).unwrap().plot;
    let companion = military_escort(&mut s.game, b);
    let mut candidates = s.game.board.neighbors(victim_plot);
    candidates.retain(|p| *p != PlotId(0));
    candidates.sort();
    // A same-layer friendly ship blocks the first alternative; two later
    // alternatives remain legal. This also exercises deterministic tie breaking.
    let blocker = unit(&mut s.game, 0, "galley", candidates[0], 100);
    let expected = candidates[1];
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let before = serde_json::to_string(&s.game).unwrap();
    let _ = s.player_view().unwrap().attack_options(a);
    assert_eq!(serde_json::to_string(&s.game).unwrap(), before);
    let mut resumed = Simulator {
        rules: s.rules.clone(),
        game: serde_json::from_str(&before).unwrap(),
    };
    attack(&mut s, a, b);
    attack(&mut resumed, a, b);
    assert_eq!(
        serde_json::to_string(&s.game).unwrap(),
        serde_json::to_string(&resumed.game).unwrap()
    );
    let captured: Vec<_> = prizes(&s, a)
        .into_iter()
        .filter(|(id, _)| *id != blocker)
        .collect();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].1.plot, expected);
    assert_eq!(s.game.units.get(companion).unwrap().plot, victim_plot);
    assert_eq!(tactics::escort(&s.game, companion), None);
    assert_eq!(s.game.units.get(blocker).unwrap().plot, candidates[0]);
    assert!(
        s.game
            .units
            .iter()
            .all(|(_, u)| u.owner != PlayerId(0) || u.plot != victim_plot)
    );
}

#[test]
fn sealed_prize_ring_skips_capture_roll_and_birth_callbacks() {
    for capability in [true, false] {
        let (s, a, b) = scenario(55, 8);
        let mut r = (*s.rules).clone();
        let mut g = s.game;
        r.units.get_mut("sea_dog").unwrap().naval_prize_capture = capability;
        let victim_plot = g.units.get(b).unwrap().plot;
        let companion = military_escort(&mut g, b);
        for p in g.board.neighbors(victim_plot) {
            if p != PlotId(0) {
                g.board.get_mut(p).unwrap().terrain = Terrain::Grassland;
            }
        }
        let before = serde_json::to_value(&g.units).unwrap();
        let mut expected = g.rng.clone();
        expected.gameplay.below(12);
        let before_gold = g.players.get(PlayerId(0)).unwrap().gold.cents();
        let mut s = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        let report = s
            .execute(
                PlayerId(0),
                Command::Attack {
                    mode: s.rules.units[s.game.units.get(a).unwrap().kind.as_str()].attack_modes[0],
                    attacker: a,
                    target: AttackTarget::Unit(b),
                },
            )
            .unwrap();
        assert!(prizes(&s, a).is_empty());
        assert!(!s.game.units.contains(b));
        assert!(s.game.units.contains(companion));
        assert_eq!(s.game.rng, expected);
        // Monotonic stores retain exactly the original tombstoned slots: no
        // speculative births, discarded units or creation effects happened.
        assert_eq!(
            serde_json::to_value(&s.game.units).unwrap()["slots"]
                .as_array()
                .unwrap()
                .len(),
            before["slots"].as_array().unwrap().len()
        );
        assert_eq!(
            s.game.players.get(PlayerId(0)).unwrap().gold.cents(),
            before_gold + 5500
        );
        let text = format!("{report:?}");
        assert_eq!(text.contains("no legal water berth"), capability);
    }
}

#[test]
fn prize_berth_rejects_land_inaccessible_ocean_and_hostile_civilian() {
    for mode in 0..3 {
        let (mut s, a, b) = scenario(20, 2);
        let victim_plot = s.game.units.get(b).unwrap().plot;
        military_escort(&mut s.game, b);
        let mut candidates = s.game.board.neighbors(victim_plot);
        candidates.retain(|p| *p != PlotId(0));
        candidates.sort();
        s.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .technologies
            .remove("cartography");
        let mut civilian = None;
        match mode {
            0 => s.game.board.get_mut(candidates[0]).unwrap().terrain = Terrain::Grassland,
            1 => s.game.board.get_mut(candidates[0]).unwrap().terrain = Terrain::Ocean,
            _ => {
                let id = unit(&mut s.game, 1, "builder", candidates[0], 100);
                s.game.units.get_mut(id).unwrap().embarked = true;
                civilian = Some(id);
            }
        }
        attack(&mut s, a, b);
        assert_eq!(prizes(&s, a)[0].1.plot, candidates[1], "mode {mode}");
        if let Some(id) = civilian {
            assert_eq!(s.game.units.get(id).unwrap().owner, PlayerId(1));
        }
    }
}

#[test]
fn hidden_blocker_does_not_change_discovered_commands_but_blocks_prize() {
    let (mut s, a, b) = scenario(20, 2);
    let victim_plot = s.game.units.get(b).unwrap().plot;
    military_escort(&mut s.game, b);
    let mut candidates = s.game.board.neighbors(victim_plot);
    candidates.retain(|p| *p != PlotId(0));
    candidates.sort();
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let hidden = unit(&mut s.game, 1, "galley", candidates[0], 100);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&candidates[0]);
    let saved = serde_json::to_string(&s.game).unwrap();
    let view = s.player_view().unwrap();
    assert!(!view.is_visible(candidates[0]));
    assert!(
        view.entity_knowledge()
            .unwrap()
            .units
            .current(hidden)
            .is_none()
    );
    let choices = view.attack_options(a);
    assert!(
        view.attack_availability(a, c6_sim::engine::AttackMode::Ranged, AttackTarget::Unit(b))
            .is_some()
    );
    let mut without = s.game.clone();
    without.units.remove(hidden);
    without
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .units
        .retain(|id| *id != hidden);
    let without = Simulator {
        rules: s.rules.clone(),
        game: without,
    };
    assert_eq!(
        serde_json::to_value(&choices).unwrap(),
        serde_json::to_value(without.player_view().unwrap().attack_options(a)).unwrap()
    );
    assert_eq!(serde_json::to_string(&s.game).unwrap(), saved);
    attack(&mut s, a, b);
    assert_eq!(prizes(&s, a)[0].1.plot, candidates[1]);
    assert_eq!(s.game.units.get(hidden).unwrap().plot, candidates[0]);
}
