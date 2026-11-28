use c6_sim::model::BuildingKind;
use c6_sim::model::GovernmentKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::membership::CivicId;
use c6_sim::{
    Command, GameConfig, Simulator,
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{City, District, Game, Plot},
    modifier::{Condition, Operation, RecipientCondition, RecipientKind, Rule, Value},
    ordinary_content::{self, CityCondition, PolicyEffect},
    production::ConstructionStatus,
    query,
    rules::Ruleset,
    setup::new_game,
    validation::validate_game,
    yields::Yields,
};
use std::sync::Arc;

const OWNER: PlayerId = PlayerId(0);

fn fixture() -> (Ruleset, Game) {
    let mut rules = Ruleset::stock();
    let chiefdom = rules.governments.get_mut(GovernmentKind::Chiefdom).unwrap();
    chiefdom.military_slots = 0;
    chiefdom.economic_slots = 2;
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let owner = game.players.get_mut(OWNER).unwrap();
    owner.civics.insert(CivicId::CodeOfLaws);
    owner.civic_research.selected = None;
    owner.free_configuration = true;
    (rules, game)
}

fn add_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        population: 1,
        loyalty: 100,
        plot,
        territory: [plot].into(),
        ..City::default()
    });
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(city);
    player.capital.get_or_insert(city);
    *game.board.get_mut(plot).unwrap() = Plot {
        owner: Some(owner),
        city: Some(city),
        ..Plot::default()
    };
    city
}

fn add_building(
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    district: DistrictKind,
    building: BuildingKind,
) -> DistrictId {
    let id = game.districts.insert(District {
        city,
        plot,
        kind: district,
        buildings: [building.into()].into(),
        construction: ConstructionStatus::Complete,
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    id
}

fn slot_policies(s: &mut Simulator) {
    s.execute(
        OWNER,
        Command::SetPolicies {
            policies: vec![PolicyKind::UrbanPlanning, PolicyKind::GodKing],
        },
    )
    .unwrap();
}

#[test]
fn district_policy_modifiers_validate_scope_operations_and_district_keys() {
    let (mut rules, game) = fixture();
    let rule = Rule {
        recipient: RecipientKind::District,
        conditions: vec![
            RecipientCondition::Fact(Condition::District(DistrictKind::Neighborhood)),
            RecipientCondition::AppealAtLeast(2),
        ],
        operations: vec![Operation::Add(Value::Gold(100))],
    };
    let set_effect = |rules: &mut Ruleset, effect| {
        rules
            .policies
            .get_mut(PolicyKind::PublicTransport)
            .unwrap()
            .effects = vec![effect];
    };
    set_effect(&mut rules, PolicyEffect::CityYieldModifier(rule.clone()));
    assert!(validate_game(&rules, &game).is_ok());
    for invalid in [
        Rule {
            recipient: RecipientKind::City,
            ..rule.clone()
        },
        Rule {
            conditions: vec![RecipientCondition::AppealAtLeast(2)],
            ..rule.clone()
        },
        Rule {
            operations: vec![Operation::AddPercent(Value::Gold(100))],
            ..rule.clone()
        },
        Rule {
            operations: vec![Operation::Add(Value::Amenities(100))],
            ..rule.clone()
        },
    ] {
        set_effect(&mut rules, PolicyEffect::CityYieldModifier(invalid));
        assert_eq!(
            validate_game(&rules, &game),
            Err("invalid policy effect: public_transport".into())
        );
    }
    // The ruleset must lack the referenced district for this invalid condition.
    let mut without_observatory = rules.clone();
    without_observatory
        .districts
        .remove(DistrictKind::Observatory);
    set_effect(
        &mut without_observatory,
        PolicyEffect::CityYieldModifier(Rule {
            conditions: vec![RecipientCondition::Fact(Condition::District(
                DistrictKind::Observatory,
            ))],
            ..rule.clone()
        }),
    );
    assert_eq!(
        validate_game(&without_observatory, &game),
        Err("invalid policy effect: public_transport".into())
    );
    set_effect(&mut rules, PolicyEffect::CityModifier(rule.clone()));
    assert_eq!(
        validate_game(&rules, &game),
        Err("invalid policy effect: public_transport".into())
    );
    set_effect(&mut rules, PolicyEffect::CityYieldModifier(rule.clone()));
    rules
        .wonders
        .get_mut(WonderKind::HangingGardens)
        .unwrap()
        .modifier_rules
        .push(rule);
    assert!(validate_game(&rules, &game).is_err());
}

#[test]
fn city_policy_additions_use_the_existing_flat_yield_stage() {
    let (mut rules, game) = fixture();
    rules
        .policies
        .get_mut(PolicyKind::UrbanPlanning)
        .unwrap()
        .effects
        .extend([
            PolicyEffect::CityYields(
                CityCondition::All,
                Yields {
                    production: 200,
                    ..Yields::ZERO
                },
            ),
            PolicyEffect::CityYieldModifier(Rule {
                recipient: RecipientKind::City,
                conditions: vec![RecipientCondition::SameOwner],
                operations: vec![Operation::AddPercent(Value::Production(40))],
            }),
            PolicyEffect::CityYieldPercent(
                CityCondition::All,
                Yields {
                    production: 60,
                    ..Yields::ZERO
                },
            ),
        ]);
    let mut s = Simulator::new(Arc::new(rules), game).unwrap();
    add_city(&mut s.game, OWNER, PlotId(0));
    let city = add_city(&mut s.game, OWNER, PlotId(1));
    {
        let state = s.game.cities.get_mut(city).unwrap();
        state.amenities_bonus = 4;
        state.loyalty = 50;
    }
    slot_policies(&mut s);
    assert_eq!(
        ordinary_content::city_yields(&s.rules, &s.game, city).production,
        300
    );
    assert_eq!(
        ordinary_content::city_yield_percent(&s.rules, &s.game, city).production,
        100
    );
    let with_grant = query::city_yields(&s.rules, &s.game, city).production;
    let rules = Arc::make_mut(&mut s.rules);
    rules
        .policies
        .get_mut(PolicyKind::UrbanPlanning)
        .unwrap()
        .effects
        .remove(0);
    assert_eq!(
        ordinary_content::city_yields(rules, &s.game, city).production,
        200
    );
    let without_grant = query::city_yields(rules, &s.game, city).production;
    // A +100 flat grant receives the policy's +100%, happy city's +10%, and 50 loyalty's -50%.
    assert_eq!(with_grant - without_grant, 110);
}

#[test]
fn serialized_building_yields_saturate_at_each_grant_in_policy_order() {
    let (mut rules, game) = fixture();
    let legacy = serde_json::json!({
        "BuildingYields": [[BuildingKind::Library, BuildingKind::Shrine], Yields {
            production: i32::MAX,
            ..Yields::ZERO
        }]
    });
    let legacy_effect: PolicyEffect = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(serde_json::to_value(&legacy_effect).unwrap(), legacy);
    let typed = |amount| {
        PolicyEffect::CityModifier(Rule {
            recipient: RecipientKind::City,
            conditions: vec![],
            operations: vec![Operation::Add(Value::Production(amount))],
        })
    };
    rules.policies.get_mut(PolicyKind::GodKing).unwrap().effects = vec![typed(-400)];
    rules
        .policies
        .get_mut(PolicyKind::UrbanPlanning)
        .unwrap()
        .effects = vec![typed(100), legacy_effect, typed(-10)];
    let mut s = Simulator::new(Arc::new(rules), game).unwrap();
    let city = add_city(&mut s.game, OWNER, PlotId(0));
    add_building(
        &mut s.game,
        city,
        PlotId(1),
        DistrictKind::Campus,
        BuildingKind::Library,
    );
    let holy_site = add_building(
        &mut s.game,
        city,
        PlotId(2),
        DistrictKind::HolySite,
        BuildingKind::Shrine,
    );
    slot_policies(&mut s);

    let production =
        |s: &Simulator| ordinary_content::city_yields(&s.rules, &s.game, city).production;
    assert_eq!(production(&s), i32::MAX - 10);
    s.game.districts.get_mut(holy_site).unwrap().pillaged = true;
    assert_eq!(production(&s), i32::MAX - 310);
}

#[test]
fn wonder_growth_requires_a_city_recipient_and_a_percentage() {
    let (mut rules, game) = fixture();
    let set_growth = |rules: &mut Ruleset, recipient, operation| {
        rules
            .wonders
            .get_mut(WonderKind::HangingGardens)
            .unwrap()
            .modifier_rules = vec![Rule {
            recipient,
            conditions: vec![RecipientCondition::SameOwner],
            operations: vec![operation],
        }];
    };
    for (recipient, operation) in [
        (RecipientKind::City, Operation::Add(Value::Growth(10))),
        (
            RecipientKind::Plot,
            Operation::AddPercent(Value::Growth(10)),
        ),
    ] {
        set_growth(&mut rules, recipient, operation);
        assert_eq!(
            validate_game(&rules, &game),
            Err("wonder modifier value is invalid for its recipient".into())
        );
    }
    set_growth(
        &mut rules,
        RecipientKind::City,
        Operation::AddPercent(Value::Growth(10)),
    );
    assert!(validate_game(&rules, &game).is_ok());
}
