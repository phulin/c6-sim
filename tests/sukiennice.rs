use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    hex::Board,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    trade::{self, Command},
    yields::Yields,
};
fn fixture(width: u32) -> (Ruleset, Game, CityId, CityId, UnitId) {
    let mut rules = stock_ruleset();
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
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    g.board = Board::new(width, 1, false, Plot::default());
    g.units = Default::default();
    g.cities = Default::default();
    g.districts = Default::default();
    g.trade_routes = Default::default();
    g.systems.trade = Default::default();
    g.systems.geography = Default::default();
    g.systems.environment = Default::default();
    g.systems.civilization = Default::default();
    for (id, p) in g.players.iter_mut() {
        p.units.clear();
        p.known_plots.clear();
        p.cities.clear();
        p.capital = None;
        p.visible = g.board.ids().collect();
        p.discovered = (*p.visible).clone();
        if p.kind == PlayerKind::Major {
            p.civilization = "america".into();
            p.leader = "teddy_roosevelt".into();
            p.civics.insert("foreign_trade".into());
            p.met.insert(PlayerId(1 - id.0));
        }
    }
    let a = city(&mut g, PlayerId(0), PlotId(0));
    let b = city(&mut g, PlayerId(0), PlotId(width - 1));
    let u = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: "trader".into(),
        plot: PlotId(0),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().units.push(u);
    configuration_fixture::repair_state(&mut rules, &mut g, PlayerId(0));
    configuration_fixture::repair_state(&mut rules, &mut g, PlayerId(1));
    for (_, p) in g.players.iter_mut() {
        p.visible = g.board.ids().collect();
        p.discovered = (*p.visible).clone();
    }
    (rules, g, a, b, u)
}
fn city(g: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let id = g.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 1,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    let capital = g.players.get(owner).unwrap().capital.is_none();
    let center = g.districts.insert(District {
        city: id,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    let c = g.cities.get_mut(id).unwrap();
    c.districts.push(center);
    g.board.get_mut(plot).unwrap().city = Some(id);
    g.board.get_mut(plot).unwrap().district = Some(center);
    g.board.get_mut(plot).unwrap().owner = Some(owner);
    let p = g.players.get_mut(owner).unwrap();
    p.cities.push(id);
    if capital {
        p.capital = Some(id);
    }
    id
}
fn start(r: &Ruleset, g: &mut Game, u: UnitId, b: CityId) -> TradeRouteId {
    let c = Command::Establish {
        trader: u,
        destination: b,
    };
    trade::validate(r, g, PlayerId(0), &c).unwrap();
    trade::apply(r, g, PlayerId(0), c);
    g.trade_routes.iter().next().unwrap().0
}
fn install(g: &mut Game, city: CityId) -> DistrictId {
    let d = g.districts.insert(District {
        city,
        kind: DistrictKind::CommercialHub,
        plot: g.cities.get(city).unwrap().plot,
        ..Default::default()
    });
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("sukiennice".into());
    g.cities.get_mut(city).unwrap().districts.push(d);
    d
}
fn without_effects(r: &Ruleset) -> Ruleset {
    let mut r = r.clone();
    r.buildings.get_mut("sukiennice").unwrap().effects.clear();
    r
}
fn delta(r: &Ruleset, g: &Game, id: TradeRouteId) -> Yields {
    let route = g.trade_routes.get(id).unwrap();
    trade::route_yields(r, g, route) - trade::route_yields(&without_effects(r), g, route)
}
fn foreign(r: &Ruleset, g: &mut Game, city: CityId) {
    c6_sim::engine::transfer_city(r, g, city, PlayerId(1)).unwrap();
    let plot = g.cities.get(city).unwrap().plot;
    let known = g.board.get(plot).unwrap().clone();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .known_plots
        .insert(plot, known);
    assert!(trade::find_path(r, g, PlayerId(0), CityId(0), city).is_some());
}
#[test]
fn domestic_and_international_origins_use_installed_data_and_hundredths() {
    for international in [false, true] {
        let (r, mut g, a, b, u) = fixture(5);
        install(&mut g, a);
        if international {
            foreign(&r, &mut g, b);
        }
        let id = start(&r, &mut g, u, b);
        let rng = serde_json::to_value(&g.rng).unwrap();
        let expected = if international {
            Yields {
                production: 200,
                ..Yields::ZERO
            }
        } else {
            Yields {
                gold: 400,
                ..Yields::ZERO
            }
        };
        assert_eq!(delta(&r, &g, id), expected);
        // The shared city query collects exactly the same route effect once.
        assert_eq!(
            c6_sim::query::city_yields(&r, &g, a)
                - c6_sim::query::city_yields(&without_effects(&r), &g, a),
            expected
        );
        assert_eq!(
            trade::incoming_yields(&r, &g, b),
            trade::incoming_yields(&without_effects(&r), &g, b)
        );
        assert_eq!(serde_json::to_value(&g.rng).unwrap(), rng);
        // Definitions, rather than the spelling of an installed building, are authoritative.
        let mut customized = r.clone();
        customized
            .buildings
            .get_mut("sukiennice")
            .unwrap()
            .effects
            .clear();
        assert_eq!(
            trade::route_yields(&customized, &g, g.trade_routes.get(id).unwrap()),
            trade::route_yields(&without_effects(&r), &g, g.trade_routes.get(id).unwrap())
        );
    }
}
#[test]
fn destination_and_other_city_buildings_do_not_boost_origin() {
    let (r, mut g, a, b, u) = fixture(7);
    install(&mut g, b);
    let other = city(&mut g, PlayerId(0), PlotId(3));
    install(&mut g, other);
    let id = start(&r, &mut g, u, b);
    assert_eq!(delta(&r, &g, id), Yields::ZERO);
    assert_eq!(
        c6_sim::query::city_yields(&r, &g, a),
        c6_sim::query::city_yields(&without_effects(&r), &g, a)
    );
}
#[test]
fn pillaged_building_district_and_unfinished_district_suspend_live_bonus() {
    let (r, mut g, a, b, u) = fixture(5);
    let d = install(&mut g, a);
    let id = start(&r, &mut g, u, b);
    for mode in 0..3 {
        let district = g.districts.get_mut(d).unwrap();
        match mode {
            0 => district.buildings.set_pillaged("sukiennice", true),
            1 => district.pillaged = true,
            _ => district.construction = c6_sim::production::ConstructionStatus::Placed,
        }
        assert_eq!(delta(&r, &g, id), Yields::ZERO);
        let district = g.districts.get_mut(d).unwrap();
        district.buildings.set_pillaged("sukiennice", false);
        district.pillaged = false;
        district.construction = c6_sim::production::ConstructionStatus::Complete;
        assert_eq!(delta(&r, &g, id).gold, 400);
    }
    assert_eq!(g.units.get(u).unwrap().plot, PlotId(1));
    assert_eq!(delta(&r, &g, id).gold, 400);
    trade::cancel(&mut g, id);
    assert_eq!(
        c6_sim::query::city_yields(&r, &g, a),
        c6_sim::query::city_yields(&without_effects(&r), &g, a)
    );
}
#[test]
fn captured_sukiennice_becomes_operational_market_and_routes_roundtrip() {
    let (r, mut g, a, b, u) = fixture(5);
    let district = install(&mut g, a);
    let id = start(&r, &mut g, u, b);
    c6_sim::engine::transfer_city(&r, &mut g, a, PlayerId(1)).unwrap();
    assert!(!g.trade_routes.contains(id));
    assert!(
        g.districts
            .get(district)
            .unwrap()
            .buildings
            .is_unpillaged("market")
    );
    assert!(
        !g.districts
            .get(district)
            .unwrap()
            .buildings
            .is_installed("sukiennice")
    );
    let destination = city(&mut g, PlayerId(1), PlotId(2));
    let trader = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "trader".into(),
        plot: PlotId(0),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    g.players.get_mut(PlayerId(1)).unwrap().units.push(trader);
    let command = Command::Establish {
        trader,
        destination,
    };
    trade::validate(&r, &g, PlayerId(1), &command).unwrap();
    trade::apply(&r, &mut g, PlayerId(1), command);
    let route = g.trade_routes.iter().next().unwrap().0;
    assert_eq!(delta(&r, &g, route), Yields::ZERO);
    assert_ne!(
        trade::route_yields(&r, &g, g.trade_routes.get(route).unwrap()),
        Yields::ZERO
    );
    let assert_market_roles = |game: &mut Game| {
        assert!(
            game.districts
                .get(district)
                .unwrap()
                .buildings
                .is_unpillaged("market")
        );
        let gold = c6_sim::query::city_yields(&r, game, a).gold;
        let points = c6_sim::culture::city_great_people_points(&r, game, a)
            [&c6_sim::culture::Class::Merchant];
        let slots = c6_sim::city_economy::specialist_slots(&r, game, district);
        game.districts
            .get_mut(district)
            .unwrap()
            .buildings
            .remove("market");
        assert!(gold > c6_sim::query::city_yields(&r, game, a).gold);
        assert_eq!(
            points
                - c6_sim::culture::city_great_people_points(&r, game, a)
                    [&c6_sim::culture::Class::Merchant],
            100
        );
        assert_eq!(
            slots - c6_sim::city_economy::specialist_slots(&r, game, district),
            1
        );
        game.districts
            .get_mut(district)
            .unwrap()
            .buildings
            .install("market".into());
        assert_eq!(c6_sim::query::trade_capacity(&r, game, PlayerId(1)), 2);
    };
    assert_market_roles(&mut g);
    let mut restored: Game = serde_json::from_slice(&serde_json::to_vec(&g).unwrap()).unwrap();
    assert_eq!(delta(&r, &restored, route), Yields::ZERO);
    assert_market_roles(&mut restored);
    trade::on_player_turn(&r, &mut g, PlayerId(1));
    trade::on_player_turn(&r, &mut restored, PlayerId(1));
    assert_eq!(
        serde_json::to_value(&restored).unwrap(),
        serde_json::to_value(&g).unwrap()
    );
}

#[test]
fn building_bonus_stacks_before_shared_route_percent_modifiers() {
    use c6_sim::ordinary_content::{PolicyEffect, TradeScope};
    let (mut r, mut g, a, b, u) = fixture(5);
    install(&mut g, a);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .policies
        .insert("caravansaries".into());
    g.players.get_mut(PlayerId(0)).unwrap().policies = ["caravansaries".into()].into();
    configuration_fixture::repair_state(&mut r, &mut g, PlayerId(0));
    r.policies
        .get_mut("caravansaries")
        .unwrap()
        .effects
        .push(PolicyEffect::TradeYieldPercent {
            scope: TradeScope::Domestic,
            percent: 25,
        });
    let id = start(&r, &mut g, u, b);
    assert_eq!(delta(&r, &g, id).gold, 500);
}
#[test]
fn ordinary_activation_settles_bonus_once_and_preserves_rng() {
    use c6_sim::{Command as EngineCommand, Simulator};
    use std::sync::Arc;
    for international in [false, true] {
        let (r, mut g, a, b, u) = fixture(5);
        g.world.victory_conditions = VictoryConditions::from_enabled(
            VictoryKind::ALL
                .into_iter()
                .filter(|&kind| kind != VictoryKind::Domination),
        );
        install(&mut g, a);
        if international {
            foreign(&r, &mut g, b);
        }
        start(&r, &mut g, u, b);
        for (_, player) in g.players.iter_mut() {
            player.research.selected = Some("pottery".into());
            player.civic_research.selected = Some("code_of_laws".into());
        }
        let mut baseline = Simulator {
            rules: Arc::new(without_effects(&r)),
            game: g.clone(),
        };
        let mut sim = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        for actor in [PlayerId(0), PlayerId(1)] {
            let cities = sim.game.players.get(actor).unwrap().cities.clone();
            for city in cities {
                let command = EngineCommand::SetProduction {
                    city,
                    production: Production::Unit("warrior".into()),
                };
                sim.execute(actor, command.clone()).unwrap();
                baseline.execute(actor, command).unwrap();
            }
            sim.execute(actor, EngineCommand::EndTurn).unwrap();
            baseline.execute(actor, EngineCommand::EndTurn).unwrap();
        }
        super::end_free_cities_turn(&mut sim);
        super::end_free_cities_turn(&mut baseline);
        assert_eq!(
            sim.game.players.get(PlayerId(0)).unwrap().gold.cents()
                - baseline.game.players.get(PlayerId(0)).unwrap().gold.cents(),
            if international { 0 } else { 400 }
        );
        assert_eq!(
            c6_sim::production::progress(&sim.game, a)
                - c6_sim::production::progress(&baseline.game, a),
            if international { 200 } else { 0 }
        );
        assert_eq!(
            serde_json::to_value(&sim.game.rng).unwrap(),
            serde_json::to_value(&baseline.game.rng).unwrap()
        );
        assert_eq!(sim.game.units.get(u).unwrap().plot, PlotId(1));
    }
}
#[test]
fn inherited_market_yields_points_slot_and_capacity_stay_shared() {
    let (r, mut g, a, _, _) = fixture(5);
    let d = install(&mut g, a);
    let mut market = g.clone();
    let district = market.districts.get_mut(d).unwrap();
    district.buildings.remove("sukiennice");
    district.buildings.install("market".into());
    assert_eq!(r.buildings["sukiennice"].yields.gold, 300);
    assert_eq!(r.buildings["market"].yields.gold, 200);
    assert_eq!(
        c6_sim::query::city_yields(&r, &g, a) - c6_sim::query::city_yields(&r, &market, a),
        Yields {
            gold: 100,
            ..Yields::ZERO
        }
    );
    assert_eq!(
        c6_sim::culture::city_great_people_points(&r, &g, a),
        c6_sim::culture::city_great_people_points(&r, &market, a)
    );
    assert_eq!(c6_sim::city_economy::specialist_slots(&r, &g, d), 1);
    assert_eq!(c6_sim::city_economy::specialist_slots(&r, &market, d), 1);
    // The inherited Market capability supplies one operational city slot.
    assert_eq!(c6_sim::query::trade_capacity(&r, &g, PlayerId(0)), 2);
    assert_eq!(
        c6_sim::query::trade_capacity(&r, &g, PlayerId(0)),
        c6_sim::query::trade_capacity(&r, &market, PlayerId(0))
    );
    g.districts.get_mut(d).unwrap().pillaged = true;
    market.districts.get_mut(d).unwrap().pillaged = true;
    assert_eq!(
        c6_sim::query::city_yields(&r, &g, a) - c6_sim::query::city_yields(&r, &market, a),
        Yields {
            gold: 100,
            ..Yields::ZERO
        }
    );
    assert_eq!(
        c6_sim::culture::city_great_people_points(&r, &g, a),
        c6_sim::culture::city_great_people_points(&r, &market, a)
    );
    assert_eq!(c6_sim::city_economy::specialist_slots(&r, &g, d), 0);
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged("sukiennice", true);
    market
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged("market", true);
    assert_eq!(
        c6_sim::query::city_yields(&r, &g, a),
        c6_sim::query::city_yields(&r, &market, a)
    );
}
