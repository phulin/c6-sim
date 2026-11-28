use crate::trade_fixture::{insert_city, two_city_trade};
use c6_sim::model::BuildingKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{ResearchKey, membership::CivicId};
use c6_sim::{
    Command as EngineCommand, Simulator,
    content::stock_ruleset,
    engine::{self, Currency},
    environment::{Age, Dedication},
    ids::*,
    model::*,
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value},
    ordinary_content::{BuildingEffect, WonderEffect},
    production::{self, QueueEdit},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    trade::{self, Command},
};
fn fixture(width: u32) -> (Ruleset, Game, CityId, CityId, UnitId) {
    two_city_trade(width, 1, 0, Some(false))
}
fn city(g: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    insert_city(g, owner, plot, Some(false))
}

fn capacity(r: &Ruleset, g: &Game) -> usize {
    query::trade_capacity(r, g, PlayerId(0))
}
fn install(
    g: &mut Game,
    city: CityId,
    kind: DistrictKind,
    building: Option<BuildingKind>,
    plot: u32,
) -> DistrictId {
    let id = g.districts.insert(District {
        city,
        kind,
        plot: PlotId(plot),
        buildings: building.into_iter().collect(),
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
    p.technologies = r
        .technologies
        .keys()
        .filter_map(|key| key.technology())
        .collect();
    p.civics = r.civics.keys().filter_map(|key| key.civic()).collect();
    p.civic_research.selected = None;
    p.gold.set_cents(100_000);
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
        .remove(&CivicId::ForeignTrade);
    assert_eq!(capacity(&r, &g), 0);
    assert!(
        engine::grant_research(
            &r,
            &mut g,
            PlayerId(0),
            &ResearchKey::Civic(CivicId::ForeignTrade),
            true
        )
        .unwrap()
    );
    assert_eq!(capacity(&r, &g), 1);
    assert!(
        !engine::grant_research(
            &r,
            &mut g,
            PlayerId(0),
            &ResearchKey::Civic(CivicId::ForeignTrade),
            true
        )
        .unwrap()
    );
    assert_eq!(capacity(&r, &g), 1);
    r.civics.remove(&CivicId::ForeignTrade.into());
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
fn city_max_sources_replacements_mixed_pillage_and_custom_definitions() {
    for first in [BuildingKind::Market, BuildingKind::Lighthouse] {
        let (mut r, mut g, a, b, _) = fixture(9);
        let (kind, other_kind, other) = if first == BuildingKind::Market {
            (
                DistrictKind::Suguba,
                DistrictKind::RoyalNavyDockyard,
                BuildingKind::Lighthouse,
            )
        } else {
            (
                DistrictKind::RoyalNavyDockyard,
                DistrictKind::Suguba,
                BuildingKind::Market,
            )
        };
        install(
            &mut g,
            a,
            DistrictKind::CommercialHub,
            Some(BuildingKind::GrandBazaar),
            3,
        );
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
        install(
            &mut g,
            b,
            DistrictKind::CommercialHub,
            Some(BuildingKind::Sukiennice),
            6,
        );
        assert_eq!(capacity(&r, &g), 3);
        install(
            &mut g,
            b,
            DistrictKind::Harbor,
            Some(BuildingKind::Lighthouse),
            7,
        );
        assert_eq!(capacity(&r, &g), 3); // Sukiennice and Lighthouse also do not stack.
        for key in [
            BuildingKind::Market,
            BuildingKind::Lighthouse,
            BuildingKind::Sukiennice,
        ] {
            r.buildings
                .get_mut(key)
                .unwrap()
                .effects
                .retain(|e| !matches!(e, BuildingEffect::CityTradeCapacity(_)));
        }
        assert_eq!(capacity(&r, &g), 1);
        let mut synthetic = r.buildings[BuildingKind::Market].clone();
        synthetic.effects = vec![BuildingEffect::CityTradeCapacity(3)];
        r.buildings.insert(BuildingKind::Granary, synthetic);
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .install(BuildingKind::Granary);
        assert_eq!(capacity(&r, &g), 4);
        r.buildings
            .get_mut(BuildingKind::GrandBazaar)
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
        let d = install(
            &mut g,
            a,
            DistrictKind::CommercialHub,
            Some(BuildingKind::Sukiennice),
            1,
        );
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .set_pillaged(BuildingKind::Sukiennice, pillaged);
        assert_eq!(capacity(&r, &g), if pillaged { 1 } else { 2 });
        engine::transfer_city(&r, &mut g, a, PlayerId(1)).unwrap();
        let inventory = &g.districts.get(d).unwrap().buildings;
        assert!(inventory.is_installed(BuildingKind::Market));
        assert!(!inventory.is_installed(BuildingKind::Sukiennice));
        assert_eq!(inventory.is_pillaged(BuildingKind::Market), pillaged);
        assert_eq!(capacity(&r, &g), 1);
        assert_eq!(
            query::trade_capacity(&r, &g, PlayerId(1)),
            if pillaged { 1 } else { 2 }
        );
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .set_pillaged(BuildingKind::Market, false);
        assert!(
            g.districts
                .get(d)
                .unwrap()
                .buildings
                .is_unpillaged(BuildingKind::Market)
        );
        assert_eq!(query::trade_capacity(&r, &g, PlayerId(1)), 2);
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .remove(BuildingKind::Market);
        assert_eq!(query::trade_capacity(&r, &g, PlayerId(1)), 1);
    }
}

#[test]
fn serialized_wonder_capacity_rules_stack_with_legacy_slots() {
    let (mut r, mut g, a, _, _) = fixture(8);
    let wonder = r.wonders.get_mut(WonderKind::Colossus).unwrap();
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
    g.world.wonders.insert(WonderKind::Colossus, a);
    assert_eq!(capacity(&r, &g), 5);

    let installed = r.wonders.get_mut(WonderKind::Colossus).unwrap();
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
    let stock = r.wonders[WonderKind::Colossus]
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
        r.wonders
            .get_mut(WonderKind::Colossus)
            .unwrap()
            .modifier_rules = vec![rule];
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
    let item = Production::Unit(UnitKind::Trader.into());
    assert_eq!(query::owned_trader_count(&r, &g, PlayerId(0)), 1);
    assert_eq!(g.trade_routes.len(), 0);
    let select = EngineCommand::SetProduction {
        city: a,
        production: item.clone(),
    };
    let purchase = buy(a, item.clone());
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let before = serde_json::to_value(&sim.game).unwrap();
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&select).unwrap());
    assert!(!view.allows(&purchase).unwrap());
    assert_eq!(before, serde_json::to_value(&sim.game).unwrap());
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
    let d = install(
        &mut sim.game,
        a,
        DistrictKind::CommercialHub,
        Some(BuildingKind::Market),
        1,
    );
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
fn current_owned_trader_orders_reserve_capacity_in_other_cities() {
    let (r, mut g, a, b, _) = fixture(8);
    unlock(&r, &mut g);
    install(
        &mut g,
        a,
        DistrictKind::CommercialHub,
        Some(BuildingKind::Market),
        1,
    );
    let rival = city(&mut g, PlayerId(1), PlotId(4));
    let actor = PlayerId(0);
    let era = g.systems.environment.eras.entry(actor).or_default();
    era.age = Age::Golden;
    era.dedications.insert(Dedication::Monumentality);
    g.players.get_mut(actor).unwrap().faith = 100_000.into();
    let trader = Production::Unit(UnitKind::Trader.into());
    let monument = Production::Building(BuildingKind::Monument);
    production::select(&r, &mut g, rival, trader.clone()).unwrap();
    production::select(&r, &mut g, b, monument.clone()).unwrap();
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let select = |city, production| EngineCommand::SetProduction { city, production };
    let purchase = |city, currency| EngineCommand::Purchase {
        city,
        item: trader.clone(),
        currency,
    };
    let append = EngineCommand::EditProductionQueue {
        city: b,
        edit: QueueEdit::Append {
            item: trader.clone(),
        },
    };
    assert_eq!(capacity(&sim.rules, &sim.game), 2);
    assert!(sim.player_view().unwrap().allows(&append).unwrap());
    sim.execute(actor, append.clone()).unwrap();

    // The idle Trader uses one slot. The rival's active order and our waiting
    // order leave the second slot available.
    let start = select(a, trader.clone());
    assert!(sim.player_view().unwrap().allows(&start).unwrap());
    sim.execute(actor, start).unwrap();
    assert!(query::can_produce(&sim.rules, &sim.game, a, &trader).is_ok());
    let blocked = [
        select(b, trader.clone()),
        append,
        EngineCommand::EditProductionQueue {
            city: b,
            edit: QueueEdit::SwapActive { index: 0 },
        },
        purchase(b, Currency::Gold),
        purchase(b, Currency::Faith),
    ];
    let before = serde_json::to_value(&sim.game).unwrap();
    let view = sim.player_view().unwrap();
    for currency in [Currency::Gold, Currency::Faith] {
        assert!(view.allows(&purchase(a, currency)).unwrap());
    }
    for command in &blocked {
        assert!(!view.allows(command).unwrap());
    }
    for command in blocked {
        assert!(matches!(
            sim.execute(actor, command),
            Err(engine::Error::Invalid(ref reason)) if reason == "trader capacity reached"
        ));
        assert_eq!(before, serde_json::to_value(&sim.game).unwrap());
    }
    for currency in [Currency::Gold, Currency::Faith] {
        let mut purchased = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        purchased.execute(actor, purchase(a, currency)).unwrap();
        let (id, unit) = purchased
            .game
            .units
            .iter()
            .find(|(id, unit)| unit.owner == actor && !sim.game.units.contains(*id))
            .unwrap();
        assert_eq!(unit.kind, UnitKind::Trader);
        assert_eq!(unit.movement, c6_sim::MovementPoints::ZERO);
        assert_eq!(unit.attacks_remaining, 1);
        assert_eq!(unit.activity, UnitActivity::Idle);
        let establish =
            EngineCommand::System(c6_sim::systems::SystemCommand::Trade(Command::Establish {
                trader: id,
                destination: b,
            }));
        assert!(!purchased.player_view().unwrap().allows(&establish).unwrap());
        assert!(matches!(
            purchased.validate(actor, &establish),
            Err(engine::Error::Invalid(reason)) if reason == "Trader must be owned, idle and have movement"
        ));
        assert_eq!(
            purchased.game.cities.get(a).unwrap().production.as_ref(),
            Some(&trader)
        );
        production::add(&purchased.rules, &mut purchased.game, a, 100).unwrap();
        assert_eq!(purchased.game.cities.get(a).unwrap().production, None);
    }

    let switch = select(a, monument);
    assert!(sim.player_view().unwrap().allows(&switch).unwrap());
    sim.execute(actor, switch).unwrap();
    let remove = EngineCommand::EditProductionQueue {
        city: b,
        edit: QueueEdit::RemoveActive,
    };
    assert!(sim.player_view().unwrap().allows(&remove).unwrap());
    sim.execute(actor, remove).unwrap();
    assert_eq!(
        sim.game.cities.get(b).unwrap().production.as_ref(),
        Some(&trader)
    );
    assert!(
        sim.game
            .cities
            .get(b)
            .unwrap()
            .production_bank
            .queue
            .is_empty()
    );
}

#[test]
fn capacity_loss_drops_trader_orders_and_preserves_work_for_later_reselection() {
    let (r, mut g, a, b, trader) = fixture(8);
    unlock(&r, &mut g);
    g.units.remove(trader);
    g.players.get_mut(PlayerId(0)).unwrap().units.clear();
    let item = Production::Unit(UnitKind::Trader.into());
    let d = install(
        &mut g,
        a,
        DistrictKind::CommercialHub,
        Some(BuildingKind::Market),
        1,
    );
    ready(&r, &mut g, a, item.clone());
    production::select(&r, &mut g, b, item.clone()).unwrap();
    production::add(&r, &mut g, b, 125).unwrap();
    let monument = Production::Building(BuildingKind::Monument);
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    for queued in [item.clone(), monument.clone()] {
        sim.execute(
            PlayerId(0),
            EngineCommand::EditProductionQueue {
                city: b,
                edit: QueueEdit::Append { item: queued },
            },
        )
        .unwrap();
    }
    let Simulator {
        rules: r,
        game: mut g,
    } = sim;
    g.districts.get_mut(d).unwrap().pillaged = true;
    production::add(&r, &mut g, b, 150).unwrap();
    let city = g.cities.get(b).unwrap();
    assert_eq!(city.production.as_ref(), Some(&monument));
    assert!(city.production_bank.queue.is_empty());
    assert_eq!(city.production_bank.invested(&item), 125);
    assert_eq!(city.production_bank.invested(&monument), 0);
    assert!(engine::complete_city_production(&r, &mut g, a, &mut vec![]));
    assert_eq!(query::owned_trader_count(&r, &g, PlayerId(0)), 1);

    g.districts.get_mut(d).unwrap().pillaged = false;
    production::select(&r, &mut g, a, item.clone()).unwrap();
    production::add(&r, &mut g, a, 123).unwrap();
    let bank =
        serde_json::to_value(g.cities.get(a).unwrap().production_bank.investment(&item)).unwrap();
    production::select(&r, &mut g, a, Production::Building(BuildingKind::Monument)).unwrap();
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
    let cost = query::production_cost_in_city(&r, &g, a, &item).unwrap();
    production::add(&r, &mut g, a, cost - 123).unwrap();
    // The capacity check already ran as the final work arrived.
    g.districts.get_mut(d).unwrap().pillaged = true;
    assert!(engine::complete_city_production(&r, &mut g, a, &mut vec![]));
    assert_eq!(query::owned_trader_count(&r, &g, PlayerId(0)), 2);
}

#[test]
fn trade_capacity_admission_distinguishes_the_native_trader_from_custom_unit_data() {
    let (mut r, mut g, a, _, trader) = fixture(8);
    let mut custom = r.units[UnitKind::Trader].clone();
    custom.requirements = Default::default();
    r.units.insert(UnitKind::MilitaryEngineer, custom);
    g.units.get_mut(trader).unwrap().kind = UnitKind::MilitaryEngineer;
    let item = Production::Unit(UnitKind::MilitaryEngineer.into());
    assert_eq!(query::owned_trader_count(&r, &g, PlayerId(0)), 1);
    assert!(query::can_produce(&r, &g, a, &item).is_err());
    r.units
        .get_mut(UnitKind::MilitaryEngineer)
        .unwrap()
        .can_trade = false;
    assert_eq!(query::owned_trader_count(&r, &g, PlayerId(0)), 0);
    assert!(query::can_produce(&r, &g, a, &item).is_ok());
    let select = EngineCommand::SetProduction {
        city: a,
        production: Production::Unit(UnitKind::Trader.into()),
    };
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    assert!(sim.player_view().unwrap().allows(&select).unwrap());
    std::sync::Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(UnitKind::MilitaryEngineer)
        .unwrap()
        .can_trade = true;
    assert_eq!(
        query::owned_trader_count(&sim.rules, &sim.game, PlayerId(0)),
        1
    );
    assert!(sim.player_view().unwrap().allows(&select).unwrap());
}
