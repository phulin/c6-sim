use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command as EngineCommand, Simulator,
    action_space::Availability,
    content::stock_ruleset,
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
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::America));
        p.leader = Some(LeaderKind::TeddyRoosevelt);
        p.visible = g.board.ids().collect();
        p.discovered = (*p.visible).clone();
        p.civics.insert(CivicId::ForeignTrade);
        p.met.insert(peer);
    }
    let a = city(&mut g, PlayerId(0), origin);
    let b = city(&mut g, PlayerId(0), destination);
    let u = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: UnitKind::Trader,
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
fn roster_entries_do_not_grant_permission_over_foreign_or_missing_units() {
    let (r, mut g, _, destination, trader) = fixture(5);
    let foreign = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: UnitKind::Trader,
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
        .insert(TechnologyId::Shipbuilding);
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
fn stock_destination_harbor_gives_exactly_three_edges_after_departure() {
    for (harbor_x, maritime_final_leg) in [(9, false), (30, false), (9, true), (30, true)] {
        for final_leg in [3, 4] {
            let (rules, mut game, _, destination, trader) = fixture(harbor_x + final_leg + 1);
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
                .insert(TechnologyId::CelestialNavigation);
            let plot = PlotId(harbor_x);
            let harbor = game.districts.insert(District {
                city: destination,
                kind: DistrictKind::Harbor,
                plot,
                ..Default::default()
            });
            game.board.get_mut(plot).unwrap().district = Some(harbor);
            assert_route_available(&rules, &game, trader, destination, final_leg == 3);
        }
    }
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
