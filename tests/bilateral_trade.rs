//! Independent public-description profile, without native parity claims.
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command, Simulator,
    content::stock_ruleset,
    diplomacy,
    hex::Board,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    trade::{self},
    yields::Yields,
};
fn fixture(width: u32) -> (Ruleset, Game, CityId, CityId, UnitId) {
    fixture_with_city_states(width, 0)
}
fn fixture_with_city_states(
    width: u32,
    city_states: u32,
) -> (Ruleset, Game, CityId, CityId, UnitId) {
    let mut rules = stock_ruleset();
    let mut g = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states,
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
    let destination_owner = if city_states > 0 {
        g.players
            .iter()
            .find_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
            .unwrap()
    } else {
        PlayerId(0)
    };
    let b = city(&mut g, destination_owner, PlotId(width - 1));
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
fn foreign(g: &mut Game, b: CityId) {
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .cities
        .retain(|id| *id != b);
    g.players.get_mut(PlayerId(1)).unwrap().cities.push(b);
    g.cities.get_mut(b).unwrap().owner = PlayerId(1);
    let plot = g.cities.get(b).unwrap().plot;
    g.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
}
fn leader(g: &mut Game, id: u32, name: &str) {
    g.players.get_mut(PlayerId(id)).unwrap().leader = name.into();
}
fn improvements(g: &mut Game, b: CityId) {
    let owner = g.cities.get(b).unwrap().owner;
    for (plot, kind) in [(PlotId(2), "camp"), (PlotId(3), "pasture")] {
        g.cities.get_mut(b).unwrap().territory.insert(plot);
        let tile = g.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.improvement = Some(Improvement {
            kind: kind.into(),
            pillaged: false,
        });
    }
}
fn route(g: &mut Game, a: CityId, b: CityId, trader: UnitId) -> TradeRouteId {
    g.trade_routes.insert(trade::TradeRoute {
        owner: PlayerId(0),
        origin: a,
        destination: b,
        trader,
        path: (0..5).map(PlotId).collect(),
        path_domains: Vec::new(),
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    })
}
#[test]
fn cleopatra_both_directions_no_catalog_double_count() {
    let (r, mut g, a, b, u) = fixture(5);
    foreign(&mut g, b);
    leader(&mut g, 1, "cleopatra");
    let id = route(&mut g, a, b, u);
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).food,
        200
    );
    // Existing foreign passing-city income is a separate +1 gold.
    assert_eq!(trade::incoming_yields(&r, &g, b).gold, 300);
    leader(&mut g, 1, "teddy_roosevelt");
    leader(&mut g, 0, "cleopatra");
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).gold,
        700
    );
    assert_eq!(trade::incoming_yields(&r, &g, b).gold, 100);
}
#[test]
fn cree_domestic_foreign_incoming_and_combined_egypt() {
    let (r, mut g, a, b, u) = fixture(5);
    leader(&mut g, 0, "poundmaker");
    improvements(&mut g, b);
    let id = route(&mut g, a, b, u);
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).food,
        300
    );
    assert_eq!(trade::incoming_yields(&r, &g, b).gold, 200);
    foreign(&mut g, b);
    for plot in [PlotId(2), PlotId(3)] {
        g.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    }
    leader(&mut g, 1, "cleopatra");
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).food,
        400
    );
    assert_eq!(trade::incoming_yields(&r, &g, b).gold, 300);
    leader(&mut g, 0, "teddy_roosevelt");
    leader(&mut g, 1, "poundmaker");
    assert_eq!(trade::incoming_yields(&r, &g, b).gold, 300);
    g.board
        .get_mut(PlotId(2))
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(trade::incoming_yields(&r, &g, b).gold, 200);
    g.board.get_mut(PlotId(3)).unwrap().owner = Some(PlayerId(0));
    assert_eq!(trade::incoming_yields(&r, &g, b).gold, 100);
}
#[test]
fn dutch_incoming_outgoing_domestic_and_installed_trait_authority() {
    use c6_sim::civilization::{Ability, traits::Trait};
    let (mut r, mut g, a, b, u) = fixture(5);
    foreign(&mut g, b);
    leader(&mut g, 1, "wilhelmina");
    let id = route(&mut g, a, b, u);
    assert_eq!(trade::incoming_yields(&r, &g, b).culture, 200);
    r.leaders
        .get_mut("wilhelmina")
        .unwrap()
        .abilities
        .retain(|a| !matches!(a, Ability::Rule(Trait::RadioOranje)));
    assert_eq!(trade::incoming_yields(&r, &g, b).culture, 0);
    r.leaders
        .get_mut("teddy_roosevelt")
        .unwrap()
        .abilities
        .push(Ability::Rule(Trait::RadioOranje));
    leader(&mut g, 1, "teddy_roosevelt");
    assert_eq!(trade::incoming_yields(&r, &g, b).culture, 200);
    leader(&mut g, 0, "wilhelmina");
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).culture,
        200
    );
    g.cities.get_mut(b).unwrap().owner = PlayerId(0);
    assert_eq!(trade::incoming_yields(&r, &g, b).culture, 0);
}
#[test]
fn portuguese_multiplier_applies_only_to_origin() {
    let (r, mut g, a, b, u) = fixture(5);
    foreign(&mut g, b);
    g.players.get_mut(PlayerId(0)).unwrap().civilization = "portugal".into();
    leader(&mut g, 1, "cleopatra");
    let id = route(&mut g, a, b, u);
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).food,
        300
    );
    assert_eq!(trade::incoming_yields(&r, &g, b).gold, 300);
}
#[test]
fn cancelled_captured_and_dead_traders_never_pay() {
    let (r, mut g, a, b, u) = fixture(5);
    foreign(&mut g, b);
    leader(&mut g, 1, "cleopatra");
    let id = route(&mut g, a, b, u);
    g.units.get_mut(u).unwrap().hp = 0;
    assert_eq!(trade::incoming_yields(&r, &g, b), Yields::ZERO);
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()),
        Yields::ZERO
    );
    g.units.get_mut(u).unwrap().hp = 100;
    g.cities.get_mut(a).unwrap().owner = PlayerId(1);
    assert_eq!(trade::incoming_yields(&r, &g, b), Yields::ZERO);
    trade::city_owner_changed(&mut g, a);
    assert!(g.trade_routes.is_empty());
    assert_eq!(trade::incoming_yields(&r, &g, b), Yields::ZERO);
}
#[test]
fn city_queries_and_owned_income_aggregate_remain_actual() {
    let (r, mut g, a, b, u) = fixture(5);
    foreign(&mut g, b);
    g.cities.get_mut(b).unwrap().amenities_bonus = 1;
    leader(&mut g, 0, "poundmaker");
    leader(&mut g, 1, "cleopatra");
    improvements(&mut g, b);
    let before_a = c6_sim::query::city_yields(&r, &g, a);
    let before_b = c6_sim::query::city_yields(&r, &g, b);
    route(&mut g, a, b, u);
    assert_eq!(
        c6_sim::query::city_yields(&r, &g, a).food - before_a.food,
        400
    );
    assert_eq!(
        c6_sim::query::city_yields(&r, &g, b).gold - before_b.gold,
        300
    );
    let mut sim = Simulator {
        rules: std::sync::Arc::new(r),
        game: g,
    };
    let own = sim.player_view().unwrap();
    assert_eq!(own.player(), PlayerId(0));
    assert_eq!(own.trade_capacity(), 1);
    let route_food = |view: &c6_sim::player_view::PlayerView<'_>| {
        view.trade_routes()
            .next()
            .unwrap()
            .owned
            .unwrap()
            .yields
            .food
    };
    assert_eq!(route_food(&own), 400);
    let p = sim.game.players.get_mut(PlayerId(0)).unwrap();
    p.visible.remove(&PlotId(2));
    p.visible.remove(&PlotId(3));
    assert_eq!(route_food(&sim.player_view().unwrap()), 400);
    sim.game.active_player = PlayerId(1);
    let other = sim.player_view().unwrap();
    assert!(other.trade_routes().next().unwrap().owned.is_none());
    assert_eq!(
        c6_sim::query::city_yields(&sim.rules, &sim.game, a).food - before_a.food,
        400
    );
}
#[test]
fn preview_does_not_disclose_hidden_improvements() {
    let (r, mut g, _a, b, u) = fixture(5);
    foreign(&mut g, b);
    leader(&mut g, 0, "poundmaker");
    improvements(&mut g, b);
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.known_plots
        .insert(PlotId(4), g.board.get(PlotId(4)).unwrap().clone());
    p.visible = g.board.ids().collect();
    let visible = trade::preview(&r, &g, PlayerId(0), u, b).unwrap();
    assert!(visible.yields_complete);
    assert_eq!(visible.yields.food, 200);
    g.players.get_mut(PlayerId(0)).unwrap().visible = [PlotId(0), PlotId(4)].into();
    let first = trade::preview(&r, &g, PlayerId(0), u, b).unwrap();
    assert_eq!(first.yields.food, 0);
    assert!(!first.yields_complete);
    g.board.get_mut(PlotId(2)).unwrap().improvement = None;
    assert_eq!(
        first.yields,
        trade::preview(&r, &g, PlayerId(0), u, b).unwrap().yields
    );
}
#[test]
fn destination_turn_credits_gold_and_culture_research_and_callback() {
    use c6_sim::{
        civilization::{Ability, traits::Trait},
        engine::{Command as EngineCommand, Simulator},
    };
    use std::sync::Arc;
    let (mut r, mut g, a, b, u) = fixture(5);
    foreign(&mut g, b);
    g.cities.get_mut(b).unwrap().amenities_bonus = 1;
    // A custom definition proves behavior follows installed rules, not names.
    r.leaders
        .get_mut("teddy_roosevelt")
        .unwrap()
        .abilities
        .extend([
            Ability::Rule(Trait::MediterraneanBride),
            Ability::Rule(Trait::RadioOranje),
        ]);
    route(&mut g, a, b, u);
    g.active_player = PlayerId(1);
    for (_, p) in g.players.iter_mut() {
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
    }
    let mut control_game = g.clone();
    control_game.trade_routes = Default::default();
    let rules = Arc::new(r);
    let mut sim = Simulator {
        rules: rules.clone(),
        game: g,
    };
    let mut control = Simulator {
        rules,
        game: control_game,
    };
    // Arrange this route's +2 culture as the civic completion trigger.
    let cost = c6_sim::research::full_cost(
        &sim.rules,
        &sim.game,
        c6_sim::research::ResearchKind::Civic,
        "code_of_laws",
    )
    .unwrap();
    let base_culture = c6_sim::query::city_yields(&control.rules, &control.game, b).culture;
    for candidate in [&mut sim, &mut control] {
        candidate
            .game
            .players
            .get_mut(PlayerId(1))
            .unwrap()
            .civic_research
            .investments
            .insert("code_of_laws".into(), (cost - base_culture - 100).max(0));
    }
    let before = sim.game.players.get(PlayerId(1)).unwrap().gold.cents();
    let control_before = control.game.players.get(PlayerId(1)).unwrap().gold.cents();
    for candidate in [&mut sim, &mut control] {
        candidate
            .execute(
                PlayerId(1),
                EngineCommand::SetProduction {
                    city: b,
                    production: Production::Unit("warrior".into()),
                },
            )
            .unwrap();
    }
    let settle_destination = |sim: &mut Simulator| {
        sim.execute(PlayerId(1), EngineCommand::EndTurn).unwrap();
        super::end_free_cities_turn(sim);
        sim.execute(
            PlayerId(0),
            EngineCommand::SetProduction {
                city: a,
                production: Production::Unit("warrior".into()),
            },
        )
        .unwrap();
        sim.execute(PlayerId(0), EngineCommand::EndTurn).unwrap()
    };
    let report = settle_destination(&mut sim);
    assert_eq!(
        report
            .events
            .iter()
            .filter(|event| event.as_str() == "Completed civic code_of_laws")
            .count(),
        1
    );
    settle_destination(&mut control);
    assert_eq!(
        (sim.game.players.get(PlayerId(1)).unwrap().gold.cents() - before)
            - (control.game.players.get(PlayerId(1)).unwrap().gold.cents() - control_before),
        300
    );
    assert!(
        sim.game
            .players
            .get(PlayerId(1))
            .unwrap()
            .civics
            .contains("code_of_laws")
    );
    assert!(
        !control
            .game
            .players
            .get(PlayerId(1))
            .unwrap()
            .civics
            .contains("code_of_laws")
    );
}
#[test]
fn explicit_cancel_and_pillage_remove_recipient_income() {
    let (r, mut g, a, b, u) = fixture(5);
    foreign(&mut g, b);
    leader(&mut g, 1, "cleopatra");
    let id = route(&mut g, a, b, u);
    trade::cancel(&mut g, id);
    assert_eq!(trade::incoming_yields(&r, &g, b), Yields::ZERO);
    let id = route(&mut g, a, b, u);
    let raider = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "warrior".into(),
        plot: PlotId(0),
        hp: 100,
        ..Default::default()
    });
    trade::plunder(&r, &mut g, PlayerId(1), raider, id);
    assert_eq!(trade::incoming_yields(&r, &g, b), Yields::ZERO);
    assert!(!g.units.contains(u));
}
#[test]
fn cree_trait_removal_and_custom_recipient_recompute_without_saved_bonus() {
    use c6_sim::civilization::{Ability, traits::Trait};
    let (mut r, mut g, a, b, u) = fixture(5);
    foreign(&mut g, b);
    leader(&mut g, 0, "poundmaker");
    leader(&mut g, 1, "poundmaker");
    improvements(&mut g, b);
    let id = route(&mut g, a, b, u);
    r.leaders
        .get_mut("poundmaker")
        .unwrap()
        .abilities
        .retain(|a| !matches!(a, Ability::Rule(Trait::FavorableTerms)));
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).food,
        0
    );
    assert_eq!(trade::incoming_yields(&r, &g, b).gold, 100);
    r.leaders
        .get_mut("teddy_roosevelt")
        .unwrap()
        .abilities
        .extend([
            Ability::Rule(Trait::FavorableTerms),
            Ability::Rule(Trait::MediterraneanBride),
        ]);
    leader(&mut g, 1, "teddy_roosevelt");
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()).food,
        200
    );
    assert_eq!(trade::incoming_yields(&r, &g, b).gold, 500);
}
#[test]
fn origin_turn_settles_combined_cree_and_egypt_food() {
    use c6_sim::engine::{Command as EngineCommand, Simulator};
    use std::sync::Arc;
    let (r, mut g, a, b, u) = fixture(5);
    foreign(&mut g, b);
    leader(&mut g, 0, "poundmaker");
    leader(&mut g, 1, "cleopatra");
    improvements(&mut g, b);
    route(&mut g, a, b, u);
    for (_, p) in g.players.iter_mut() {
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
    }
    let mut baseline = g.clone();
    baseline.trade_routes = Default::default();
    let rules = Arc::new(r);
    let mut sim = Simulator {
        rules: rules.clone(),
        game: g,
    };
    let mut control = Simulator {
        rules,
        game: baseline,
    };
    for candidate in [&mut sim, &mut control] {
        candidate
            .execute(
                PlayerId(0),
                EngineCommand::SetProduction {
                    city: a,
                    production: Production::Unit("warrior".into()),
                },
            )
            .unwrap();
        super::owner_activation::next_activation(candidate, PlayerId(0));
    }
    assert_eq!(
        sim.game.cities.get(a).unwrap().food.raw_q8()
            - control.game.cities.get(a).unwrap().food.raw_q8(),
        4 * 256
    );
}
#[test]
fn current_war_and_dead_recipient_stop_both_income_endpoints() {
    let (r, mut g, a, b, u) = fixture(5);
    foreign(&mut g, b);
    leader(&mut g, 1, "cleopatra");
    let id = route(&mut g, a, b, u);
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    assert_eq!(trade::incoming_yields(&r, &g, b), Yields::ZERO);
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()),
        Yields::ZERO
    );
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = false;
    g.players.get_mut(PlayerId(1)).unwrap().alive = false;
    assert_eq!(trade::incoming_yields(&r, &g, b), Yields::ZERO);
    assert_eq!(
        trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()),
        Yields::ZERO
    );
}

fn establish_wisselbanken_route(
    rules: Ruleset,
    game: Game,
    trader: UnitId,
    destination: CityId,
) -> (Simulator, TradeRouteId) {
    let actor = PlayerId(0);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let player = sim.game.players.get_mut(actor).unwrap();
    player
        .civics
        .extend(["political_philosophy".into(), "diplomatic_service".into()]);
    player.free_configuration = true;
    sim.execute(
        actor,
        Command::SetGovernment {
            government: "classical_republic".into(),
        },
    )
    .unwrap();
    configuration_fixture::select(&mut sim, actor, &["wisselbanken"]);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let destination_plot = sim.game.cities.get(destination).unwrap().plot;
    let destination_snapshot = sim.game.board.get(destination_plot).unwrap().clone();
    let player = sim.game.players.get_mut(actor).unwrap();
    player
        .known_plots
        .insert(destination_plot, destination_snapshot);
    sim.execute(
        actor,
        Command::System(SystemCommand::Trade(trade::Command::Establish {
            trader,
            destination,
        })),
    )
    .unwrap();
    let id = sim.game.trade_routes.iter().next().unwrap().0;
    (sim, id)
}

fn assert_wisselbanken_endpoint_yields(sim: &Simulator, id: TradeRouteId, each: i32) {
    let route = sim.game.trade_routes.get(id).unwrap();
    for (endpoint, yields) in [
        ("origin", trade::route_yields(&sim.rules, &sim.game, route)),
        (
            "destination",
            trade::incoming_yields(&sim.rules, &sim.game, route.destination),
        ),
    ] {
        assert_eq!((yields.food, yields.production), (each, each), "{endpoint}");
    }
}

#[test]
fn wisselbanken_recomputes_both_route_endpoints_when_suzerainty_changes() {
    let (rules, mut game, origin, destination, trader) = fixture_with_city_states(5, 1);
    let (actor, rival) = (PlayerId(0), PlayerId(1));
    let city_state = game.cities.get(destination).unwrap().owner;
    city(&mut game, rival, PlotId(2));
    for id in [actor, rival] {
        let player = game.players.get_mut(id).unwrap();
        player.met.insert(city_state);
        player.envoys.insert(city_state, 2);
        player.unassigned_envoys = if id == actor { 1 } else { 2 };
    }
    game.players
        .get_mut(city_state)
        .unwrap()
        .met
        .extend([actor, rival]);
    game.systems.diplomacy.first_meet_envoys.clear();
    let (mut sim, id) = establish_wisselbanken_route(rules, game, trader, destination);
    assert_eq!(diplomacy::suzerain(&sim.game, city_state), None);
    assert_wisselbanken_endpoint_yields(&sim, id, 0);

    let envoy = Command::System(SystemCommand::Diplomacy(diplomacy::Command::SendEnvoy {
        city_state,
    }));
    sim.execute(actor, envoy.clone()).unwrap();
    assert_eq!(diplomacy::suzerain(&sim.game, city_state), Some(actor));
    assert_wisselbanken_endpoint_yields(&sim, id, 200);

    let player = sim.game.players.get_mut(actor).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    sim.execute(
        actor,
        Command::SetProduction {
            city: origin,
            production: Production::Unit("warrior".into()),
        },
    )
    .unwrap();
    super::owner_activation::next_activation(&mut sim, actor);
    assert!(sim.game.trade_routes.get(id).unwrap().path_index > 0);
    sim.execute(actor, Command::EndTurn).unwrap();
    sim.execute(rival, envoy.clone()).unwrap();
    assert_eq!(diplomacy::suzerain(&sim.game, city_state), None);
    assert_wisselbanken_endpoint_yields(&sim, id, 0);
    sim.execute(rival, envoy).unwrap();
    assert_eq!(diplomacy::suzerain(&sim.game, city_state), Some(rival));
    assert_wisselbanken_endpoint_yields(&sim, id, 0);
}

#[test]
fn wisselbanken_keeps_bilateral_ally_yields_and_alliance_points() {
    let (rules, mut game, _, destination, trader) = fixture(5);
    let (actor, ally) = (PlayerId(0), PlayerId(1));
    foreign(&mut game, destination);
    game.systems.diplomacy.alliances.insert(
        Diplomacy::key(actor, ally),
        diplomacy::Alliance {
            a: actor,
            b: ally,
            kind: diplomacy::AllianceKind::Military,
            experience: 0,
            until: game.turn + 10,
            boost_elapsed: 0,
        },
    );
    let (sim, id) = establish_wisselbanken_route(rules, game, trader, destination);
    assert_wisselbanken_endpoint_yields(&sim, id, 200);
    assert_eq!(
        c6_sim::ordinary_content::alliance_points_per_turn(&sim.rules, &sim.game, actor),
        25
    );
}
