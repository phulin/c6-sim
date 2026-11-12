//! Public-rule coverage for the independent approximate simulator.
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    engine::{Command, Currency, Simulator},
    ids::*,
    model::*,
    production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;
fn fixture() -> (Simulator, CityId, DistrictId) {
    let rules = Ruleset::stock();
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = Simulator::new(Arc::new(rules), game).unwrap();
    let a = s.game.active_player;
    let found = s
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
        .unwrap();
    s.execute(a, found).unwrap();
    let city = s.game.players.get(a).unwrap().cities[0];
    let center = s.game.cities.get(city).unwrap().plot;
    for plot in std::iter::once(center).chain(s.game.board.neighbors(center)) {
        let t = s.game.board.get_mut(plot).unwrap();
        t.terrain = Terrain::Grassland;
        t.feature = None;
        t.hills = false;
        t.resource = None;
        t.owner = Some(a);
        s.game.cities.get_mut(city).unwrap().territory.insert(plot);
    }
    let plot = s.game.board.neighbors(center)[0];
    let district = s.game.districts.insert(District {
        fortification: Some(Default::default()),
        city,
        kind: "encampment".into(),
        plot,
        buildings: [
            "barracks".into(),
            "armory".into(),
            "military_academy".into(),
        ]
        .into(),
        ..Default::default()
    });
    s.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    s.game.board.get_mut(plot).unwrap().district = Some(district);
    let p = s.game.players.get_mut(a).unwrap();
    p.civics
        .extend(["nationalism".into(), "mobilization".into()]);
    p.technologies.insert("sailing".into());
    p.gold = 10_000_000;
    p.faith = 10_000_000;
    configuration_fixture::repair(&mut s, a);
    (s, city, district)
}
fn order(kind: &str, formation: UnitFormation) -> Production {
    Production::Unit(UnitOrder::new(kind, formation))
}
#[test]
fn formation_gates_costs_and_atomic_purchase() {
    let (mut s, city, district) = fixture();
    let a = s.game.active_player;
    let corps = order("warrior", UnitFormation::CorpsOrFleet);
    let army = order("warrior", UnitFormation::ArmyOrArmada);
    assert_ne!(corps, Production::Unit("warrior".into()));
    assert_ne!(corps, army);
    assert_eq!(
        query::production_cost(&s.rules, &corps),
        Some(s.rules.units["warrior"].cost * 150 / 100)
    );
    assert_eq!(
        query::production_cost(&s.rules, &army),
        Some(s.rules.units["warrior"].cost * 225 / 100)
    );
    assert_eq!(
        query::purchase_cost(&s.rules, &s.game, a, city, &corps, false),
        query::purchase_cost(
            &s.rules,
            &s.game,
            a,
            city,
            &Production::Unit("warrior".into()),
            false
        )
        .map(|v| v * 2)
    );
    s.game.districts.get_mut(district).unwrap().pillaged = true;
    let before = serde_json::to_value(&s.game).unwrap();
    assert!(
        s.execute(
            a,
            Command::Purchase {
                city,
                item: corps.clone(),
                currency: Currency::Gold
            }
        )
        .is_err()
    );
    assert_eq!(before, serde_json::to_value(&s.game).unwrap());
    s.game.districts.get_mut(district).unwrap().pillaged = false;
    let ids: Vec<_> = s.game.units.ids().collect();
    s.execute(
        a,
        Command::Purchase {
            city,
            item: corps,
            currency: Currency::Gold,
        },
    )
    .unwrap();
    let id = s.game.units.ids().find(|id| !ids.contains(id)).unwrap();
    assert_eq!(c6_sim::tactics::formation(&s.game, id), 2);
    assert_eq!(c6_sim::tactics::maintenance_percent(&s.game, id), 150);
    assert!(s.game.units.get(id).unwrap().training_experience_percent > 0);
    for kind in ["builder", "battering_ram", "fighter", "giant_death_robot"] {
        assert!(
            query::can_produce(
                &s.rules,
                &s.game,
                city,
                &order(kind, UnitFormation::ArmyOrArmada)
            )
            .is_err()
        );
    }
}
#[test]
fn investments_resource_receipts_resume_and_completion_preserve_formation() {
    let (mut s, city, _) = fixture();
    let a = s.game.active_player;
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert("iron_working".into());
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .resources
        .insert("iron".into(), 100);
    let kind = c6_sim::civilization::replacement_for(
        &s.rules,
        s.game.players.get(a).unwrap(),
        c6_sim::civilization::ContentKind::Unit,
        "swordsman",
    )
    .to_owned();
    let single = Production::Unit(kind.clone().into());
    let corps = order(&kind, UnitFormation::CorpsOrFleet);
    s.execute(
        a,
        Command::SetProduction {
            city,
            production: corps.clone(),
        },
    )
    .unwrap();
    let paid = 100 - s.game.players.get(a).unwrap().resources["iron"];
    assert_eq!(
        paid,
        s.rules.units[&kind]
            .resource_cost
            .as_ref()
            .unwrap()
            .acquisition
            * 2
    );
    production::add(&s.rules, &mut s.game, city, 123).unwrap();
    s.execute(
        a,
        Command::SetProduction {
            city,
            production: single.clone(),
        },
    )
    .unwrap();
    let stock = s.game.players.get(a).unwrap().resources["iron"];
    s.execute(
        a,
        Command::SetProduction {
            city,
            production: corps.clone(),
        },
    )
    .unwrap();
    assert_eq!(stock, s.game.players.get(a).unwrap().resources["iron"]);
    assert_eq!(production::progress(&s.game, city), 123);
    let text = serde_json::to_string(&s.game).unwrap();
    s.game = serde_json::from_str(&text).unwrap();
    c6_sim::validation::validate_game(&s.rules, &s.game).unwrap();
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &corps).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    let old: Vec<_> = s.game.units.ids().collect();
    assert!(c6_sim::engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut Vec::new()
    ));
    let id = s.game.units.ids().find(|id| !old.contains(id)).unwrap();
    assert_eq!(c6_sim::tactics::formation(&s.game, id), 2);
    assert_eq!(s.game.units.get(id).unwrap().kind, kind);
    assert!(
        s.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .investment(&single)
            .is_some()
    );
}
#[test]
fn ikanda_buildings_yields_and_formation_rate_stack_only_when_operational() {
    let (mut s, city, district) = fixture();
    let a = s.game.active_player;
    s.game.districts.get_mut(district).unwrap().kind = "ikanda".into();
    s.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .remove("military_academy");
    let corps = order("warrior", UnitFormation::CorpsOrFleet);
    s.execute(
        a,
        Command::SetProduction {
            city,
            production: corps.clone(),
        },
    )
    .unwrap();
    assert_eq!(query::production_yield(&s.rules, &s.game, city, 100), 125);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .civics
        .insert("craftsmanship".into());
    configuration_fixture::select(&mut s, a, &["agoge"]);
    assert_eq!(query::production_yield(&s.rules, &s.game, city, 100), 175);
    configuration_fixture::select(&mut s, a, &[]);
    s.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("military_academy".into());
    assert_eq!(query::production_yield(&s.rules, &s.game, city, 100), 125);
    s.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .remove("military_academy");
    let with = query::city_yields(&s.rules, &s.game, city);
    s.game.districts.get_mut(district).unwrap().kind = "encampment".into();
    let without = query::city_yields(&s.rules, &s.game, city);
    assert_eq!(with.gold - without.gold, 400);
    assert_eq!(with.science - without.science, 200);
    assert_eq!(query::production_yield(&s.rules, &s.game, city, 100), 100);
    assert!(query::can_produce(&s.rules, &s.game, city, &corps).is_err());
    s.game.districts.get_mut(district).unwrap().kind = "ikanda".into();
    s.game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(query::production_yield(&s.rules, &s.game, city, 100), 100);
    s.game.districts.get_mut(district).unwrap().pillaged = false;
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .civics
        .remove("nationalism");
    assert!(query::can_produce(&s.rules, &s.game, city, &corps).is_err());
}
#[test]
fn discovery_orders_are_pure_roundtrip_and_all_submit() {
    let (s, city, _) = fixture();
    let a = s.game.active_player;
    let before = s.snapshot_json().unwrap();
    let observation = c6_sim::visibility::observe_with_rules(&s.rules, &s.game, a).unwrap();
    let wire = serde_json::to_string(&observation).unwrap();
    let decoded: c6_sim::visibility::Observation = serde_json::from_str(&wire).unwrap();
    assert!(!query::construction::observed_production_options(&s.rules, &decoded).is_empty());
    let decision = s.decision();
    assert_eq!(before, s.snapshot_json().unwrap());
    let commands: Vec<_> = decision.legal_commands.into_iter().filter(|c| matches!(c, Command::SetProduction { city: id, production: Production::Unit(_) } | Command::Purchase { city: id, item: Production::Unit(_), .. } if *id == city)).collect();
    assert!(commands.iter().any(|c| matches!(
        c,
        Command::SetProduction {
            production: Production::Unit(UnitOrder {
                formation: UnitFormation::ArmyOrArmada,
                ..
            }),
            ..
        }
    )));
    for command in commands {
        let wire = serde_json::to_string(&command).unwrap();
        let decoded = serde_json::from_str(&wire).unwrap();
        let mut candidate = Simulator::from_snapshot_json(s.rules.clone(), &before).unwrap();
        candidate
            .execute(a, decoded)
            .unwrap_or_else(|e| panic!("offered {command:?}: {e:?}"));
    }
}
#[test]
fn naval_facility_and_shaka_early_civic_orders() {
    let (mut s, city, district) = fixture();
    let a = s.game.active_player;
    let d = s.game.districts.get_mut(district).unwrap();
    d.kind = "harbor".into();
    d.buildings = ["lighthouse".into(), "shipyard".into(), "seaport".into()].into();
    let center = s.game.cities.get(city).unwrap().plot;
    for plot in s.game.board.neighbors(center) {
        s.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    let army = order("galley", UnitFormation::ArmyOrArmada);
    let ids: Vec<_> = s.game.units.ids().collect();
    s.execute(
        a,
        Command::Purchase {
            city,
            item: army,
            currency: Currency::Gold,
        },
    )
    .unwrap();
    let id = s.game.units.ids().find(|id| !ids.contains(id)).unwrap();
    assert_eq!(c6_sim::tactics::formation(&s.game, id), 3);
    assert_eq!(c6_sim::tactics::maintenance_percent(&s.game, id), 200);
    let (mut s, city, district) = fixture();
    let a = s.game.active_player;
    let p = s.game.players.get_mut(a).unwrap();
    p.civilization = "zulu".into();
    p.leader = "shaka".into();
    p.civics.clear();
    p.civics.insert("mercenaries".into());
    configuration_fixture::repair(&mut s, a);
    let d = s.game.districts.get_mut(district).unwrap();
    d.kind = "ikanda".into();
    d.buildings.remove("military_academy");
    assert!(
        query::can_produce(
            &s.rules,
            &s.game,
            city,
            &order("warrior", UnitFormation::CorpsOrFleet)
        )
        .is_ok()
    );
    assert!(
        query::can_produce(
            &s.rules,
            &s.game,
            city,
            &order("warrior", UnitFormation::ArmyOrArmada)
        )
        .is_err()
    );
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .civics
        .insert("nationalism".into());
    assert!(
        query::can_produce(
            &s.rules,
            &s.game,
            city,
            &order("warrior", UnitFormation::ArmyOrArmada)
        )
        .is_ok()
    );
}
#[test]
fn recurring_resource_upkeep_matches_merged_formations() {
    let (mut s, city, _) = fixture();
    let a = s.game.active_player;
    let plot = s.game.cities.get(city).unwrap().plot;
    let id =
        c6_sim::civilization::complete::spawn(&s.rules, &mut s.game, a, "infantry", plot).unwrap();
    c6_sim::tactics::grant_formation(
        &s.rules,
        &mut s.game,
        id,
        c6_sim::tactics::Formation::ArmyOrArmada,
    )
    .unwrap();
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .resources
        .insert("oil".into(), 10);
    c6_sim::unit_economy::settle_resources(&s.rules, &mut s.game, a);
    assert_eq!(s.game.players.get(a).unwrap().resources["oil"], 9);
    let unit = &s.rules.units["infantry"];
    let payment = c6_sim::formation_production::resource_cost(
        unit,
        &UnitOrder::new("infantry", UnitFormation::ArmyOrArmada),
        100,
    )
    .unwrap();
    assert_eq!(
        payment.amount,
        unit.resource_cost.as_ref().unwrap().acquisition * 3
    );
}
#[test]
fn turn_completion_and_upgrade_keep_order_identity() {
    let (mut s, city, _) = fixture();
    let a = s.game.active_player;
    let corps = order("warrior", UnitFormation::CorpsOrFleet);
    s.execute(
        a,
        Command::SetProduction {
            city,
            production: corps.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &corps).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    for _ in 0..50 {
        let decision = s.decision();
        let Some(command) = decision
            .legal_commands
            .iter()
            .find(|c| decision.is_required_command(c))
            .cloned()
        else {
            break;
        };
        s.execute(a, command).unwrap();
    }
    let ids: Vec<_> = s.game.units.ids().collect();
    s.execute(a, Command::EndTurn).unwrap();
    let id = s.game.units.ids().find(|id| !ids.contains(id)).unwrap();
    assert_eq!(c6_sim::tactics::formation(&s.game, id), 2);
    assert!(s.game.cities.get(city).unwrap().production.is_none());
    // A separate command-driven purchase can immediately use the ordinary upgrade pipeline.
    let (mut s, city, _) = fixture();
    let a = s.game.active_player;
    let old: Vec<_> = s.game.units.ids().collect();
    s.execute(
        a,
        Command::Purchase {
            city,
            item: corps,
            currency: Currency::Gold,
        },
    )
    .unwrap();
    let id = s.game.units.ids().find(|id| !old.contains(id)).unwrap();
    let experience = s.game.units.get(id).unwrap().training_experience_percent;
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert("iron_working".into());
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .resources
        .insert("iron".into(), 100);
    s.execute(a, Command::UpgradeUnit { unit: id }).unwrap();
    assert_eq!(c6_sim::tactics::formation(&s.game, id), 2);
    assert_ne!(s.game.units.get(id).unwrap().kind, "warrior");
    assert_eq!(
        s.game.units.get(id).unwrap().training_experience_percent,
        experience
    );
}
#[test]
fn purchased_corps_merges_with_single_into_army() {
    let (mut s, city, _) = fixture();
    let a = s.game.active_player;
    let old: Vec<_> = s.game.units.ids().collect();
    s.execute(
        a,
        Command::Purchase {
            city,
            item: order("warrior", UnitFormation::CorpsOrFleet),
            currency: Currency::Gold,
        },
    )
    .unwrap();
    let corps = s.game.units.ids().find(|id| !old.contains(id)).unwrap();
    let single = old
        .into_iter()
        .find(|id| {
            s.game
                .units
                .get(*id)
                .is_some_and(|u| u.owner == a && u.kind == "warrior")
        })
        .unwrap();
    let center = s.game.units.get(corps).unwrap().plot;
    s.game.units.get_mut(single).unwrap().plot = s.game.board.neighbors(center)[1];
    s.execute(
        a,
        Command::System(c6_sim::systems::SystemCommand::Tactics(
            c6_sim::tactics::Command::FormFormation {
                unit: corps,
                other: single,
            },
        )),
    )
    .unwrap();
    assert_eq!(c6_sim::tactics::formation(&s.game, corps), 3);
    assert!(s.game.units.get(single).is_none());
}
#[test]
fn inland_seaport_deployment_and_pending_duplicate_keep_full_order() {
    let (mut s, city, district) = fixture();
    let a = s.game.active_player;
    let center = s.game.cities.get(city).unwrap().plot;
    let harbor = s
        .game
        .board
        .ids()
        .find(|id| s.game.board.distance(center, *id) == Some(2))
        .unwrap();
    let old = s.game.districts.get(district).unwrap().plot;
    s.game.board.get_mut(old).unwrap().district = None;
    let d = s.game.districts.get_mut(district).unwrap();
    d.kind = "harbor".into();
    d.plot = harbor;
    d.buildings = ["lighthouse".into(), "shipyard".into(), "seaport".into()].into();
    let t = s.game.board.get_mut(harbor).unwrap();
    t.terrain = Terrain::Coast;
    t.owner = Some(a);
    t.city = None;
    t.feature = None;
    t.resource = None;
    t.district = Some(district);
    s.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(harbor);
    let item = order("galley", UnitFormation::CorpsOrFleet);
    assert_eq!(query::can_produce(&s.rules, &s.game, city, &item), Ok(()));
    s.game.world.wonders.insert("venetian_arsenal".into(), city);
    s.execute(
        a,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
    production::add(&s.rules, &mut s.game, city, cost).unwrap();
    for _ in 0..50 {
        let decision = s.decision();
        let Some(command) = decision
            .legal_commands
            .iter()
            .find(|c| decision.is_required_command(c))
            .cloned()
        else {
            break;
        };
        s.execute(a, command).unwrap();
    }
    s.execute(a, Command::EndTurn).unwrap();
    let unit = s
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == a && u.kind == "galley")
        .unwrap()
        .0;
    assert_eq!(s.game.units.get(unit).unwrap().plot, harbor);
    assert_eq!(c6_sim::tactics::formation(&s.game, unit), 2);
    let pending = c6_sim::ordinary_content::pending_unit_grants(&s.game, a);
    assert_eq!(pending.len(), 1);
    assert_eq!(
        pending[0].order,
        UnitOrder::new("galley", UnitFormation::CorpsOrFleet)
    );
    let json = serde_json::to_string(&s.game).unwrap();
    s.game = serde_json::from_str(&json).unwrap();
    let slot = s
        .game
        .board
        .neighbors(harbor)
        .into_iter()
        .find(|id| *id != center && !s.game.cities.get(city).unwrap().territory.contains(id))
        .unwrap();
    s.game.cities.get_mut(city).unwrap().territory.insert(slot);
    let t = s.game.board.get_mut(slot).unwrap();
    t.terrain = Terrain::Coast;
    t.owner = Some(a);
    t.feature = None;
    t.resource = None;
    c6_sim::ordinary_content::on_event(
        &s.rules,
        &mut s.game,
        &c6_sim::engine::GameEvent::TurnStarted { actor: a },
    );
    let units: Vec<_> = s
        .game
        .units
        .iter()
        .filter(|(_, u)| u.owner == a && u.kind == "galley")
        .map(|(id, _)| id)
        .collect();
    assert_eq!(units.len(), 2);
    assert!(
        units
            .into_iter()
            .all(|id| c6_sim::tactics::formation(&s.game, id) == 2)
    );
    assert!(c6_sim::ordinary_content::pending_unit_grants(&s.game, a).is_empty());
}

#[test]
fn malformed_formation_investments_are_rejected_by_snapshot_validation() {
    let (mut s, city, _) = fixture();
    s.game
        .cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .investments
        .push(production::ProductionInvestment {
            item: order("builder", UnitFormation::CorpsOrFleet),
            invested: 0,
            upfront_resources: Default::default(),
            started_turn: s.game.turn,
        });
    assert!(c6_sim::validation::validate_game(&s.rules, &s.game).is_err());
}

#[test]
fn blocked_formation_quotes_preserve_reasons_investment_and_recover_on_unlock_or_repair() {
    use query::construction::{PurchaseItem, observe_facts};
    let (mut s, city, district) = fixture();
    let a = s.game.active_player;
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .technologies
        .insert("iron_working".into());
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .resources
        .insert("iron".into(), 100);
    let kind = c6_sim::civilization::replacement_for(
        &s.rules,
        s.game.players.get(a).unwrap(),
        c6_sim::civilization::ContentKind::Unit,
        "swordsman",
    )
    .to_owned();
    let unit_order = UnitOrder::new(kind, UnitFormation::CorpsOrFleet);
    let item = Production::Unit(unit_order.clone());
    let price_key = PurchaseItem::Unit(unit_order.clone());
    s.execute(
        a,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    production::add(&s.rules, &mut s.game, city, 123).unwrap();
    let investment =
        serde_json::to_value(&s.game.cities.get(city).unwrap().production_bank).unwrap();
    let stock = s.game.players.get(a).unwrap().resources.clone();
    assert!(
        observe_facts(&s.rules, &s.game, a).cities[&city].prices[&price_key]
            .gold
            .is_some()
    );
    for facility_block in [false, true] {
        if facility_block {
            s.game.districts.get_mut(district).unwrap().pillaged = true;
        } else {
            s.game
                .players
                .get_mut(a)
                .unwrap()
                .civics
                .remove("nationalism");
        }
        let expected = if facility_block {
            "formation requires operating military_academy"
        } else {
            "formation civic not unlocked"
        };
        let before = s.snapshot_json().unwrap();
        let facts = observe_facts(&s.rules, &s.game, a);
        let cf = &facts.cities[&city];
        assert_eq!(cf.unit_recruitment[&unit_order], Err(expected.into()));
        assert!(!cf.prices.contains_key(&price_key));
        assert_eq!(
            query::can_produce(&s.rules, &s.game, city, &item),
            Err(expected.into())
        );
        assert!(
            matches!(s.execute(a, Command::Purchase { city, item: item.clone(), currency: Currency::Gold }), Err(c6_sim::engine::Error::Invalid(reason)) if reason == expected)
        );
        assert_eq!(before, s.snapshot_json().unwrap());
        for command in s.decision().legal_commands {
            let mut candidate = Simulator::from_snapshot_json(s.rules.clone(), &before).unwrap();
            candidate
                .execute(a, command.clone())
                .unwrap_or_else(|error| panic!("offered {command:?}: {error:?}"));
        }
        assert_eq!(
            investment,
            serde_json::to_value(&s.game.cities.get(city).unwrap().production_bank).unwrap()
        );
        assert_eq!(stock, s.game.players.get(a).unwrap().resources);
        assert_eq!(production::progress(&s.game, city), 123);
        if facility_block {
            s.game.districts.get_mut(district).unwrap().pillaged = false;
        } else {
            s.game
                .players
                .get_mut(a)
                .unwrap()
                .civics
                .insert("nationalism".into());
        }
        let cf = &observe_facts(&s.rules, &s.game, a).cities[&city];
        assert_eq!(cf.unit_recruitment[&unit_order], Ok(()));
        assert!(cf.prices[&price_key].gold.is_some());
        assert!(query::can_produce(&s.rules, &s.game, city, &item).is_ok());
        assert_eq!(production::progress(&s.game, city), 123);
    }
}
