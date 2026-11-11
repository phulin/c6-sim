//! Independent public-reference profile, without native parity claims.
use c6_sim::{
    MovementPoints, Simulator, canals,
    engine::{self, Command},
    hex::{Board, Hex},
    ids::*,
    model::*,
    production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game, PlayerId, CityId) {
    let rules = Ruleset::stock();
    let mut sim = Simulator::new(
        Arc::new(rules.clone()),
        new_game(
            &rules,
            GameConfig {
                width: 20,
                height: 14,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, found).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    // A controlled owned arena preserves entity identities but replaces geography.
    let center = PlotId(6 * 20 + 8);
    let old = sim.game.cities.get(city).unwrap().plot;
    sim.game.board.get_mut(old).unwrap().city = None;
    sim.game.cities.get_mut(city).unwrap().plot = center;
    sim.game.board.river_edges.clear();
    for p in &mut sim.game.board.plots {
        *p = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    sim.game.board.get_mut(center).unwrap().city = Some(city);
    let center_district = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .districts
        .iter()
        .copied()
        .find(|id| sim.game.districts.get(*id).unwrap().kind == "city_center")
        .unwrap();
    sim.game.districts.get_mut(center_district).unwrap().plot = center;
    sim.game.board.get_mut(center).unwrap().district = Some(center_district);
    sim.game.cities.get_mut(city).unwrap().territory.clear();
    for i in 0..sim.game.board.plots.len() {
        let p = PlotId(i as u32);
        if sim.game.board.distance(center, p).is_some_and(|d| d <= 3) {
            sim.game.cities.get_mut(city).unwrap().territory.insert(p);
            sim.game.board.get_mut(p).unwrap().owner = Some(actor);
        }
    }
    let player = sim.game.players.get_mut(actor).unwrap();
    player
        .technologies
        .extend(rules.technologies.keys().cloned());
    player.civics.extend(rules.civics.keys().cloned());
    player.research = Default::default();
    player.civic_research = Default::default();
    c6_sim::city_economy::assign_citizens(&rules, &mut sim.game, city);
    visibility::refresh_visibility(&rules, &mut sim.game);
    (rules, sim.game, actor, city)
}
fn at(game: &Game, plot: PlotId, direction: usize) -> PlotId {
    game.board
        .id_at(game.board.hex(plot).unwrap().neighbor(direction))
        .unwrap()
}
fn water(game: &mut Game, plot: PlotId) {
    game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
}
fn finish(rules: &Ruleset, game: &mut Game, city: CityId) {
    let item = game.cities.get(city).unwrap().production.clone().unwrap();
    let cost = query::production_cost_in_city(rules, game, city, &item).unwrap();
    production::add(rules, game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        rules,
        game,
        city,
        &mut vec![]
    ));
}
fn ordinary(game: &Game, plot: PlotId) -> Production {
    let ports = canals::ordinary_ports(game.board.geometry(), plot, None, |id| {
        game.board.get(id).cloned()
    })
    .unwrap();
    Production::District {
        kind: "canal".into(),
        plot,
        layout: DistrictLayout::NavalPassage { ports },
    }
}
#[test]
fn ordinary_build_snapshot_naval_path_pillage_repair_and_capture() {
    let (rules, mut game, actor, city) = fixture();
    let plot = at(&game, at(&game, game.cities.get(city).unwrap().plot, 0), 0);
    let a = at(&game, plot, 1);
    let b = at(&game, plot, 4);
    water(&mut game, a);
    water(&mut game, b);
    let order = ordinary(&game, plot);
    production::select(&rules, &mut game, city, order).unwrap();
    let id = game.board.get(plot).unwrap().district.unwrap();
    assert!(!canals::naval_passage(&rules, &game, plot));
    production::validate_state(&rules, &game).unwrap();
    finish(&rules, &mut game, city);
    let ship = game.units.insert(Unit {
        owner: actor,
        kind: "galley".into(),
        plot: a,
        hp: 100,
        movement: MovementPoints::from_whole(8),
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(ship);
    assert!(query::can_enter(&rules, &game, ship, plot));
    visibility::refresh_visibility(&rules, &mut game);
    let o = visibility::observe_with_rules(&rules, &game, actor).unwrap();
    assert!(canals::observed_naval_passage(&rules, &o, plot));
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert!(query::can_enter(&rules, &restored.game, ship, plot));
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: ship,
            to: plot,
        },
    )
    .unwrap();
    sim.execute(actor, Command::MoveUnit { unit: ship, to: b })
        .unwrap();
    sim.game.districts.get_mut(id).unwrap().pillaged = true;
    assert!(!query::can_enter(&rules, &sim.game, ship, plot));
    production::select(
        &rules,
        &mut sim.game,
        city,
        Production::Repair(c6_sim::tactics::RepairTarget::District(id)),
    )
    .unwrap();
    finish(&rules, &mut sim.game, city);
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: ship,
            to: plot,
        },
    )
    .unwrap();
    sim.game.districts.get_mut(id).unwrap().pillaged = true;
    assert!(query::can_enter(&rules, &sim.game, ship, b));
    sim.execute(actor, Command::MoveUnit { unit: ship, to: b })
        .unwrap();
    production::select(
        &rules,
        &mut sim.game,
        city,
        Production::Repair(c6_sim::tactics::RepairTarget::District(id)),
    )
    .unwrap();
    finish(&rules, &mut sim.game, city);
    let recipient = sim
        .game
        .players
        .iter()
        .find(|(p, _)| *p != actor)
        .unwrap()
        .0;
    engine::transfer_city(&mut sim.game, city, recipient).unwrap();
    assert!(canals::naval_passage(&rules, &sim.game, plot));
}
#[test]
fn rejects_hills_junctions_adjacent_openings_and_chains() {
    let (rules, mut game, _, city) = fixture();
    let plot = at(&game, at(&game, game.cities.get(city).unwrap().plot, 0), 0);
    let a = at(&game, plot, 1);
    let b = at(&game, plot, 4);
    water(&mut game, a);
    water(&mut game, b);
    let order = ordinary(&game, plot);
    game.board.get_mut(plot).unwrap().hills = true;
    assert!(production::select(&rules, &mut game, city, order.clone()).is_err());
    game.board.get_mut(plot).unwrap().hills = false;
    let third = at(&game, plot, 2);
    water(&mut game, third);
    assert!(production::select(&rules, &mut game, city, order).is_err());
    game.board.get_mut(third).unwrap().terrain = Terrain::Grassland;
    game.board.get_mut(a).unwrap().terrain = Terrain::Grassland;
    let adjacent_canal = game.districts.insert(District {
        city,
        kind: "canal".into(),
        plot: a,
        ..Default::default()
    });
    game.board.get_mut(a).unwrap().district = Some(adjacent_canal);
    assert_eq!(
        canals::ordinary_topology(game.board.geometry(), plot, None, |id| game
            .board
            .get(id)
            .cloned()),
        Some(false)
    );
    let mut board = Board::new(7, 7, false, Plot::default());
    let p = board.id_at(Hex { q: 2, r: 3 }).unwrap();
    let h = board.hex(p).unwrap();
    for direction in [0, 1] {
        let id = board.id_at(h.neighbor(direction)).unwrap();
        board.get_mut(id).unwrap().terrain = Terrain::Coast;
    }
    assert_eq!(
        canals::ordinary_topology(board.geometry(), p, None, |id| board.get(id).cloned()),
        Some(false)
    );
}
#[test]
fn panama_reserves_completes_real_side_canals_and_rejects_forged_axis() {
    let (rules, mut game, _, city) = fixture();
    let center = game.cities.get(city).unwrap().plot;
    let plot = at(&game, center, 0);
    let side = at(&game, plot, 0);
    let outer = at(&game, side, 0);
    water(&mut game, outer);
    // West side is the City Center, east side is a promised Canal.
    let plans = query::construction::canal_wonder_plans(&rules, &game, city, plot);
    let plan = plans.into_iter().find(|p| p.axis == 0).unwrap();
    assert_eq!(plan.districts.len(), 1);
    let mut forged = plan.clone();
    forged.axis = 3;
    let bad = Production::Wonder {
        kind: "panama_canal".into(),
        plot,
        layout: WonderLayout::Canal(forged),
    };
    assert!(production::select(&rules, &mut game, city, bad).is_err());
    let item = Production::Wonder {
        kind: "panama_canal".into(),
        plot,
        layout: WonderLayout::Canal(plan.clone()),
    };
    production::select(&rules, &mut game, city, item.clone()).unwrap();
    let side_id = game.board.get(side).unwrap().district.unwrap();
    assert!(!production::district_completed(
        game.districts.get(side_id).unwrap()
    ));
    production::validate_state(&rules, &game).unwrap();
    let side_order = Production::District {
        kind: "canal".into(),
        plot: side,
        layout: DistrictLayout::NavalPassage {
            ports: plan.districts[0].ports,
        },
    };
    assert!(production::select(&rules, &mut game, city, side_order).is_err());
    production::select(&rules, &mut game, city, Production::Unit("scout".into())).unwrap();
    production::select(&rules, &mut game, city, item).unwrap();
    finish(&rules, &mut game, city);
    assert!(canals::naval_passage(&rules, &game, side));
    assert!(canals::naval_passage(&rules, &game, plot));
}

#[test]
fn two_side_panama_feature_resource_gates_and_explicit_choice() {
    let (rules, mut game, actor, city) = fixture();
    // Build north of the center, with two land side lots and outer coasts.
    let center = game.cities.get(city).unwrap().plot;
    let plot = at(&game, at(&game, center, 2), 2);
    let a = at(&game, plot, 0);
    let b = at(&game, plot, 3);
    let outer_a = at(&game, a, 0);
    let outer_b = at(&game, b, 3);
    water(&mut game, outer_a);
    water(&mut game, outer_b);
    let plan = query::construction::canal_wonder_plans(&rules, &game, city, plot)
        .into_iter()
        .find(|p| p.axis == 0)
        .unwrap();
    assert_eq!(plan.districts.len(), 2);
    let order = Production::Wonder {
        kind: "panama_canal".into(),
        plot,
        layout: WonderLayout::Canal(plan.clone()),
    };
    let luxury = rules
        .resources
        .iter()
        .find(|(_, r)| {
            r.class == c6_sim::rules::ResourceClass::Luxury && r.reveal_technology.is_none()
        })
        .unwrap()
        .0
        .clone();
    game.board.get_mut(a).unwrap().resource = Some(luxury);
    assert!(production::select(&rules, &mut game, city, order.clone()).is_err());
    game.board.get_mut(a).unwrap().resource = None;
    game.board.get_mut(a).unwrap().feature = Some(Feature::Woods);
    game.board.get_mut(a).unwrap().original_vegetation =
        OriginalVegetation::Intact(VegetationKind::Woods);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove("mining");
    assert!(production::select(&rules, &mut game, city, order.clone()).is_err());
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("mining".into());
    visibility::refresh_visibility(&rules, &mut game);
    let sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    assert!(sim.decision().legal_commands.iter().any(|c|matches!(c,Command::SetProduction{city:id,production} if *id==city && *production==order)));
    let mut game = sim.game;
    production::select(&rules, &mut game, city, order).unwrap();
    assert_eq!(game.board.get(a).unwrap().feature, None);
    finish(&rules, &mut game, city);
    assert!(
        plan.districts
            .iter()
            .all(|d| canals::naval_passage(&rules, &game, d.plot))
    );
    assert!(canals::naval_edge(&rules, &game, a, plot));
    assert!(!canals::naval_edge(&rules, &game, center, plot));
}

#[test]
fn destroying_a_reserved_side_releases_the_parent_commitment() {
    let (rules, mut game, _, city) = fixture();
    let plot = at(&game, game.cities.get(city).unwrap().plot, 0);
    let side = at(&game, plot, 0);
    let outer = at(&game, side, 0);
    water(&mut game, outer);
    let plan = query::construction::canal_wonder_plans(&rules, &game, city, plot)
        .into_iter()
        .find(|p| p.axis == 0)
        .unwrap();
    let item = Production::Wonder {
        kind: "panama_canal".into(),
        plot,
        layout: WonderLayout::Canal(plan),
    };
    production::select(&rules, &mut game, city, item.clone()).unwrap();
    let id = game.board.get(side).unwrap().district.unwrap();
    let removed = game.districts.remove(id).unwrap();
    game.board.get_mut(side).unwrap().district = None;
    game.cities
        .get_mut(city)
        .unwrap()
        .districts
        .retain(|i| *i != id);
    production::district_removed(&mut game, id, &removed);
    assert!(
        game.cities
            .get(city)
            .unwrap()
            .production_bank
            .investment(&item)
            .is_none()
    );
    assert_eq!(game.cities.get(city).unwrap().production, None);
    assert!(production::wonder_layout(&game, plot).is_none());
    production::validate_state(&rules, &game).unwrap();
}

#[test]
fn installed_capability_and_effect_follow_custom_keys() {
    let (mut rules, mut game, _, city) = fixture();
    let canal = rules.districts.remove("canal").unwrap();
    rules.districts.insert("custom_lock".into(), canal);
    let panama = rules.wonders.remove("panama_canal").unwrap();
    rules.wonders.insert("custom_cut".into(), panama);
    let plot = at(&game, game.cities.get(city).unwrap().plot, 0);
    let side = at(&game, plot, 0);
    let outer = at(&game, side, 0);
    water(&mut game, outer);
    let plan = query::construction::canal_wonder_plans(&rules, &game, city, plot)
        .into_iter()
        .find(|p| p.axis == 0)
        .unwrap();
    assert_eq!(plan.districts[0].kind, "custom_lock");
    let item = Production::Wonder {
        kind: "custom_cut".into(),
        plot,
        layout: WonderLayout::Canal(plan),
    };
    production::select(&rules, &mut game, city, item).unwrap();
    finish(&rules, &mut game, city);
    assert!(canals::naval_passage(&rules, &game, plot));
    assert!(canals::naval_passage(&rules, &game, side));
}
