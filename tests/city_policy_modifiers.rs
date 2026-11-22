use c6_sim::{
    Command, GameConfig, Simulator, engine,
    government::GovernmentPhase,
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{City, District, Era, Game, Plot},
    modifier::{
        Condition, Operation, RecipientCondition, RecipientKind, Rule, Value, city_policy_modifiers,
    },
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
const RIVAL: PlayerId = PlayerId(1);

fn fixture() -> (Ruleset, Game) {
    let mut rules = Ruleset::stock();
    let chiefdom = rules.governments.get_mut("chiefdom").unwrap();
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
    owner.civics.insert("code_of_laws".into());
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
    district: &str,
    building: &str,
) -> DistrictId {
    let id = game.districts.insert(District {
        city,
        plot,
        kind: district.into(),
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
            policies: vec!["urban_planning".into(), "god_king".into()],
        },
    )
    .unwrap();
}

#[test]
fn stock_policy_sources_follow_current_owners_capital_and_eligibility() {
    let (rules, game) = fixture();
    let mut s = Simulator::new(Arc::new(rules), game).unwrap();
    let capital = add_city(&mut s.game, OWNER, PlotId(0));
    let second = add_city(&mut s.game, OWNER, PlotId(1));
    let rival = add_city(&mut s.game, RIVAL, PlotId(2));
    let yields = |s: &Simulator, city| ordinary_content::city_yields(&s.rules, &s.game, city);

    assert_eq!(city_policy_modifiers(&s.rules, &s.game, capital).count(), 0);
    assert_eq!(yields(&s, capital), Yields::ZERO);
    slot_policies(&mut s);
    let grants: Vec<_> = city_policy_modifiers(&s.rules, &s.game, capital).collect();
    assert_eq!(grants.len(), 2);
    assert_eq!(grants[0].policy, "god_king");
    assert_eq!(grants[1].policy, "urban_planning");
    assert!(
        grants
            .iter()
            .all(|grant| grant.owner == OWNER && grant.effect_index == 0)
    );
    assert_eq!(grants[0].adjustments.add.yields.gold, 100);
    assert_eq!(grants[0].adjustments.add.yields.faith, 100);
    assert_eq!(grants[1].adjustments.add.yields.production, 100);
    let planning = Yields {
        production: 100,
        ..Yields::ZERO
    };
    let capital_grants = Yields {
        gold: 100,
        faith: 100,
        ..planning
    };
    assert_eq!(yields(&s, capital), capital_grants);
    assert_eq!(yields(&s, second), planning);
    assert_eq!(yields(&s, rival), Yields::ZERO);

    engine::transfer_city(&s.rules, &mut s.game, capital, RIVAL).unwrap();
    assert_eq!(s.game.players.get(OWNER).unwrap().capital, Some(second));
    assert_eq!(yields(&s, capital), Yields::ZERO);
    assert_eq!(yields(&s, second), capital_grants);

    let owner = s.game.players.get_mut(OWNER).unwrap();
    owner.government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 0,
    };
    assert_eq!(city_policy_modifiers(&s.rules, &s.game, second).count(), 0);
    assert_eq!(yields(&s, second), Yields::ZERO);
    let owner = s.game.players.get_mut(OWNER).unwrap();
    owner.government_phase = GovernmentPhase::Stable;
    owner.civics.remove("code_of_laws");
    assert_eq!(yields(&s, second), Yields::ZERO);
    s.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .civics
        .insert("code_of_laws".into());
    assert_eq!(yields(&s, second), capital_grants);
}

#[test]
fn city_policy_additions_use_the_existing_flat_yield_stage() {
    let (mut rules, game) = fixture();
    rules
        .policies
        .get_mut("urban_planning")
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
        .get_mut("urban_planning")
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
fn stock_building_policy_grants_stack_for_operating_families() {
    let (rules, mut game) = fixture();
    let owner = game.players.get_mut(OWNER).unwrap();
    owner.government = "fascism".into();
    owner
        .civics
        .extend(["fascism".into(), "urbanization".into()]);
    owner.policies = ["military_research".into(), "third_alternative".into()].into();

    let city = add_city(&mut game, OWNER, PlotId(0));
    let walls = add_building(&mut game, city, PlotId(0), "city_center", "tsikhe");
    add_building(&mut game, city, PlotId(1), "encampment", "military_academy");
    let harbor = add_building(&mut game, city, PlotId(2), "harbor", "seaport");
    add_building(&mut game, city, PlotId(3), "campus", "research_lab");
    let industry = add_building(
        &mut game,
        city,
        PlotId(4),
        "industrial_zone",
        "coal_power_plant",
    );

    let check_grants = |game: &Game, expected: &[(&str, usize)]| {
        let grants = city_policy_modifiers(&rules, game, city)
            .map(|grant| (grant.policy, grant.effect_index))
            .collect::<Vec<_>>();
        assert_eq!(grants, expected);
    };
    check_grants(
        &game,
        &[
            ("military_research", 0),
            ("military_research", 1),
            ("military_research", 2),
            ("third_alternative", 0),
            ("third_alternative", 1),
            ("third_alternative", 2),
        ],
    );
    let yields = |game: &Game| ordinary_content::city_yields(&rules, game, city);
    let full = Yields {
        gold: 1200,
        science: 600,
        culture: 600,
        ..Yields::ZERO
    };
    assert_eq!(yields(&game), full);

    for (old, new) in [
        ("coal_power_plant", "oil_power_plant"),
        ("oil_power_plant", "nuclear_power_plant"),
    ] {
        let plants = &mut game.districts.get_mut(industry).unwrap().buildings;
        plants.remove(old);
        plants.install(new.into());
        assert_eq!(yields(&game), full);
    }

    game.districts.get_mut(harbor).unwrap().pillaged = true;
    game.districts
        .get_mut(walls)
        .unwrap()
        .buildings
        .set_pillaged("tsikhe", true);
    assert_eq!(
        yields(&game),
        Yields {
            science: 200,
            ..full
        }
    );
    game.players.get_mut(OWNER).unwrap().government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 0,
    };
    check_grants(&game, &[]);
    assert_eq!(yields(&game), Yields::ZERO);
}

#[test]
fn serialized_building_yields_saturate_at_each_grant_in_policy_order() {
    let (mut rules, game) = fixture();
    let legacy = serde_json::json!({
        "BuildingYields": [["library", "shrine"], Yields {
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
    rules.policies.get_mut("god_king").unwrap().effects = vec![typed(-400)];
    rules.policies.get_mut("urban_planning").unwrap().effects =
        vec![typed(100), legacy_effect, typed(-10)];
    let mut s = Simulator::new(Arc::new(rules), game).unwrap();
    let city = add_city(&mut s.game, OWNER, PlotId(0));
    add_building(&mut s.game, city, PlotId(1), "campus", "library");
    let holy_site = add_building(&mut s.game, city, PlotId(2), "holy_site", "shrine");
    slot_policies(&mut s);

    let production =
        |s: &Simulator| ordinary_content::city_yields(&s.rules, &s.game, city).production;
    assert_eq!(production(&s), i32::MAX - 10);
    s.game.districts.get_mut(holy_site).unwrap().pillaged = true;
    assert_eq!(production(&s), i32::MAX - 310);
}

#[test]
fn validation_rejects_inapplicable_policy_modifier_conditions() {
    let (mut rules, game) = fixture();
    for condition in [
        RecipientCondition::DifferentOwner,
        RecipientCondition::SameCity,
        RecipientCondition::OtherCity,
        RecipientCondition::WithinRadius(1),
        RecipientCondition::Fact(Condition::HasTechnology("missing".into())),
        RecipientCondition::City(CityCondition::District("missing".into())),
        RecipientCondition::City(CityCondition::BuildingEither(
            "factory".into(),
            "missing".into(),
        )),
    ] {
        rules.policies.get_mut("urban_planning").unwrap().effects =
            vec![PolicyEffect::CityYieldModifier(Rule {
                recipient: RecipientKind::City,
                conditions: vec![condition],
                operations: vec![Operation::Add(Value::Production(100))],
            })];
        assert_eq!(
            validate_game(&rules, &game),
            Err("invalid policy effect: urban_planning".into())
        );
    }
}

#[test]
fn stock_monasticism_conditions_science_on_operating_holy_sites() {
    let (mut rules, mut game) = fixture();
    rules
        .governments
        .get_mut("chiefdom")
        .unwrap()
        .wildcard_slots = 1;
    game.world.era = Era::Classical;
    game.systems.environment.eras.get_mut(&OWNER).unwrap().age = c6_sim::environment::Age::Dark;
    let empire_science_percent = query::recurring_science_percent(&rules, &game, OWNER);
    game.players.get_mut(OWNER).unwrap().policies = ["monasticism".into()].into();
    let temple_city = add_city(&mut game, OWNER, PlotId(0));
    let second = add_city(&mut game, OWNER, PlotId(2));
    let holy_site = game.districts.insert(District {
        city: temple_city,
        plot: PlotId(1),
        kind: "holy_site".into(),
        construction: ConstructionStatus::Complete,
        ..District::default()
    });
    game.cities
        .get_mut(temple_city)
        .unwrap()
        .districts
        .push(holy_site);

    let expected = Yields {
        culture: -25,
        ..Yields::ZERO
    };
    assert_eq!(
        ordinary_content::city_yield_percent(&rules, &game, second),
        expected
    );
    assert_eq!(
        ordinary_content::city_yield_percent(&rules, &game, temple_city),
        Yields {
            science: 75,
            ..expected
        },
    );
    assert_eq!(
        query::recurring_science_percent(&rules, &game, OWNER),
        empire_science_percent
    );
    game.districts.get_mut(holy_site).unwrap().pillaged = true;
    assert_eq!(
        ordinary_content::city_yield_percent(&rules, &game, temple_city),
        expected
    );
}

#[test]
fn typed_and_legacy_housing_keep_policy_source_order_and_whole_units() {
    use query::housing::{HousingSource, breakdown};

    let (mut rules, game) = fixture();
    let legacy = serde_json::from_value(serde_json::json!({
        "Housing": [{"PopulationAtLeast": 1}, 2]
    }))
    .unwrap();
    for (key, effect) in [
        ("god_king", legacy),
        (
            "urban_planning",
            PolicyEffect::CityModifier(Rule {
                recipient: RecipientKind::City,
                conditions: vec![RecipientCondition::City(CityCondition::PopulationAtLeast(
                    2,
                ))],
                operations: vec![
                    Operation::Add(Value::Housing(3)),
                    Operation::Add(Value::Amenities(1)),
                ],
            }),
        ),
    ] {
        rules.policies.get_mut(key).unwrap().effects.push(effect);
    }
    let mut s = Simulator::new(Arc::new(rules), game).unwrap();
    let city = add_city(&mut s.game, OWNER, PlotId(0));
    slot_policies(&mut s);

    let policy_housing = |s: &Simulator| {
        breakdown(&s.rules, &s.game, city)
            .contributions
            .into_iter()
            .filter_map(|contribution| {
                if let HousingSource::Policy(key) = contribution.source {
                    return Some((key.to_owned(), contribution.hundredths));
                }
                None
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(policy_housing(&s), [("god_king".into(), 200)]);
    assert_eq!(ordinary_content::amenities(&s.rules, &s.game, city), 0);
    s.game.cities.get_mut(city).unwrap().population = 2;
    assert_eq!(ordinary_content::housing(&s.rules, &s.game, city), 5);
    assert_eq!(ordinary_content::amenities(&s.rules, &s.game, city), 1);
    assert_eq!(
        policy_housing(&s),
        [("god_king".into(), 200), ("urban_planning".into(), 300)]
    );
}

#[test]
fn generalized_city_rules_validate_the_operation_for_each_channel() {
    let (mut rules, game) = fixture();
    for operation in [
        Operation::AddPercent(Value::Housing(10)),
        Operation::AddPercent(Value::Amenities(10)),
        Operation::AddPercent(Value::Loyalty(10)),
        Operation::Add(Value::Growth(10)),
    ] {
        rules.policies.get_mut("urban_planning").unwrap().effects =
            vec![PolicyEffect::CityModifier(Rule {
                recipient: RecipientKind::City,
                conditions: vec![],
                operations: vec![operation],
            })];
        assert_eq!(
            validate_game(&rules, &game),
            Err("invalid policy effect: urban_planning".into())
        );
    }
    rules.policies.get_mut("urban_planning").unwrap().effects =
        vec![PolicyEffect::CityModifier(Rule {
            recipient: RecipientKind::City,
            conditions: vec![],
            operations: vec![
                Operation::Add(Value::Loyalty(10)),
                Operation::AddPercent(Value::Growth(10)),
            ],
        })];
    assert!(validate_game(&rules, &game).is_ok());
}

#[test]
fn wonder_growth_requires_a_city_recipient_and_a_percentage() {
    let (mut rules, game) = fixture();
    let set_growth = |rules: &mut Ruleset, recipient, operation| {
        rules
            .wonders
            .get_mut("hanging_gardens")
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

#[test]
fn policy_percentage_validation_preserves_city_yield_only_scope() {
    let (mut rules, game) = fixture();
    for (recipient, operations) in [
        (
            RecipientKind::City,
            vec![Operation::AddPercent(Value::Amenities(10))],
        ),
        (
            RecipientKind::City,
            vec![Operation::AddPercent(Value::Loyalty(10))],
        ),
        (
            RecipientKind::City,
            vec![Operation::AddPercent(Value::Growth(10))],
        ),
        (
            RecipientKind::Plot,
            vec![Operation::AddPercent(Value::Production(10))],
        ),
        (RecipientKind::City, vec![]),
    ] {
        rules.policies.get_mut("urban_planning").unwrap().effects =
            vec![PolicyEffect::CityYieldModifier(Rule {
                recipient,
                conditions: vec![],
                operations,
            })];
        assert_eq!(
            validate_game(&rules, &game),
            Err("invalid policy effect: urban_planning".into())
        );
    }
    rules.policies.get_mut("urban_planning").unwrap().effects =
        vec![PolicyEffect::CityYieldModifier(Rule {
            recipient: RecipientKind::City,
            conditions: vec![RecipientCondition::ForeignContinentFromOriginalCapital],
            operations: vec![Operation::AddPercent(Value::Production(10))],
        })];
    assert!(validate_game(&rules, &game).is_ok());
}
