//! Public-documentation simulator profile, without original-engine comparison.
use c6_sim::research::membership::TechnologyId;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;

use c6_sim::model::DistrictKind;
use c6_sim::tactics::PromotionId;
use c6_sim::{
    Command, MovementPoints as Mp, Simulator, cliffs,
    engine::{AttackMode, AttackTarget, MovementResult},
    hex::Board,
    ids::*,
    model::*,
    production::ConstructionStatus,
    query::{self, movement::Affordability},
    rules::{Domain, Ruleset},
    setup::{GameConfig, new_game},
    tactics, visibility,
};
const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const LAND: PlotId = PlotId(0);
const SEA: PlotId = PlotId(1);
fn fixture() -> Simulator {
    let rules = Ruleset::stock();
    let mut g = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.units = Default::default();
    g.systems.geography = Default::default();
    g.board = Board::new(
        g.board.width,
        g.board.height,
        g.board.wrap_x,
        Plot::default(),
    );
    g.board.get_mut(LAND).unwrap().hills = true;
    g.board.get_mut(SEA).unwrap().terrain = Terrain::Coast;
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.known_plots.clear();
        p.known_cliff_edges.clear();
        p.visible.clear();
        p.discovered.clear();
        p.technologies.insert(TechnologyId::Shipbuilding);
        p.technologies.insert(TechnologyId::Cartography);
    }
    Simulator::new(rules.into(), g).unwrap()
}
fn unit(s: &mut Simulator, owner: PlayerId, kind: UnitKind, at: PlotId) -> UnitId {
    let embarked = s.rules.units[kind].domain == Domain::Land
        && s.game.board.get(at).is_some_and(query::is_water);
    let id = s.game.units.insert(Unit {
        owner,
        kind,
        plot: at,
        hp: 100,
        movement: Mp::from_whole(8),
        movement_start: Some(Mp::from_whole(8)),
        embarked,
        charges: 3,
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn reveal(s: &mut Simulator) {
    visibility::refresh_visibility(&s.rules, &mut s.game);
}
fn order(u: UnitId, to: PlotId) -> Command {
    Command::MoveUnit { unit: u, to }
}
fn has(s: &Simulator, c: &Command) -> bool {
    s.player_view().unwrap().allows(c).unwrap()
}
fn tactical(c: tactics::Command) -> Command {
    Command::System(c6_sim::systems::SystemCommand::Tactics(c))
}
fn war(s: &mut Simulator) {
    s.game.diplomacy.relation_mut(A, B).at_war = true;
}

#[test]
fn edge_geometry_is_canonical_symmetric_and_rejects_invalid_additions() {
    let mut s = fixture();
    assert!(s.game.board.set_cliff(SEA, LAND, true));
    assert_eq!(
        s.game.board.cliff_edges.iter().copied().collect::<Vec<_>>(),
        vec![(LAND, SEA)]
    );
    assert!(s.game.board.has_cliff(LAND, SEA));
    assert!(!s.game.board.set_cliff(LAND, LAND, true));
    assert!(!s.game.board.set_cliff(LAND, PlotId(u32::MAX), true));
    assert!(!s.game.board.set_cliff(LAND, PlotId(2), true));
    assert!(!s.game.board.set_cliff(SEA, PlotId(2), true));
    let before = serde_json::to_value(&s.game.board).unwrap();
    assert!(!s.game.board.set_cliff(LAND, PlotId(2), false));
    assert_eq!(serde_json::to_value(&s.game.board).unwrap(), before);
    assert!(s.game.board.set_cliff(SEA, LAND, false));
    assert!(!s.game.board.has_cliff(LAND, SEA));
    let mut tiny = Board::new(2, 1, true, Plot::default());
    tiny.get_mut(LAND).unwrap().hills = true;
    tiny.get_mut(SEA).unwrap().terrain = Terrain::Coast;
    assert!(tiny.set_cliff(LAND, SEA, true));
    assert_eq!(tiny.cliff_edges.len(), 1);
}

#[test]
fn physical_shoreline_roundtrips_with_ocean_and_live_flat_land() {
    let mut s = fixture();
    s.game.board.get_mut(SEA).unwrap().terrain = Terrain::Ocean;
    assert!(!s.game.board.set_cliff(LAND, SEA, true));
    s.game.board.get_mut(SEA).unwrap().terrain = Terrain::Coast;
    s.game.board.get_mut(LAND).unwrap().hills = false;
    assert!(!s.game.board.set_cliff(LAND, SEA, true));

    s.game.board.get_mut(SEA).unwrap().terrain = Terrain::Ocean;
    s.game.board.cliff_edges.insert((LAND, SEA));
    cliffs::reconcile(&mut s.game.board);
    let json = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    assert!(restored.game.board.has_cliff(LAND, SEA));
    restored.game.board.get_mut(LAND).unwrap().terrain = Terrain::Coast;
    cliffs::reconcile(&mut restored.game.board);
    assert!(!restored.game.board.has_cliff(LAND, SEA));
}

#[test]
fn ordinary_units_cannot_embark_or_disembark_cliffs_even_with_free_landing() {
    for kind in [UnitKind::Warrior, UnitKind::Builder, UnitKind::Redcoat] {
        for (from, to) in [(LAND, SEA), (SEA, LAND)] {
            let mut s = fixture();
            let u = unit(&mut s, A, kind, from);
            s.game.board.set_cliff(LAND, SEA, true);
            reveal(&mut s);
            let before = s.snapshot_json().unwrap();
            assert!(
                !query::can_enter(&s.rules, &s.game, u, to),
                "{kind} {from:?}"
            );
            assert!(query::movement_cost(&s.rules, &s.game, u, to).is_err());
            assert!(!has(&s, &order(u, to)));
            assert!(s.execute(A, order(u, to)).is_err());
            assert_eq!(s.snapshot_json().unwrap(), before);
        }
    }
}

#[test]
fn personal_commando_scales_both_directions_and_preserves_ordinary_cost_rng_and_terrain() {
    for (from, to) in [(LAND, SEA), (SEA, LAND)] {
        let mut s = fixture();
        let u = unit(&mut s, A, UnitKind::Warrior, from);
        s.game
            .units
            .get_mut(u)
            .unwrap()
            .promotions
            .extend([PromotionId::Battlecry, PromotionId::Commando]);
        s.game.board.get_mut(LAND).unwrap().feature = Some(Feature::Woods);
        s.game.board.get_mut(LAND).unwrap().road = c6_sim::RouteTier::Railroad;
        s.game.board.set_cliff(LAND, SEA, true);
        reveal(&mut s);
        assert!(has(&s, &order(u, to)));
        assert_eq!(
            query::movement_cost(&s.rules, &s.game, u, to).unwrap(),
            Mp::from_whole(if to == LAND { 5 } else { 3 })
        );
        let rng = s.game.rng.clone();
        let terrain = serde_json::to_value(&s.game.board).unwrap();
        s.execute(A, order(u, to)).unwrap();
        assert_eq!(s.game.rng, rng);
        assert_eq!(serde_json::to_value(&s.game.board).unwrap(), terrain);
        assert_eq!(s.game.units.get(u).unwrap().embarked, to == SEA);
    }
    let mut s = fixture();
    let builder = unit(&mut s, A, UnitKind::Builder, SEA);
    s.game
        .units
        .get_mut(builder)
        .unwrap()
        .promotions
        .insert_id(PromotionId::Commando);
    s.game.board.set_cliff(LAND, SEA, true);
    assert!(cliffs::blocked(&s.rules, &s.game, builder, LAND));
}

#[test]
fn escort_cannot_inherit_commandos_cliff_capability() {
    for from in [LAND, SEA] {
        let to = if from == LAND { SEA } else { LAND };
        let mut s = fixture();
        let guard = unit(&mut s, A, UnitKind::Warrior, from);
        let civilian = unit(&mut s, A, UnitKind::Builder, from);
        s.game
            .units
            .get_mut(guard)
            .unwrap()
            .promotions
            .extend([PromotionId::Battlecry, PromotionId::Commando]);
        reveal(&mut s);
        s.execute(
            A,
            tactical(tactics::Command::LinkEscort {
                military: guard,
                civilian,
            }),
        )
        .unwrap();
        s.game.board.set_cliff(LAND, SEA, true);
        reveal(&mut s);
        assert!(!has(&s, &order(guard, to)));
        assert!(!has(&s, &order(civilian, to)));
        assert!(s.execute(A, order(guard, to)).is_err());
        s.execute(A, tactical(tactics::Command::UnlinkEscort { unit: guard }))
            .unwrap();
        s.execute(A, order(guard, to)).unwrap();
        assert_eq!(s.game.units.get(civilian).unwrap().plot, from);
    }
}

#[test]
fn hidden_edge_does_not_change_movement_choices_and_stops_without_rng() {
    let mut s = fixture();
    let u = unit(&mut s, A, UnitKind::Warrior, SEA);
    reveal(&mut s);
    s.game.players.get_mut(A).unwrap().visible.remove(&LAND);
    assert_eq!(
        s.game
            .players
            .get(A)
            .unwrap()
            .known_cliff_edges
            .get(&(LAND, SEA)),
        Some(&false)
    );
    let order = order(u, LAND);
    let view = s.player_view().unwrap();
    assert!(!view.is_visible(LAND));
    assert!(view.allows(&order).unwrap());
    assert_eq!(
        view.move_unit_affordability(u, LAND),
        Affordability::Unresolved
    );

    s.game.board.set_cliff(LAND, SEA, true);
    let view = s.player_view().unwrap();
    assert!(view.allows(&order).unwrap());
    assert_eq!(
        view.move_unit_affordability(u, LAND),
        Affordability::Unresolved
    );
    let rng = s.game.rng.clone();
    let result = s.execute(A, order).unwrap().movement.unwrap();
    assert_eq!(result.result, MovementResult::Stopped);
    assert_eq!(s.game.units.get(u).unwrap().plot, SEA);
    assert_eq!(s.game.rng, rng);
}

#[test]
fn knowledge_tracks_unknown_positive_and_negative_edges_and_roundtrips() {
    let mut s = fixture();
    let u = unit(&mut s, A, UnitKind::Warrior, SEA);
    assert!(
        !s.game
            .players
            .get(A)
            .unwrap()
            .known_cliff_edges
            .contains_key(&(LAND, SEA))
    );
    s.game.board.set_cliff(LAND, SEA, true);
    reveal(&mut s);
    assert_eq!(
        s.game
            .players
            .get(A)
            .unwrap()
            .known_cliff_edges
            .get(&(LAND, SEA)),
        Some(&true)
    );
    s.game.players.get_mut(A).unwrap().visible.remove(&LAND);
    s.game.board.set_cliff(LAND, SEA, false);
    let view = s.player_view().unwrap();
    assert!(!view.is_visible(LAND));
    assert!(!view.allows(&order(u, LAND)).unwrap());
    let json = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    assert_eq!(
        restored.game.players.get(A).unwrap().known_cliff_edges,
        s.game.players.get(A).unwrap().known_cliff_edges
    );
    reveal(&mut restored);
    assert_eq!(
        restored
            .game
            .players
            .get(A)
            .unwrap()
            .known_cliff_edges
            .get(&(LAND, SEA)),
        Some(&false)
    );
    let mut bad = restored.game.clone();
    bad.board.cliff_edges.insert((SEA, LAND));
    assert!(Simulator::new(restored.rules.clone(), bad).is_err());
    let mut bad = restored.game.clone();
    bad.board.cliff_edges.insert((LAND, SEA));
    bad.board.get_mut(SEA).unwrap().terrain = Terrain::Grassland;
    assert!(Simulator::new(restored.rules.clone(), bad).is_err());
}

#[test]
fn land_assault_and_civilian_capture_require_actual_cliff_access() {
    for capture in [false, true] {
        let mut s = fixture();
        war(&mut s);
        let u = unit(&mut s, A, UnitKind::Warrior, SEA);
        let enemy = unit(
            &mut s,
            B,
            if capture {
                UnitKind::Builder
            } else {
                UnitKind::Warrior
            },
            LAND,
        );
        s.game.board.set_cliff(LAND, SEA, true);
        reveal(&mut s);
        let c = if capture {
            tactical(tactics::Command::CaptureCivilian {
                unit: u,
                target: enemy,
            })
        } else {
            Command::Attack {
                mode: AttackMode::Melee,
                attacker: u,
                target: AttackTarget::Unit(enemy),
            }
        };
        assert!(!has(&s, &c));
        assert!(s.execute(A, c.clone()).is_err());
        s.game
            .units
            .get_mut(u)
            .unwrap()
            .promotions
            .extend([PromotionId::Battlecry, PromotionId::Commando]);
        assert!(has(&s, &c));
        s.execute(A, c).unwrap();
        if capture {
            assert!(!s.game.units.contains(enemy));
            assert!(s.game.units.iter().any(|(_, unit)| {
                unit.owner == A && unit.kind == UnitKind::Builder && unit.plot == LAND
            }));
            assert!(!s.game.units.get(u).unwrap().embarked);
        }
    }
}

#[test]
fn naval_melee_city_attacks_and_coastal_raids_ignore_cliffs() {
    let mut s = fixture();
    war(&mut s);
    let ship = unit(&mut s, A, UnitKind::Galley, SEA);
    let city = s.game.cities.insert(City {
        owner: B,
        founder: B,
        plot: LAND,
        hp: 200,
        population: 1,
        ..Default::default()
    });
    s.game.players.get_mut(B).unwrap().cities.push(city);
    s.game.board.get_mut(LAND).unwrap().city = Some(city);
    s.game.board.get_mut(LAND).unwrap().owner = Some(B);
    s.game.board.set_cliff(LAND, SEA, true);
    reveal(&mut s);
    let c = Command::Attack {
        mode: AttackMode::Melee,
        attacker: ship,
        target: AttackTarget::City(city),
    };
    assert!(has(&s, &c));
    s.validate(A, &c).unwrap();
    s.execute(A, c).unwrap();
    let mut s = fixture();
    war(&mut s);
    let ship = unit(&mut s, A, UnitKind::Privateer, SEA);
    let civilian = unit(&mut s, B, UnitKind::Builder, LAND);
    s.game.board.set_cliff(LAND, SEA, true);
    reveal(&mut s);
    let c = tactical(tactics::Command::CoastalRaid {
        unit: ship,
        plot: LAND,
        target: tactics::PillageTarget::Civilian(civilian),
    });
    assert!(has(&s, &c));
    s.execute(A, c).unwrap();
    assert!(!s.game.units.contains(civilian));
    assert!(s.game.units.iter().any(|(_, unit)| {
        unit.owner == A && unit.kind == UnitKind::Builder && unit.plot == LAND
    }));
    assert_eq!(s.game.units.get(ship).unwrap().plot, SEA);
}

#[test]
fn own_operational_harbor_bypasses_but_enemy_pillaged_and_removed_harbors_do_not() {
    let mut s = fixture();
    let u = unit(&mut s, A, UnitKind::Warrior, LAND);
    let city = s.game.cities.insert(City {
        owner: A,
        founder: A,
        plot: PlotId(20),
        hp: 200,
        population: 1,
        ..Default::default()
    });
    let district = s.game.districts.insert(District {
        city,
        kind: DistrictKind::Harbor,
        plot: SEA,
        construction: ConstructionStatus::Complete,
        ..Default::default()
    });
    s.game.board.get_mut(SEA).unwrap().district = Some(district);
    s.game.board.get_mut(SEA).unwrap().owner = Some(A);
    s.game.board.set_cliff(LAND, SEA, true);
    reveal(&mut s);
    assert!(!cliffs::blocked(&s.rules, &s.game, u, SEA));
    assert!(has(&s, &order(u, SEA)));
    for owner in [A, B] {
        s.game.board.get_mut(SEA).unwrap().owner = Some(owner);
        s.game.districts.get_mut(district).unwrap().pillaged = owner == A;
        assert!(cliffs::blocked(&s.rules, &s.game, u, SEA));
    }
    s.game.board.get_mut(SEA).unwrap().district = None;
    assert!(cliffs::blocked(&s.rules, &s.game, u, SEA));
    assert!(s.game.board.has_cliff(LAND, SEA));
}

#[test]
fn flooding_removes_impossible_edges_and_preserves_fog_memory_until_seen() {
    let mut s = fixture();
    let _u = unit(&mut s, A, UnitKind::Warrior, SEA);
    s.game.board.set_cliff(LAND, SEA, true);
    reveal(&mut s);
    s.game
        .systems
        .environment
        .hazards
        .entry(LAND)
        .or_default()
        .lowland = Some(0);
    vegetation_fixture::advance_climate_to(&s.rules, &mut s.game, 7);
    assert_eq!(s.game.board.get(LAND).unwrap().terrain, Terrain::Coast);
    assert!(!s.game.board.has_cliff(LAND, SEA));
    assert_eq!(
        s.game
            .players
            .get(A)
            .unwrap()
            .known_cliff_edges
            .get(&(LAND, SEA)),
        Some(&true)
    );
    reveal(&mut s);
    assert_eq!(
        s.game
            .players
            .get(A)
            .unwrap()
            .known_cliff_edges
            .get(&(LAND, SEA)),
        Some(&false)
    );
}

#[test]
fn generated_cliffs_are_seeded_valid_and_leave_each_land_component_a_landing() {
    let r = Ruleset::stock();
    let mut total = 0;
    for seed in 0..12 {
        let config = GameConfig {
            seed,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        };
        let a = new_game(&r, config.clone()).unwrap();
        let b = new_game(&r, config).unwrap();
        assert_eq!(a.board.cliff_edges, b.board.cliff_edges);
        assert_eq!(a.rng, b.rng);
        total += a.board.cliff_edges.len();
        for &(x, y) in &a.board.cliff_edges {
            assert!(x < y && cliffs::eligible(&a.board, x, y));
        }
        let mut unseen: std::collections::BTreeSet<_> = a
            .board
            .ids()
            .filter(|&p| query::is_passable_land(a.board.get(p).unwrap()))
            .collect();
        while let Some(start) = unseen.pop_first() {
            let mut queue = std::collections::VecDeque::from([start]);
            let mut shoreline = vec![];
            while let Some(p) = queue.pop_front() {
                for n in a.board.neighbors(p) {
                    if a.board.get(n).unwrap().terrain == Terrain::Coast {
                        shoreline.push((p, n));
                    }
                    if unseen.remove(&n) {
                        queue.push_back(n);
                    }
                }
            }
            assert!(
                shoreline.is_empty() || shoreline.iter().any(|&(p, n)| !a.board.has_cliff(p, n))
            );
        }
    }
    assert!(total > 0);
}
