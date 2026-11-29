//! Public-rule coverage for the independent approximate simulator.
use c6_sim::congress::MercenaryCurrency;
use c6_sim::diplomacy::CityStateIdentity;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::ResourceKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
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
    crate::founding::found_first_city(&mut s, a);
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
            BuildingKind::Barracks,
            BuildingKind::Armory,
            BuildingKind::MilitaryAcademy,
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
        .extend([CivicId::Nationalism, CivicId::Mobilization]);
    p.technologies.insert(TechnologyId::Sailing);
    p.gold.set_cents(10_000_000);
    p.faith = 10_000_000.into();
    configuration_fixture::repair(&mut s, a);
    (s, city, district)
}
fn order(kind: UnitKind, formation: UnitFormation) -> Production {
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

fn check_training_experience(s: &Simulator, city: CityId, cases: &[(UnitKind, i32)]) {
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
fn nihang_faith_recruitment_uses_the_stock_basis_at_every_rank() {
    use c6_sim::{
        diplomacy::{Alliance, AllianceKind},
        player_view::{ConstructionCategory, ConstructionMethod},
    };

    let (mut s, city, _) = fixture();
    let actor = s.game.active_player;
    let lahore = add_purchase_city_state(&mut s.game, CityStateIdentity::Lahore);
    let partner = s
        .game
        .players
        .iter()
        .find(|&(id, player)| id != actor && player.kind == PlayerKind::Major)
        .unwrap()
        .0;
    let single = order(UnitKind::Nihang, UnitFormation::Single);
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
        .filter_map(|key| key.technology())
        .collect();
    assert_eq!(
        c6_sim::city_economy::research_progress_percent(&s.rules, player),
        50
    );
    assert_eq!(s.rules.units[UnitKind::Nihang].cost, 10_000);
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
        let item = order(UnitKind::Nihang, formation);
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
        assert_eq!(s.game.units.get(id).unwrap().kind, UnitKind::Nihang);
        assert_eq!(tactics::formation(&s.game, id), formation.size());
    }
}

#[test]
fn nihang_faith_recruitment_applies_speed_facility_and_currency_modifiers() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};

    let (mut s, city, _) = fixture();
    let actor = s.game.active_player;
    let lahore = add_purchase_city_state(&mut s.game, CityStateIdentity::Lahore);
    let ngazargamu = add_purchase_city_state(&mut s.game, CityStateIdentity::Ngazargamu);
    let player = s.game.players.get_mut(actor).unwrap();
    player.envoys.extend([(lahore, 3), (ngazargamu, 3)]);
    player
        .civics
        .extend(s.rules.civics.keys().filter_map(|key| key.civic()));
    assert_eq!(
        c6_sim::city_economy::research_progress_percent(&s.rules, player),
        100
    );
    Arc::make_mut(&mut s.rules)
        .governments
        .get_mut(GovernmentKind::Chiefdom)
        .unwrap()
        .abilities
        .faith_purchase_discount = 25;
    s.game.systems.environment.speed_percent = 67;
    let item = order(UnitKind::Nihang, UnitFormation::CorpsOrFleet);
    // Quick scales the single basis to 268. The Academy saves 134 of 536.
    // The resulting 804 Faith is reduced to 120 after the city and government discounts.
    assert_eq!(
        query::purchase_cost(&s.rules, &s.game, actor, city, &item, true),
        Some(12_000)
    );
    s.game.systems.congress.active.push(Enactment {
        resolution: Resolution::MercenaryCompanies,
        side: Side::B,
        target: Target::Currency(Currency::Faith.into()),
        expires: s.game.turn + 1,
    });
    assert_eq!(
        query::purchase_cost(&s.rules, &s.game, actor, city, &item, true),
        Some(6_000)
    );
    s.game.systems.congress.active[0].target = Target::Currency(MercenaryCurrency::Production);
    assert_eq!(
        query::purchase_cost(&s.rules, &s.game, actor, city, &item, true),
        Some(12_000)
    );
}

fn add_purchase_city_state(game: &mut Game, identity: CityStateIdentity) -> PlayerId {
    use c6_sim::diplomacy::{CityState, city_state_definition};

    let definition = city_state_definition(identity);
    let player = game.players.insert(Player {
        alive: true,
        kind: PlayerKind::CityState,
        ..Default::default()
    });
    game.systems.diplomacy.city_states.insert(
        player,
        CityState {
            identity,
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
        [BuildingKind::GrandMastersChapel].into(),
    );
    let center = s.game.cities.get(city).unwrap().plot;
    let muster = s.game.districts.get(encampment).unwrap().plot;
    for (_, unit) in s.game.units.iter_mut() {
        if unit.owner == actor && unit.plot == center {
            unit.plot = muster;
        }
    }
    let corps = order(UnitKind::Warrior, UnitFormation::CorpsOrFleet);
    s.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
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
            (UnitKind::Warrior, 75),
            (UnitKind::Archer, 75),
            (UnitKind::Spearman, 75),
            (UnitKind::Scout, 0),
            (UnitKind::Skirmisher, 0),
            (UnitKind::Ranger, 75),
            (UnitKind::SpecOps, 0),
            (UnitKind::Warakaq, 75),
            (UnitKind::Horseman, 50),
            (UnitKind::Catapult, 50),
            (UnitKind::Keshig, 50),
            (UnitKind::Builder, 0),
            (UnitKind::BatteringRam, 0),
            (UnitKind::Apostle, 0),
            (UnitKind::GiantDeathRobot, 0),
            (UnitKind::Galley, 0),
            (UnitKind::AircraftCarrier, 0),
            (UnitKind::Fighter, 0),
        ],
    );
    let buildings = &mut s.game.districts.get_mut(encampment).unwrap().buildings;
    buildings.install(BuildingKind::BasilikoiPaides);
    check_training_experience(&s, city, &[(UnitKind::Warrior, 75), (UnitKind::Ranger, 75)]);
    let buildings = &mut s.game.districts.get_mut(encampment).unwrap().buildings;
    buildings.set_pillaged(BuildingKind::Barracks, true);
    check_training_experience(&s, city, &[(UnitKind::Warrior, 75), (UnitKind::Ranger, 75)]);
    let buildings = &mut s.game.districts.get_mut(encampment).unwrap().buildings;
    buildings.set_pillaged(BuildingKind::BasilikoiPaides, true);
    buildings.install(BuildingKind::Ordu);
    buildings.install(BuildingKind::Stable);
    check_training_experience(
        &s,
        city,
        &[
            (UnitKind::Warrior, 50),
            (UnitKind::Scout, 0),
            (UnitKind::Ranger, 50),
            (UnitKind::Warakaq, 50),
            (UnitKind::Horseman, 75),
            (UnitKind::Catapult, 75),
            (UnitKind::Keshig, 75),
        ],
    );
    s.game.districts.get_mut(encampment).unwrap().pillaged = true;
    check_training_experience(
        &s,
        city,
        &[
            (UnitKind::Warrior, 50),
            (UnitKind::Keshig, 75),
            (UnitKind::Ranger, 50),
        ],
    );
    s.game
        .districts
        .get_mut(encampment)
        .unwrap()
        .buildings
        .pillage_all();
    check_training_experience(
        &s,
        city,
        &[
            (UnitKind::Warrior, 0),
            (UnitKind::Keshig, 0),
            (UnitKind::Ranger, 0),
        ],
    );

    install_training_district(
        &mut s,
        city,
        DistrictKind::Harbor,
        [
            BuildingKind::Lighthouse,
            BuildingKind::Shipyard,
            BuildingKind::Seaport,
        ]
        .into(),
    );
    check_training_experience(
        &s,
        city,
        &[
            (UnitKind::Galley, 75),
            (UnitKind::AircraftCarrier, 75),
            (UnitKind::Fighter, 0),
            (UnitKind::Warrior, 0),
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
        [BuildingKind::Hangar, BuildingKind::Airport].into(),
    );
    let actor = s.game.active_player;
    let player = s.game.players.get_mut(actor).unwrap();
    player.technologies.insert(TechnologyId::Flight);
    player.resources.insert(ResourceKind::Oil, 40);

    let item = Production::Unit(UnitKind::Biplane.into());
    let mut planes = Vec::new();
    for (airport_pillaged, expected) in [(false, 75), (true, 25)] {
        s.game
            .districts
            .get_mut(aerodrome)
            .unwrap()
            .buildings
            .set_pillaged(BuildingKind::Airport, airport_pillaged);
        check_training_experience(
            &s,
            city,
            &[
                (UnitKind::Biplane, expected),
                (UnitKind::Bomber, expected),
                (UnitKind::Warrior, 75),
                (UnitKind::AircraftCarrier, 0),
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
    let mut old_definition = serde_json::to_value(&rules.buildings[BuildingKind::Armory]).unwrap();
    old_definition
        .as_object_mut()
        .unwrap()
        .remove("modifier_rules");
    rules.buildings.insert(
        BuildingKind::Armory,
        serde_json::from_value(old_definition).unwrap(),
    );
    rules
        .buildings
        .get_mut(BuildingKind::MilitaryAcademy)
        .unwrap()
        .modifier_rules
        .clear();
    rules
        .buildings
        .get_mut(BuildingKind::Barracks)
        .unwrap()
        .modifier_rules = vec![Rule {
        recipient: RecipientKind::TrainedUnit,
        conditions: vec![
            RecipientCondition::SameCity,
            RecipientCondition::UnitKind(UnitKind::Warrior),
        ],
        operations: vec![Operation::AddPercent(Value::Experience(63))],
    }];
    c6_sim::validation::validate_game(&s.rules, &s.game).unwrap();
    let ids: Vec<_> = s.game.units.ids().collect();
    s.execute(
        a,
        Command::Purchase {
            city,
            item: Production::Unit(UnitKind::Warrior.into()),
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
        .set_pillaged(BuildingKind::Barracks, true);
    assert_eq!(
        tactics::training_experience_percent(&s.rules, &s.game, city, UnitKind::Warrior),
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
            conditions: vec![RecipientCondition::UnitKind(UnitKind::GreatScientist)],
            ..valid.clone()
        },
        Rule {
            recipient: RecipientKind::City,
            ..valid.clone()
        },
    ] {
        rules
            .buildings
            .get_mut(BuildingKind::Barracks)
            .unwrap()
            .modifier_rules = vec![rule];
        assert!(c6_sim::validation::validate_game(&rules, &s.game).is_err());
    }
    rules
        .buildings
        .get_mut(BuildingKind::Barracks)
        .unwrap()
        .modifier_rules = vec![valid];
    s = Simulator::new(Arc::new(rules), s.game).unwrap();
    let ids: Vec<_> = s.game.units.ids().collect();
    s.execute(
        a,
        Command::Purchase {
            city,
            item: Production::Unit(UnitKind::Warrior.into()),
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
        modifier::recipient::{Modifier, UnitModifier},
        player_view::{ConstructionCategory, ConstructionMethod},
        setup::GameSpeed,
    };

    let mut rules = Ruleset::stock();
    let warrior = rules.units.get_mut(UnitKind::Warrior).unwrap();
    warrior.gold_cost = 101;
    warrior.cost = 43;
    let (mut s, city, _) = fixture_with_rules(rules);
    let actor = s.game.active_player;
    configuration_fixture::select(&mut s, actor, &[]);
    let player = s.game.players.get(actor).unwrap();
    let government = player.government.unwrap();
    let policy = player.policies.first().unwrap();
    let rules = Arc::make_mut(&mut s.rules);
    let government = &mut rules.governments.get_mut(government).unwrap().abilities;
    government.gold_purchase_discount = 15;
    government.faith_purchase_discount = 17;
    rules
        .policies
        .get_mut(policy)
        .unwrap()
        .modifiers
        .push(Modifier::Unit(UnitModifier::LandProductionCostPercent(13)));
    s.game.systems.environment.speed_percent = GameSpeed::Quick.percent();

    let center = s.game.cities.get(city).unwrap().plot;
    let plot = s.game.board.neighbors(center)[1];
    let chapel = s.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::GovernmentPlaza,
        buildings: [BuildingKind::GrandMastersChapel].into(),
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
            .set_pillaged(BuildingKind::GrandMastersChapel, pillaged);
        let view = s.player_view().unwrap();
        let [gold_orders, faith_orders] = [Currency::Gold, Currency::Faith].map(|currency| {
            view.construction_candidates(
                city,
                ConstructionCategory::Units,
                ConstructionMethod::Purchase(currency),
            )
            .unwrap()
        });
        for formation in [
            UnitFormation::Single,
            UnitFormation::CorpsOrFleet,
            UnitFormation::ArmyOrArmada,
        ] {
            let item = Production::Unit(UnitOrder::new(UnitKind::Warrior, formation));
            for currency in [Currency::Gold, Currency::Faith] {
                let faith = currency == Currency::Faith;
                let price = query::purchase_cost(&s.rules, &s.game, actor, city, &item, faith);
                assert_eq!(price.is_some(), !(faith && pillaged));
                if let Some(price) = price.filter(|_| formation != UnitFormation::Single) {
                    assert_eq!(price % 500, 0);
                }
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
        item: order(UnitKind::Warrior, UnitFormation::ArmyOrArmada),
        currency: Currency::Faith,
    };
    let charge = query::purchase_cost(
        &s.rules,
        &s.game,
        actor,
        city,
        &order(UnitKind::Warrior, UnitFormation::ArmyOrArmada),
        true,
    )
    .unwrap();
    s.execute(actor, faith_purchase).unwrap();
    assert_eq!(
        s.game.players.get(actor).unwrap().faith.hundredths(),
        before - charge
    );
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
        .insert(TechnologyId::IronWorking);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .resources
        .insert(ResourceKind::Iron, 100);
    let kind = c6_sim::civilization::replacement_for(
        &s.rules,
        s.game.players.get(a).unwrap(),
        c6_sim::civilization::ContentKind::Unit,
        UnitKind::Swordsman,
    )
    .to_owned();
    let single = Production::Unit(kind.clone().into());
    let corps = order(kind, UnitFormation::CorpsOrFleet);
    s.execute(
        a,
        Command::SetProduction {
            city,
            production: corps.clone(),
        },
    )
    .unwrap();
    let reserved = s.game.players.get(a).unwrap().reserved_resources[ResourceKind::Iron];
    assert_eq!(
        reserved,
        s.rules.units[kind]
            .resource_cost
            .as_ref()
            .unwrap()
            .acquisition
            * 150
            / 100
    );
    assert_eq!(
        s.game.players.get(a).unwrap().resources[ResourceKind::Iron],
        100
    );
    production::add(&s.rules, &mut s.game, city, 123).unwrap();
    let p = s.game.players.get_mut(a).unwrap();
    assert_eq!(p.resources[ResourceKind::Iron], 100 - reserved);
    p.resources.insert(ResourceKind::Iron, 0);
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
    assert_eq!(
        s.game.players.get(a).unwrap().resources[ResourceKind::Iron],
        0
    );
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
fn ikanda_and_academy_stack_for_formation_training_and_both_currencies() {
    use c6_sim::player_view::ConstructionMethod;

    let (mut s, city, district) = fixture();
    let actor = s.game.active_player;
    let player = s.game.players.get_mut(actor).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Zulu));
    player.leader = Some(LeaderKind::Shaka);
    player.civics.insert(CivicId::Mercenaries);
    player.technologies.insert(TechnologyId::IronWorking);
    configuration_fixture::select(&mut s, actor, &[]);
    install_training_district(
        &mut s,
        city,
        DistrictKind::GovernmentPlaza,
        [BuildingKind::GrandMastersChapel].into(),
    );
    let corps = order(UnitKind::Swordsman, UnitFormation::CorpsOrFleet);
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
            .set_pillaged(BuildingKind::MilitaryAcademy, academy_pillaged);
        s.game
            .players
            .get_mut(actor)
            .unwrap()
            .resources
            .insert(ResourceKind::Iron, iron);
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
        assert_eq!(player.reserved_resources[ResourceKind::Iron], iron);
        production::add(&training.rules, &mut training.game, city, 1).unwrap();
        assert_eq!(
            training.game.players.get(actor).unwrap().resources[ResourceKind::Iron],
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
                purchase.game.players.get(actor).unwrap().resources[ResourceKind::Iron],
                0
            );
        }
    }
}

#[test]
fn spanish_naval_and_shaka_land_formations_use_their_early_civics() {
    let (mut s, city, district) = fixture();
    let a = s.game.active_player;
    let p = s.game.players.get_mut(a).unwrap();
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Spain));
    p.leader = Some(LeaderKind::PhilipIi);
    p.civics.clear();
    configuration_fixture::repair(&mut s, a);
    let d = s.game.districts.get_mut(district).unwrap();
    d.kind = DistrictKind::Harbor;
    d.buildings = [
        BuildingKind::Lighthouse,
        BuildingKind::Shipyard,
        BuildingKind::Seaport,
    ]
    .into();
    let center = s.game.cities.get(city).unwrap().plot;
    for plot in s.game.board.neighbors(center) {
        s.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    s.game.cities.get_mut(city).unwrap().naval_access = Some(true);
    s.game.districts.get_mut(district).unwrap().pillaged = true;
    let fleet = order(UnitKind::Galley, UnitFormation::CorpsOrFleet);
    let army = order(UnitKind::Galley, UnitFormation::ArmyOrArmada);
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
        .insert(CivicId::Mercantilism);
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
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Zulu));
    p.leader = Some(LeaderKind::Shaka);
    p.civics.clear();
    p.civics.insert(CivicId::Mercenaries);
    configuration_fixture::repair(&mut s, a);
    let d = s.game.districts.get_mut(district).unwrap();
    d.kind = DistrictKind::Ikanda;
    d.buildings.remove(BuildingKind::MilitaryAcademy);
    assert!(
        query::can_produce(
            &s.rules,
            &s.game,
            city,
            &order(UnitKind::Warrior, UnitFormation::CorpsOrFleet)
        )
        .is_ok()
    );
    assert!(
        query::can_produce(
            &s.rules,
            &s.game,
            city,
            &order(UnitKind::Warrior, UnitFormation::ArmyOrArmada)
        )
        .is_err()
    );
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .civics
        .insert(CivicId::Nationalism);
    assert!(
        query::can_produce(
            &s.rules,
            &s.game,
            city,
            &order(UnitKind::Warrior, UnitFormation::ArmyOrArmada)
        )
        .is_ok()
    );
}
#[test]
fn turn_completion_and_upgrade_keep_order_identity() {
    let (mut s, city, _) = fixture();
    let a = s.game.active_player;
    let corps = order(UnitKind::Warrior, UnitFormation::CorpsOrFleet);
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
        s.rules.units[UnitKind::Warrior].melee + 10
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
        .insert(TechnologyId::IronWorking);
    s.game
        .players
        .get_mut(a)
        .unwrap()
        .resources
        .insert(ResourceKind::Iron, 100);
    let id = upgrade_replacement::upgrade(&mut s, a, id);
    assert_eq!(c6_sim::tactics::formation(&s.game, id), 2);
    let upgraded_kind = s.game.units.get(id).unwrap().kind;
    assert_ne!(upgraded_kind, UnitKind::Warrior);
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
            player.technologies.insert(TechnologyId::Combustion);
            player.resources.insert(ResourceKind::Oil, 100);
            let center = s.game.cities.get(city).unwrap().plot;
            let site = s.game.districts.get(district).unwrap().plot;
            let mut neighbors = s.game.board.neighbors(center).into_iter().filter(|&plot| {
                plot != site && !s.game.units.iter().any(|(_, unit)| unit.plot == plot)
            });
            let army_plot = neighbors.next().unwrap();
            let tank_plot = neighbors.next().unwrap();
            let armada_plot = neighbors.next().unwrap();
            s.game.board.get_mut(armada_plot).unwrap().terrain = Terrain::Coast;
            let army = spawn(&s.rules, &mut s.game, actor, UnitKind::Tank, army_plot).unwrap();
            spawn(&s.rules, &mut s.game, actor, UnitKind::Tank, tank_plot).unwrap();
            let armada =
                spawn(&s.rules, &mut s.game, actor, UnitKind::Galley, armada_plot).unwrap();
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
            let item = order(UnitKind::Tank, UnitFormation::ArmyOrArmada);
            let training =
                tactics::training_experience_percent(&s.rules, &s.game, city, UnitKind::Tank);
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
                MovementPoints::from_whole(s.rules.units[UnitKind::Tank].movement)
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
                assert_eq!(unit.kind, UnitKind::Tank);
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
            item: order(UnitKind::Warrior, UnitFormation::CorpsOrFleet),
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
                .is_some_and(|u| u.owner == a && u.kind == UnitKind::Warrior)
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
        s.rules.units[UnitKind::Warrior].melee + 10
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
    d.buildings = [
        BuildingKind::Lighthouse,
        BuildingKind::Shipyard,
        BuildingKind::Seaport,
    ]
    .into();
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
    let item = order(UnitKind::Galley, UnitFormation::CorpsOrFleet);
    assert_eq!(query::can_produce(&s.rules, &s.game, city, &item), Ok(()));
    for pillaged in [true, false] {
        s.game
            .districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged(BuildingKind::Seaport, pillaged);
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
    s.game
        .world
        .wonders
        .insert(WonderKind::VenetianArsenal, city);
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
        .find(|(_, u)| u.owner == a && u.kind == UnitKind::Galley)
        .unwrap()
        .0;
    assert_eq!(s.game.units.get(unit).unwrap().plot, harbor);
    assert_eq!(c6_sim::tactics::formation(&s.game, unit), 2);
    let pending = c6_sim::ordinary_content::pending_unit_grants(&s.game, a);
    assert_eq!(pending.len(), 1);
    assert_eq!(
        pending[0].order,
        UnitOrder::new(UnitKind::Galley, UnitFormation::CorpsOrFleet)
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
        .filter(|(_, u)| u.owner == a && u.kind == UnitKind::Galley)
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
