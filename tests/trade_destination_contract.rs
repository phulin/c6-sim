use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command as EngineCommand, Simulator,
    action_space::Availability,
    content::stock_ruleset,
    engine::Error,
    hex::Board,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    trade::{self, Command},
    visibility,
};
fn fixture(width: u32) -> (Ruleset, Game, CityId, CityId, UnitId) {
    route_fixture(
        Board::new(width, 1, false, Plot::default()),
        PlotId(0),
        PlotId(width - 1),
    )
}

fn route_fixture(
    board: Board,
    origin: PlotId,
    destination: PlotId,
) -> (Ruleset, Game, CityId, CityId, UnitId) {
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
    g.board = board;
    g.units = Default::default();
    g.cities = Default::default();
    g.districts = Default::default();
    g.trade_routes = Default::default();
    g.systems.trade = Default::default();
    g.systems.geography = Default::default();
    g.systems.environment = Default::default();
    g.systems.civilization = Default::default();
    for (id, peer) in [(PlayerId(0), PlayerId(1)), (PlayerId(1), PlayerId(0))] {
        let p = g.players.get_mut(id).unwrap();
        p.units.clear();
        p.known_plots.clear();
        p.cities.clear();
        p.capital = None;
        p.civilization = "america".into();
        p.leader = "teddy_roosevelt".into();
        p.visible = g.board.ids().collect();
        p.discovered = (*p.visible).clone();
        p.civics.insert("foreign_trade".into());
        p.met.insert(peer);
    }
    let a = city(&mut g, PlayerId(0), origin);
    let b = city(&mut g, PlayerId(0), destination);
    let u = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: "trader".into(),
        plot: origin,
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

fn simulator(rules: &Ruleset, game: &Game) -> Simulator {
    Simulator {
        rules: rules.clone().into(),
        game: game.clone(),
    }
}

fn allows(rules: &Ruleset, game: &Game, order: &EngineCommand) -> bool {
    simulator(rules, game)
        .player_view()
        .unwrap()
        .allows(order)
        .unwrap()
}

fn command(trader: UnitId, destination: CityId) -> EngineCommand {
    EngineCommand::System(SystemCommand::Trade(Command::Establish {
        trader,
        destination,
    }))
}

fn assert_route_available(
    rules: &Ruleset,
    game: &Game,
    trader: UnitId,
    destination: CityId,
    available: bool,
) {
    let sim = simulator(rules, game);
    let actor = PlayerId(0);
    let view = sim.player_view().unwrap();
    let order = Command::Establish {
        trader,
        destination,
    };
    let checked = command(trader, destination);
    assert_eq!(view.trade_options(trader).contains(&order), available);
    assert_eq!(view.trade_orders().contains(&order), available);
    assert_eq!(view.allows(&checked).unwrap(), available);
    assert_eq!(sim.validate(actor, &checked).is_ok(), available);
    assert_eq!(
        trade::preview(rules, game, actor, trader, destination).is_ok(),
        available
    );
}

fn remember_foreign(g: &mut Game, destination: CityId) {
    let plot = g.cities.get(destination).unwrap().plot;
    g.cities.get_mut(destination).unwrap().owner = PlayerId(1);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .cities
        .retain(|c| *c != destination);
    g.players
        .get_mut(PlayerId(1))
        .unwrap()
        .cities
        .push(destination);
    g.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    visibility::refresh_visibility(&stock_ruleset(), g);
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.visible.remove(&plot);
    p.known_plots
        .insert(plot, g.board.get(plot).unwrap().clone());
    assert_eq!(p.known_plots[&plot].city, Some(destination));
}
#[test]
fn remembered_removed_destination_is_not_a_selectable_order_and_memory_survives() {
    let (r, mut live, _, destination, trader) = fixture(5);
    remember_foreign(&mut live, destination);
    let mut removed = live.clone();
    let plot = removed.cities.get(destination).unwrap().plot;
    removed.cities.remove(destination);
    removed.board.get_mut(plot).unwrap().city = None;
    removed.players.get_mut(PlayerId(1)).unwrap().cities.clear();
    let before = serde_json::to_value(&removed).unwrap();
    let live_sim = simulator(&r, &live);
    let mut removed_sim = Simulator {
        rules: r.into(),
        game: removed,
    };
    let a = live_sim.player_view().unwrap();
    let b = removed_sim.player_view().unwrap();
    let order = command(trader, destination);
    assert!(a.allows(&order).unwrap());
    assert_eq!(
        live_sim
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&order),
        Some(&Availability::Known)
    );
    assert!(!b.allows(&order).unwrap());
    assert_eq!(b.known_plot(plot).unwrap().city, Some(destination));
    assert!(!b.is_visible(plot));
    assert!(
        b.entity_knowledge()
            .is_none_or(|facts| facts.cities.current(destination).is_none())
    );
    assert_eq!(
        serde_json::to_value(a.known_plots().collect::<Vec<_>>()).unwrap(),
        serde_json::to_value(b.known_plots().collect::<Vec<_>>()).unwrap()
    );
    assert_eq!(
        serde_json::to_value(a.owned_units().collect::<Vec<_>>()).unwrap(),
        serde_json::to_value(b.owned_units().collect::<Vec<_>>()).unwrap()
    );
    assert_eq!(before, serde_json::to_value(&removed_sim.game).unwrap());
    assert!(removed_sim.execute(PlayerId(0), order).is_err());
    assert_eq!(before, serde_json::to_value(&removed_sim.game).unwrap());
}
#[test]
fn current_permissions_track_capacity_war_path_control_and_owned_origin_transfer() {
    let (r, mut g, from, destination, trader) = fixture(5);
    remember_foreign(&mut g, destination);
    let order = command(trader, destination);
    let offered = |g: &Game| allows(&r, g, &order);
    assert!(offered(&g));
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    assert!(!offered(&g));
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = false;
    g.board.get_mut(PlotId(2)).unwrap().terrain = Terrain::Mountain;
    assert!(!offered(&g));
    g.board.get_mut(PlotId(2)).unwrap().terrain = Terrain::Grassland;
    assert!(offered(&g));
    // A changed endpoint owner is checked live, without replacing remembered ownership.
    let old = g.players.get(PlayerId(0)).unwrap().known_plots.clone();
    g.cities.get_mut(destination).unwrap().owner = PlayerId(0);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .cities
        .push(destination);
    g.players.get_mut(PlayerId(1)).unwrap().cities.clear();
    assert!(offered(&g));
    assert_eq!(
        serde_json::to_value(old).unwrap(),
        serde_json::to_value(&g.players.get(PlayerId(0)).unwrap().known_plots).unwrap()
    );
    let transfer = EngineCommand::System(SystemCommand::Trade(Command::ChangeOrigin {
        trader,
        city: destination,
    }));
    assert!(allows(&r, &g, &transfer));
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .modifiers
        .push(c6_sim::modifier::Modifier {
            target: c6_sim::modifier::Target::Player,
            condition: c6_sim::modifier::Condition::Always,
            effect: c6_sim::modifier::Effect::TradeCapacity(-1),
        });
    assert!(!offered(&g));
    assert!(allows(&r, &g, &transfer));
    g.players.get_mut(PlayerId(0)).unwrap().modifiers.clear();
    trade::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::Establish {
            trader,
            destination,
        },
    );
    assert!(!offered(&g));
    assert_eq!(g.trade_routes.iter().next().unwrap().1.origin, from);
}
#[test]
fn permissions_omit_unremembered_cities() {
    let (r, mut g, _, destination, trader) = fixture(5);
    remember_foreign(&mut g, destination);
    let plot = g.cities.get(destination).unwrap().plot;
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .known_plots
        .get_mut(&plot)
        .unwrap()
        .city = None;
    let sim = simulator(&r, &g);
    let view = sim.player_view().unwrap();
    assert!(view.known_plot(plot).unwrap().city.is_none());
    assert!(!view.allows(&command(trader, destination)).unwrap());
    assert!(!view.trade_options(trader).contains(&Command::Establish {
        trader,
        destination
    }));
}
#[test]
fn all_advertised_trade_orders_submit_with_unchanged_rng_and_identity() {
    let (r, g, origin, destination, trader) = fixture(5);
    let sim = simulator(&r, &g);
    let orders = sim.player_view().unwrap().trade_options(trader);
    assert!(orders.contains(&Command::Establish {
        trader,
        destination
    }));
    for order in orders {
        let expected = match order {
            Command::Establish { destination, .. } => {
                Some(trade::find_itinerary(&r, &g, PlayerId(0), origin, destination).unwrap())
            }
            Command::ChangeOrigin { .. } => None,
        };
        let mut sim = Simulator {
            rules: r.clone().into(),
            game: g.clone(),
        };
        let rng = serde_json::to_value(&sim.game.rng).unwrap();
        sim.execute(
            PlayerId(0),
            EngineCommand::System(SystemCommand::Trade(order.clone())),
        )
        .unwrap();
        assert_eq!(rng, serde_json::to_value(&sim.game.rng).unwrap());
        assert!(sim.game.units.contains(trader));
        let unit = sim.game.units.get(trader).unwrap();
        assert_eq!(unit.owner, PlayerId(0));
        assert!(unit.movement.is_empty());
        match order {
            Command::Establish { destination, .. } => {
                let routes: Vec<_> = sim.game.trade_routes.iter().collect();
                assert_eq!(routes.len(), 1);
                let (id, route) = routes[0];
                assert_eq!(id, TradeRouteId(0));
                assert_eq!(route.owner, PlayerId(0));
                assert_eq!(route.origin, origin);
                assert_eq!(route.destination, destination);
                assert_eq!(route.trader, trader);
                let expected = expected.unwrap();
                assert_eq!(route.path, expected.path);
                assert_eq!(route.path_domains, expected.domains);
                assert_eq!(route.path, (0..5).map(PlotId).collect::<Vec<_>>());
                assert!(
                    route
                        .path_domains
                        .iter()
                        .all(|d| *d == trade::RouteDomain::Land)
                );
                assert_eq!(route.path_index, 1);
                assert!(!route.returning);
                assert_eq!(route.elapsed_turns, 1);
                assert_eq!(unit.plot, route.path[1]);
            }
            Command::ChangeOrigin { city, .. } => {
                assert_eq!(unit.plot, g.cities.get(city).unwrap().plot);
                assert!(sim.game.trade_routes.is_empty());
                assert_eq!(unit.standing_order, StandingOrder::None);
                assert!(!unit.fortified);
            }
        }
    }
}

#[test]
fn remembered_former_owned_city_does_not_reappear_as_destination() {
    let (r, mut g, _, destination, trader) = fixture(5);
    visibility::refresh_visibility(&r, &mut g);
    let plot = g.cities.get(destination).unwrap().plot;
    g.cities.remove(destination);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .cities
        .retain(|c| *c != destination);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&plot);
    g.board.get_mut(plot).unwrap().city = None;
    let sim = simulator(&r, &g);
    let view = sim.player_view().unwrap();
    assert_eq!(view.known_plot(plot).unwrap().city, Some(destination));
    assert!(view.owned_city(destination).is_none());
    assert!(!view.allows(&command(trader, destination)).unwrap());
}

#[test]
fn congress_and_civilization_destination_restrictions_share_admission() {
    let (r, mut g, _, destination, trader) = fixture(5);
    remember_foreign(&mut g, destination);
    let order = command(trader, destination);
    let offered = |g: &Game| allows(&r, g, &order);
    g.systems.congress.active.push(c6_sim::congress::Enactment {
        resolution: c6_sim::congress::Resolution::TradePolicy,
        side: c6_sim::congress::Side::B,
        target: c6_sim::congress::Target::Player(PlayerId(1)),
        expires: g.turn + 2,
    });
    assert!(!offered(&g));
    g.turn += 2;
    assert!(offered(&g));
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.civilization = "portugal".into();
    p.leader = "joao_iii".into();
    assert!(!offered(&g));
    assert!(
        trade::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Establish {
                trader,
                destination
            }
        )
        .is_err()
    );
}

#[test]
fn guessed_unknown_endpoint_ids_reject_identically_without_state_or_rng_changes() {
    let (r, mut g, _, destination, trader) = fixture(5);
    remember_foreign(&mut g, destination);
    let plot = g.cities.get(destination).unwrap().plot;
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .known_plots
        .get_mut(&plot)
        .unwrap()
        .city = None;
    let mut live = Simulator {
        rules: r.clone().into(),
        game: g.clone(),
    };
    g.cities.remove(destination);
    let mut absent = Simulator {
        rules: r.into(),
        game: g,
    };
    let order = command(trader, destination);
    let mut errors = Vec::new();
    for sim in [&mut live, &mut absent] {
        let before = sim.snapshot_json().unwrap();
        assert!(!sim.player_view().unwrap().allows(&order).unwrap());
        errors.push(format!(
            "{:?}",
            sim.execute(PlayerId(0), order.clone()).unwrap_err()
        ));
        assert_eq!(before, sim.snapshot_json().unwrap());
    }
    assert_eq!(errors[0], errors[1]);
    assert_eq!(errors[0], "Invalid(\"trade destination unavailable\")");
}

#[test]
fn trade_destination_identity_requires_the_city_id_at_its_own_plot() {
    let (rules, mut game, origin, destination, trader) = fixture(5);
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    remember_foreign(&mut game, destination);

    let plot = game.cities.get(destination).unwrap().plot;
    let mut mischarted = game.clone();
    let known = &mut mischarted.players.get_mut(actor).unwrap().known_plots;
    let snapshot = known.remove(&plot).unwrap();
    known.insert(PlotId(2), snapshot);

    for at_war in [false, true] {
        mischarted.diplomacy.relation_mut(actor, rival).at_war = at_war;
        assert_route_available(&rules, &mischarted, trader, destination, false);
        let mut sim = simulator(&rules, &mischarted);
        let before = sim.snapshot_json().unwrap();
        assert_eq!(
            sim.execute(actor, command(trader, destination))
                .unwrap_err(),
            Error::Invalid("trade destination unavailable".into())
        );
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }

    assert_route_available(&rules, &game, trader, destination, true);
    let mut sim = simulator(&rules, &game);
    sim.execute(actor, command(trader, destination)).unwrap();
    let (_, route) = sim.game.trade_routes.iter().next().unwrap();
    assert_eq!((route.origin, route.destination), (origin, destination));
}

#[test]
fn roster_entries_do_not_grant_permission_over_foreign_or_missing_units() {
    let (r, mut g, _, destination, trader) = fixture(5);
    let foreign = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "trader".into(),
        plot: PlotId(0),
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .extend([foreign, UnitId(u32::MAX)]);
    let sim = simulator(&r, &g);
    let view = sim.player_view().unwrap();
    assert!(view.trade_options(trader).contains(&Command::Establish {
        trader,
        destination
    }));
    let missing = UnitId(u32::MAX);
    for invalid in [foreign, missing] {
        assert!(view.trade_options(invalid).is_empty());
        assert!(!view.allows(&command(invalid, destination)).unwrap());
    }
    assert_eq!(
        view.owned_units().map(|(id, _)| id).collect::<Vec<_>>(),
        [trader]
    );
}

#[test]
fn shared_origin_menus_preserve_roster_order_and_endpoint_knowledge() {
    let (r, mut g, origin, far, trader) = fixture(35);
    let actor = PlayerId(0);
    let relay = city(&mut g, actor, PlotId(14));
    let hidden = city(&mut g, actor, PlotId(28));
    trade::establish_post(&r, &mut g, relay, actor);
    trade::establish_post(&r, &mut g, hidden, actor);
    let same_origin = g.units.insert(g.units.get(trader).unwrap().clone());
    let other_origin = g.units.insert(Unit {
        plot: PlotId(14),
        ..g.units.get(trader).unwrap().clone()
    });
    let player = g.players.get_mut(actor).unwrap();
    player.units = vec![same_origin, other_origin, trader];
    player.cities = vec![origin, relay, far, hidden];
    player.visible.remove(&PlotId(28));
    player.discovered.remove(&PlotId(28));

    let mut expected = Vec::new();
    for trader in player.units.clone() {
        for destination in [origin, far, relay, hidden] {
            let order = Command::Establish {
                trader,
                destination,
            };
            if trade::validate(&r, &g, actor, &order).is_ok() {
                expected.push(order);
            }
        }
        for city in [origin, relay, far, hidden] {
            let order = Command::ChangeOrigin { trader, city };
            if trade::validate(&r, &g, actor, &order).is_ok() {
                expected.push(order);
            }
        }
    }
    assert!(expected.contains(&Command::Establish {
        trader,
        destination: hidden,
    }));
    assert!(!expected.contains(&Command::Establish {
        trader,
        destination: far,
    }));
    let sim = simulator(&r, &g);
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.owned_units()
            .flat_map(|(id, _)| view.trade_options(id))
            .collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn destination_port_permission_does_not_extend_to_other_cities() {
    let (r, mut g, _, harbor_city, trader) = fixture(13);
    let actor = PlayerId(0);
    let other_city = city(&mut g, PlayerId(1), PlotId(11));
    let remembered = g.board.get(PlotId(11)).unwrap().clone();
    for x in 1..10 {
        g.board.get_mut(PlotId(x)).unwrap().terrain = Terrain::Coast;
    }
    let player = g.players.get_mut(actor).unwrap();
    player.known_plots.insert(PlotId(11), remembered);
    player.technologies.insert("shipbuilding".into());
    let harbor = g.districts.insert(District {
        city: harbor_city,
        kind: DistrictKind::Harbor,
        plot: PlotId(9),
        ..Default::default()
    });
    g.board.get_mut(PlotId(9)).unwrap().district = Some(harbor);
    assert_route_available(&r, &g, trader, harbor_city, true);
    assert_route_available(&r, &g, trader, other_city, false);

    trade::establish_post(&r, &mut g, harbor_city, actor);
    assert_route_available(&r, &g, trader, harbor_city, true);
    assert_route_available(&r, &g, trader, other_city, true);
    for kind in [
        DistrictKind::Harbor,
        DistrictKind::RoyalNavyDockyard,
        DistrictKind::Cothon,
    ] {
        let district = g.districts.get_mut(harbor).unwrap();
        district.kind = kind.into();
        district.construction = c6_sim::production::ConstructionStatus::Complete;
        district.pillaged = true;
        assert_route_available(&r, &g, trader, other_city, true);
        let district = g.districts.get_mut(harbor).unwrap();
        district.pillaged = false;
        district.construction = c6_sim::production::ConstructionStatus::Placed;
        assert_route_available(&r, &g, trader, other_city, true);
    }
}

#[test]
fn stock_trade_uses_plot_cost_and_neighbor_ties_for_domestic_and_foreign_routes() {
    let actor = PlayerId(0);
    let start = PlotId(4);
    let goal = PlotId(0);
    let west = PlotId(3);
    let north = PlotId(1);
    let mut board = Board::new(
        3,
        3,
        false,
        Plot {
            terrain: Terrain::Mountain,
            ..Default::default()
        },
    );
    for plot in [start, goal, west, north] {
        *board.get_mut(plot).unwrap() = Plot::default();
    }
    let (rules, mut game, origin, destination, trader) = route_fixture(board, start, goal);
    for foreign in [false, true] {
        if foreign {
            remember_foreign(&mut game, destination);
        }
        for plot in [west, north] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.road = c6_sim::RouteTier::None;
            tile.route_pillaged = false;
        }
        game.board.get_mut(west).unwrap().feature = Some(Feature::Woods);
        let tile = game.board.get_mut(north).unwrap();
        tile.feature = None;
        tile.hills = true;

        let find = |g: &Game| trade::find_path(&rules, g, actor, origin, destination).unwrap();
        assert_eq!(find(&game), [start, west, goal]);
        for feature in [
            Feature::BurningWoods,
            Feature::BurntWoods,
            Feature::BurningRainforest,
            Feature::BurntRainforest,
        ] {
            let tile = game.board.get_mut(north).unwrap();
            tile.hills = false;
            tile.feature = Some(feature);
            assert_eq!(find(&game), [start, west, goal]);
        }
        let tile = game.board.get_mut(north).unwrap();
        tile.road = c6_sim::RouteTier::Ancient;
        tile.route_pillaged = true;
        assert_eq!(find(&game), [start, north, goal]);
        game.board.get_mut(west).unwrap().road = c6_sim::RouteTier::Railroad;
        let chosen = [start, west, goal];
        assert_eq!(find(&game), chosen);
        assert_route_available(&rules, &game, trader, destination, true);
        assert_eq!(
            trade::preview(&rules, &game, actor, trader, destination)
                .unwrap()
                .path,
            chosen
        );
        let mut sim = simulator(&rules, &game);
        sim.execute(actor, command(trader, destination)).unwrap();
        assert_eq!(sim.game.trade_routes.iter().next().unwrap().1.path, chosen);
    }

    for plot in [west, north] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.road = c6_sim::RouteTier::None;
        tile.route_pillaged = false;
    }
    let dead_end = PlotId(8);
    game.board.get_mut(dead_end).unwrap().terrain = Terrain::Grassland;
    city(&mut game, actor, dead_end);
    assert_eq!(
        trade::find_path(&rules, &game, actor, origin, destination).unwrap(),
        [start, north, goal]
    );
}

#[test]
fn stock_trade_prefers_a_sea_detour_to_a_hard_domain_switch() {
    let actor = PlayerId(0);
    let start = PlotId(4);
    let walk = PlotId(5);
    let harbor_plot = PlotId(6);
    let goal = PlotId(7);
    let coast = [PlotId(9), PlotId(10)];
    let mut board = Board::new(
        4,
        3,
        false,
        Plot {
            terrain: Terrain::Mountain,
            ..Default::default()
        },
    );
    for plot in [start, walk, goal] {
        board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    }
    for plot in [harbor_plot, coast[0], coast[1]] {
        board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    let (rules, mut game, origin, destination, trader) = route_fixture(board, start, goal);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    let harbor = game.districts.insert(District {
        city: destination,
        kind: DistrictKind::Harbor,
        plot: harbor_plot,
        ..Default::default()
    });
    game.board.get_mut(harbor_plot).unwrap().district = Some(harbor);

    let find = |g: &Game| trade::find_path(&rules, g, actor, origin, destination).unwrap();
    assert_eq!(find(&game), [start, coast[0], coast[1], harbor_plot, goal]);
    game.board.get_mut(coast[1]).unwrap().terrain = Terrain::Mountain;
    assert_route_available(&rules, &game, trader, destination, true);
    assert_eq!(find(&game), [start, walk, harbor_plot, goal]);
}

#[test]
fn stock_trade_keeps_the_cheapest_parent_even_when_its_range_is_exhausted() {
    let width = 15;
    let plot = |x, y| PlotId(y * width + x);
    let start = plot(0, 2);
    let goal = plot(14, 2);
    let mut board = Board::new(
        width,
        3,
        false,
        Plot {
            terrain: Terrain::Mountain,
            ..Default::default()
        },
    );
    for x in 0..width {
        *board.get_mut(plot(x, 2)).unwrap() = Plot {
            terrain: Terrain::Grassland,
            hills: true,
            feature: Some(Feature::Woods),
            ..Default::default()
        };
    }
    for id in (1..=12)
        .map(|x| plot(x, 0))
        .chain([plot(0, 1), plot(12, 1)])
    {
        *board.get_mut(id).unwrap() = Plot {
            terrain: Terrain::Grassland,
            road: c6_sim::RouteTier::Ancient,
            ..Default::default()
        };
    }

    let (rules, mut game, origin, destination, trader) = route_fixture(board, start, goal);
    assert_route_available(&rules, &game, trader, destination, false);
    game.board.get_mut(plot(6, 0)).unwrap().terrain = Terrain::Mountain;
    assert_route_available(&rules, &game, trader, destination, true);
    assert_eq!(
        trade::find_path(&rules, &game, PlayerId(0), origin, destination).unwrap(),
        (0..width).map(|x| plot(x, 2)).collect::<Vec<_>>()
    );
}

#[test]
fn stock_trade_crosses_revealed_ocean_with_either_embarkation_unlock() {
    let actor = PlayerId(0);
    for technology in ["celestial_navigation", "shipbuilding"] {
        let (rules, mut game, _, destination, trader) = fixture(5);
        for x in 1..4 {
            game.board.get_mut(PlotId(x)).unwrap().terrain = Terrain::Ocean;
        }
        assert_route_available(&rules, &game, trader, destination, false);
        let player = game.players.get_mut(actor).unwrap();
        player.technologies.insert(technology.into());
        player.discovered.remove(&PlotId(2));
        assert_route_available(&rules, &game, trader, destination, false);
        game.players
            .get_mut(actor)
            .unwrap()
            .discovered
            .insert(PlotId(2));
        assert_route_available(&rules, &game, trader, destination, true);

        let mut sim = simulator(&rules, &game);
        sim.execute(actor, command(trader, destination)).unwrap();
        let route = trade::unit_route(&sim.game, trader).unwrap();
        assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(1));
        sim.game.turn += 1;
        trade::on_player_turn(&rules, &mut sim.game, actor);
        assert_eq!(sim.game.units.get(trader).unwrap().plot, PlotId(2));
        assert!(sim.game.trade_routes.contains(route));
    }
}

#[test]
fn stock_trade_range_counts_edges_and_accepts_exact_bounds() {
    for (max_edges, maritime) in [(15, false), (30, true)] {
        for edges in [max_edges, max_edges + 1] {
            let (rules, mut game, _, destination, trader) = fixture(edges + 1);
            if maritime {
                for x in 1..edges {
                    game.board.get_mut(PlotId(x)).unwrap().terrain = Terrain::Coast;
                }
                game.players
                    .get_mut(PlayerId(0))
                    .unwrap()
                    .technologies
                    .insert("celestial_navigation".into());
            }
            let rough_ground = game.board.get_mut(PlotId(edges - 1)).unwrap();
            rough_ground.hills = !maritime;
            rough_ground.feature = (!maritime).then_some(Feature::Woods);
            assert_route_available(&rules, &game, trader, destination, edges == max_edges);
        }
    }
}

#[test]
fn stock_destination_harbor_gives_exactly_three_edges_after_departure() {
    for (harbor_x, maritime_final_leg) in [(9, false), (30, false), (9, true), (30, true)] {
        for final_leg in [3, 4] {
            let (mut rules, mut game, _, destination, trader) = fixture(harbor_x + final_leg + 1);
            let actor = PlayerId(0);
            let last_water = if maritime_final_leg {
                harbor_x + final_leg - 1
            } else {
                harbor_x
            };
            for x in 1..=last_water {
                game.board.get_mut(PlotId(x)).unwrap().terrain = Terrain::Coast;
            }
            game.players
                .get_mut(actor)
                .unwrap()
                .technologies
                .insert("celestial_navigation".into());
            let plot = PlotId(harbor_x);
            let harbor = game.districts.insert(District {
                city: destination,
                kind: DistrictKind::Harbor,
                plot,
                ..Default::default()
            });
            game.board.get_mut(plot).unwrap().district = Some(harbor);
            assert_route_available(&rules, &game, trader, destination, final_leg == 3);
            // Authored range still starts a full land leg when an eligible
            // destination Harbor changes the route's traversal mode.
            if !maritime_final_leg {
                rules.id = "authored_trade_range_fixture".into();
                assert_route_available(&rules, &game, trader, destination, true);
            }
        }
    }
}

#[test]
fn stock_trade_options_do_not_use_an_unseen_new_harbor() {
    let (rules, mut game, _, destination, trader) = fixture(13);
    let actor = PlayerId(0);
    remember_foreign(&mut game, destination);
    for x in 1..10 {
        game.board.get_mut(PlotId(x)).unwrap().terrain = Terrain::Coast;
    }
    let plot = PlotId(9);
    let harbor = game.districts.insert(District {
        city: destination,
        kind: DistrictKind::Harbor,
        plot,
        ..Default::default()
    });
    game.board.get_mut(plot).unwrap().district = Some(harbor);
    let remembered = game.board.get(plot).unwrap().clone();
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.insert("celestial_navigation".into());
    player.visible.remove(&plot);
    assert!(player.discovered.contains(&plot));
    assert_route_available(&rules, &game, trader, destination, false);
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(plot, remembered);
    assert_route_available(&rules, &game, trader, destination, true);
}

#[test]
fn stale_offered_establish_orders_reject_without_state_or_rng_changes() {
    let (r, g, origin, destination, trader) = fixture(5);
    let order = command(trader, destination);
    assert!(allows(&r, &g, &order));
    let mut stale_states = Vec::new();
    let mut missing_trader = g.clone();
    missing_trader.units.remove(trader);
    stale_states.push(missing_trader);
    let mut exhausted = g.clone();
    exhausted.units.get_mut(trader).unwrap().movement = c6_sim::MovementPoints::ZERO;
    stale_states.push(exhausted);
    let mut transferred_origin = g.clone();
    transferred_origin.cities.get_mut(origin).unwrap().owner = PlayerId(1);
    stale_states.push(transferred_origin);
    let mut removed = g.clone();
    removed.cities.remove(destination);
    stale_states.push(removed);
    let mut blocked = g.clone();
    blocked.board.get_mut(PlotId(2)).unwrap().terrain = Terrain::Mountain;
    stale_states.push(blocked);
    let mut no_capacity = g.clone();
    no_capacity
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .modifiers
        .push(c6_sim::modifier::Modifier {
            target: c6_sim::modifier::Target::Player,
            condition: c6_sim::modifier::Condition::Always,
            effect: c6_sim::modifier::Effect::TradeCapacity(-1),
        });
    stale_states.push(no_capacity);
    let mut war = g.clone();
    remember_foreign(&mut war, destination);
    assert!(allows(&r, &war, &order));
    war.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    stale_states.push(war);
    for (case, state) in stale_states.into_iter().enumerate() {
        for stale_order in [
            order.clone(),
            EngineCommand::System(SystemCommand::EstablishTradeRoute {
                from: origin,
                to: destination,
            }),
        ] {
            let mut sim = Simulator {
                rules: r.clone().into(),
                game: state.clone(),
            };
            let before = sim.snapshot_json().unwrap();
            assert!(
                sim.execute(PlayerId(0), stale_order).is_err(),
                "stale case {case}"
            );
            assert_eq!(before, sim.snapshot_json().unwrap(), "stale case {case}");
        }
    }
}

#[test]
fn compatibility_establish_matches_typed_command_and_idle_trader_selection() {
    let (r, mut g, origin, destination, trader) = fixture(5);
    // The first Trader is exhausted, so compatibility resolution must select
    // the next eligible stable unit ID and retain it through application.
    let eligible = g.units.insert(g.units.get(trader).unwrap().clone());
    g.players.get_mut(PlayerId(0)).unwrap().units.push(eligible);
    g.units.get_mut(trader).unwrap().movement = c6_sim::MovementPoints::ZERO;
    let mut typed = Simulator {
        rules: r.clone().into(),
        game: g.clone(),
    };
    let mut legacy = Simulator {
        rules: r.into(),
        game: g,
    };
    let typed_result = typed
        .execute(PlayerId(0), command(eligible, destination))
        .unwrap();
    let legacy_result = legacy
        .execute(
            PlayerId(0),
            EngineCommand::System(SystemCommand::EstablishTradeRoute {
                from: origin,
                to: destination,
            }),
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(typed_result).unwrap(),
        serde_json::to_value(legacy_result).unwrap()
    );
    assert_eq!(
        typed.snapshot_json().unwrap(),
        legacy.snapshot_json().unwrap()
    );
    assert_eq!(
        legacy.game.trade_routes.iter().next().unwrap().1.trader,
        eligible
    );
}

#[test]
fn eliminated_actor_rejects_before_resolving_trade_payloads() {
    let (r, mut g, _, _, _) = fixture(5);
    g.players.get_mut(PlayerId(0)).unwrap().alive = false;
    for order in [
        EngineCommand::System(SystemCommand::Trade(Command::Establish {
            trader: UnitId(u32::MAX),
            destination: CityId(u32::MAX),
        })),
        EngineCommand::System(SystemCommand::EstablishTradeRoute {
            from: CityId(u32::MAX),
            to: CityId(u32::MAX),
        }),
    ] {
        let mut sim = Simulator {
            rules: r.clone().into(),
            game: g.clone(),
        };
        let before = sim.snapshot_json().unwrap();
        assert_eq!(
            format!("{:?}", sim.execute(PlayerId(0), order).unwrap_err()),
            "Invalid(\"player eliminated\")"
        );
        assert_eq!(before, sim.snapshot_json().unwrap());
    }
}

#[test]
fn stale_offered_origin_transfers_reject_without_state_or_rng_changes() {
    let (r, g, _, destination, trader) = fixture(5);
    let order = EngineCommand::System(SystemCommand::Trade(Command::ChangeOrigin {
        trader,
        city: destination,
    }));
    assert!(allows(&r, &g, &order));
    let mut transferred = g.clone();
    transferred.cities.get_mut(destination).unwrap().owner = PlayerId(1);
    let mut removed = g.clone();
    removed.cities.remove(destination);
    let mut exhausted = g;
    exhausted.units.get_mut(trader).unwrap().movement = c6_sim::MovementPoints::ZERO;
    for state in [transferred, removed, exhausted] {
        let mut sim = Simulator {
            rules: r.clone().into(),
            game: state,
        };
        let before = sim.snapshot_json().unwrap();
        assert!(sim.execute(PlayerId(0), order.clone()).is_err());
        assert_eq!(before, sim.snapshot_json().unwrap());
    }
}
