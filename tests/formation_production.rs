//! Public-rule coverage for the independent approximate simulator.
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use super::owner_activation::next_activation;
use c6_sim::{
    engine::{Command, Currency, Simulator},
    ids::*,
    model::*,
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value},
    production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    tactics::{self, Experience},
};
use std::sync::Arc;
fn fixture() -> (Simulator, CityId, DistrictId) {
    fixture_with_rules(Ruleset::stock())
}

fn fixture_with_rules(rules: Ruleset) -> (Simulator, CityId, DistrictId) {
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
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    s.execute(a, found).unwrap();
    let city = s.game.players.get(a).unwrap().cities[0];
    let center = s.game.cities.get(city).unwrap().plot;
    for plot in std::iter::once(center).chain(s.game.board.neighbors(center)) {
        let t = s.game.board.get_mut(plot).unwrap();
        t.terrain = Terrain::Grassland;
        vegetation_fixture::clear_feature(t);
        t.hills = false;
        t.resource = None;
        t.owner = Some(a);
        s.game.cities.get_mut(city).unwrap().territory.insert(plot);
    }
    let plot = s.game.board.neighbors(center)[0];
    let district = s.game.districts.insert(District {
        fortification: Some(Default::default()),
        city,
        kind: DistrictKind::Encampment,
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
    p.gold.set_cents(10_000_000);
    p.faith = 10_000_000.into();
    configuration_fixture::repair(&mut s, a);
    (s, city, district)
}
fn order(kind: &str, formation: UnitFormation) -> Production {
    Production::Unit(UnitOrder::new(kind, formation))
}

fn install_training_district(
    s: &mut Simulator,
    city: CityId,
    kind: DistrictKind,
    buildings: BuildingInventory,
) -> DistrictId {
    let center = s.game.cities.get(city).unwrap().plot;
    let plot = s
        .game
        .board
        .neighbors(center)
        .into_iter()
        .find(|&plot| s.game.board.get(plot).unwrap().district.is_none())
        .unwrap();
    let district = s.game.districts.insert(District {
        city,
        kind,
        plot,
        buildings,
        ..District::default()
    });
    s.game.board.get_mut(plot).unwrap().district = Some(district);
    s.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    district
}

fn check_training_experience(s: &Simulator, city: CityId, cases: &[(&str, i32)]) {
    for &(kind, expected) in cases {
        assert!(
            s.rules.units.contains_key(kind),
            "missing fixture unit {kind}"
        );
        assert_eq!(
            tactics::training_experience_percent(&s.rules, &s.game, city, kind),
            expected,
            "{kind}"
        );
    }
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
        Some(s.rules.units["warrior"].cost * 2)
    );
    assert_eq!(
        query::production_cost(&s.rules, &army),
        Some(s.rules.units["warrior"].cost * 3)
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
        .map(|v| v * 3 / 2)
    );
    s.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("military_academy", true);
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
    s.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("military_academy", false);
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
    assert_eq!(
        s.game.units.get(id).unwrap().training_experience_bonus(),
        75
    );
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
fn nihang_faith_recruitment_uses_the_stock_basis_at_every_rank() {
    use c6_sim::{
        diplomacy::{Alliance, AllianceKind},
        player_view::{ConstructionCategory, ConstructionMethod},
    };

    let (mut s, city, _) = fixture();
    let actor = s.game.active_player;
    let lahore = add_purchase_city_state(&mut s.game, "lahore");
    let partner = s
        .game
        .players
        .iter()
        .find(|&(id, player)| id != actor && player.kind == PlayerKind::Major)
        .unwrap()
        .0;
    let single = order("nihang", UnitFormation::Single);
    let mut opening = s.game.clone();
    let opening_player = opening.players.get_mut(actor).unwrap();
    opening_player.technologies.clear();
    opening_player.civics.clear();
    assert_eq!(
        query::purchase_cost(&s.rules, &opening, actor, city, &single, true),
        Some(20_000)
    );
    let player = s.game.players.get_mut(actor).unwrap();
    player.technologies = s
        .rules
        .technologies
        .keys()
        .take(s.rules.technologies.len().div_ceil(2))
        .cloned()
        .collect();
    assert_eq!(
        c6_sim::city_economy::research_progress_percent(&s.rules, player),
        50
    );
    assert_eq!(s.rules.units["nihang"].cost, 10_000);
    let mut authored = (*s.rules).clone();
    authored.id = "authored_nihang_prices".into();
    let mut authored_game = s.game.clone();
    authored_game.ruleset_id.clone_from(&authored.id);
    assert_eq!(
        query::purchase_cost(&authored, &authored_game, actor, city, &single, true),
        Some(20_000)
    );
    let mut quick = s.game.clone();
    quick.systems.environment.speed_percent = 67;
    assert_eq!(
        query::purchase_cost(&s.rules, &quick, actor, city, &single, true),
        Some(33_000)
    );

    let method = ConstructionMethod::Purchase(Currency::Faith);
    let purchase = |item: &Production| Command::Purchase {
        city,
        item: item.clone(),
        currency: Currency::Faith,
    };
    assert!(!s.player_view().unwrap().allows(&purchase(&single)).unwrap());
    assert!(s.execute(actor, purchase(&single)).is_err());

    s.game
        .players
        .get_mut(partner)
        .unwrap()
        .envoys
        .insert(lahore, 3);
    s.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(actor, partner),
        Alliance {
            a: actor.min(partner),
            b: actor.max(partner),
            kind: AllianceKind::Economic,
            experience: 24_000,
            until: s.game.turn + 10,
            boost_elapsed: 0,
        },
    );
    assert!(s.player_view().unwrap().allows(&purchase(&single)).unwrap());
    s.game.systems.diplomacy.alliances.clear();
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .envoys
        .insert(lahore, 4);

    let initial = s.game.clone();
    for (formation, price) in [
        (UnitFormation::Single, 50_000),
        (UnitFormation::CorpsOrFleet, 75_000),
        (UnitFormation::ArmyOrArmada, 112_500),
    ] {
        s.game = initial.clone();
        let item = order("nihang", formation);
        let command = purchase(&item);
        assert_eq!(
            query::purchase_cost(&s.rules, &s.game, actor, city, &item, true),
            Some(price)
        );
        assert_eq!(
            query::purchase_cost(&s.rules, &s.game, actor, city, &item, false),
            None
        );
        assert!(
            !s.player_view()
                .unwrap()
                .allows(&Command::SetProduction {
                    city,
                    production: item.clone(),
                })
                .unwrap()
        );
        s.game.players.get_mut(actor).unwrap().faith = (price - 1).into();
        assert!(!s.player_view().unwrap().allows(&command).unwrap());
        assert!(s.execute(actor, command.clone()).is_err());
        assert_eq!(
            s.game.players.get(actor).unwrap().faith.hundredths(),
            price - 1
        );

        s.game.players.get_mut(actor).unwrap().faith = price.into();
        let view = s.player_view().unwrap();
        assert_eq!(
            view.construction_candidates(city, ConstructionCategory::Units, method)
                .unwrap()
                .into_iter()
                .find(|(candidate, _)| candidate == &item)
                .and_then(|(_, choice)| choice.purchase_cost),
            Some(price)
        );
        assert_eq!(
            view.assess_construction(city, &item, method)
                .unwrap()
                .purchase_cost,
            Some(price)
        );
        s.execute(actor, command).unwrap();
        assert_eq!(s.game.players.get(actor).unwrap().faith.hundredths(), 0);
        let id = s
            .game
            .units
            .ids()
            .find(|id| !initial.units.contains(*id))
            .unwrap();
        assert_eq!(s.game.units.get(id).unwrap().kind, "nihang");
        assert_eq!(tactics::formation(&s.game, id), formation.size());
    }
}

#[test]
fn nihang_faith_recruitment_applies_speed_facility_and_currency_modifiers() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};

    let (mut s, city, _) = fixture();
    let actor = s.game.active_player;
    let lahore = add_purchase_city_state(&mut s.game, "lahore");
    let ngazargamu = add_purchase_city_state(&mut s.game, "ngazargamu");
    let player = s.game.players.get_mut(actor).unwrap();
    player.envoys.extend([(lahore, 3), (ngazargamu, 3)]);
    player.civics.extend(s.rules.civics.keys().cloned());
    assert_eq!(
        c6_sim::city_economy::research_progress_percent(&s.rules, player),
        100
    );
    Arc::make_mut(&mut s.rules)
        .governments
        .get_mut("chiefdom")
        .unwrap()
        .abilities
        .faith_purchase_discount = 25;
    s.game.systems.environment.speed_percent = 67;
    let item = order("nihang", UnitFormation::CorpsOrFleet);
    // Quick scales the single basis to 268. The Academy saves 134 of 536.
    // The resulting 804 Faith is reduced to 120 after the city and government discounts.
    assert_eq!(
        query::purchase_cost(&s.rules, &s.game, actor, city, &item, true),
        Some(12_000)
    );
    s.game.systems.congress.active.push(Enactment {
        resolution: Resolution::MercenaryCompanies,
        side: Side::B,
        target: Target::Currency("faith".into()),
        expires: s.game.turn + 1,
    });
    assert_eq!(
        query::purchase_cost(&s.rules, &s.game, actor, city, &item, true),
        Some(6_000)
    );
    s.game.systems.congress.active[0].target = Target::Currency("production".into());
    assert_eq!(
        query::purchase_cost(&s.rules, &s.game, actor, city, &item, true),
        Some(12_000)
    );
}

fn add_purchase_city_state(game: &mut Game, key: &str) -> PlayerId {
    use c6_sim::diplomacy::{CityState, CityStateIdentity, city_state_definition};

    let definition = city_state_definition(key).unwrap();
    let player = game.players.insert(Player {
        alive: true,
        kind: PlayerKind::CityState,
        ..Default::default()
    });
    game.systems.diplomacy.city_states.insert(
        player,
        CityState {
            identity: CityStateIdentity::Other(definition.key.into()),
            category: definition.category,
            quests: Default::default(),
        },
    );
    player
}

#[test]
fn intact_academy_admits_formations_through_the_city_center() {
    use c6_sim::player_view::{ConstructionCategory, ConstructionMethod};
    use production::QueueEdit;

    let (mut s, city, encampment) = fixture();
    let actor = s.game.active_player;
    install_training_district(
        &mut s,
        city,
        DistrictKind::GovernmentPlaza,
        ["grand_masters_chapel".into()].into(),
    );
    let center = s.game.cities.get(city).unwrap().plot;
    let muster = s.game.districts.get(encampment).unwrap().plot;
    for (_, unit) in s.game.units.iter_mut() {
        if unit.owner == actor && unit.plot == center {
            unit.plot = muster;
        }
    }
    let corps = order("warrior", UnitFormation::CorpsOrFleet);
    s.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
    )
    .unwrap();
    s.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append {
                item: corps.clone(),
            },
        },
    )
    .unwrap();
    s.game.districts.get_mut(encampment).unwrap().pillaged = true;

    assert_eq!(query::can_produce(&s.rules, &s.game, city, &corps), Ok(()));
    let view = s.player_view().unwrap();
    for method in [ConstructionMethod::Select, ConstructionMethod::Append] {
        assert!(view.assess_construction(city, &corps, method).is_ok());
    }
    for currency in [Currency::Gold, Currency::Faith] {
        let method = ConstructionMethod::Purchase(currency);
        let quote = view.assess_construction(city, &corps, method).unwrap();
        assert!(quote.purchase_cost.is_some());
        assert!(
            view.construction_candidates(city, ConstructionCategory::Units, method)
                .unwrap()
                .iter()
                .any(|(item, choice)| item == &corps && choice == &quote)
        );
        let mut candidate = Simulator {
            game: s.game.clone(),
            rules: s.rules.clone(),
        };
        let units = candidate.game.units.ids().collect::<Vec<_>>();
        candidate
            .execute(
                actor,
                Command::Purchase {
                    city,
                    item: corps.clone(),
                    currency,
                },
            )
            .unwrap();
        let unit = candidate
            .game
            .units
            .ids()
            .find(|id| !units.contains(id))
            .unwrap();
        assert_eq!(tactics::formation(&candidate.game, unit), 2);
        assert_eq!(candidate.game.units.get(unit).unwrap().plot, center);
    }
    s.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::RemoveActive,
        },
    )
    .unwrap();
    assert_eq!(s.game.cities.get(city).unwrap().production, Some(corps));
}

#[test]
fn training_experience_follows_intact_building_families_and_unit_eligibility() {
    let (mut s, city, encampment) = fixture();
    check_training_experience(
        &s,
        city,
        &[
            ("warrior", 75),
            ("archer", 75),
            ("spearman", 75),
            ("scout", 0),
            ("skirmisher", 0),
            ("ranger", 75),
            ("spec_ops", 0),
            ("warakaq", 75),
            ("horseman", 50),
            ("catapult", 50),
            ("keshig", 50),
            ("builder", 0),
            ("battering_ram", 0),
            ("apostle", 0),
            ("giant_death_robot", 0),
            ("galley", 0),
            ("aircraft_carrier", 0),
            ("fighter", 0),
        ],
    );
    let buildings = &mut s.game.districts.get_mut(encampment).unwrap().buildings;
    buildings.install("basilikoi_paides".into());
    check_training_experience(&s, city, &[("warrior", 75), ("ranger", 75)]);
    let buildings = &mut s.game.districts.get_mut(encampment).unwrap().buildings;
    buildings.set_pillaged("barracks", true);
    check_training_experience(&s, city, &[("warrior", 75), ("ranger", 75)]);
    let buildings = &mut s.game.districts.get_mut(encampment).unwrap().buildings;
    buildings.set_pillaged("basilikoi_paides", true);
    buildings.install("ordu".into());
    buildings.install("stable".into());
    check_training_experience(
        &s,
        city,
        &[
            ("warrior", 50),
            ("scout", 0),
            ("ranger", 50),
            ("warakaq", 50),
            ("horseman", 75),
            ("catapult", 75),
            ("keshig", 75),
        ],
    );
    s.game.districts.get_mut(encampment).unwrap().pillaged = true;
    check_training_experience(&s, city, &[("warrior", 50), ("keshig", 75), ("ranger", 50)]);
    s.game
        .districts
        .get_mut(encampment)
        .unwrap()
        .buildings
        .pillage_all();
    check_training_experience(&s, city, &[("warrior", 0), ("keshig", 0), ("ranger", 0)]);

    install_training_district(
        &mut s,
        city,
        DistrictKind::Harbor,
        ["lighthouse".into(), "shipyard".into(), "seaport".into()].into(),
    );
    check_training_experience(
        &s,
        city,
        &[
            ("galley", 75),
            ("aircraft_carrier", 75),
            ("fighter", 0),
            ("warrior", 0),
        ],
    );
}

#[test]
fn aircraft_record_the_operating_hangar_and_airport_bonus_at_training() {
    let (mut s, city, _) = fixture();
    let aerodrome = install_training_district(
        &mut s,
        city,
        DistrictKind::Aerodrome,
        ["hangar".into(), "airport".into()].into(),
    );
    let actor = s.game.active_player;
    let player = s.game.players.get_mut(actor).unwrap();
    player.technologies.insert("flight".into());
    player.resources.insert("oil".into(), 40);

    let item = Production::Unit("biplane".into());
    let mut planes = Vec::new();
    for (airport_pillaged, expected) in [(false, 75), (true, 25)] {
        s.game
            .districts
            .get_mut(aerodrome)
            .unwrap()
            .buildings
            .set_pillaged("airport", airport_pillaged);
        check_training_experience(
            &s,
            city,
            &[
                ("biplane", expected),
                ("bomber", expected),
                ("warrior", 75),
                ("aircraft_carrier", 0),
            ],
        );
        s.execute(
            actor,
            Command::SetProduction {
                city,
                production: item.clone(),
            },
        )
        .unwrap();
        let cost = query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
        production::add(&s.rules, &mut s.game, city, cost).unwrap();
        assert!(c6_sim::engine::complete_city_production(
            &s.rules,
            &mut s.game,
            city,
            &mut Vec::new(),
        ));
        planes.push(*s.game.players.get(actor).unwrap().units.last().unwrap());
    }
    assert_eq!(
        s.game
            .units
            .get(planes[0])
            .unwrap()
            .training_experience_bonus(),
        75
    );
    assert_eq!(
        s.game
            .units
            .get(planes[1])
            .unwrap()
            .training_experience_bonus(),
        25
    );
}

#[test]
fn edited_training_rules_are_recorded_once_and_absent_rules_grant_nothing() {
    let (mut s, city, district) = fixture();
    let a = s.game.active_player;
    let rules = Arc::make_mut(&mut s.rules);
    let mut old_definition = serde_json::to_value(&rules.buildings["armory"]).unwrap();
    old_definition
        .as_object_mut()
        .unwrap()
        .remove("modifier_rules");
    rules.buildings.insert(
        "armory".into(),
        serde_json::from_value(old_definition).unwrap(),
    );
    rules
        .buildings
        .get_mut("military_academy")
        .unwrap()
        .modifier_rules
        .clear();
    rules.buildings.get_mut("barracks").unwrap().modifier_rules = vec![Rule {
        recipient: RecipientKind::TrainedUnit,
        conditions: vec![
            RecipientCondition::SameCity,
            RecipientCondition::UnitKind("warrior".into()),
        ],
        operations: vec![Operation::AddPercent(Value::Experience(63))],
    }];
    c6_sim::validation::validate_game(&s.rules, &s.game).unwrap();
    let ids: Vec<_> = s.game.units.ids().collect();
    s.execute(
        a,
        Command::Purchase {
            city,
            item: Production::Unit("warrior".into()),
            currency: Currency::Gold,
        },
    )
    .unwrap();
    let unit = s.game.units.ids().find(|id| !ids.contains(id)).unwrap();
    assert_eq!(
        s.game.units.get(unit).unwrap().training_experience_bonus(),
        63
    );
    s.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("barracks", true);
    assert_eq!(
        tactics::training_experience_percent(&s.rules, &s.game, city, "warrior"),
        0
    );
    let snapshot = s.snapshot_json().unwrap();
    let s = Simulator::from_snapshot_json(Arc::clone(&s.rules), &snapshot).unwrap();
    assert_eq!(
        s.game.units.get(unit).unwrap().training_experience_bonus(),
        63
    );
}

#[test]
fn training_percentage_admission_and_extreme_combat_gain() {
    let (mut s, city, _) = fixture();
    let a = s.game.active_player;
    let mut rules = (*s.rules).clone();
    let valid = Rule {
        recipient: RecipientKind::TrainedUnit,
        conditions: vec![RecipientCondition::SameCity],
        operations: vec![Operation::AddPercent(Value::Experience(i32::MAX))],
    };
    for rule in [
        Rule {
            operations: vec![Operation::Add(Value::Experience(25))],
            ..valid.clone()
        },
        Rule {
            conditions: vec![RecipientCondition::OtherCity],
            ..valid.clone()
        },
        Rule {
            conditions: vec![RecipientCondition::UnitKind("missing_unit".into())],
            ..valid.clone()
        },
        Rule {
            recipient: RecipientKind::City,
            ..valid.clone()
        },
    ] {
        rules.buildings.get_mut("barracks").unwrap().modifier_rules = vec![rule];
        assert!(c6_sim::validation::validate_game(&rules, &s.game).is_err());
    }
    rules.buildings.get_mut("barracks").unwrap().modifier_rules = vec![valid];
    s = Simulator::new(Arc::new(rules), s.game).unwrap();
    let ids: Vec<_> = s.game.units.ids().collect();
    s.execute(
        a,
        Command::Purchase {
            city,
            item: Production::Unit("warrior".into()),
            currency: Currency::Gold,
        },
    )
    .unwrap();
    let unit = s.game.units.ids().find(|id| !ids.contains(id)).unwrap();
    assert_eq!(
        s.game.units.get(unit).unwrap().training_experience_bonus(),
        i32::MAX
    );
    assert_eq!(
        tactics::experience_gain(
            &s.rules,
            &s.game,
            unit,
            Experience::CityAttack {
                reduced_to_zero: false,
                already_zero: false,
                opponent: PlayerKind::Major,
            },
        ),
        tactics::experience_required(0)
    );
    assert_eq!(
        tactics::experience_gain(&s.rules, &s.game, unit, Experience::CityDefense),
        2
    );
}
#[test]
fn formation_purchase_quotes_round_per_order_and_match_faith_debit() {
    use c6_sim::{
        action_space::Availability,
        ordinary_content::PolicyEffect,
        player_view::{ConstructionCategory, ConstructionMethod},
        setup::GameSpeed,
    };

    let mut rules = Ruleset::stock();
    rules.id = "authored_formation_currency".into();
    let warrior = rules.units.get_mut("warrior").unwrap();
    warrior.gold_cost = 101;
    warrior.cost = 43;
    let (mut s, city, _) = fixture_with_rules(rules);
    let actor = s.game.active_player;
    configuration_fixture::select(&mut s, actor, &[]);
    let player = s.game.players.get(actor).unwrap();
    let government = player.government.clone();
    let policy = player.policies.first().unwrap().clone();
    let rules = Arc::make_mut(&mut s.rules);
    let government = &mut rules
        .governments
        .get_mut(government.as_str())
        .unwrap()
        .abilities;
    government.gold_purchase_discount = 15;
    government.faith_purchase_discount = 17;
    rules
        .policies
        .get_mut(&policy)
        .unwrap()
        .effects
        .push(PolicyEffect::UnitProductionCostPercent(13));
    s.game.systems.environment.speed_percent = GameSpeed::Quick.percent();

    let center = s.game.cities.get(city).unwrap().plot;
    let plot = s.game.board.neighbors(center)[1];
    let chapel = s.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::GovernmentPlaza,
        buildings: ["grand_masters_chapel".into()].into(),
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().districts.push(chapel);
    s.game.board.get_mut(plot).unwrap().district = Some(chapel);

    for pillaged in [true, false] {
        s.game
            .districts
            .get_mut(chapel)
            .unwrap()
            .buildings
            .set_pillaged("grand_masters_chapel", pillaged);
        let view = s.player_view().unwrap();
        let [gold_orders, faith_orders] = [Currency::Gold, Currency::Faith].map(|currency| {
            view.construction_candidates(
                city,
                ConstructionCategory::Units,
                ConstructionMethod::Purchase(currency),
            )
            .unwrap()
        });
        for (formation, gold, faith) in [
            (UnitFormation::Single, 64, 52),
            (UnitFormation::CorpsOrFleet, 97, 106),
            (UnitFormation::ArmyOrArmada, 146, 160),
        ] {
            let item = Production::Unit(UnitOrder::new("warrior", formation));
            for (currency, price) in [
                (Currency::Gold, Some(gold)),
                (Currency::Faith, (!pillaged).then_some(faith)),
            ] {
                assert_eq!(
                    query::purchase_cost(
                        &s.rules,
                        &s.game,
                        actor,
                        city,
                        &item,
                        currency == Currency::Faith
                    ),
                    price,
                );
                let quote =
                    view.assess_construction(city, &item, ConstructionMethod::Purchase(currency));
                assert_eq!(
                    quote.as_ref().ok().and_then(|choice| choice.purchase_cost),
                    price,
                );
                let listings = match currency {
                    Currency::Gold => &gold_orders,
                    Currency::Faith => &faith_orders,
                };
                assert_eq!(
                    listings
                        .iter()
                        .find(|(offered, _)| offered == &item)
                        .and_then(|(_, choice)| choice.purchase_cost),
                    price,
                );
                let command = Command::Purchase {
                    city,
                    item: item.clone(),
                    currency,
                };
                assert_eq!(view.allows(&command).unwrap(), price.is_some());
                if let Ok(choice) = quote {
                    assert_eq!(choice.availability, Availability::Known);
                }
            }
        }
    }

    let before = s.game.players.get(actor).unwrap().faith.hundredths();
    let faith_purchase = Command::Purchase {
        city,
        item: order("warrior", UnitFormation::ArmyOrArmada),
        currency: Currency::Faith,
    };
    s.execute(actor, faith_purchase).unwrap();
    assert_eq!(
        s.game.players.get(actor).unwrap().faith.hundredths(),
        before - 160
    );
}

#[test]
fn stock_formation_training_and_currency_share_the_city_production_basis() {
    use c6_sim::player_view::{ConstructionCategory, ConstructionMethod};

    for (kind, formation, production, gold, faith) in [
        (
            "infantry",
            UnitFormation::CorpsOrFleet,
            432,
            1_725,
            Some(860),
        ),
        ("frigate", UnitFormation::ArmyOrArmada, 421, 1_680, None),
    ] {
        let (mut s, city, _) = quick_formation_fixture(kind);
        let actor = s.game.active_player;
        let unit = UnitOrder::new(kind, formation);
        let expected_rate = if kind == "infantry" { 150 } else { 200 };
        assert_eq!(
            c6_sim::production_rules::adapter::unit_order_production_rate(
                &s.rules, &s.game, city, &unit, 100,
            ),
            expected_rate
        );
        let item = Production::Unit(unit);
        let cost = production * 100;
        assert_eq!(
            query::production_cost_in_city(&s.rules, &s.game, city, &item),
            Some(cost)
        );

        let initial_game = s.game.clone();
        for (currency, price) in [(Currency::Gold, Some(gold)), (Currency::Faith, faith)] {
            s.game = initial_game.clone();
            let is_faith = currency == Currency::Faith;
            let price = price.map(|amount| amount * 100);
            let method = ConstructionMethod::Purchase(currency);
            assert_eq!(
                query::purchase_cost(&s.rules, &s.game, actor, city, &item, is_faith),
                price
            );
            let view = s.player_view().unwrap();
            assert_eq!(
                view.construction_candidates(city, ConstructionCategory::Units, method)
                    .unwrap()
                    .into_iter()
                    .find(|(order, _)| order == &item)
                    .and_then(|(_, choice)| choice.purchase_cost),
                price
            );
            let Some(price) = price else { continue };
            let command = Command::Purchase {
                city,
                item: item.clone(),
                currency,
            };
            let balance = |player: &Player| {
                if is_faith {
                    player.faith.hundredths()
                } else {
                    player.gold.cents()
                }
            };
            let set_balance = |player: &mut Player, amount: i32| {
                if is_faith {
                    player.faith = amount.into();
                } else {
                    player.gold.set_cents(amount);
                }
            };
            set_balance(s.game.players.get_mut(actor).unwrap(), price - 1);
            assert!(!s.player_view().unwrap().allows(&command).unwrap());
            assert!(s.execute(actor, command.clone()).is_err());
            assert_eq!(balance(s.game.players.get(actor).unwrap()), price - 1);
            set_balance(s.game.players.get_mut(actor).unwrap(), price);
            assert_eq!(
                s.player_view()
                    .unwrap()
                    .assess_construction(city, &item, method)
                    .unwrap()
                    .purchase_cost,
                Some(price)
            );
            s.execute(actor, command).unwrap();
            assert_eq!(balance(s.game.players.get(actor).unwrap()), 0);
        }

        s.game = initial_game;
        s.execute(
            actor,
            Command::SetProduction {
                city,
                production: item,
            },
        )
        .unwrap();
        production::add(&s.rules, &mut s.game, city, cost - 1).unwrap();
        assert!(!c6_sim::engine::complete_city_production(
            &s.rules,
            &mut s.game,
            city,
            &mut Vec::new()
        ));
        production::add(&s.rules, &mut s.game, city, 1).unwrap();
        assert!(c6_sim::engine::complete_city_production(
            &s.rules,
            &mut s.game,
            city,
            &mut Vec::new()
        ));
    }
}

#[test]
fn stock_formation_mercenary_yield_changes_the_threshold_or_quote_without_changing_progress() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};

    let (mut s, city, seaport) = quick_formation_fixture("frigate");
    let actor = s.game.active_player;
    let unit = UnitOrder::new("frigate", UnitFormation::ArmyOrArmada);
    let item = Production::Unit(unit.clone());
    assert_eq!(
        c6_sim::production_rules::adapter::unit_order_production_rate(
            &s.rules, &s.game, city, &unit, 100,
        ),
        200
    );
    for (side, yield_kind, expected_work, expected_gold) in [
        (Side::B, "production", 211, 1_685),
        (Side::A, "production", 842, 1_680),
        (Side::B, "gold", 421, 840),
        (Side::A, "gold", 421, 3_365),
        (Side::B, "faith", 421, 1_680),
        (Side::B, "science", 421, 1_680),
    ] {
        s.game.systems.congress.active = vec![Enactment {
            resolution: Resolution::MercenaryCompanies,
            side,
            target: Target::Currency(yield_kind.into()),
            expires: s.game.turn + 1,
        }];
        assert_eq!(
            query::production_cost_in_city(&s.rules, &s.game, city, &item),
            Some(expected_work * 100)
        );
        assert_eq!(
            query::purchase_cost(&s.rules, &s.game, actor, city, &item, false),
            Some(expected_gold * 100)
        );
        assert_eq!(
            c6_sim::production_rules::adapter::unit_order_production_rate(
                &s.rules, &s.game, city, &unit, 100,
            ),
            200
        );
    }
    s.game.systems.congress.active[0] = Enactment {
        resolution: Resolution::MercenaryCompanies,
        side: Side::B,
        target: Target::Currency("production".into()),
        expires: s.game.turn,
    };
    s.game.districts.get_mut(seaport).unwrap().pillaged = true;
    assert_eq!(
        query::production_cost_in_city(&s.rules, &s.game, city, &item),
        Some(42_100)
    );
    s.game
        .districts
        .get_mut(seaport)
        .unwrap()
        .buildings
        .set_pillaged("seaport", true);
    assert_eq!(
        query::production_cost_in_city(&s.rules, &s.game, city, &item),
        Some(56_100)
    );
    assert_eq!(
        query::purchase_cost(&s.rules, &s.game, actor, city, &item, false),
        Some(224_000)
    );
}

fn quick_formation_fixture(kind: &str) -> (Simulator, CityId, DistrictId) {
    use c6_sim::setup::GameSpeed;

    let (mut s, city, facility) = fixture();
    let actor = s.game.active_player;
    s.game.systems.environment.speed_percent = GameSpeed::Quick.percent();
    let player = s.game.players.get_mut(actor).unwrap();
    player
        .technologies
        .extend(["replaceable_parts".into(), "square_rigging".into()]);
    player
        .civics
        .extend(["rapid_deployment".into(), "cold_war".into()]);
    player
        .resources
        .extend([("oil".into(), 100), ("niter".into(), 100)]);
    let center = s.game.cities.get(city).unwrap().plot;
    let neighbors = s.game.board.neighbors(center);
    let facility_plot = s.game.districts.get(facility).unwrap().plot;
    let reserve_plot = neighbors
        .iter()
        .copied()
        .find(|&plot| {
            plot != facility_plot && s.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    for (_, unit) in s.game.units.iter_mut().filter(|(_, unit)| {
        unit.owner == actor && (unit.plot == center || unit.plot == facility_plot)
    }) {
        unit.plot = reserve_plot;
    }
    let policy = if kind == "frigate" {
        let district = s.game.districts.get_mut(facility).unwrap();
        district.kind = DistrictKind::Harbor;
        district.buildings = ["lighthouse".into(), "shipyard".into(), "seaport".into()].into();
        for plot in neighbors.into_iter().filter(|&plot| plot != reserve_plot) {
            s.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        "international_waters"
    } else {
        "military_first"
    };
    install_training_district(
        &mut s,
        city,
        DistrictKind::GovernmentPlaza,
        ["grand_masters_chapel".into()].into(),
    );
    configuration_fixture::select(&mut s, actor, &[policy]);
    (s, city, facility)
}

#[test]
fn unit_work_is_shared_and_completion_uses_the_selected_formation() {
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
    let reserved = s.game.players.get(a).unwrap().reserved_resources["iron"];
    assert_eq!(
        reserved,
        s.rules.units[&kind]
            .resource_cost
            .as_ref()
            .unwrap()
            .acquisition
            * 150
            / 100
    );
    assert_eq!(s.game.players.get(a).unwrap().resources["iron"], 100);
    production::add(&s.rules, &mut s.game, city, 123).unwrap();
    let p = s.game.players.get_mut(a).unwrap();
    assert_eq!(p.resources["iron"], 100 - reserved);
    p.resources.insert("iron".into(), 0);
    s.execute(
        a,
        Command::SetProduction {
            city,
            production: single.clone(),
        },
    )
    .unwrap();
    assert_eq!(production::progress(&s.game, city), 123);
    s.execute(
        a,
        Command::SetProduction {
            city,
            production: corps.clone(),
        },
    )
    .unwrap();
    assert_eq!(s.game.players.get(a).unwrap().resources["iron"], 0);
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
            .is_none()
    );
}
#[test]
fn ikanda_buildings_yields_and_formation_rate_stack_only_when_operational() {
    let (mut s, city, district) = fixture();
    let a = s.game.active_player;
    s.game.districts.get_mut(district).unwrap().kind = DistrictKind::Ikanda;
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
    s.game.districts.get_mut(district).unwrap().kind = DistrictKind::Encampment;
    let without = query::city_yields(&s.rules, &s.game, city);
    assert_eq!(with.gold - without.gold, 400);
    assert_eq!(with.science - without.science, 200);
    assert_eq!(query::production_yield(&s.rules, &s.game, city, 100), 100);
    assert!(query::can_produce(&s.rules, &s.game, city, &corps).is_err());
    s.game.districts.get_mut(district).unwrap().kind = DistrictKind::Ikanda;
    s.game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(query::production_yield(&s.rules, &s.game, city, 100), 100);
    assert!(query::can_produce(&s.rules, &s.game, city, &corps).is_err());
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
fn ikanda_and_academy_stack_for_formation_training_and_both_currencies() {
    use c6_sim::player_view::ConstructionMethod;

    let (mut s, city, district) = fixture();
    let actor = s.game.active_player;
    let player = s.game.players.get_mut(actor).unwrap();
    player.civilization = "zulu".into();
    player.leader = "shaka".into();
    player.civics.insert("mercenaries".into());
    player.technologies.insert("iron_working".into());
    configuration_fixture::select(&mut s, actor, &[]);
    install_training_district(
        &mut s,
        city,
        DistrictKind::GovernmentPlaza,
        ["grand_masters_chapel".into()].into(),
    );
    let corps = order("swordsman", UnitFormation::CorpsOrFleet);
    s.game.districts.get_mut(district).unwrap().kind = DistrictKind::Ikanda;
    for academy_pillaged in [false, true] {
        let (production_cost, expected_gold, expected_faith, iron) = if academy_pillaged {
            (13_500, 54_000, 27_000, 30)
        } else {
            (9_000, 36_000, 18_000, 20)
        };
        s.game
            .districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged("military_academy", academy_pillaged);
        s.game
            .players
            .get_mut(actor)
            .unwrap()
            .resources
            .insert("iron".into(), iron);
        assert_eq!(
            query::production_cost_in_city(&s.rules, &s.game, city, &corps),
            Some(production_cost),
        );
        let mut training = Simulator {
            game: s.game.clone(),
            rules: s.rules.clone(),
        };
        training
            .execute(
                actor,
                Command::SetProduction {
                    city,
                    production: corps.clone(),
                },
            )
            .unwrap();
        let player = training.game.players.get(actor).unwrap();
        assert_eq!(player.reserved_resources["iron"], iron);
        production::add(&training.rules, &mut training.game, city, 1).unwrap();
        assert_eq!(
            training.game.players.get(actor).unwrap().resources["iron"],
            0
        );

        for (currency, expected) in [
            (Currency::Gold, expected_gold),
            (Currency::Faith, expected_faith),
        ] {
            let quote = s
                .player_view()
                .unwrap()
                .assess_construction(city, &corps, ConstructionMethod::Purchase(currency))
                .unwrap();
            assert_eq!(quote.purchase_cost, Some(expected));
            let balance = |sim: &Simulator| {
                let p = sim.game.players.get(actor).unwrap();
                match currency {
                    Currency::Gold => p.gold.cents(),
                    Currency::Faith => p.faith.hundredths(),
                }
            };
            let mut purchase = Simulator {
                game: s.game.clone(),
                rules: s.rules.clone(),
            };
            purchase
                .execute(
                    actor,
                    Command::Purchase {
                        city,
                        item: corps.clone(),
                        currency,
                    },
                )
                .unwrap();
            assert_eq!(balance(&s) - balance(&purchase), expected);
            assert_eq!(
                purchase.game.players.get(actor).unwrap().resources["iron"],
                0
            );
        }
    }
}

#[test]
fn discovery_orders_are_pure_roundtrip_and_all_submit() {
    use c6_sim::player_view::{ConstructionCategory, ConstructionMethod};

    let (s, city, _) = fixture();
    let a = s.game.active_player;
    let before = s.snapshot_json().unwrap();
    let view = s.player_view().unwrap();
    let orders = |method| {
        view.construction_candidates(city, ConstructionCategory::Units, method)
            .unwrap()
    };
    let mut commands = orders(ConstructionMethod::Select)
        .into_iter()
        .map(|(production, _)| Command::SetProduction { city, production })
        .collect::<Vec<_>>();
    for currency in [Currency::Gold, Currency::Faith] {
        commands.extend(
            orders(ConstructionMethod::Purchase(currency))
                .into_iter()
                .map(|(item, _)| Command::Purchase {
                    city,
                    item,
                    currency,
                }),
        );
    }
    assert_eq!(before, s.snapshot_json().unwrap());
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
fn spanish_naval_and_shaka_land_formations_use_their_early_civics() {
    let (mut s, city, district) = fixture();
    let a = s.game.active_player;
    let p = s.game.players.get_mut(a).unwrap();
    p.civilization = "spain".into();
    p.leader = "philip_ii".into();
    p.civics.clear();
    configuration_fixture::repair(&mut s, a);
    let d = s.game.districts.get_mut(district).unwrap();
    d.kind = DistrictKind::Harbor;
    d.buildings = ["lighthouse".into(), "shipyard".into(), "seaport".into()].into();
    let center = s.game.cities.get(city).unwrap().plot;
    for plot in s.game.board.neighbors(center) {
        s.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    s.game.cities.get_mut(city).unwrap().naval_access = Some(true);
    s.game.districts.get_mut(district).unwrap().pillaged = true;
    let fleet = order("galley", UnitFormation::CorpsOrFleet);
    let army = order("galley", UnitFormation::ArmyOrArmada);
    for item in [&fleet, &army] {
        assert_eq!(
            query::can_produce(&s.rules, &s.game, city, item),
            Err("formation civic not unlocked".into())
        );
    }
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .civics
        .insert("mercantilism".into());
    assert_eq!(query::can_produce(&s.rules, &s.game, city, &fleet), Ok(()));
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
    d.kind = DistrictKind::Ikanda;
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
    let ids: Vec<_> = s.game.units.ids().collect();
    next_activation(&mut s, a);
    let id = s.game.units.ids().find(|id| !ids.contains(id)).unwrap();
    assert_eq!(c6_sim::tactics::formation(&s.game, id), 2);
    assert_eq!(
        s.game.systems.tactics.strongest_melee[&a],
        s.rules.units["warrior"].melee + 10
    );
    assert_eq!(
        s.game.units.get(id).unwrap().training_experience_bonus(),
        75
    );
    assert!(s.game.cities.get(city).unwrap().production.is_none());
    // The purchased corps can upgrade after movement refreshes.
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
    let experience = s.game.units.get(id).unwrap().training_experience_bonus();
    next_activation(&mut s, a);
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
    let id = upgrade_replacement::upgrade(&mut s, a, id);
    assert_eq!(c6_sim::tactics::formation(&s.game, id), 2);
    let upgraded_kind = s.game.units.get(id).unwrap().kind.as_str();
    assert_ne!(upgraded_kind, "warrior");
    assert_eq!(
        s.game.systems.tactics.strongest_melee[&a],
        s.rules.units[upgraded_kind].melee + 10
    );
    assert_eq!(
        s.game.units.get(id).unwrap().training_experience_bonus(),
        experience
    );
}
#[test]
fn stock_city_factory_checks_unit_creation_before_restoring_formation() {
    use c6_sim::{MovementPoints, civilization::complete::spawn};

    for purchase in [false, true] {
        for placed in [false, true] {
            let (mut s, city, district) = fixture();
            let actor = s.game.active_player;
            let player = s.game.players.get_mut(actor).unwrap();
            player.technologies.insert("combustion".into());
            player.resources.insert("oil".into(), 100);
            let center = s.game.cities.get(city).unwrap().plot;
            let site = s.game.districts.get(district).unwrap().plot;
            let mut neighbors = s.game.board.neighbors(center).into_iter().filter(|&plot| {
                plot != site && !s.game.units.iter().any(|(_, unit)| unit.plot == plot)
            });
            let army_plot = neighbors.next().unwrap();
            let tank_plot = neighbors.next().unwrap();
            let armada_plot = neighbors.next().unwrap();
            s.game.board.get_mut(armada_plot).unwrap().terrain = Terrain::Coast;
            let army = spawn(&s.rules, &mut s.game, actor, "tank", army_plot).unwrap();
            spawn(&s.rules, &mut s.game, actor, "tank", tank_plot).unwrap();
            let armada = spawn(&s.rules, &mut s.game, actor, "galley", armada_plot).unwrap();
            for id in [army, armada] {
                tactics::grant_formation(
                    &s.rules,
                    &mut s.game,
                    id,
                    tactics::Formation::ArmyOrArmada,
                )
                .unwrap();
            }
            let existing: Vec<_> = s.game.units.ids().collect();
            let item = order("tank", UnitFormation::ArmyOrArmada);
            let training = tactics::training_experience_percent(&s.rules, &s.game, city, "tank");
            assert!(training > 0);
            if !purchase {
                s.execute(
                    actor,
                    Command::SetProduction {
                        city,
                        production: item.clone(),
                    },
                )
                .unwrap();
                let cost = query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
                production::add(&s.rules, &mut s.game, city, cost).unwrap();
            }
            if !placed {
                s.game.board.get_mut(site).unwrap().terrain = Terrain::Mountain;
            }
            let report = if purchase {
                s.execute(
                    actor,
                    Command::Purchase {
                        city,
                        item,
                        currency: Currency::Gold,
                    },
                )
                .unwrap()
            } else {
                assert!(c6_sim::engine::complete_city_production(
                    &s.rules,
                    &mut s.game,
                    city,
                    &mut Vec::new(),
                ));
                s.execute(actor, Command::SkipUnit { unit: army }).unwrap()
            };
            assert!(
                report
                    .events
                    .iter()
                    .filter_map(|event| event.strip_prefix("Research boost: "))
                    .eq(["composites", "combined_arms"]),
                "purchase={purchase}, placed={placed}: {:?}",
                report.events,
            );
            s.game.board.get_mut(site).unwrap().terrain = Terrain::Grassland;
            let snapshot = s.snapshot_json().unwrap();
            let restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
            let movement = if purchase {
                MovementPoints::ZERO
            } else {
                MovementPoints::from_whole(s.rules.units["tank"].movement)
            };
            if placed {
                let id = restored
                    .game
                    .units
                    .ids()
                    .find(|id| !existing.contains(id))
                    .unwrap();
                let unit = restored.game.units.get(id).unwrap();
                assert_eq!(tactics::formation(&restored.game, id), 3);
                assert_eq!(unit.training_experience_bonus(), training);
                assert_eq!(unit.movement, movement);
                assert_eq!(unit.attacks_remaining, 1);
            } else {
                let view = restored.player_view().unwrap();
                let (id, unit) = view.owned_unplaced_units().next().unwrap();
                assert_eq!(unit.kind, "tank");
                assert_eq!(unit.formation, UnitFormation::ArmyOrArmada);
                assert_eq!(unit.movement, Some(movement));
                assert_eq!(unit.attacks_remaining, Some(1));
                let saved: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
                let abilities = &saved["game"]["units"]["unplaced"][id.0.to_string()]["training"]["permanent_abilities"];
                assert_eq!(abilities["ArmoryExperience"], 25);
                assert_eq!(abilities["MilitaryAcademyExperience"], 25);
            }
        }
    }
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
    next_activation(&mut s, a);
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
    assert_eq!(
        s.game.systems.tactics.strongest_melee[&a],
        s.rules.units["warrior"].melee + 10
    );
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
    d.kind = DistrictKind::Harbor;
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
    for pillaged in [true, false] {
        s.game
            .districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged("seaport", pillaged);
        assert_eq!(
            query::can_produce(&s.rules, &s.game, city, &item),
            if pillaged {
                Err("formation requires an intact Seaport".into())
            } else {
                Ok(())
            }
        );
    }
    s.game.districts.get_mut(district).unwrap().pillaged = true;
    let blocked = "unit requires a recruiting site without enemy occupation, pillage, or fallout";
    assert_eq!(
        query::can_produce(&s.rules, &s.game, city, &item),
        Err(blocked.into())
    );
    assert_eq!(
        s.player_view().unwrap().assess_construction(
            city,
            &item,
            c6_sim::player_view::ConstructionMethod::Select,
        ),
        Err(blocked.into())
    );
    s.game.districts.get_mut(district).unwrap().pillaged = false;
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
    next_activation(&mut s, a);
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
            invested: 0.into(),
            completion_overflow: None,
            upfront_resources: Default::default(),
            pending_unit_carbon_payer: None,
            started_turn: s.game.turn,
        });
    assert!(c6_sim::validation::validate_game(&s.rules, &s.game).is_err());
}

#[test]
fn blocked_formation_quotes_preserve_reasons_investment_and_recover_on_unlock_or_repair() {
    use c6_sim::player_view::ConstructionMethod;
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
    let item = Production::Unit(UnitOrder::new(kind, UnitFormation::CorpsOrFleet));
    let purchase = ConstructionMethod::Purchase(Currency::Gold);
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
        s.player_view()
            .unwrap()
            .assess_construction(city, &item, purchase)
            .unwrap()
            .purchase_cost
            .is_some()
    );
    for facility_block in [false, true] {
        if facility_block {
            s.game
                .districts
                .get_mut(district)
                .unwrap()
                .buildings
                .set_pillaged("military_academy", true);
        } else {
            s.game
                .players
                .get_mut(a)
                .unwrap()
                .civics
                .remove("nationalism");
        }
        let expected = if facility_block {
            "formation requires an intact Military Academy or an operating Ikanda"
        } else {
            "formation civic not unlocked"
        };
        let before = s.snapshot_json().unwrap();
        assert_eq!(
            s.player_view()
                .unwrap()
                .assess_construction(city, &item, purchase),
            Err(expected.into()),
        );
        assert_eq!(
            query::can_produce(&s.rules, &s.game, city, &item),
            Err(expected.into())
        );
        assert!(
            matches!(s.execute(a, Command::Purchase { city, item: item.clone(), currency: Currency::Gold }), Err(c6_sim::engine::Error::Invalid(reason)) if reason == expected)
        );
        assert_eq!(before, s.snapshot_json().unwrap());
        for command in s
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .representative_commands()
        {
            let mut candidate = Simulator::from_snapshot_json(s.rules.clone(), &before).unwrap();
            match candidate.execute(a, command.clone()) {
                Ok(_) => {}
                Err(c6_sim::engine::Error::Invalid(reason))
                    if matches!(
                        command,
                        Command::Purchase {
                            item: Production::Unit(_),
                            ..
                        }
                    ) && reason == "no room for purchased unit" =>
                {
                    // Stock purchase preview leaves occupancy to the execution preflight.
                    assert_eq!(candidate.snapshot_json().unwrap(), before);
                }
                Err(error) => panic!("offered {command:?}: {error:?}"),
            }
        }
        assert_eq!(
            investment,
            serde_json::to_value(&s.game.cities.get(city).unwrap().production_bank).unwrap()
        );
        assert_eq!(stock, s.game.players.get(a).unwrap().resources);
        assert_eq!(production::progress(&s.game, city), 123);
        if facility_block {
            s.game
                .districts
                .get_mut(district)
                .unwrap()
                .buildings
                .set_pillaged("military_academy", false);
        } else {
            s.game
                .players
                .get_mut(a)
                .unwrap()
                .civics
                .insert("nationalism".into());
        }
        assert!(
            s.player_view()
                .unwrap()
                .assess_construction(city, &item, purchase)
                .unwrap()
                .purchase_cost
                .is_some()
        );
        assert!(query::can_produce(&s.rules, &s.game, city, &item).is_ok());
        assert_eq!(production::progress(&s.game, city), 123);
    }
}
