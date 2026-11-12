#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command as EngineCommand, Simulator,
    action_space::{self, Availability},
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
    for (_, player) in g.players.iter_mut() { player.known_cliff_edges.clear(); }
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
        p.civilization = "america".into();
        p.leader = "teddy_roosevelt".into();
        p.visible = g.board.ids().collect();
        p.discovered = p.visible.clone();
        p.civics.insert("foreign_trade".into());
        p.met.insert(PlayerId(1 - id.0));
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
        p.discovered = p.visible.clone();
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
        kind: "city_center".into(),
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

fn observe(r: &Ruleset, g: &Game) -> visibility::Observation {
    visibility::observe_with_rules(r, g, PlayerId(0)).unwrap()
}
fn command(trader: UnitId, destination: CityId) -> EngineCommand {
    EngineCommand::System(SystemCommand::Trade(Command::Establish {
        trader,
        destination,
    }))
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
    let mut a = observe(&r, &live);
    let mut b = observe(&r, &removed);
    let order = command(trader, destination);
    assert_eq!(
        action_space::from_observation(&r, &a).availability(&order),
        Some(&Availability::Known)
    );
    assert!(!action_space::from_observation(&r, &b).contains(&order));
    assert_eq!(b.known_tiles[&plot].city, Some(destination));
    assert!(!b.cities.iter().any(|(id, _)| *id == destination));
    // The trade view changes only its bounded permission; map memory stays identical.
    a.domains.trade.as_mut().unwrap().available_orders = None;
    b.domains.trade.as_mut().unwrap().available_orders = None;
    assert_eq!(
        serde_json::to_value((&a.domains.trade, &a.known_tiles, &a.cities, &a.units)).unwrap(),
        serde_json::to_value((&b.domains.trade, &b.known_tiles, &b.cities, &b.units)).unwrap()
    );
    assert_eq!(before, serde_json::to_value(&removed).unwrap());
    let mut sim = Simulator {
        rules: r.into(),
        game: removed,
    };
    assert!(sim.execute(PlayerId(0), order).is_err());
    assert_eq!(before, serde_json::to_value(&sim.game).unwrap());
}
#[test]
fn current_permissions_track_capacity_war_path_control_and_owned_origin_transfer() {
    let (r, mut g, from, destination, trader) = fixture(5);
    remember_foreign(&mut g, destination);
    let order = command(trader, destination);
    let offered = |g: &Game| action_space::from_observation(&r, &observe(&r, g)).contains(&order);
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
    assert!(action_space::from_observation(&r, &observe(&r, &g)).contains(&transfer));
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
    assert!(action_space::from_observation(&r, &observe(&r, &g)).contains(&transfer));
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
fn permissions_omit_unremembered_cities_and_missing_imported_context() {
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
    let mut o = observe(&r, &g);
    assert!(!action_space::from_observation(&r, &o).contains(&command(trader, destination)));
    let mut json = serde_json::to_value(o.domains.trade.as_ref().unwrap()).unwrap();
    json.as_object_mut().unwrap().remove("available_orders");
    o.domains.trade = Some(serde_json::from_value(json).unwrap());
    let space = action_space::from_observation(&r, &o);
    assert!(
        space
            .unavailable_domains
            .iter()
            .any(|d| d.domain == action_space::ActionDomain::Trade)
    );
}
#[test]
fn all_advertised_trade_orders_submit_with_unchanged_rng_and_identity() {
    let (r, g, _, destination, trader) = fixture(5);
    let o = observe(&r, &g);
    let orders = o.domains.trade.unwrap().available_orders.unwrap();
    assert!(orders.contains(&Command::Establish {
        trader,
        destination
    }));
    for order in orders {
        let mut sim = Simulator {
            rules: r.clone().into(),
            game: g.clone(),
        };
        let rng = serde_json::to_value(&sim.game.rng).unwrap();
        sim.execute(
            PlayerId(0),
            EngineCommand::System(SystemCommand::Trade(order)),
        )
        .unwrap();
        assert_eq!(rng, serde_json::to_value(&sim.game.rng).unwrap());
        assert!(sim.game.units.contains(trader));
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
    let o = observe(&r, &g);
    assert_eq!(o.known_tiles[&plot].city, Some(destination));
    assert!(!action_space::from_observation(&r, &o).contains(&command(trader, destination)));
}

#[test]
fn congress_and_civilization_destination_restrictions_share_admission() {
    let (r, mut g, _, destination, trader) = fixture(5);
    remember_foreign(&mut g, destination);
    let order = command(trader, destination);
    let offered = |g: &Game| action_space::from_observation(&r, &observe(&r, g)).contains(&order);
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
        assert!(
            !action_space::from_observation(&sim.rules, &observe(&sim.rules, &sim.game))
                .contains(&order)
        );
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
    let orders = trade::observe(&r, &g, PlayerId(0))
        .available_orders
        .unwrap();
    assert!(orders.contains(&Command::Establish {
        trader,
        destination
    }));
    assert!(!orders.iter().any(|order| matches!(order,
        Command::Establish { trader, .. } | Command::ChangeOrigin { trader, .. }
            if *trader == foreign || *trader == UnitId(u32::MAX)
    )));
}
