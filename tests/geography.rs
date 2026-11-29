use c6_sim::tactics::PromotionId;
use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::ImprovementKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::ResearchKey;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
#[path = "support/owner_activation.rs"]
mod owner_activation;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use c6_sim::{
    Simulator,
    geography::*,
    hex::{Board, Hex},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    store::Store,
};
use std::collections::BTreeSet;
use std::sync::Arc;
fn fixture() -> (Ruleset, Game, PlayerId) {
    let r = Ruleset::stock();
    let mut g = new_game(&r, GameConfig::default()).unwrap();
    let p = g.active_player;
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    g.board = Board::new(12, 12, false, Plot::default());
    g.units = Default::default();
    g.world.camps.clear();
    g.systems.npc.villages.clear();
    g.cities = Store::default();
    g.districts = Store::default();
    g.systems.geography = State::default();
    g.systems.research_boosts = Default::default();
    g.systems.environment.historic_moments.clear();
    g.systems.environment.world_firsts.clear();
    for (_, v) in g.players.iter_mut() {
        v.units.clear();
        v.cities.clear();
        v.capital = None;
        v.visible.clear();
        v.discovered.clear();
        v.known_plots.clear();
    }
    (r, g, p)
}
fn at(g: &Game, q: i32, r: i32) -> PlotId {
    g.board.id_at(Hex { q, r }).unwrap()
}
fn tiles(g: &Game, k: NaturalWonder) -> BTreeSet<PlotId> {
    definition(k)
        .shape
        .offsets()
        .iter()
        .map(|(q, r)| at(g, 3 + q, 3 + r))
        .collect()
}
fn put(g: &mut Game, k: NaturalWonder) -> WonderId {
    let d = definition(k);
    let ts = tiles(g, k);
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for t in &mut g.board.plots {
        t.terrain = match d.habitat {
            Habitat::Desert => Terrain::Desert,
            Habitat::Tundra => Terrain::Tundra,
            Habitat::Coast => Terrain::Coast,
            Habitat::Ocean => Terrain::Ocean,
            _ => Terrain::Grassland,
        };
    }
    if d.habitat == Habitat::CoastalLand {
        for p in &ts {
            let ns = g.board.neighbors(*p);
            for n in ns {
                if !ts.contains(&n) {
                    g.board.get_mut(n).unwrap().terrain = Terrain::Coast;
                }
            }
        }
    }
    place_wonder(g, k, ts).unwrap()
}
fn unit(g: &mut Game, p: PlayerId, kind: UnitKind, coords: (i32, i32)) -> UnitId {
    let plot = at(g, coords.0, coords.1);
    let id = g.units.insert(Unit {
        owner: p,
        kind,
        plot,
        hp: 50,
        movement: c6_sim::MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    g.players.get_mut(p).unwrap().units.push(id);
    id
}

#[test]
fn natural_wonder_occupancy_tracks_raw_edits_and_snapshot_round_trips() {
    let (_, mut game, _) = fixture();
    let first_plot = PlotId(3);
    let second_plot = PlotId(8);
    let high_id = WonderId(u32::MAX);
    let low_id = WonderId(2);
    let high_kind = NaturalWonder::FountainOfYouth;
    let low_kind = NaturalWonder::MountEverest;
    let edited_kind = NaturalWonder::ChocolateHills;

    assert_eq!(natural_wonder_at(&game, first_plot), None);
    game.systems.geography.wonders.insert(
        high_id,
        WonderInstance {
            kind: high_kind,
            tiles: [first_plot].into(),
        },
    );
    let before_lookup = serde_json::to_vec(&game).unwrap();
    assert_eq!(
        natural_wonder_at(&game, first_plot),
        Some((high_id, high_kind))
    );
    assert_eq!(serde_json::to_vec(&game).unwrap(), before_lookup);
    let snapshot = game.clone();

    game.systems.geography.wonders.insert(
        low_id,
        WonderInstance {
            kind: low_kind,
            tiles: [first_plot].into(),
        },
    );
    assert_eq!(
        natural_wonder_at(&game, first_plot),
        Some((low_id, low_kind))
    );
    assert_eq!(
        natural_wonder_at(&snapshot, first_plot),
        Some((high_id, high_kind))
    );

    let edited = game.systems.geography.wonders.get_mut(&low_id).unwrap();
    edited.kind = edited_kind;
    edited.tiles = [second_plot].into();
    let bytes = serde_json::to_vec(&game).unwrap();
    let loaded: Game = serde_json::from_slice(&bytes).unwrap();
    for state in [&game, &loaded] {
        assert_eq!(
            natural_wonder_at(state, first_plot),
            Some((high_id, high_kind))
        );
        assert_eq!(
            natural_wonder_at(state, second_plot),
            Some((low_id, edited_kind))
        );
        assert_eq!(serde_json::to_vec(state).unwrap(), bytes);
    }

    game.systems.geography.wonders.clear();
    assert_eq!(natural_wonder_at(&game, first_plot), None);
    assert_eq!(natural_wonder_at(&game, second_plot), None);
}

#[test]
fn discover_instances_once_not_tiles_and_record_foreign_continents() {
    let (r, mut g, p) = fixture();
    let id = put(&mut g, NaturalWonder::ChocolateHills);
    let scout = unit(&mut g, p, UnitKind::Scout, (2, 3));
    let home = at(&g, 2, 3);
    let foreign = at(&g, 1, 3);
    g.systems
        .geography
        .continent_names
        .insert(ContinentId(0), "Home".into());
    g.systems
        .geography
        .continent_names
        .insert(ContinentId(1), "Foreign".into());
    g.systems.geography.continents.insert(home, ContinentId(0));
    g.systems
        .geography
        .continents
        .insert(foreign, ContinentId(1));
    let mut seen = g.systems.geography.wonders[&id].tiles.clone();
    seen.extend([home, foreign]);
    g.players.get_mut(p).unwrap().visible = seen.clone().into();
    g.players.get_mut(p).unwrap().discovered = seen.into();
    let rng = g.rng.clone();
    let score = g.players.get(p).unwrap().era_score;
    refresh_discoveries(&r, &mut g);
    refresh_discoveries(&r, &mut g);
    assert_eq!(g.players.get(p).unwrap().era_score, score + 3);
    assert_eq!(g.units.get(scout).unwrap().experience, 10);
    let h = &g.systems.research_boosts.players[&p].counters;
    assert_eq!(
        h[&c6_sim::research_boosts::Historical::NaturalWonderDiscovered],
        1
    );
    assert_eq!(
        h[&c6_sim::research_boosts::Historical::ContinentDiscovered],
        1
    );
    assert_eq!(g.rng, rng);
    assert_eq!(g.systems.geography.knowledge[&p].wonders.len(), 1);
    let decoded: State =
        serde_json::from_str(&serde_json::to_string(&g.systems.geography).unwrap()).unwrap();
    assert_eq!(
        decoded.wonders[&id].tiles,
        g.systems.geography.wonders[&id].tiles
    );
}

#[test]
fn lysefjord_grants_one_next_promotion_per_ship_type() {
    use c6_sim::{MovementPoints, Simulator, engine::Command, systems::SystemCommand, tactics};
    use std::sync::Arc;

    let (rules, mut game, actor) = fixture();
    let wonder = put(&mut game, NaturalWonder::Lysefjord);
    let outside = at(&game, 1, 3);
    let adjacent = at(&game, 2, 3);
    let tile = game.board.get_mut(outside).unwrap();
    tile.terrain = Terrain::Coast;
    tile.owner = Some(actor);
    let mut ship = unit(&mut game, actor, UnitKind::Galley, (1, 3));
    // Keep the unfounded player alive while the visiting Galley is replaced.
    let reserve = at(&game, 5, 10);
    game.board.get_mut(reserve).unwrap().terrain = Terrain::Coast;
    unit(&mut game, actor, UnitKind::Galley, (5, 10));
    game.units.get_mut(ship).unwrap().experience = 15;
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.insert(TechnologyId::Cartography);
    player.gold.set_cents(100_000);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };

    let promote = |ship, promotion: PromotionId| {
        Command::System(SystemCommand::Tactics(tactics::Command::Promote {
            unit: ship,
            promotion,
        }))
    };
    let sail_to = |sim: &mut Simulator, ship, to| {
        sim.execute(actor, Command::MoveUnit { unit: ship, to })
            .unwrap();
        assert_eq!(sim.game.units.get(ship).unwrap().plot, to);
    };
    let restore_movement = |sim: &mut Simulator, ship| {
        sim.game.units.get_mut(ship).unwrap().movement = MovementPoints::from_whole(4);
    };

    sim.execute(actor, promote(ship, PromotionId::Helmsman))
        .unwrap();
    for (level, promotion) in [(1, PromotionId::Rutter), (2, PromotionId::Convoy)] {
        restore_movement(&mut sim, ship);
        assert_eq!(tactics::promotion_level(&sim.game, ship), level);
        assert!(sim.validate(actor, &promote(ship, promotion)).is_err());
        sail_to(&mut sim, ship, adjacent);
        sim.validate(actor, &promote(ship, promotion)).unwrap();
        assert_eq!(tactics::free_promotion_count(&sim.game, ship), 1);
        assert_eq!(tactics::promotion_level(&sim.game, ship), level);

        sail_to(&mut sim, ship, outside);
        sail_to(&mut sim, ship, adjacent);
        assert_eq!(tactics::free_promotion_count(&sim.game, ship), 1);
        sim.execute(actor, promote(ship, promotion)).unwrap();
        assert_eq!(tactics::free_promotion_count(&sim.game, ship), 0);
        assert_eq!(tactics::promotion_level(&sim.game, ship), level + 1);
        assert_eq!(sim.game.units.get(ship).unwrap().experience, 15);

        restore_movement(&mut sim, ship);
        sail_to(&mut sim, ship, outside);
        sail_to(&mut sim, ship, adjacent);
        assert_eq!(tactics::free_promotion_count(&sim.game, ship), 0);
        if level == 1 {
            sail_to(&mut sim, ship, outside);
            let old_ship = ship;
            ship = upgrade_replacement::upgrade(&mut sim, actor, ship);
            assert_eq!(sim.game.units.get(ship).unwrap().kind, UnitKind::Caravel);
            assert!(
                !sim.game
                    .systems
                    .geography
                    .fjord_visits
                    .contains_key(&old_ship)
            );
            assert_eq!(
                sim.game.systems.geography.fjord_visits[&ship],
                BTreeSet::from([FjordVisit {
                    wonder,
                    kind: UnitKind::Galley
                }])
            );
        }
    }
    assert_eq!(
        sim.game.systems.geography.fjord_visits[&ship],
        BTreeSet::from([
            FjordVisit {
                wonder,
                kind: UnitKind::Galley
            },
            FjordVisit {
                wonder,
                kind: UnitKind::Caravel
            },
        ])
    );
}

#[test]
fn lysefjord_legacy_visit_keys_round_trip_in_lexical_order() {
    let empty = serde_json::to_string(&State::default()).unwrap();
    let saved = empty.replace(
        r#""fjord_visits":{}"#,
        r#""fjord_visits":{"2":["10:caravel","10:galley","1:galley","2:galley"],"10":[]}"#,
    );
    let restored: State = serde_json::from_str(&saved).unwrap();
    assert_eq!(restored.fjord_visits[&UnitId(2)].len(), 4);
    assert!(restored.fjord_visits[&UnitId(2)].contains(&FjordVisit {
        wonder: WonderId(10),
        kind: UnitKind::Caravel,
    }));
    assert_eq!(serde_json::to_string(&restored).unwrap(), saved);
}

#[test]
fn lysefjord_visit_history_tracks_fjord_identity_and_formation_survivor() {
    let (rules, mut game, actor) = fixture();
    let old_fjord = put(&mut game, NaturalWonder::Lysefjord);
    game.board.get_mut(at(&game, 2, 3)).unwrap().terrain = Terrain::Coast;
    game.board.get_mut(at(&game, 1, 3)).unwrap().terrain = Terrain::Coast;
    let consumed = unit(&mut game, actor, UnitKind::Galley, (2, 3));
    let survivor = unit(&mut game, actor, UnitKind::Galley, (1, 3));
    refresh_discoveries(&rules, &mut game);
    let old_visit = FjordVisit {
        wonder: old_fjord,
        kind: UnitKind::Galley,
    };
    assert_eq!(
        game.systems.geography.fjord_visits[&consumed],
        BTreeSet::from([old_visit])
    );
    merge_unit_effects(&mut game, survivor, consumed);
    assert!(game.systems.geography.fjord_visits.is_empty());
    game.units.remove(consumed);

    let adjacent = at(&game, 2, 3);
    game.units.get_mut(survivor).unwrap().plot = adjacent;
    refresh_discoveries(&rules, &mut game);
    let geography = &mut game.systems.geography;
    let old_site = geography.wonders.remove(&old_fjord).unwrap();
    geography.retired_wonders.insert(
        old_fjord,
        RetiredWonder {
            instance: old_site,
            remembered: Default::default(),
        },
    );
    assert_eq!(
        geography.fjord_visits[&survivor],
        BTreeSet::from([old_visit])
    );
    validate_state(&rules, &game).unwrap();

    let new_fjord = put(&mut game, NaturalWonder::Lysefjord);
    assert_ne!(new_fjord, old_fjord);
    refresh_discoveries(&rules, &mut game);
    assert_eq!(
        game.systems.geography.fjord_visits[&survivor],
        BTreeSet::from([
            old_visit,
            FjordVisit {
                wonder: new_fjord,
                kind: UnitKind::Galley
            }
        ])
    );
}

#[test]
fn adjacent_harbor_grants_lysefjord_promotion_at_alternate_deployment() {
    use c6_sim::{
        Simulator,
        engine::{Command, Currency},
        tactics,
    };
    use std::sync::Arc;

    let (rules, mut game, actor) = fixture();
    let wonder = put(&mut game, NaturalWonder::Lysefjord);
    let harbor = at(&game, 3, 5);
    let deployment = at(&game, 4, 5);
    let visit = at(&game, 4, 4);
    let footprint = &game.systems.geography.wonders[&wonder].tiles;
    assert!(
        game.board
            .neighbors(harbor)
            .iter()
            .any(|p| footprint.contains(p))
    );
    assert!(
        !game
            .board
            .neighbors(deployment)
            .iter()
            .any(|p| footprint.contains(p))
    );
    // The occupied Harbor can send the Galley to a City Center on open sea.
    let coast = at(&game, 5, 4);
    game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    assert!(!is_lake(&game, visit));
    let settler = unit(&mut game, actor, UnitKind::Settler, (4, 5));
    let blocker = unit(&mut game, actor, UnitKind::Galley, (3, 5));
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Harbor City".into(),
        },
    )
    .unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    let city = player.cities[0];
    player.gold.set_cents(100_000);
    player.technologies.insert(TechnologyId::Sailing);
    let district = sim.game.districts.insert(District {
        city,
        kind: DistrictKind::Harbor,
        plot: harbor,
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(harbor).unwrap().district = Some(district);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    sim.execute(
        actor,
        Command::Purchase {
            city,
            item: Production::Unit(UnitKind::Galley.into()),
            currency: Currency::Gold,
        },
    )
    .unwrap();
    let (ship, unit) = sim
        .game
        .units
        .iter()
        .find(|(id, u)| *id != blocker && u.kind == UnitKind::Galley)
        .unwrap();
    assert_eq!(unit.plot, deployment);
    assert_eq!(tactics::free_promotion_count(&sim.game, ship), 1);
    owner_activation::next_activation(&mut sim, actor);
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: ship,
            to: visit,
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(ship).unwrap().plot, visit);
    assert_eq!(tactics::free_promotion_count(&sim.game, ship), 1);
}

#[test]
fn sight_blocks_forests_mountains_and_respects_high_ground_and_sentry() {
    let (_, mut g, _) = fixture();
    let a = at(&g, 1, 4);
    let b = at(&g, 3, 4);
    let mid = at(&g, 2, 4);
    assert!(line_of_sight(&g, a, b));
    g.board.get_mut(mid).unwrap().feature = Some(Feature::Woods);
    assert!(!line_of_sight(&g, a, b));
    assert!(line_of_sight_with_woods(&g, a, b, true));
    g.board.get_mut(a).unwrap().hills = true;
    assert!(line_of_sight(&g, a, b));
    g.board.get_mut(mid).unwrap().terrain = Terrain::Mountain;
    assert!(!line_of_sight(&g, a, b));
    g.board.get_mut(b).unwrap().terrain = Terrain::Mountain;
    assert!(!line_of_sight(&g, a, b));
    assert!(line_of_sight(&g, a, mid));
    assert!(!line_of_sight(&g, PlotId(u32::MAX), b));
}
#[test]
fn two_step_sight_uses_both_diagonal_rays_with_incomplete_knowledge() {
    let (_, mut game, player) = fixture();
    let source = at(&game, 1, 4);
    let target = at(&game, 3, 3);
    let first = at(&game, 2, 3);
    let second = at(&game, 2, 4);
    let viewer = game.players.get_mut(player).unwrap();
    for plot in [source, target, second] {
        viewer.visible.insert(plot);
        viewer
            .known_plots
            .insert(plot, game.board.get(plot).unwrap().clone());
    }
    assert_eq!(
        actor_line_of_sight(&game, player, source, target),
        Sight::Clear
    );

    let viewer = game.players.get_mut(player).unwrap();
    viewer.known_plots.get_mut(&second).unwrap().feature = Some(Feature::Woods);
    assert_eq!(
        actor_line_of_sight(&game, player, source, target),
        Sight::Unconfirmed
    );

    let viewer = game.players.get_mut(player).unwrap();
    viewer.visible.insert(first);
    let mut first_tile = game.board.get(first).unwrap().clone();
    first_tile.terrain = Terrain::Mountain;
    viewer.known_plots.insert(first, first_tile);
    assert_eq!(
        actor_line_of_sight(&game, player, source, target),
        Sight::Blocked
    );
}

#[test]
fn sight_refresh_can_reveal_a_plot_blocked_for_another_source() {
    let (r, mut g, p) = fixture();
    let woods = at(&g, 2, 4);
    let behind_woods = at(&g, 3, 4);
    g.board.get_mut(woods).unwrap().feature = Some(Feature::Woods);
    unit(&mut g, p, UnitKind::Warrior, (1, 4));
    let sentry = unit(&mut g, p, UnitKind::Scout, (1, 4));
    g.units
        .get_mut(sentry)
        .unwrap()
        .promotions
        .insert_id(PromotionId::Sentry);
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    assert!(g.players.get(p).unwrap().visible.contains(&behind_woods));

    g.units
        .get_mut(sentry)
        .unwrap()
        .promotions
        .remove_id(PromotionId::Sentry);
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let viewer = g.players.get(p).unwrap();
    assert!(!viewer.visible.contains(&behind_woods));
    assert!(viewer.discovered.contains(&behind_woods));
    assert!(viewer.known_plots.contains_key(&behind_woods));
}
#[test]
fn sight_refresh_preserves_first_wonder_on_a_wrapped_ray() {
    let (rules, mut game, player) = fixture();
    game.board.wrap_x = true;
    let source = at(&game, -2, 4);
    let middle = at(&game, 9, 4);
    let target = at(&game, 8, 4);
    unit(&mut game, player, UnitKind::Warrior, (-2, 4));
    let wonders = &mut game.systems.geography.wonders;
    wonders.insert(
        WonderId(2),
        WonderInstance {
            kind: NaturalWonder::MountEverest,
            tiles: BTreeSet::from([middle]),
        },
    );
    assert!(!line_of_sight(&game, source, target));
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    assert!(!game.players.get(player).unwrap().visible.contains(&target));

    game.systems.geography.wonders.insert(
        WonderId(1),
        WonderInstance {
            kind: NaturalWonder::FountainOfYouth,
            tiles: BTreeSet::from([middle]),
        },
    );
    assert!(line_of_sight(&game, source, target));
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    assert!(game.players.get(player).unwrap().visible.contains(&target));
}

#[test]
fn scout_sight_respects_range_and_repeatability_on_narrow_and_wide_boards() {
    let (rules, mut game, player) = fixture();
    let range = rules.units[UnitKind::Scout].sight;
    for (width, wrap_x) in [(1, true), (4, true), (5, true), (12, true), (12, false)] {
        game.board = Board::new(width, 6, wrap_x, Plot::default());
        game.systems.geography = Default::default();
        game.units = Default::default();
        game.players.get_mut(player).unwrap().units.clear();
        for (index, tile) in game.board.plots.iter_mut().enumerate() {
            tile.hills = index % 5 == 3;
            tile.feature = (index % 3 == 2).then_some(Feature::Woods);
        }
        let observer = unit(&mut game, player, UnitKind::Scout, (0, 1));
        let source = game.units.get(observer).unwrap().plot;
        for sentry in [false, true] {
            if sentry {
                game.units
                    .get_mut(observer)
                    .unwrap()
                    .promotions
                    .insert_id(PromotionId::Sentry);
            }
            c6_sim::visibility::refresh_visibility(&rules, &mut game);
            let visible = game.players.get(player).unwrap().visible.clone();
            assert!(visible.contains(&source));
            assert!(visible.iter().all(|plot| {
                game.board
                    .distance(source, plot)
                    .is_some_and(|distance| distance <= range)
            }));
            let rng = game.rng.clone();
            c6_sim::visibility::refresh_visibility(&rules, &mut game);
            assert_eq!(game.players.get(player).unwrap().visible, visible);
            assert_eq!(game.rng, rng);
        }
    }
}

#[test]
fn appeal_is_pure_and_changes_after_adjacent_development() {
    let (r, mut g, _) = fixture();
    let a = at(&g, 2, 3);
    let n = at(&g, 3, 3);
    let rng = g.rng.clone();
    assert_eq!(appeal(&r, &g, a), 0);
    g.board.get_mut(n).unwrap().feature = Some(Feature::Woods);
    assert_eq!(appeal(&r, &g, a), 1);
    g.board.get_mut(n).unwrap().feature = Some(Feature::Rainforest);
    assert_eq!(appeal(&r, &g, a), -1);
    g.board.get_mut(n).unwrap().feature = None;
    g.board.get_mut(n).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
        pillaged: false,
    });
    assert_eq!(appeal(&r, &g, a), -1);
    let mine = g.board.get_mut(n).unwrap().improvement.as_mut().unwrap();
    mine.pillaged = true;
    assert_eq!(appeal_value(&g, a), -2);
    let mine = g.board.get_mut(n).unwrap().improvement.as_mut().unwrap();
    mine.pillaged = false;
    assert_eq!(appeal_value(&g, a), -1);
    assert_eq!(g.rng, rng);
    let (r, mut g, _) = fixture();
    put(&mut g, NaturalWonder::CliffsOfDover);
    assert!(appeal(&r, &g, at(&g, 2, 3)) >= 4);
    assert_eq!(appeal(&r, &g, at(&g, 3, 3)), 5);
}

#[test]
fn live_barbarian_outposts_reduce_adjacent_appeal_until_cleared() {
    use c6_sim::{
        engine::{Command, Simulator},
        npc::place_camp,
        visibility::refresh_visibility,
    };
    use std::sync::Arc;

    let (rules, mut game, actor) = fixture();
    put(&mut game, NaturalWonder::Matterhorn);
    let wonder = at(&game, 3, 3);
    let camp = at(&game, 4, 3);
    let second_camp = at(&game, 5, 2);
    let mountain = at(&game, 4, 2);
    let recipient = at(&game, 5, 3);
    let distant = at(&game, 1, 1);
    game.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
    game.board.get_mut(camp).unwrap().feature = Some(Feature::Woods);
    game.board.get_mut(recipient).unwrap().owner = Some(actor);
    let warrior = unit(&mut game, actor, UnitKind::Warrior, (5, 3));

    assert_eq!(appeal_value(&game, recipient), 1);
    place_camp(&mut game, camp).unwrap();
    assert_eq!(appeal_value(&game, recipient), 0);
    place_camp(&mut game, second_camp).unwrap();
    assert_eq!(appeal_value(&game, recipient), -1);
    assert_eq!(appeal_value(&game, distant), 0);
    assert_eq!(appeal_value(&game, mountain), 4);
    assert_eq!(appeal_value(&game, wonder), 5);
    assert!(game.board.get(camp).unwrap().improvement.is_none());

    refresh_visibility(&rules, &mut game);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: warrior,
            to: camp,
        },
    )
    .unwrap();
    assert!(!sim.game.world.camps.contains_key(&camp));
    assert_eq!(appeal_value(&sim.game, recipient), 0);
}

#[test]
fn forestry_management_stacks_after_establishment_and_excludes_improved_sources() {
    use c6_sim::diplomacy::feature_appeal_bonus;
    let (rules, mut game, player) = fixture();
    let recipient = at(&game, 5, 5);
    let woods = at(&game, 6, 5);
    let rainforest = at(&game, 4, 5);
    let city = game.cities.insert(City {
        owner: player,
        territory: [recipient, woods, rainforest].into(),
        ..Default::default()
    });
    for plot in [recipient, woods, rainforest] {
        game.board.get_mut(plot).unwrap().owner = Some(player);
    }
    game.board.get_mut(woods).unwrap().feature = Some(Feature::Woods);
    game.board.get_mut(rainforest).unwrap().feature = Some(Feature::Rainforest);
    game.players
        .get_mut(player)
        .unwrap()
        .governors
        .push(Governor {
            city: Some(city),
            established_turn: game.turn + 1,
            ..Governor::new(GovernorKind::Reyna)
        });
    assert_eq!(appeal(&rules, &game, recipient), 0);
    game.turn += 1;
    assert_eq!(appeal(&rules, &game, recipient), 0);
    let reyna = &mut game.players.get_mut(player).unwrap().governors[0];
    reyna.promotions.insert_id(Promotion::ForestryManagement);
    reyna.established_turn = game.turn + 1;
    assert_eq!(appeal(&rules, &game, recipient), 0);
    game.turn += 1;
    assert_eq!(appeal(&rules, &game, recipient), 2);
    assert_eq!(feature_appeal_bonus(&game, city, recipient), 2);
    assert_eq!(appeal(&rules, &game, woods), 0);

    game.board.get_mut(woods).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::LumberMill,
        pillaged: false,
    });
    assert_eq!(appeal(&rules, &game, recipient), 1);
    game.board
        .get_mut(woods)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(appeal(&rules, &game, recipient), 0);
    assert_eq!(feature_appeal_bonus(&game, city, recipient), 1);
}

#[test]
fn forestry_management_tracks_live_source_territory_across_recipient_borders() {
    let (_, mut game, player) = fixture();
    let other_player = game.players.iter().find(|(id, _)| *id != player).unwrap().0;
    let recipient = at(&game, 5, 5);
    let source = at(&game, 6, 5);
    let source_tile = game.board.get_mut(source).unwrap();
    source_tile.owner = Some(player);
    source_tile.feature = Some(Feature::Oasis);
    let reyna_city = game.cities.insert(City {
        owner: player,
        plot: at(&game, 8, 5),
        territory: [source].into(),
        ..Default::default()
    });
    let other_city = game.cities.insert(City {
        owner: player,
        plot: at(&game, 3, 5),
        ..Default::default()
    });
    let foreign_city = game.cities.insert(City {
        owner: other_player,
        plot: at(&game, 5, 7),
        ..Default::default()
    });
    game.players
        .get_mut(player)
        .unwrap()
        .governors
        .push(Governor {
            city: Some(reyna_city),
            promotions: [Promotion::ForestryManagement].into(),
            ..Governor::new(GovernorKind::Reyna)
        });
    assert_eq!(appeal_value(&game, recipient), 2);
    game.board.get_mut(recipient).unwrap().owner = Some(player);
    game.cities
        .get_mut(other_city)
        .unwrap()
        .territory
        .insert(recipient);
    assert_eq!(appeal_value(&game, recipient), 2);
    game.board.get_mut(recipient).unwrap().owner = Some(other_player);
    game.cities
        .get_mut(other_city)
        .unwrap()
        .territory
        .remove(&recipient);
    game.cities
        .get_mut(foreign_city)
        .unwrap()
        .territory
        .insert(recipient);
    assert_eq!(appeal_value(&game, recipient), 2);

    // A stale territory entry cannot grant Appeal after a change of plot ownership.
    game.board.get_mut(source).unwrap().owner = Some(other_player);
    assert_eq!(appeal_value(&game, recipient), 1);
    game.board.get_mut(source).unwrap().owner = Some(player);
    game.cities
        .get_mut(reyna_city)
        .unwrap()
        .territory
        .remove(&source);
    game.cities
        .get_mut(other_city)
        .unwrap()
        .territory
        .insert(source);
    assert_eq!(appeal_value(&game, recipient), 1);
    game.players.get_mut(player).unwrap().governors[0].city = Some(other_city);
    assert_eq!(appeal_value(&game, recipient), 2);
}

#[test]
fn observer_does_not_leak_hidden_continents_or_wonder_footprints() {
    let (rules, mut game, actor) = fixture();
    let id = put(&mut game, NaturalWonder::ChocolateHills);
    let seen = at(&game, 3, 3);
    let hidden = game.systems.geography.wonders[&id]
        .tiles
        .iter()
        .copied()
        .find(|&plot| plot != seen)
        .unwrap();
    game.systems
        .geography
        .continents
        .extend([(seen, ContinentId(0)), (hidden, ContinentId(0))]);
    game.players.get_mut(actor).unwrap().discovered.insert(seen);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let view = sim.player_view().unwrap();
    assert_eq!(view.known_natural_wonder_at(seen), None);
    sim.game
        .systems
        .geography
        .knowledge
        .entry(actor)
        .or_default()
        .wonders
        .insert(id);

    let view = sim.player_view().unwrap();
    assert_eq!(
        view.known_natural_wonder_at(seen),
        Some((id, NaturalWonder::ChocolateHills))
    );
    assert_eq!(view.known_natural_wonder_at(hidden), None);
    assert_eq!(view.known_continent_at(seen), Some(ContinentId(0)));
    assert_eq!(view.known_continent_at(hidden), None);
}
#[test]
fn distinct_wonder_effects_city_scope_and_freshwater() {
    let (r, mut g, p) = fixture();
    put(&mut g, NaturalWonder::ZhangyeDanxia);
    let a = at(&g, 3, 3);
    g.board.get_mut(a).unwrap().owner = Some(p);
    turn(&r, &mut g, p);
    assert_eq!(
        g.players.get(p).unwrap().great_people_points[c6_sim::culture::Class::General],
        200
    );
    assert_eq!(
        g.players.get(p).unwrap().great_people_points[c6_sim::culture::Class::Merchant],
        200
    );
    let (_, mut g, p) = fixture();
    put(&mut g, NaturalWonder::Paititi);
    let a = at(&g, 3, 3);
    let city = g.cities.insert(City {
        owner: p,
        territory: [a].into(),
        ..Default::default()
    });
    assert_eq!(trade_gold_bonus(&g, city), 400);
    let (_, mut g, _) = fixture();
    put(&mut g, NaturalWonder::IkKil);
    let a = at(&g, 2, 3);
    assert_eq!(production_bonus(&g, a), 50);
    assert!(freshwater(&g, a));
    let (_, mut g, _) = fixture();
    put(&mut g, NaturalWonder::DeadSea);
    assert!(!freshwater(&g, at(&g, 2, 3)));
}
#[test]
fn pamukkale_extra_adjacency_and_permanent_amenities_survive_tile_transfer() {
    let (_, mut g, p) = fixture();
    let id = put(&mut g, NaturalWonder::Pamukkale);
    let a = *g.systems.geography.wonders[&id].tiles.first().unwrap();
    let c = g.cities.insert(City {
        owner: p,
        territory: [a].into(),
        ..Default::default()
    });
    assert_eq!(
        district_adjacency(&g, at(&g, 2, 3), DistrictKind::HolySite),
        300
    );
    assert_eq!(city_amenities(&g, c), 1);
    refresh_city_effects(&mut g);
    let site = at(&g, 2, 3);
    let d = g.districts.insert(District {
        city: c,
        kind: DistrictKind::EntertainmentComplex,
        plot: site,
        ..Default::default()
    });
    g.cities.get_mut(c).unwrap().districts.push(d);
    refresh_city_effects(&mut g);
    assert_eq!(city_amenities(&g, c), 2);
    g.cities.get_mut(c).unwrap().territory.clear();
    g.cities.get_mut(c).unwrap().districts.clear();
    refresh_city_effects(&mut g);
    assert_eq!(city_amenities(&g, c), 2);

    g.systems.geography.wonders.remove(&id);
    refresh_city_effects(&mut g);
    assert_eq!(city_amenities(&g, c), 2);
    g.cities.remove(c);
    refresh_city_effects(&mut g);
    assert!(!g.systems.geography.pamukkale_amenities.contains_key(&c));
}

#[test]
fn rules_aware_wonder_appeal_evaluates_custom_adjacency_values() {
    use c6_sim::ordinary_content::{WonderEffect, appeal_bonus};

    let (mut rules, mut game, player) = fixture();
    let plot = at(&game, 5, 5);
    game.board.get_mut(plot).unwrap().owner = Some(player);
    for (q, feature) in [(4, Feature::Marsh), (6, Feature::Rainforest)] {
        let neighbor = at(&game, q, 5);
        game.board.get_mut(neighbor).unwrap().feature = Some(feature);
    }

    let host = game.cities.insert(City {
        owner: player,
        ..Default::default()
    });
    let mut custom = rules.wonders[WonderKind::Biosphere].clone();
    custom.effects = vec![WonderEffect::MarshAdjacentAppeal(3)];
    rules.wonders.insert(WonderKind::HangingGardens, custom);
    game.world.wonders.insert(WonderKind::HangingGardens, host);
    assert_eq!(appeal_bonus(&rules, &game, plot), 6);
    assert_eq!(appeal(&rules, &game, plot), -2);
    assert_eq!(appeal_value(&game, plot), -2);

    rules
        .wonders
        .get_mut(WonderKind::HangingGardens)
        .unwrap()
        .effects = vec![WonderEffect::MarshAdjacentAppeal(i32::MAX)];
    assert_eq!(appeal_bonus(&rules, &game, plot), i16::MAX);
}

#[test]
fn mountain_and_wonder_base_appeal_ignore_neighbors_but_accept_empire_bonus() {
    use c6_sim::ordinary_content::appeal_bonus;

    let (r, mut g, p) = fixture();
    let id = put(&mut g, NaturalWonder::Uluru);
    let tile = *g.systems.geography.wonders[&id].tiles.first().unwrap();
    g.board.get_mut(tile).unwrap().owner = Some(p);
    let c = g.cities.insert(City {
        owner: p,
        territory: [tile].into(),
        ..Default::default()
    });
    g.world.wonders.insert(WonderKind::EiffelTower, c);
    g.world.wonders.insert(WonderKind::Biosphere, c);
    let neighbor = g.board.neighbors(tile)[0];
    g.board.get_mut(neighbor).unwrap().feature = Some(Feature::Rainforest);
    assert_eq!(appeal(&r, &g, tile), 7);
    assert_eq!(appeal_bonus(&r, &g, tile), 2);
    let a = at(&g, 7, 4);
    g.board.get_mut(a).unwrap().terrain = Terrain::Mountain;
    g.board.get_mut(a).unwrap().owner = Some(p);
    for n in g.board.neighbors(a) {
        g.board.get_mut(n).unwrap().feature = Some(Feature::Marsh);
    }
    assert_eq!(appeal(&r, &g, a), 6);
    assert_eq!(appeal_bonus(&r, &g, a), 2);
}
#[test]
fn full_game_snapshot_preserves_geography_ids_knowledge_and_streams() {
    use c6_sim::engine::Simulator;
    use std::sync::Arc;
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let json = sim.snapshot_json().unwrap();
    let resumed = Simulator::from_snapshot_json(rules, &json).unwrap();
    assert_eq!(sim.game.rng, resumed.game.rng);
    assert_eq!(
        serde_json::to_string(&sim.game.systems.geography).unwrap(),
        serde_json::to_string(&resumed.game.systems.geography).unwrap()
    );
    assert_eq!(json, resumed.snapshot_json().unwrap());
}
fn has_boost(r: &Ruleset, g: &Game, p: PlayerId, key: ResearchKey, civic: bool) -> bool {
    c6_sim::research_boosts::eligible(r, g, p)
        .iter()
        .any(|b| b.key == key && b.civic == civic)
}
#[test]
fn astrology_and_foreign_trade_require_real_discovery_and_ocean_start_learns_first_continent() {
    let (r, mut g, p) = fixture();
    g.players
        .get_mut(p)
        .unwrap()
        .technologies
        .remove(&TechnologyId::Astrology);
    g.players
        .get_mut(p)
        .unwrap()
        .boosted_techs
        .remove(&TechnologyId::Astrology);
    g.players
        .get_mut(p)
        .unwrap()
        .civics
        .remove(&CivicId::ForeignTrade);
    g.players
        .get_mut(p)
        .unwrap()
        .boosted_civics
        .remove(&CivicId::ForeignTrade);
    assert!(!has_boost(
        &r,
        &g,
        p,
        ResearchKey::Technology(TechnologyId::Astrology),
        false
    ));
    let id = put(&mut g, NaturalWonder::ChocolateHills);
    let seen = *g.systems.geography.wonders[&id].tiles.first().unwrap();
    g.players.get_mut(p).unwrap().visible.insert(seen);
    refresh_discoveries(&r, &mut g);
    assert!(has_boost(
        &r,
        &g,
        p,
        ResearchKey::Technology(TechnologyId::Astrology),
        false
    ));
    g.players.get_mut(p).unwrap().visible.clear();
    assert!(has_boost(
        &r,
        &g,
        p,
        ResearchKey::Technology(TechnologyId::Astrology),
        false
    ));
    let (r, mut g, p) = fixture();
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for t in &mut g.board.plots {
        t.terrain = Terrain::Ocean;
    }
    let home = at(&g, 2, 3);
    let foreign = at(&g, 7, 3);
    for (tile, id) in [(home, ContinentId(0)), (foreign, ContinentId(1))] {
        g.board.get_mut(tile).unwrap().terrain = Terrain::Grassland;
        g.systems.geography.continents.insert(tile, id);
        g.systems
            .geography
            .continent_names
            .insert(id, format!("{}", id.0));
    }
    let ocean = at(&g, 1, 3);
    unit(&mut g, p, UnitKind::Scout, (1, 3));
    assert!(
        g.board
            .get(ocean)
            .is_some_and(|t| t.terrain == Terrain::Ocean)
    );
    let rng = g.rng.clone();
    g.players.get_mut(p).unwrap().visible = [home].into();
    refresh_discoveries(&r, &mut g);
    assert!(!has_boost(
        &r,
        &g,
        p,
        ResearchKey::Civic(CivicId::ForeignTrade),
        true
    ));
    assert_eq!(
        g.systems.geography.knowledge[&p].home_continent,
        Some(ContinentId(0))
    );
    g.players.get_mut(p).unwrap().visible = [foreign].into();
    refresh_discoveries(&r, &mut g);
    assert!(has_boost(
        &r,
        &g,
        p,
        ResearchKey::Civic(CivicId::ForeignTrade),
        true
    ));
    assert_eq!(g.rng, rng);
}
#[test]
fn discovery_infers_missing_home_from_known_visible_continents() {
    let (rules, mut game, player) = fixture();
    let nearer = at(&game, 2, 3);
    let farther = at(&game, 5, 3);
    let home = ContinentId(5);
    let other = ContinentId(11);
    let geography = &mut game.systems.geography;
    geography
        .continents
        .extend([(nearer, other), (farther, home)]);
    geography
        .continent_names
        .extend([(home, "Home".into()), (other, "Other".into())]);
    geography.knowledge.insert(
        player,
        serde_json::from_value(serde_json::json!({
            "continents": [home, other],
            "wonders": [],
        }))
        .unwrap(),
    );
    game.players.get_mut(player).unwrap().visible = [nearer, farther].into();

    refresh_discoveries(&rules, &mut game);

    let geography = &game.systems.geography;
    assert_eq!(geography.knowledge[&player].home_continent, Some(home));
    assert!(geography.discoveries.is_empty());
}
#[test]
fn rapid_deployment_requires_actual_foreign_airfield_construction_and_preserves_history() {
    use c6_sim::engine::{GameEvent, ProductionSource};
    let (r, mut g, p) = fixture();
    let home = at(&g, 1, 3);
    let away = at(&g, 7, 3);
    g.systems
        .geography
        .continent_names
        .insert(ContinentId(0), "Home".into());
    g.systems
        .geography
        .continent_names
        .insert(ContinentId(1), "Away".into());
    g.systems.geography.continents.insert(home, ContinentId(0));
    g.systems.geography.continents.insert(away, ContinentId(1));
    let c = g.cities.insert(City {
        owner: p,
        founder: p,
        plot: home,
        ..Default::default()
    });
    g.players.get_mut(p).unwrap().capital = Some(c);
    for plot in [home, away] {
        g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::Airstrip,
            pillaged: false,
        });
    }
    assert!(!has_boost(
        &r,
        &g,
        p,
        ResearchKey::Civic(CivicId::RapidDeployment),
        true
    ));
    on_event(
        &r,
        &mut g,
        &GameEvent::ImprovementBuilt {
            actor: p,
            plot: home,
            kind: ImprovementKind::Airstrip,
        },
    );
    assert!(!has_boost(
        &r,
        &g,
        p,
        ResearchKey::Civic(CivicId::RapidDeployment),
        true
    ));
    let rng = g.rng.clone();
    on_event(
        &r,
        &mut g,
        &GameEvent::ImprovementBuilt {
            actor: p,
            plot: away,
            kind: ImprovementKind::Airstrip,
        },
    );
    assert!(has_boost(
        &r,
        &g,
        p,
        ResearchKey::Civic(CivicId::RapidDeployment),
        true
    ));
    g.board.get_mut(away).unwrap().improvement = None;
    assert!(has_boost(
        &r,
        &g,
        p,
        ResearchKey::Civic(CivicId::RapidDeployment),
        true
    ));
    assert_eq!(g.rng, rng);
    let snapshot = serde_json::to_string(&g.systems.geography).unwrap();
    g.systems.geography = serde_json::from_str(&snapshot).unwrap();
    assert!(has_boost(
        &r,
        &g,
        p,
        ResearchKey::Civic(CivicId::RapidDeployment),
        true
    ));
    g.systems.geography.foreign_airfields_built.clear();
    let d = g.districts.insert(District {
        city: c,
        plot: away,
        kind: DistrictKind::Aerodrome,
        ..Default::default()
    });
    g.cities.get_mut(c).unwrap().districts.push(d);
    on_event(
        &r,
        &mut g,
        &GameEvent::ProductionCompleted {
            actor: p,
            city: c,
            item: Production::District {
                kind: DistrictKind::Aerodrome,
                plot: away,
                layout: Default::default(),
            },
            source: ProductionSource::Production,
            plaza_legacy_resolved: false,
        },
    );
    assert!(has_boost(
        &r,
        &g,
        p,
        ResearchKey::Civic(CivicId::RapidDeployment),
        true
    ));
}
