#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command as EngineCommand, Simulator, action_space,
    content::stock_ruleset,
    engine::{self, Currency},
    hex::Board,
    ids::*,
    model::*,
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value},
    ordinary_content::{BuildingEffect, WonderEffect},
    production::{self, ConstructionStatus},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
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
        p.civilization = "america".into();
        p.leader = "teddy_roosevelt".into();
        p.visible = g.board.ids().collect();
        p.discovered = (*p.visible).clone();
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

fn capacity(r: &Ruleset, g: &Game) -> usize {
    query::trade_capacity(r, g, PlayerId(0))
}
fn install(
    g: &mut Game,
    city: CityId,
    kind: &str,
    building: Option<&str>,
    plot: u32,
) -> DistrictId {
    let id = g.districts.insert(District {
        city,
        kind: kind.into(),
        plot: PlotId(plot),
        buildings: building.into_iter().map(str::to_string).collect(),
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(id);
    g.cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(PlotId(plot));
    let tile = g.board.get_mut(PlotId(plot)).unwrap();
    tile.district = Some(id);
    tile.owner = Some(PlayerId(0));
    id
}
fn ready(r: &Ruleset, g: &mut Game, city: CityId, item: Production) {
    production::select(r, g, city, item.clone()).unwrap();
    let cost = query::production_cost_in_city(r, g, city, &item).unwrap();
    production::add(r, g, city, cost).unwrap();
}
fn unlock(r: &Ruleset, g: &mut Game) {
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.technologies = r.technologies.keys().cloned().collect();
    p.civics = r.civics.keys().cloned().collect();
    p.gold = 100_000;
}
fn buy(city: CityId, item: Production) -> EngineCommand {
    EngineCommand::Purchase {
        city,
        item,
        currency: Currency::Gold,
    }
}
#[test]
fn initial_slot_requires_installed_completed_foreign_trade() {
    let (mut r, mut g, _, _, _) = fixture(8);
    assert_eq!(capacity(&r, &g), 1);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .remove("foreign_trade");
    assert_eq!(capacity(&r, &g), 0);
    assert!(engine::grant_research(&r, &mut g, PlayerId(0), "foreign_trade", true).unwrap());
    assert_eq!(capacity(&r, &g), 1);
    assert!(!engine::grant_research(&r, &mut g, PlayerId(0), "foreign_trade", true).unwrap());
    assert_eq!(capacity(&r, &g), 1);
    r.civics.remove("foreign_trade");
    assert_eq!(capacity(&r, &g), 0);
    assert_eq!(query::trade_capacity(&r, &g, PlayerId(999)), 0);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .modifiers
        .push(c6_sim::modifier::Modifier {
            target: c6_sim::modifier::Target::Player,
            condition: c6_sim::modifier::Condition::Always,
            effect: c6_sim::modifier::Effect::TradeCapacity(3),
        });
    assert_eq!(capacity(&r, &g), 3); // Other sources survive without an initial slot.
}
#[test]
fn buildings_complete_purchase_and_repair_without_district_slots() {
    let (r, mut g, a, _, _) = fixture(8);
    unlock(&r, &mut g);
    let d = install(&mut g, a, "commercial_hub", None, 1);
    assert_eq!(capacity(&r, &g), 1);
    for status in [ConstructionStatus::Placed, ConstructionStatus::Complete] {
        g.districts.get_mut(d).unwrap().construction = status;
        assert_eq!(capacity(&r, &g), 1);
    }
    ready(&r, &mut g, a, Production::Building("market".into()));
    assert_eq!(capacity(&r, &g), 1);
    assert!(engine::complete_city_production(&r, &mut g, a, &mut vec![]));
    assert_eq!(capacity(&r, &g), 2);
    let raider = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "warrior".into(),
        plot: PlotId(1),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        ..Default::default()
    });
    g.players.get_mut(PlayerId(1)).unwrap().units.push(raider);
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    let pillage = c6_sim::tactics::Command::Pillage {
        unit: raider,
        target: c6_sim::tactics::PillageTarget::Building("market".into()),
    };
    let rng = g.rng.clone();
    c6_sim::tactics::validate(&r, &g, PlayerId(1), &pillage).unwrap();
    c6_sim::tactics::apply(&r, &mut g, PlayerId(1), pillage);
    assert_eq!(g.rng, rng);
    assert!(!g.districts.get(d).unwrap().pillaged);
    assert_eq!(capacity(&r, &g), 1);
    ready(
        &r,
        &mut g,
        a,
        Production::Repair(c6_sim::tactics::RepairTarget::Building {
            district: d,
            building: "market".into(),
        }),
    );
    assert!(engine::complete_city_production(&r, &mut g, a, &mut vec![]));
    assert_eq!(capacity(&r, &g), 2);
    g.districts.get_mut(d).unwrap().pillaged = true;
    assert_eq!(capacity(&r, &g), 1);
    ready(
        &r,
        &mut g,
        a,
        Production::Repair(c6_sim::tactics::RepairTarget::District(d)),
    );
    assert!(engine::complete_city_production(&r, &mut g, a, &mut vec![]));
    assert_eq!(capacity(&r, &g), 2);
    g.districts.get_mut(d).unwrap().buildings.remove("market");
    assert_eq!(capacity(&r, &g), 1);
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(PlayerId(0), buy(a, Production::Building("market".into())))
        .unwrap();
    assert_eq!(capacity(&sim.rules, &sim.game), 2);
}
#[test]
fn city_max_sources_replacements_mixed_pillage_and_custom_definitions() {
    for first in ["market", "lighthouse"] {
        let (mut r, mut g, a, b, _) = fixture(9);
        let (kind, other_kind, other) = if first == "market" {
            ("suguba", "royal_navy_dockyard", "lighthouse")
        } else {
            ("royal_navy_dockyard", "suguba", "market")
        };
        install(&mut g, a, "commercial_hub", Some("grand_bazaar"), 3);
        assert_eq!(capacity(&r, &g), 1); // Bank replacement alone supplies no slot.
        let d = install(&mut g, a, kind, Some(first), 1);
        assert_eq!(capacity(&r, &g), 2);
        let e = install(&mut g, a, other_kind, Some(other), 2);
        assert_eq!(capacity(&r, &g), 2);
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .set_pillaged(first, true);
        assert_eq!(capacity(&r, &g), 2); // Explicit max-operating profile.
        g.districts.get_mut(e).unwrap().pillaged = true;
        assert_eq!(capacity(&r, &g), 1);
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .set_pillaged(first, false);
        install(&mut g, b, "commercial_hub", Some("sukiennice"), 6);
        assert_eq!(capacity(&r, &g), 3);
        install(&mut g, b, "harbor", Some("lighthouse"), 7);
        assert_eq!(capacity(&r, &g), 3); // Sukiennice and Lighthouse also do not stack.
        for key in ["market", "lighthouse", "sukiennice"] {
            r.buildings
                .get_mut(key)
                .unwrap()
                .effects
                .retain(|e| !matches!(e, BuildingEffect::CityTradeCapacity(_)));
        }
        assert_eq!(capacity(&r, &g), 1);
        let mut synthetic = r.buildings["market"].clone();
        synthetic.effects = vec![BuildingEffect::CityTradeCapacity(3)];
        r.buildings.insert("custom_capacity".into(), synthetic);
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .install("custom_capacity".into());
        assert_eq!(capacity(&r, &g), 4);
        r.buildings
            .get_mut("grand_bazaar")
            .unwrap()
            .effects
            .push(BuildingEffect::CityTradeCapacity(2));
        assert_eq!(capacity(&r, &g), 4); // Max, not sum, even for custom amounts.
    }
}
#[test]
fn captured_foreign_unique_follows_current_owner_and_disabled_state() {
    for pillaged in [false, true] {
        let (r, mut g, a, _, _) = fixture(8);
        let d = install(&mut g, a, "commercial_hub", Some("sukiennice"), 1);
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .set_pillaged("sukiennice", pillaged);
        assert_eq!(capacity(&r, &g), if pillaged { 1 } else { 2 });
        engine::transfer_city(&r, &mut g, a, PlayerId(1)).unwrap();
        let inventory = &g.districts.get(d).unwrap().buildings;
        assert!(inventory.is_installed("market"));
        assert!(!inventory.is_installed("sukiennice"));
        assert_eq!(inventory.is_pillaged("market"), pillaged);
        assert_eq!(capacity(&r, &g), 1);
        assert_eq!(
            query::trade_capacity(&r, &g, PlayerId(1)),
            if pillaged { 1 } else { 2 }
        );
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .set_pillaged("market", false);
        assert!(
            g.districts
                .get(d)
                .unwrap()
                .buildings
                .is_unpillaged("market")
        );
        assert_eq!(query::trade_capacity(&r, &g, PlayerId(1)), 2);
        g.districts.get_mut(d).unwrap().buildings.remove("market");
        assert_eq!(query::trade_capacity(&r, &g, PlayerId(1)), 1);
    }
}

#[test]
fn completed_wonder_capacity_follows_capture_without_canceling_unrelated_routes() {
    let (r, mut g, a, b, trader) = fixture(12);
    unlock(&r, &mut g);
    let owner = PlayerId(0);
    let captor = PlayerId(1);
    let host = city(&mut g, owner, PlotId(2));
    let other_destination = city(&mut g, owner, PlotId(7));
    let hub = install(&mut g, host, "commercial_hub", Some("market"), 3);
    let site = PlotId(4);
    g.cities.get_mut(host).unwrap().territory.insert(site);
    g.board.get_mut(site).unwrap().owner = Some(owner);
    g.board.get_mut(PlotId(5)).unwrap().resource = Some("cattle".into());

    let template = g.units.get(trader).unwrap().clone();
    let [second, idle] = [PlotId(0), PlotId(11)].map(|plot| {
        let unit = g.units.insert(Unit {
            plot,
            ..template.clone()
        });
        g.players.get_mut(owner).unwrap().units.push(unit);
        unit
    });
    let first_order = Command::Establish {
        trader,
        destination: b,
    };
    trade::validate(&r, &g, owner, &first_order).unwrap();
    trade::apply(&r, &mut g, owner, first_order);

    ready(
        &r,
        &mut g,
        host,
        Production::Wonder {
            kind: "great_zimbabwe".into(),
            plot: site,
            layout: Default::default(),
        },
    );
    assert_eq!(capacity(&r, &g), 2);
    assert!(engine::complete_city_production(
        &r,
        &mut g,
        host,
        &mut vec![]
    ));
    assert_eq!(capacity(&r, &g), 3);
    g.districts
        .get_mut(hub)
        .unwrap()
        .buildings
        .set_pillaged("market", true);
    assert_eq!(capacity(&r, &g), 2);
    assert_eq!(query::trade_capacity(&r, &g, captor), 1);
    trade::preview(&r, &g, owner, second, other_destination).unwrap();
    trade::apply(
        &r,
        &mut g,
        owner,
        Command::Establish {
            trader: second,
            destination: other_destination,
        },
    );
    let routes = serde_json::to_value(&g.trade_routes).unwrap();
    assert_eq!(g.trade_routes.len(), 2);

    engine::transfer_city(&r, &mut g, host, captor).unwrap();
    assert_eq!(capacity(&r, &g), 1);
    assert_eq!(query::trade_capacity(&r, &g, captor), 2);
    assert_eq!(routes, serde_json::to_value(&g.trade_routes).unwrap());
    assert_eq!(
        trade::preview(&r, &g, owner, idle, a).unwrap_err(),
        "trade capacity reached",
    );
}

#[test]
fn serialized_wonder_capacity_rules_stack_with_legacy_slots() {
    let (mut r, mut g, a, _, _) = fixture(8);
    let wonder = r.wonders.get_mut("colossus").unwrap();
    assert!(
        !wonder
            .effects
            .iter()
            .any(|effect| matches!(effect, WonderEffect::TradeCapacity(_)))
    );
    wonder
        .modifier_rules
        .retain(|rule| rule.recipient != RecipientKind::Player);
    wonder
        .effects
        .push(serde_json::from_value(serde_json::json!({"TradeCapacity": 4})).unwrap());
    g.world.wonders.insert("colossus".into(), a);
    assert_eq!(capacity(&r, &g), 5);

    let installed = r.wonders.get_mut("colossus").unwrap();
    installed.modifier_rules.push(
        serde_json::from_value(serde_json::json!({
            "recipient": "Player",
            "conditions": ["SameOwner"],
            "operations": [{"Add": {"TradeCapacity": 2}}, {"Add": {"TradeCapacity": 3}}]
        }))
        .unwrap(),
    );
    assert_eq!(capacity(&r, &g), 10);
}

#[test]
fn wonder_capacity_rules_require_player_ownership_and_additive_slots() {
    let mut r = stock_ruleset();
    let g = new_game(&r, GameConfig::default()).unwrap();
    let stock = r.wonders["colossus"]
        .modifier_rules
        .iter()
        .find(|rule| rule.recipient == RecipientKind::Player)
        .unwrap()
        .clone();
    let invalid = [
        Rule {
            recipient: RecipientKind::City,
            ..stock.clone()
        },
        Rule {
            conditions: vec![
                RecipientCondition::SameOwner,
                RecipientCondition::WithinRadius(6),
            ],
            ..stock.clone()
        },
        Rule {
            conditions: vec![],
            ..stock.clone()
        },
        Rule {
            operations: vec![Operation::AddPercent(Value::TradeCapacity(1))],
            ..stock.clone()
        },
        Rule {
            operations: vec![Operation::Add(Value::Gold(100))],
            ..stock.clone()
        },
    ];
    for rule in invalid {
        r.wonders.get_mut("colossus").unwrap().modifier_rules = vec![rule];
        let error = c6_sim::validation::validate_game(&r, &g).unwrap_err();
        assert!(
            error.contains("wonder") && error.contains("modifier"),
            "{error}"
        );
    }
}

#[test]
fn idle_traders_fill_acquisition_capacity_but_can_establish_and_change_origin() {
    let (r, mut g, a, b, trader) = fixture(8);
    unlock(&r, &mut g);
    let item = Production::Unit("trader".into());
    assert_eq!(query::owned_trader_count(&r, &g, PlayerId(0)), 1);
    assert_eq!(g.trade_routes.len(), 0);
    let select = EngineCommand::SetProduction {
        city: a,
        production: item.clone(),
    };
    let purchase = buy(a, item.clone());
    let before = serde_json::to_value(&g).unwrap();
    let observation = visibility::observe_with_rules(&r, &g, PlayerId(0)).unwrap();
    let menu = action_space::from_observation(&r, &observation);
    assert!(!menu.contains(&select));
    assert!(!menu.contains(&purchase));
    assert_eq!(before, serde_json::to_value(&g).unwrap());
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    for cmd in [select, purchase] {
        assert!(sim.execute(PlayerId(0), cmd).is_err());
        assert_eq!(before, serde_json::to_value(&sim.game).unwrap());
    }
    trade::validate(
        &sim.rules,
        &sim.game,
        PlayerId(0),
        &Command::Establish {
            trader,
            destination: b,
        },
    )
    .unwrap();
    trade::validate(
        &sim.rules,
        &sim.game,
        PlayerId(0),
        &Command::ChangeOrigin { trader, city: b },
    )
    .unwrap();
    let d = install(&mut sim.game, a, "commercial_hub", Some("market"), 1);
    assert!(query::can_produce(&sim.rules, &sim.game, a, &item).is_ok());
    sim.execute(PlayerId(0), buy(a, item)).unwrap();
    assert_eq!(
        query::owned_trader_count(&sim.rules, &sim.game, PlayerId(0)),
        2
    );
    sim.game.districts.get_mut(d).unwrap().pillaged = true;
    assert_eq!(
        query::owned_trader_count(&sim.rules, &sim.game, PlayerId(0)),
        2
    );
}
#[test]
fn selected_orders_finish_without_reservations_banks_resume_only_with_room() {
    let (r, mut g, a, b, trader) = fixture(8);
    unlock(&r, &mut g);
    g.units.remove(trader);
    g.players.get_mut(PlayerId(0)).unwrap().units.clear();
    let item = Production::Unit("trader".into());
    ready(&r, &mut g, a, item.clone());
    ready(&r, &mut g, b, item.clone());
    let invested = g.cities.get(b).unwrap().production_bank.invested(&item);
    assert!(engine::complete_city_production(&r, &mut g, a, &mut vec![]));
    assert!(query::can_produce(&r, &g, b, &item).is_err());
    assert!(engine::complete_city_production(&r, &mut g, b, &mut vec![]));
    assert_eq!(query::owned_trader_count(&r, &g, PlayerId(0)), 2);
    assert!(invested > 0);

    let d = install(&mut g, a, "commercial_hub", Some("market"), 1);
    // Increase the same installed capability to open a slot, then bank a partial order.
    let mut r = r;
    r.buildings
        .get_mut("market")
        .unwrap()
        .effects
        .push(BuildingEffect::CityTradeCapacity(3));
    production::select(&r, &mut g, a, item.clone()).unwrap();
    production::add(&r, &mut g, a, 123).unwrap();
    let bank =
        serde_json::to_value(g.cities.get(a).unwrap().production_bank.investment(&item)).unwrap();
    production::select(&r, &mut g, a, Production::Building("monument".into())).unwrap();
    g.districts.get_mut(d).unwrap().pillaged = true;
    let before = serde_json::to_value(&g).unwrap();
    assert!(production::select(&r, &mut g, a, item.clone()).is_err());
    assert_eq!(before, serde_json::to_value(&g).unwrap());
    assert_eq!(
        g.cities.get(a).unwrap().production_bank.invested(&item),
        123
    );
    g.districts.get_mut(d).unwrap().pillaged = false;
    production::select(&r, &mut g, a, item.clone()).unwrap();
    assert_eq!(
        bank,
        serde_json::to_value(g.cities.get(a).unwrap().production_bank.investment(&item)).unwrap()
    );
    g.districts.get_mut(d).unwrap().pillaged = true;
    let cost = query::production_cost_in_city(&r, &g, a, &item).unwrap();
    production::add(&r, &mut g, a, cost - 123).unwrap();
    assert!(engine::complete_city_production(&r, &mut g, a, &mut vec![]));
    assert_eq!(query::owned_trader_count(&r, &g, PlayerId(0)), 3);
}
#[test]
fn capacity_loss_preserves_routes_and_roundtrips_without_auto_decisions() {
    let (r, mut g, a, b, trader) = fixture(10);
    let c = city(&mut g, PlayerId(0), PlotId(4));
    let d = install(&mut g, c, "commercial_hub", Some("market"), 5);
    let second = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: "trader".into(),
        plot: PlotId(0),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().units.push(second);
    for (trader, destination) in [(trader, b), (second, c)] {
        let order = Command::Establish {
            trader,
            destination,
        };
        trade::validate(&r, &g, PlayerId(0), &order).unwrap();
        trade::apply(&r, &mut g, PlayerId(0), order);
    }
    let routes = serde_json::to_value(&g.trade_routes).unwrap();
    let units = serde_json::to_value(&g.units).unwrap();
    let rng = serde_json::to_value(&g.rng).unwrap();
    let yields: Vec<_> = g
        .trade_routes
        .iter()
        .map(|(id, route)| (id, trade::route_yields(&r, &g, route)))
        .collect();
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged("market", true);
    assert_eq!(capacity(&r, &g), 1);
    assert_eq!(routes, serde_json::to_value(&g.trade_routes).unwrap());
    assert_eq!(units, serde_json::to_value(&g.units).unwrap());
    for (id, income) in yields {
        assert_eq!(
            trade::route_yields(&r, &g, g.trade_routes.get(id).unwrap()),
            income
        );
    }
    let idle = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: "trader".into(),
        plot: PlotId(0),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().units.push(idle);
    let order = Command::Establish {
        trader: idle,
        destination: b,
    };
    assert!(trade::validate(&r, &g, PlayerId(0), &order).is_err());
    trade::validate(
        &r,
        &g,
        PlayerId(0),
        &Command::ChangeOrigin {
            trader: idle,
            city: b,
        },
    )
    .unwrap();
    let before = serde_json::to_value(&g).unwrap();
    let sim = Simulator {
        rules: r.clone().into(),
        game: g,
    };
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(r.clone().into(), &snapshot).unwrap();
    assert_eq!(before, serde_json::to_value(&restored.game).unwrap());
    trade::on_player_turn(&r, &mut restored.game, PlayerId(0));
    assert_eq!(restored.game.trade_routes.len(), 2);
    assert!(
        restored
            .game
            .trade_routes
            .iter()
            .all(|(_, route)| route.elapsed_turns == 2 && route.path_index == 2)
    );
    assert_eq!(rng, serde_json::to_value(&restored.game.rng).unwrap());
    // Restore enough capability for a third route and choose a distinct origin pair.
    restored
        .game
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged("market", false);
    let mut r = r;
    r.buildings
        .get_mut("market")
        .unwrap()
        .effects
        .push(BuildingEffect::CityTradeCapacity(2));
    restored.game.units.get_mut(idle).unwrap().plot = PlotId(9);
    trade::validate(
        &r,
        &restored.game,
        PlayerId(0),
        &Command::Establish {
            trader: idle,
            destination: a,
        },
    )
    .unwrap();
}
#[test]
fn acquisition_uses_installed_unit_capability_and_missing_observation_fails_closed() {
    let (mut r, mut g, a, _, trader) = fixture(8);
    let mut custom = r.units["trader"].clone();
    custom.requirements = Default::default();
    r.units.insert("custom_trader".into(), custom);
    g.units.get_mut(trader).unwrap().kind = "custom_trader".into();
    let item = Production::Unit("custom_trader".into());
    assert_eq!(query::owned_trader_count(&r, &g, PlayerId(0)), 1);
    assert!(query::can_produce(&r, &g, a, &item).is_err());
    r.units.get_mut("custom_trader").unwrap().can_trade = false;
    assert_eq!(query::owned_trader_count(&r, &g, PlayerId(0)), 0);
    assert!(query::can_produce(&r, &g, a, &item).is_ok());
    let mut observed = visibility::observe_with_rules(&r, &g, PlayerId(0)).unwrap();
    let select = EngineCommand::SetProduction {
        city: a,
        production: Production::Unit("trader".into()),
    };
    assert!(action_space::from_observation(&r, &observed).contains(&select));
    observed
        .construction
        .as_mut()
        .unwrap()
        .trader_capacity_available = Some(false);
    let full = action_space::from_observation(&r, &observed);
    assert!(!full.contains(&select));
    assert!(
        !full
            .unavailable_domains
            .iter()
            .any(|missing| missing.domain == action_space::ActionDomain::Primitive)
    );
    observed
        .construction
        .as_mut()
        .unwrap()
        .trader_capacity_available = None;
    let missing = action_space::from_observation(&r, &observed);
    assert!(!missing.contains(&select));
    assert!(
        missing
            .unavailable_domains
            .iter()
            .any(
                |missing| missing.domain == action_space::ActionDomain::Primitive
                    && missing.reason == "Owned Trader acquisition capacity context is missing"
            )
    );
}

#[test]
fn spare_capacity_allows_acquisition_without_a_destination_or_route_preview() {
    let (r, mut g, a, b, trader) = fixture(8);
    g.units.remove(trader);
    g.players.get_mut(PlayerId(0)).unwrap().units.clear();
    engine::transfer_city(&r, &mut g, b, PlayerId(1)).unwrap();
    // The only other city is foreign and absent from destination memory.
    let destination_plot = g.cities.get(b).unwrap().plot;
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .discovered
        .remove(&destination_plot);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&destination_plot);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .known_plots
        .remove(&destination_plot);
    let item = Production::Unit("trader".into());
    let select = EngineCommand::SetProduction {
        city: a,
        production: item.clone(),
    };
    assert!(query::can_produce(&r, &g, a, &item).is_ok());
    let observation = visibility::observe_with_rules(&r, &g, PlayerId(0)).unwrap();
    assert!(!observation.cities.iter().any(|(id, _)| *id == b));
    assert!(action_space::from_observation(&r, &observation).contains(&select));
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    sim.execute(PlayerId(0), select).unwrap();
    assert_eq!(sim.game.cities.get(a).unwrap().production, Some(item));
}
