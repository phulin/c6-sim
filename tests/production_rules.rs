//! Domain integration checks for the approximate simulator, not native parity.
use super::owner_activation::next_activation;
use c6_sim::{
    engine::{self, Command, Simulator},
    ids::{CityId, PlotId},
    model::{
        City, District, DistrictLayout, Era, Game, OriginalVegetation, Player, Production, Terrain,
        UnitFormation, UnitOrder, WonderLayout,
    },
    modifier::{
        Condition, Context, Effect, ItemProductionModifier, ItemProductionSelector, Modifier,
        Operation, Target, Value, WonderProductionModifier,
    },
    ordinary_content::{self, PolicyEffect, ProductionSelector, WonderEffect},
    production_rules::{
        self, ActivatedSource, ProductionContext, ProductionFact, ProductionFactKind as Fact,
        ProductionRuleSource as Source, ProductionScope, UnitProductionModifier,
        UnitProductionRule, UnitSelector,
        adapter::{
            unit_order_production_breakdown, unit_order_production_rate, unit_production_rate,
        },
    },
    query,
    rules::{PolicyDef, PolicySlot, Ruleset, UnitClass, UnitDef},
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

fn declaration(id: &str, source: Source, percent: i32) -> UnitProductionRule {
    UnitProductionRule {
        id: id.into(),
        source,
        scope: ProductionScope::Empire,
        selector: UnitSelector::All,
        percent,
        requires: None,
        scale: None,
    }
}
fn q8_amount(base: i32, percents: &[i32]) -> i32 {
    let raw = (i64::from(base) * 256 + 50) / 100;
    let factor = 256
        + percents
            .iter()
            .map(|&p| i64::from(p) * 256 / 100)
            .sum::<i64>();
    (raw * factor / 256 * 100 / 256) as i32
}

fn fixture(mut rules: Ruleset) -> (Ruleset, c6_sim::model::Game, CityId) {
    rules.units.get_mut("warrior").unwrap().cost = 1_000_000;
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
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let actor = sim.game.active_player;
    if let Some(command) = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|c| matches!(c, Command::SetPolicies { .. }))
    {
        sim.execute(actor, command).unwrap();
    }
    let command = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, command).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
    )
    .unwrap();
    // The opening loadout lets the fixture found its city. Each test starts
    // its own policy decisions from this unconfigured city.
    let player = sim.game.players.get_mut(actor).unwrap();
    player.policies.clear();
    player.last_policy_change_turn = None;
    (rules, sim.game, city)
}

#[test]
fn origins_share_one_evaluator_with_additive_stack_and_one_rounding() {
    let rules = Ruleset {
        policies: [(
            "arbitrary_policy".into(),
            PolicyDef {
                effects: vec![PolicyEffect::UnitProduction(UnitProductionModifier {
                    selector: UnitSelector::CombatStrength,
                    operation: Operation::AddPercent(Value::Production(5)),
                    requires: Some(Fact::TrainingFormation),
                    scale: Some(Fact::PersistentMilitaryProductionGrant),
                })],
                ..Default::default()
            },
        )]
        .into(),
        unit_production_rules: vec![declaration(
            "civilization",
            Source::Civilization("arbitrary_civ".into()),
            25,
        )],
        ..Default::default()
    };
    let player = Player {
        civilization: "arbitrary_civ".into(),
        policies: ["arbitrary_policy".into()].into(),
        ..Default::default()
    };
    let city = City::default();
    let unit = UnitDef {
        worker: Default::default(),
        melee: 10,
        ..Default::default()
    };
    let eligible_policies = player.policies.iter().cloned().collect();
    let mut context = ProductionContext {
        rules: &rules,
        player: &player,
        eligible_policies: &eligible_policies,
        city: &city,
        unit_key: "anything",
        unit: &unit,
        activated: &[],
        facts: &[],
        modifiers: &[],
        modifier_context: Context::default(),
    };
    let scale = ProductionFact {
        kind: Fact::PersistentMilitaryProductionGrant,
        value: 5,
    };
    context.facts = std::slice::from_ref(&scale);
    assert_eq!(production_rules::evaluate(&context, 103).percent, 25);
    let facts = [
        scale,
        ProductionFact {
            kind: Fact::TrainingFormation,
            value: 1,
        },
    ];
    context.facts = &facts;
    let rate = production_rules::evaluate(&context, 103);
    assert_eq!((rate.percent, rate.amount), (50, 154));
    assert_eq!(rate.contributions.len(), 2);
    assert_eq!(rate.contributions[0].rule, "policy:arbitrary_policy:0");
    assert_eq!(rate.contributions[0].percent, 25);
    assert_eq!(rate.contributions[1].rule, "civilization");
    assert_eq!(rate.contributions[1].percent, 25);
}

#[test]
fn authored_numeric_unit_rates_match_breakdowns_with_signed_and_wide_totals() {
    let (mut rules, mut game, city) = fixture(Ruleset::stock());
    rules.id = "authored_production_rates".into();
    let player = game.players.get_mut(game.active_player).unwrap();
    player
        .civics
        .extend(["code_of_laws".into(), "craftsmanship".into()]);
    player.policies.insert("agoge".into());
    player.modifiers = [0, -15]
        .into_iter()
        .map(|percent| Modifier {
            target: Target::City,
            condition: Condition::UnitClass("anti_cavalry".into()),
            effect: Effect::ProductionPercent(percent),
        })
        .collect();
    let government = player.government.to_string();
    let set_government_percent = |rules: &mut Ruleset, percent| {
        rules
            .governments
            .get_mut(&government)
            .unwrap()
            .abilities
            .unit_production_percent = percent;
    };
    set_government_percent(&mut rules, -125);
    game.world.wonders.insert("statue_of_zeus".into(), city);
    let city_state = game.cities.get_mut(city).unwrap();
    city_state.districts.push(game.districts.insert(District {
        city,
        kind: "encampment".into(),
        plot: city_state.plot,
        ..Default::default()
    }));
    let source = Source::District("encampment".into());
    let mut rule = declaration("custom_formation", source.clone(), -75);
    rule.scope = ProductionScope::City;
    rule.requires = Some(Fact::TrainingFormation);
    rules.unit_production_rules.push(rule);
    rules
        .unit_production_rules
        .push(declaration("custom_zero", source.clone(), 0));

    let order = UnitOrder::new("spearman", UnitFormation::CorpsOrFleet);
    city_state.production = Some(Production::Unit(order.clone()));
    assert_eq!(
        unit_production_rate(&rules, &game, city, "spearman", 103),
        61
    );
    let check = |rules: &Ruleset, base, percent, amount| {
        let rate = unit_order_production_breakdown(rules, &game, city, &order, base).unwrap();
        assert_eq!(
            (rate.base, rate.percent, rate.amount),
            (base, percent, amount)
        );
        assert_eq!(
            unit_order_production_rate(rules, &game, city, &order, base),
            amount
        );
        assert_eq!(query::production_yield(rules, &game, city, base), amount);
        rate.contributions
    };
    let contributions = check(&rules, 103, -115, -15);
    assert_eq!(
        contributions
            .iter()
            .map(|c| (c.rule.as_str(), c.source.clone(), c.percent))
            .collect::<Vec<_>>(),
        [
            (
                format!("government:{government}:units").as_str(),
                Source::Government(government.clone()),
                -125
            ),
            ("policy:agoge:0", Source::Policy("agoge".into()), 50),
            (
                "wonder:statue_of_zeus:0",
                Source::Wonder("statue_of_zeus".into()),
                50
            ),
            ("custom_formation", source, -75),
            ("modifier:0", Source::Modifier(0), 0),
            ("modifier:1", Source::Modifier(1), -15),
        ],
    );
    check(&rules, -103, -115, 15);
    check(&rules, 0, -115, 0);

    for (percent, amount) in [(i32::MAX, 42_949_674), (i32::MIN, -42_949_671)] {
        set_government_percent(&mut rules, percent);
        let formation_rule_index = rules.unit_production_rules.len() - 2;
        rules.unit_production_rules[formation_rule_index].percent = percent;
        check(&rules, 1, percent, amount);
        check(&rules, i32::MAX, percent, percent);
    }
}

#[test]
fn physical_unit_rate_sources_preserve_ownership_scope_and_presence() {
    use c6_sim::civilization::{ContentKind, UniqueContent};

    let (mut rules, mut game, host) = fixture(Ruleset::stock());
    let owner = game.active_player;
    let rival = game.players.ids().find(|&id| id != owner).unwrap();
    let host_plot = game.cities.get(host).unwrap().plot;
    let mut other_plots = game.board.ids().filter(|&plot| plot != host_plot);
    let [remote_plot, damaged_plot, foreign_plot] =
        std::array::from_fn(|_| other_plots.next().unwrap());
    let replacement = "custom_barracks";
    rules
        .buildings
        .insert(replacement.into(), rules.buildings["barracks"].clone());
    rules.unique_content.insert(
        replacement.into(),
        UniqueContent {
            constructible: true,
            kind: ContentKind::Building,
            civilization: None,
            leader: None,
            replaces: Some("barracks".into()),
        },
    );

    let district = Source::District("encampment".into());
    let building = Source::Building("barracks".into());
    rules.unit_production_rules = [
        ("local_district", district.clone(), ProductionScope::City, 7),
        (
            "empire_building",
            building.clone(),
            ProductionScope::Empire,
            11,
        ),
        (
            "empire_district",
            district.clone(),
            ProductionScope::Empire,
            13,
        ),
        (
            "local_building",
            building.clone(),
            ProductionScope::City,
            17,
        ),
    ]
    .into_iter()
    .map(|(id, source, scope, percent)| UnitProductionRule {
        scope,
        selector: UnitSelector::Key("warrior".into()),
        ..declaration(id, source, percent)
    })
    .collect();

    let mut insert_city = |owner, plot| {
        game.cities.insert(City {
            owner,
            plot,
            ..Default::default()
        })
    };
    let colocated = insert_city(owner, host_plot);
    let remote = insert_city(owner, remote_plot);
    let damaged = insert_city(owner, damaged_plot);
    let foreign = insert_city(rival, foreign_plot);
    for (city, pillaged_district, pillaged_building) in [
        (host, false, false),
        (host, false, false),
        (colocated, false, false),
        (remote, false, true),
        (damaged, true, false),
        (foreign, false, false),
    ] {
        let city_state = game.cities.get_mut(city).unwrap();
        let mut district = District {
            city,
            plot: city_state.plot,
            kind: "encampment".into(),
            pillaged: pillaged_district,
            ..Default::default()
        };
        district.buildings.install(replacement.into());
        district
            .buildings
            .set_pillaged(replacement, pillaged_building);
        city_state.districts.push(game.districts.insert(district));
    }

    let check = |rules: &Ruleset, city, expected, contributions: &[(&str, &Source, i32)]| {
        let breakdown = production_rules::adapter::unit_production_breakdown(
            rules, &game, city, "warrior", 103,
        )
        .unwrap();
        assert_eq!(
            breakdown.percent,
            contributions.iter().map(|c| c.2).sum::<i32>()
        );
        assert_eq!(breakdown.amount, expected);
        assert_eq!(
            unit_production_rate(rules, &game, city, "warrior", 103),
            expected
        );
        assert_eq!(
            breakdown
                .contributions
                .iter()
                .map(|c| (c.rule.as_str(), &c.source, c.percent))
                .collect::<Vec<_>>(),
            contributions
        );
    };
    let local_sources = [
        ("local_district", &district, 7),
        ("empire_building", &building, 22),
        ("empire_district", &district, 26),
        ("local_building", &building, 34),
    ];
    check(
        &rules,
        host,
        q8_amount(103, &[7, 11, 11, 13, 13, 17, 17]),
        &local_sources,
    );
    check(
        &rules,
        colocated,
        q8_amount(103, &[7, 11, 11, 13, 13, 17, 17]),
        &local_sources,
    );
    check(&rules, remote, 158, &local_sources[..3]);
    let builder =
        production_rules::adapter::unit_production_breakdown(&rules, &game, host, "builder", 103)
            .unwrap();
    assert_eq!(builder.amount, 103);
    assert!(builder.contributions.is_empty());

    rules
        .unit_production_rules
        .retain(|rule| rule.scope == ProductionScope::City);
    check(
        &rules,
        host,
        q8_amount(103, &[7, 17, 17]),
        &[local_sources[0], local_sources[3]],
    );
    check(&rules, remote, q8_amount(103, &[7]), &[local_sources[0]]);
}

#[test]
fn selectors_respect_class_era_and_city_source_scope() {
    let mut rule = declaration("local", Source::Building("custom_foundry".into()), 50);
    rule.scope = ProductionScope::City;
    rule.selector = UnitSelector::Classes {
        classes: vec![UnitClass::Melee],
        through: Era::Classical,
    };
    let rules = Ruleset {
        unit_production_rules: vec![rule],
        ..Default::default()
    };
    let player = Player::default();
    let city = City {
        plot: PlotId(3),
        ..Default::default()
    };
    let unit = UnitDef::default();
    let activated = [ActivatedSource {
        source: Source::Building("custom_foundry".into()),
        city_plot: PlotId(4),
        quantity: 1,
    }];
    let eligible_policies = player.policies.iter().cloned().collect();
    let mut context = ProductionContext {
        rules: &rules,
        player: &player,
        eligible_policies: &eligible_policies,
        city: &city,
        unit_key: "warrior",
        unit: &unit,
        activated: &activated,
        facts: &[],
        modifiers: &[],
        modifier_context: Context::default(),
    };
    assert_eq!(production_rules::evaluate(&context, 100).amount, 100);
    let local = [ActivatedSource {
        city_plot: city.plot,
        ..activated[0].clone()
    }];
    context.activated = &local;
    assert_eq!(production_rules::evaluate(&context, 100).amount, 150);
    let medieval = UnitDef {
        worker: Default::default(),
        era: Era::Medieval,
        ..unit.clone()
    };
    context.unit = &medieval;
    assert_eq!(production_rules::evaluate(&context, 100).amount, 100);
    let ranged = UnitDef {
        worker: Default::default(),
        class: UnitClass::Ranged,
        ..Default::default()
    };
    context.unit = &ranged;
    assert_eq!(production_rules::evaluate(&context, 100).amount, 100);
}

#[test]
fn stock_unit_operations_agree_with_legacy_selectors_and_attribution() {
    let mut typed = Ruleset::stock();
    let external = "external_rock_band_exception";
    typed.policies.insert(
        external.into(),
        PolicyDef {
            effects: vec![PolicyEffect::UnitProduction(UnitProductionModifier {
                selector: UnitSelector::ExceptKeys(vec!["rock_band".into()]),
                operation: Operation::AddPercent(Value::Production(-10)),
                requires: None,
                scale: None,
            })],
            ..Default::default()
        },
    );
    let mut legacy = typed.clone();
    let comparisons = [
        (
            "colonization",
            0,
            ProductionSelector::Unit("settler".into()),
            50,
        ),
        (
            "chivalry",
            0,
            ProductionSelector::Classes(
                vec![UnitClass::LightCavalry, UnitClass::HeavyCavalry],
                Era::Industrial,
            ),
            50,
        ),
        (
            "defense_of_motherland",
            1,
            ProductionSelector::ClassesBetween(
                vec![UnitClass::Support],
                Era::Modern,
                Era::Information,
            ),
            100,
        ),
        ("to_arms", 1, ProductionSelector::Military, 15),
        (
            "maritime_industries",
            0,
            ProductionSelector::Naval(Era::Classical),
            100,
        ),
        (
            "strategic_air_force",
            0,
            ProductionSelector::AircraftAndCarriers,
            50,
        ),
        (
            external,
            0,
            ProductionSelector::AllUnitsExceptRockBands,
            -10,
        ),
    ];
    let eligible_policies = comparisons.iter().map(|(key, ..)| (*key).into()).collect();
    for (key, index, selector, percent) in comparisons {
        assert!(matches!(
            typed.policies[key].effects[index],
            PolicyEffect::UnitProduction(_)
        ));
        legacy.policies.get_mut(key).unwrap().effects[index] =
            PolicyEffect::Production(selector, percent);
    }
    let player = Player::default();
    let city = City::default();
    for (key, unit) in &typed.units {
        let rate = |rules| {
            production_rules::evaluate(
                &ProductionContext {
                    rules,
                    player: &player,
                    eligible_policies: &eligible_policies,
                    city: &city,
                    unit_key: key,
                    unit,
                    activated: &[],
                    facts: &[],
                    modifiers: &[],
                    modifier_context: Context::default(),
                },
                103,
            )
        };
        assert_eq!(rate(&typed), rate(&legacy), "{key}");
    }
}

#[test]
fn installed_replacement_controls_admission_production_and_snapshot_identity() {
    let key = "colonization";
    let stock = Ruleset::stock();
    let mut custom = stock.clone();
    custom.policies.insert(
        key.into(),
        PolicyDef {
            name: "Custom Colonization".into(),
            effects: vec![PolicyEffect::Production(
                ProductionSelector::Unit("warrior".into()),
                33,
            )],
            ..Default::default()
        },
    );
    let (custom, game, city) = fixture(custom);
    let actor = game.active_player;
    let command = Command::SetPolicies {
        policies: vec![key.into()],
    };
    let stock_sim = Simulator::new(Arc::new(stock), game.clone()).unwrap();
    assert!(stock_sim.validate(actor, &command).is_err());
    let mut sim = Simulator::new(Arc::new(custom), game).unwrap();
    sim.execute(actor, command).unwrap();
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, 101),
        q8_amount(101, &[33])
    );
    let rules_json = serde_json::to_string(&*sim.rules).unwrap();
    let mut restored: Ruleset = serde_json::from_str(&rules_json).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(Arc::new(restored.clone()), &snapshot).unwrap();
    assert_eq!(
        query::production_yield(&replay.rules, &replay.game, city, 101),
        q8_amount(101, &[33])
    );
    let base = query::city_yields(&replay.rules, &replay.game, city).production;
    let before = c6_sim::production::progress(&replay.game, city);
    replay
        .execute(
            actor,
            Command::ChooseResearch {
                technology: "pottery".into(),
            },
        )
        .unwrap();
    replay
        .execute(
            actor,
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
            },
        )
        .unwrap();
    next_activation(&mut replay, actor);
    assert_eq!(
        c6_sim::production::progress(&replay.game, city) - before,
        q8_amount(base, &[33])
    );
    restored.policies.get_mut(key).unwrap().effects = vec![PolicyEffect::Production(
        ProductionSelector::Unit("warrior".into()),
        75,
    )];
    assert_eq!(
        query::production_yield(&restored, &sim.game, city, 101),
        176
    );
    assert!(Simulator::from_snapshot_json(Arc::new(restored), &snapshot).is_err());
    assert!(Simulator::from_snapshot_json(stock_sim.rules, &snapshot).is_err());
}

#[test]
fn owner_activation_accrues_using_installed_policy_effects() {
    let key = "external_content_production_policy";
    let mut rules = Ruleset::stock();
    rules.policies.insert(
        key.into(),
        PolicyDef {
            effects: vec![PolicyEffect::Production(
                ProductionSelector::Unit("warrior".into()),
                75,
            )],
            ..Default::default()
        },
    );
    let (rules, mut game, city) = fixture(rules);
    let actor = game.active_player;
    game.players.get_mut(actor).unwrap().policies = [key.into()].into();
    let base = query::city_yields(&rules, &game, city).production;
    assert!(base > 0);
    let expected = base * 175 / 100;
    assert!(expected > base);
    let before = c6_sim::production::progress(&game, city);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    for command in [
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    ] {
        sim.execute(actor, command).unwrap();
    }
    next_activation(&mut sim, actor);
    assert_eq!(
        c6_sim::production::progress(&sim.game, city) - before,
        expected
    );
}

#[test]
fn agoge_applies_once_to_eligible_training_without_increasing_displayed_city_production() {
    let (rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    let displayed = query::city_yields(&rules, &game, city).production;
    assert!(displayed > 0);
    let breakdown = |rules: &Ruleset, game: &c6_sim::model::Game, key| {
        production_rules::adapter::unit_production_breakdown(rules, game, city, key, 103).unwrap()
    };
    let player = game.players.get_mut(actor).unwrap();
    player.civics.insert("code_of_laws".into());
    player.policies = ["agoge".into(), "god_king".into()].into();
    assert_eq!(breakdown(&rules, &game, "warrior").amount, 103);
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("craftsmanship".into());
    for key in ["warrior", "swordsman", "archer", "spearman"] {
        let rate = breakdown(&rules, &game, key);
        assert_eq!((rate.percent, rate.amount), (50, 154), "{key}");
        assert_eq!(
            rate.contributions,
            [production_rules::ProductionContribution {
                rule: "policy:agoge:0".into(),
                source: Source::Policy("agoge".into()),
                percent: 50,
            }]
        );
    }
    for key in ["builder", "heavy_chariot", "man_at_arms"] {
        let rate = breakdown(&rules, &game, key);
        assert_eq!(rate.amount, 103, "{key}");
        assert!(rate.contributions.is_empty());
    }
    assert_eq!(
        query::city_yields(&rules, &game, city).production,
        displayed
    );
    assert_eq!(query::production_yield(&rules, &game, city, 103), 154);
    game.cities.get_mut(city).unwrap().production = Some(Production::Building("monument".into()));
    assert_eq!(query::production_yield(&rules, &game, city, 103), 103);
    game.cities.get_mut(city).unwrap().production = Some(Production::Unit("warrior".into()));

    let mut restored: Ruleset =
        serde_json::from_str(&serde_json::to_string(&rules).unwrap()).unwrap();
    assert_eq!(query::production_yield(&restored, &game, city, 103), 154);
    let active_government = game
        .players
        .get(actor)
        .unwrap()
        .active_government()
        .unwrap();
    let mut blocked = restored.clone();
    blocked
        .governments
        .get_mut(active_government)
        .unwrap()
        .military_slots = 0;
    assert_eq!(query::production_yield(&blocked, &game, city, 103), 103);
    let [PolicyEffect::UnitProduction(modifier)] = restored
        .policies
        .get_mut("agoge")
        .unwrap()
        .effects
        .as_mut_slice()
    else {
        panic!("Agoge must declare exactly one unit production operation");
    };
    assert_eq!(
        modifier.operation,
        Operation::AddPercent(Value::Production(50))
    );
    modifier.operation = Operation::AddPercent(Value::Production(75));
    assert_eq!(query::production_yield(&restored, &game, city, 103), 180);

    let mut sim = Simulator::new(Arc::new(restored), game).unwrap();
    let before = c6_sim::production::progress(&sim.game, city);
    for command in [
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
        Command::ChooseCivic {
            civic: "foreign_trade".into(),
        },
    ] {
        sim.execute(actor, command).unwrap();
    }
    next_activation(&mut sim, actor);
    assert_eq!(
        c6_sim::production::progress(&sim.game, city) - before,
        displayed * 175 / 100
    );
}

#[test]
fn invalid_unit_production_modifiers_are_rejected() {
    let (rules, game, _) = fixture(Ruleset::stock());
    for (selector, operation) in [
        (UnitSelector::All, Operation::Add(Value::Production(50))),
        (UnitSelector::All, Operation::AddPercent(Value::Gold(50))),
        (
            UnitSelector::Key("unknown_unit".into()),
            Operation::AddPercent(Value::Production(50)),
        ),
    ] {
        let modifier = UnitProductionModifier {
            selector,
            operation,
            requires: None,
            scale: None,
        };
        let mut policy_rules = rules.clone();
        policy_rules.policies.get_mut("agoge").unwrap().effects =
            vec![PolicyEffect::UnitProduction(modifier.clone())];
        let Err(error) = Simulator::new(Arc::new(policy_rules), game.clone()) else {
            panic!("invalid policy unit production modifier was accepted");
        };
        assert!(error.to_string().contains("invalid policy effect: agoge"));

        let mut wonder_rules = rules.clone();
        wonder_rules
            .wonders
            .get_mut("statue_of_zeus")
            .unwrap()
            .effects = vec![WonderEffect::UnitProductionModifier(modifier)];
        let Err(error) = Simulator::new(Arc::new(wonder_rules), game.clone()) else {
            panic!("invalid wonder unit production modifier was accepted");
        };
        assert!(
            error
                .to_string()
                .contains("invalid wonder effect reference")
        );
    }
}

#[test]
fn statue_of_zeus_unit_rate_follows_ownership_and_matches_legacy_rules() {
    let key = "statue_of_zeus";
    let (rules, mut game, host) = fixture(Ruleset::stock());
    let owner = game.active_player;
    let rival = game.players.ids().find(|&id| id != owner).unwrap();
    let rate = |rules: &Ruleset, game: &Game, city, unit| {
        production_rules::adapter::unit_production_breakdown(rules, game, city, unit, 103).unwrap()
    };
    let wonder_contribution = production_rules::ProductionContribution {
        rule: "wonder:statue_of_zeus:0".into(),
        source: Source::Wonder(key.into()),
        percent: 50,
    };
    let wonder_contributions = std::slice::from_ref(&wonder_contribution);
    let [WonderEffect::UnitProductionModifier(modifier)] = rules.wonders[key].effects.as_slice()
    else {
        panic!("Statue of Zeus must declare one unit production modifier");
    };
    assert_eq!(
        modifier.operation,
        Operation::AddPercent(Value::Production(50))
    );
    let mut legacy = rules.clone();
    legacy.wonders.get_mut(key).unwrap().effects[0] =
        serde_json::from_str(r#"{"UnitProduction":{"class":"AntiCavalry","percent":50}}"#).unwrap();
    Simulator::new(Arc::new(legacy.clone()), game.clone()).unwrap();

    let plot = game
        .board
        .ids()
        .find(|&plot| game.board.get(plot).unwrap().owner.is_none())
        .unwrap();
    let other_city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 1,
        territory: [plot].into(),
        ..Default::default()
    });
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(other_city);
    tile.owner = Some(owner);
    game.players.get_mut(owner).unwrap().cities.push(other_city);
    let player = game.players.get_mut(owner).unwrap();
    player
        .civics
        .extend(["code_of_laws".into(), "craftsmanship".into()]);
    player.policies = ["agoge".into(), "god_king".into()].into();

    assert_eq!(rate(&rules, &game, other_city, "spearman").amount, 154);
    game.world.wonders.insert(key.into(), host);
    let stacked = rate(&rules, &game, other_city, "spearman");
    assert_eq!((stacked.percent, stacked.amount), (100, 206));
    assert_eq!(stacked.contributions[0].rule, "policy:agoge:0");
    assert_eq!(&stacked.contributions[1..], wonder_contributions);
    let later = rate(&rules, &game, other_city, "modern_at");
    assert_eq!(later.amount, 154);
    assert_eq!(later.contributions.as_slice(), wonder_contributions);
    assert_eq!(rate(&rules, &game, other_city, "archer").amount, 154);
    for unit in rules.units.keys() {
        assert_eq!(
            rate(&rules, &game, other_city, unit),
            rate(&legacy, &game, other_city, unit),
            "{unit}",
        );
    }

    engine::transfer_city(&rules, &mut game, host, rival).unwrap();
    assert!(
        rate(&rules, &game, other_city, "modern_at")
            .contributions
            .is_empty()
    );
    assert_eq!(
        rate(&rules, &game, host, "modern_at")
            .contributions
            .as_slice(),
        wonder_contributions
    );
}

#[test]
fn kilwa_unit_production_tracks_current_militaristic_suzerainty() {
    use c6_sim::{
        diplomacy::{CityState, CityStateCategory, CityStateIdentity},
        model::{PlayerKind, UnitFormation, UnitOrder},
    };

    let (rules, mut game, host) = fixture(Ruleset::stock());
    let owner = game.active_player;
    let rival = game.players.ids().find(|&id| id != owner).unwrap();
    let plot = game
        .board
        .ids()
        .find(|&id| game.board.get(id).unwrap().owner.is_none())
        .unwrap();
    let other_city = game.cities.insert(City {
        owner,
        plot,
        ..Default::default()
    });
    let add_suzerainty = |game: &mut Game, identity, category| {
        let state = game.players.insert(Player {
            kind: PlayerKind::CityState,
            alive: true,
            ..Default::default()
        });
        game.systems.diplomacy.city_states.insert(
            state,
            CityState {
                identity,
                category,
                quests: Default::default(),
            },
        );
        game.players.get_mut(owner).unwrap().envoys.insert(state, 3);
        state
    };
    let check_rates = |rules: &Ruleset, game: &mut Game, city, unit, infrastructure| {
        let mut unboosted = game.clone();
        unboosted.world.wonders.remove("kilwa_kisiwani");
        for (order, expected) in [
            (Production::Unit("builder".into()), unit),
            (
                Production::Unit(UnitOrder::new("warrior", UnitFormation::CorpsOrFleet)),
                unit,
            ),
            (Production::Building("monument".into()), infrastructure),
            (
                Production::District {
                    kind: "campus".into(),
                    plot,
                    layout: DistrictLayout::SinglePlot,
                },
                infrastructure,
            ),
            (wonder_order("pyramids", plot), infrastructure),
            (Production::Project("campus_research_grants".into()), 100),
        ] {
            game.cities.get_mut(city).unwrap().production = Some(order.clone());
            unboosted.cities.get_mut(city).unwrap().production = Some(order.clone());
            let display = query::city_yields(rules, game, city).production;
            let base = query::city_yields(rules, &unboosted, city).production;
            assert!(
                (display - base * expected / 100).abs() <= 1,
                "{order:?} in {city:?}"
            );
            assert_eq!(
                query::production_yield(rules, game, city, 103),
                103,
                "{order:?} in {city:?}"
            );
        }
    };

    add_suzerainty(
        &mut game,
        CityStateIdentity::Other("auckland".into()),
        CityStateCategory::Industrial,
    );
    let kabul = add_suzerainty(
        &mut game,
        CityStateIdentity::Kabul,
        CityStateCategory::Militaristic,
    );
    check_rates(&rules, &mut game, host, 100, 100);
    let mut custom_rules = rules.clone();
    let fact = Fact::MilitaristicSuzerains;
    let mut custom_rule = declaration("custom_suzerainty", Source::Mechanic(fact), 20);
    custom_rule.requires = Some(fact);
    custom_rules.unit_production_rules.push(custom_rule);
    assert_eq!(
        production_rules::adapter::unit_production_rate(&custom_rules, &game, host, "builder", 103),
        123
    );
    game.cities.get_mut(host).unwrap().production = Some(Production::Unit("builder".into()));
    game.world.wonders.insert("kilwa_kisiwani".into(), host);
    check_rates(&rules, &mut game, host, 115, 115);
    check_rates(&rules, &mut game, other_city, 100, 100);

    let valletta = add_suzerainty(
        &mut game,
        CityStateIdentity::Other("valletta".into()),
        CityStateCategory::Militaristic,
    );
    let mut legacy_rules = rules.clone();
    let legacy = legacy_rules.wonders.get_mut("kilwa_kisiwani").unwrap();
    legacy.modifier_rules.clear();
    legacy.effects = vec![WonderEffect::SuzerainYieldPercent(15)];
    for definition in [&rules, &legacy_rules] {
        check_rates(definition, &mut game, host, 130, 115);
        check_rates(definition, &mut game, other_city, 115, 100);
    }
    let rate =
        production_rules::adapter::unit_production_breakdown(&rules, &game, host, "builder", 103)
            .unwrap();
    assert_eq!(
        rate.contributions,
        [10, 11].map(|index| production_rules::ProductionContribution {
            rule: format!("wonder:kilwa_kisiwani:modifier:{index}"),
            source: Source::Wonder("kilwa_kisiwani".into()),
            percent: 15,
        })
    );

    let rival_envoys = &mut game.players.get_mut(rival).unwrap().envoys;
    rival_envoys.insert(valletta, 3);
    for definition in [&rules, &legacy_rules] {
        check_rates(definition, &mut game, host, 115, 115);
        check_rates(definition, &mut game, other_city, 100, 100);
    }
    game.players.get_mut(rival).unwrap().envoys.insert(kabul, 4);
    for definition in [&rules, &legacy_rules] {
        check_rates(definition, &mut game, host, 100, 115);
    }

    add_suzerainty(
        &mut game,
        CityStateIdentity::Other("cardiff".into()),
        CityStateCategory::Industrial,
    );
    for definition in [&rules, &legacy_rules] {
        check_rates(definition, &mut game, host, 100, 130);
        check_rates(definition, &mut game, other_city, 100, 115);
    }

    game.cities.get_mut(host).unwrap().owner = rival;
    for definition in [&rules, &legacy_rules] {
        check_rates(definition, &mut game, host, 115, 100);
    }
}

fn wonder_order(kind: &str, plot: PlotId) -> Production {
    Production::Wonder {
        kind: kind.into(),
        plot,
        layout: WonderLayout::SinglePlot,
    }
}

#[test]
fn city_patron_goddess_targets_all_district_orders_until_a_specialty_district_completes() {
    use c6_sim::{production::ConstructionStatus, religion, rules::BeliefDef};

    let (rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    let plot = game.cities.get(city).unwrap().plot;
    let district_order = |kind: &str| Production::District {
        kind: kind.into(),
        plot,
        layout: DistrictLayout::SinglePlot,
    };
    game.cities.get_mut(city).unwrap().production = Some(district_order("campus"));
    assert_eq!(query::production_yield(&rules, &game, city, 104), 104);
    let displayed = query::city_yields(&rules, &game, city).production;
    game.players.get_mut(actor).unwrap().faith = 100_000.into();
    religion::apply(
        &rules,
        &mut game,
        actor,
        religion::Command::SelectPantheon {
            belief: "city_patron_goddess".into(),
        },
    );

    let mut legacy = rules.clone();
    let unrelated = &rules.beliefs["god_of_the_sea"].modifier_rules;
    let old_definition: BeliefDef = serde_json::from_value(serde_json::json!({
        "name": "City Patron Goddess",
        "modifiers": [],
        "modifier_rules": unrelated,
    }))
    .unwrap();
    legacy
        .beliefs
        .insert("city_patron_goddess".into(), old_definition);
    for (item, expected) in [
        (district_order("campus"), 125),
        (district_order("aqueduct"), 125),
        (Production::Building("monument".into()), 100),
        (Production::Unit("warrior".into()), 100),
        (wonder_order("pyramids", plot), 100),
        (Production::Project("campus_research_grants".into()), 100),
    ] {
        game.cities.get_mut(city).unwrap().production = Some(item);
        for definition in [&rules, &legacy] {
            assert_eq!(query::production_yield(definition, &game, city, 104), 104);
            assert_eq!(
                query::city_yields(definition, &game, city).production,
                displayed * expected / 100
            );
        }
    }
    assert_eq!(
        query::city_yields(&rules, &game, city).production,
        displayed
    );

    let specialty = game.districts.insert(District {
        city,
        kind: "campus".into(),
        plot,
        construction: ConstructionStatus::Placed,
        ..Default::default()
    });
    let c = game.cities.get_mut(city).unwrap();
    c.districts.push(specialty);
    c.production = Some(district_order("campus"));
    assert_eq!(
        query::city_yields(&rules, &game, city).production,
        displayed * 125 / 100
    );
    game.districts.get_mut(specialty).unwrap().construction = ConstructionStatus::Complete;
    game.cities.get_mut(city).unwrap().production = Some(district_order("aqueduct"));
    assert_eq!(query::production_yield(&rules, &game, city, 104), 104);
    game.districts.get_mut(specialty).unwrap().pillaged = true;
    assert_eq!(query::production_yield(&rules, &game, city, 104), 104);
}

#[test]
fn monument_to_the_gods_uses_the_wonders_latest_prerequisite_era() {
    let (mut rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    let plot = game.cities.get(city).unwrap().plot;
    let displayed = query::city_yields(&rules, &game, city).production;
    let mut prerequisite_free = rules.wonders["pyramids"].clone();
    prerequisite_free.requirements = Default::default();
    rules
        .wonders
        .insert("prerequisite_free".into(), prerequisite_free);
    let mut mixed_eras = rules.wonders["pyramids"].clone();
    mixed_eras.requirements.civic = Some("divine_right".into());
    rules.wonders.insert("mixed_eras".into(), mixed_eras);
    let player = game.players.get_mut(actor).unwrap();
    player.pantheon = Some("monument_to_the_gods".into());
    player.civics.insert("state_workforce".into());
    player.policies.insert("corvee".into());
    let mut legacy = rules.clone();
    legacy
        .beliefs
        .get_mut("monument_to_the_gods")
        .unwrap()
        .item_production_modifiers
        .clear();

    for (kind, expected) in [
        ("pyramids", q8_amount(104, &[15, 15])),
        ("apadana", q8_amount(104, &[15, 15])),
        ("forbidden_city", 104),
        ("mixed_eras", 104),
        ("prerequisite_free", 119),
    ] {
        game.cities.get_mut(city).unwrap().production = Some(wonder_order(kind, plot));
        for definition in [&rules, &legacy] {
            assert_eq!(
                query::production_yield(definition, &game, city, 104),
                expected,
                "{kind}",
            );
        }
    }
    legacy.beliefs.remove("monument_to_the_gods");
    assert_eq!(query::production_yield(&legacy, &game, city, 104), 119);

    game.cities.get_mut(city).unwrap().production = Some(Production::Building("monument".into()));
    assert_eq!(query::production_yield(&rules, &game, city, 104), 104);
    assert_eq!(
        query::city_yields(&rules, &game, city).production,
        displayed
    );
}

#[test]
fn authored_pantheon_production_uses_live_city_conditions_at_activation() {
    use c6_sim::{
        modifier::{CityItemProductionModifier, RecipientCondition},
        ordinary_content::CityCondition,
        religion,
        systems::SystemCommand,
    };

    let (mut rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    let plot = game.cities.get(city).unwrap().plot;
    let displayed = query::city_yields(&rules, &game, city).production;
    let rule = CityItemProductionModifier {
        conditions: vec![RecipientCondition::City(CityCondition::PopulationAtMost(1))],
        item: ItemProductionModifier {
            selector: ItemProductionSelector::Buildings(vec!["monument".into()]),
            operation: Operation::AddPercent(Value::Production(35)),
        },
    };
    rules
        .beliefs
        .get_mut("city_patron_goddess")
        .unwrap()
        .item_production_modifiers = vec![rule];
    let rules = serde_json::from_str(&serde_json::to_string(&rules).unwrap()).unwrap();
    game.players.get_mut(actor).unwrap().faith = 100_000.into();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    if let Some(command) = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|command| matches!(command, Command::SetPolicies { .. }))
    {
        sim.execute(actor, command).unwrap();
    }
    for command in [
        Command::System(SystemCommand::Religion(religion::Command::SelectPantheon {
            belief: "city_patron_goddess".into(),
        })),
        Command::SetProduction {
            city,
            production: Production::Building("monument".into()),
        },
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    ] {
        sim.execute(actor, command).unwrap();
    }

    let rate = |sim: &Simulator| query::production_yield(&sim.rules, &sim.game, city, 104);
    assert_eq!(rate(&sim), q8_amount(104, &[35]));
    sim.game.cities.get_mut(city).unwrap().population = 2;
    assert_eq!(rate(&sim), 104);
    let c = sim.game.cities.get_mut(city).unwrap();
    c.population = 1;
    let order = c.production.replace(Production::District {
        kind: "campus".into(),
        plot,
        layout: DistrictLayout::SinglePlot,
    });
    assert_eq!(rate(&sim), 104);
    sim.game.cities.get_mut(city).unwrap().production = order;

    let base = query::city_yields(&sim.rules, &sim.game, city).production;
    assert_eq!(base, displayed);
    assert!(base > 0);
    let before = c6_sim::production::progress(&sim.game, city);
    next_activation(&mut sim, actor);
    assert_eq!(
        c6_sim::production::progress(&sim.game, city) - before,
        q8_amount(base, &[35]),
    );
}

#[test]
fn pantheon_item_production_validation_rejects_unsupported_operations_and_conditions() {
    use c6_sim::{
        modifier::RecipientCondition, ordinary_content::CityCondition, validation::validate_game,
    };

    let (rules, game, _) = fixture(Ruleset::stock());
    let stock = &rules.beliefs["city_patron_goddess"].item_production_modifiers[0];
    for (selector, operation, conditions, expected_error) in [
        (
            ItemProductionSelector::Districts(vec!["missing_district".into()]),
            stock.item.operation,
            stock.conditions.clone(),
            "valid item selector",
        ),
        (
            stock.item.selector.clone(),
            Operation::AddPercent(Value::Gold(25)),
            stock.conditions.clone(),
            "Production percentage",
        ),
        (
            stock.item.selector.clone(),
            stock.item.operation,
            vec![RecipientCondition::NoImprovement],
            "unsupported Pantheon item production city condition",
        ),
        (
            stock.item.selector.clone(),
            stock.item.operation,
            vec![RecipientCondition::City(CityCondition::Building(
                "missing_building".into(),
            ))],
            "known district and building keys",
        ),
    ] {
        let mut invalid = rules.clone();
        let modifier = &mut invalid
            .beliefs
            .get_mut("city_patron_goddess")
            .unwrap()
            .item_production_modifiers[0];
        modifier.item.selector = selector;
        modifier.item.operation = operation;
        modifier.conditions = conditions;
        let error = validate_game(&invalid, &game).unwrap_err();
        assert!(error.contains(expected_error), "{error}");
    }
    let mut invalid = rules.clone();
    invalid
        .beliefs
        .get_mut("feed_the_world")
        .unwrap()
        .item_production_modifiers = vec![stock.clone()];
    assert!(
        validate_game(&invalid, &game)
            .unwrap_err()
            .contains("item production modifiers require a catalog Pantheon")
    );
}

#[test]
fn stock_wonder_policies_apply_only_in_their_eras_and_while_active() {
    let (mut rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    let plot = game.cities.get(city).unwrap().plot;
    let displayed = query::city_yields(&rules, &game, city).production;
    let mut prerequisite_free = rules.wonders["pyramids"].clone();
    prerequisite_free.requirements = Default::default();
    rules
        .wonders
        .insert("prerequisite_free".into(), prerequisite_free);

    for (policy, civic, through, expected) in [
        (
            "corvee",
            "state_workforce",
            Era::Classical,
            [118, 118, 103, 103, 103],
        ),
        (
            "gothic_architecture",
            "divine_right",
            Era::Renaissance,
            [118, 118, 118, 103, 103],
        ),
        (
            "skyscrapers",
            "civil_engineering",
            Era::Future,
            [118, 118, 118, 118, 103],
        ),
    ] {
        assert_eq!(
            rules.policies[policy].effects,
            [PolicyEffect::ItemProduction(ItemProductionModifier {
                selector: ItemProductionSelector::Wonders {
                    from: Era::Ancient,
                    through
                },
                operation: Operation::AddPercent(Value::Production(15)),
            })],
        );
        let player = game.players.get_mut(actor).unwrap();
        player.policies = [policy.into()].into();
        game.cities.get_mut(city).unwrap().production = Some(wonder_order("pyramids", plot));
        assert_eq!(query::production_yield(&rules, &game, city, 103), 103);

        game.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert(civic.into());
        for (kind, amount) in [
            "pyramids",
            "apadana",
            "forbidden_city",
            "ruhr_valley",
            "prerequisite_free",
        ]
        .into_iter()
        .zip(expected)
        {
            game.cities.get_mut(city).unwrap().production = Some(wonder_order(kind, plot));
            assert_eq!(
                query::production_yield(&rules, &game, city, 103),
                amount,
                "{policy} on {kind}"
            );
        }
        assert_eq!(
            query::city_yields(&rules, &game, city).production,
            displayed
        );
        for item in [
            Production::Building("monument".into()),
            Production::Unit("warrior".into()),
            Production::Project("campus_research_grants".into()),
        ] {
            game.cities.get_mut(city).unwrap().production = Some(item);
            assert_eq!(query::production_yield(&rules, &game, city, 103), 103);
        }
    }

    game.players.get_mut(actor).unwrap().policies = ["corvee".into()].into();
    game.cities.get_mut(city).unwrap().production = Some(wonder_order("pyramids", plot));
    assert_eq!(query::production_yield(&rules, &game, city, 103), 103);
}

#[test]
fn brussels_and_corvee_multiply_separate_wonder_factors() {
    use c6_sim::diplomacy::{CityState, CityStateCategory, CityStateIdentity};
    let (rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    let brussels = game.players.insert(Player {
        kind: c6_sim::model::PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    game.systems.diplomacy.city_states.insert(
        brussels,
        CityState {
            identity: CityStateIdentity::Brussels,
            category: CityStateCategory::Industrial,
            quests: Default::default(),
        },
    );
    let player = game.players.get_mut(actor).unwrap();
    player.envoys.insert(brussels, 3);
    player.civics.insert("state_workforce".into());
    player.policies.insert("corvee".into());
    let c = game.cities.get_mut(city).unwrap();
    c.production = Some(wonder_order("pyramids", c.plot));
    assert_eq!(query::production_yield(&rules, &game, city, 2_000), 2_632);
}

#[test]
fn two_future_tech_completions_add_separately_quantized_project_production() {
    let (rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    game.cities.get_mut(city).unwrap().production =
        Some(Production::Project("campus_research_grants".into()));
    for expected in [2_093, 2_187] {
        c6_sim::engine::grant_research(&rules, &mut game, actor, "future_tech", false).unwrap();
        assert_eq!(
            query::production_yield(&rules, &game, city, 2_000),
            expected
        );
    }
}

#[test]
fn installed_wonder_modifiers_stack_with_legacy_policy_percentages_and_accrue() {
    let mut rules = Ruleset::stock();
    rules.policies.insert(
        "custom_wonder_rate".into(),
        PolicyDef {
            effects: rules.policies["corvee"].effects.clone(),
            ..Default::default()
        },
    );
    rules.policies.insert(
        "legacy_wonder_rate".into(),
        PolicyDef {
            slot: PolicySlot::Military,
            effects: vec![PolicyEffect::Production(
                ProductionSelector::Wonders(Era::Ancient, Era::Classical),
                15,
            )],
            ..Default::default()
        },
    );
    let (rules, mut game, city) = fixture(rules);
    let actor = game.active_player;
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.insert("masonry".into());
    let c = game.cities.get(city).unwrap();
    let plot = c
        .territory
        .iter()
        .copied()
        .find(|plot| {
            *plot != c.plot
                && !game
                    .systems
                    .geography
                    .wonders
                    .values()
                    .any(|wonder| wonder.tiles.contains(plot))
        })
        .unwrap();
    let p = game.board.get_mut(plot).unwrap();
    p.terrain = Terrain::Desert;
    p.hills = false;
    p.feature = None;
    p.original_vegetation = OriginalVegetation::Absent;
    p.resource = None;
    p.improvement = None;
    let restored: Ruleset = serde_json::from_str(&serde_json::to_string(&rules).unwrap()).unwrap();
    let mut sim = Simulator::new(Arc::new(restored), game).unwrap();
    for command in [
        Command::SetPolicies {
            policies: vec!["custom_wonder_rate".into(), "legacy_wonder_rate".into()],
        },
        Command::SetProduction {
            city,
            production: wonder_order("pyramids", plot),
        },
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    ] {
        sim.execute(actor, command).unwrap();
    }
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, 104),
        q8_amount(104, &[15, 15])
    );

    let mut edited = (*sim.rules).clone();
    edited
        .policies
        .get_mut("legacy_wonder_rate")
        .unwrap()
        .effects = vec![PolicyEffect::WonderProduction(WonderProductionModifier {
        from: Era::Ancient,
        through: Era::Classical,
        operation: Operation::AddPercent(Value::Production(15)),
    })];
    assert_eq!(
        query::production_yield(&edited, &sim.game, city, 104),
        q8_amount(104, &[15, 15])
    );
    let [PolicyEffect::ItemProduction(modifier)] = edited
        .policies
        .get_mut("custom_wonder_rate")
        .unwrap()
        .effects
        .as_mut_slice()
    else {
        panic!("the custom policy must declare one wonder production operation");
    };
    modifier.operation = Operation::AddPercent(Value::Production(35));
    assert_eq!(
        query::production_yield(&edited, &sim.game, city, 104),
        q8_amount(104, &[35, 15])
    );

    let base = query::city_yields(&sim.rules, &sim.game, city).production;
    assert!(base > 0);
    let before = c6_sim::production::progress(&sim.game, city);
    next_activation(&mut sim, actor);
    assert_eq!(
        c6_sim::production::progress(&sim.game, city) - before,
        q8_amount(base, &[15, 15])
    );
}

#[test]
fn invalid_wonder_production_modifiers_are_rejected() {
    let (mut rules, game, _) = fixture(Ruleset::stock());
    for (from, through, operation) in [
        (
            Era::Ancient,
            Era::Classical,
            Operation::Add(Value::Production(50)),
        ),
        (
            Era::Ancient,
            Era::Classical,
            Operation::AddPercent(Value::Gold(50)),
        ),
        (
            Era::Classical,
            Era::Ancient,
            Operation::AddPercent(Value::Production(50)),
        ),
    ] {
        rules.policies.get_mut("corvee").unwrap().effects =
            vec![PolicyEffect::WonderProduction(WonderProductionModifier {
                from,
                through,
                operation,
            })];
        let Err(error) = Simulator::new(Arc::new(rules.clone()), game.clone()) else {
            panic!("invalid wonder production modifier was accepted");
        };
        assert!(error.to_string().contains("invalid policy effect: corvee"));
    }
}

#[test]
fn stock_building_and_district_operations_keep_item_scope_and_replacements() {
    let (rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    let plot = game.cities.get(city).unwrap().plot;
    let displayed = query::city_yields(&rules, &game, city);
    for (policy, civic, legacy_selector, percent, items) in [
        (
            "limes",
            "defensive_tactics",
            ProductionSelector::DefensiveBuildings,
            100,
            vec![
                (Production::Building("ancient_walls".into()), 206),
                (Production::Building("medieval_walls".into()), 206),
                (Production::Building("barracks".into()), 103),
            ],
        ),
        (
            "veterancy",
            "military_training",
            ProductionSelector::DistrictsAndBuildings(vec!["encampment".into(), "harbor".into()]),
            30,
            vec![
                (Production::Building("barracks".into()), 133),
                (Production::Building("lighthouse".into()), 133),
                (Production::Building("library".into()), 103),
                (
                    Production::District {
                        kind: "encampment".into(),
                        plot,
                        layout: DistrictLayout::SinglePlot,
                    },
                    133,
                ),
                (
                    Production::District {
                        kind: "ikanda".into(),
                        plot,
                        layout: DistrictLayout::SinglePlot,
                    },
                    133,
                ),
                (
                    Production::District {
                        kind: "royal_navy_dockyard".into(),
                        plot,
                        layout: DistrictLayout::SinglePlot,
                    },
                    133,
                ),
                (
                    Production::District {
                        kind: "campus".into(),
                        plot,
                        layout: DistrictLayout::SinglePlot,
                    },
                    103,
                ),
            ],
        ),
    ] {
        assert!(matches!(
            rules.policies[policy].effects.as_slice(),
            [PolicyEffect::ItemProduction(_)]
        ));
        let mut legacy = rules.clone();
        legacy.policies.get_mut(policy).unwrap().effects[0] =
            PolicyEffect::Production(legacy_selector, percent);
        let player = game.players.get_mut(actor).unwrap();
        player.policies = [policy.into()].into();
        player.civics.insert(civic.into());
        for (item, expected) in items.into_iter().chain([
            (Production::Unit("warrior".into()), 103),
            (Production::Unit("galley".into()), 103),
            (wonder_order("pyramids", plot), 103),
            (Production::Project("campus_research_grants".into()), 103),
        ]) {
            game.cities.get_mut(city).unwrap().production = Some(item.clone());
            assert_eq!(
                query::production_yield(&rules, &game, city, 103),
                expected,
                "{policy}: {item:?}"
            );
            assert_eq!(query::production_yield(&legacy, &game, city, 103), expected);
            assert_eq!(query::city_yields(&rules, &game, city), displayed);
        }
    }
}

#[test]
fn stock_project_operations_match_legacy_order_scope_and_accrue() {
    let (mut rules, mut game, city) = fixture(Ruleset::stock());
    let chiefdom = rules.governments.get_mut("chiefdom").unwrap();
    chiefdom.military_slots = 0;
    chiefdom.economic_slots = 0;
    chiefdom.wildcard_slots = 1;
    let actor = game.active_player;
    game.world.era = Era::Future;
    game.systems.environment.eras.entry(actor).or_default().age = c6_sim::environment::Age::Dark;
    let plot = game.cities.get(city).unwrap().plot;
    let initial_production = game.cities.get(city).unwrap().production.clone();
    for (policy, selector, typed_selector, bonus) in [
        (
            "automated_workforce",
            ProductionSelector::Projects,
            ItemProductionSelector::Projects,
            20,
        ),
        (
            "rogue_state",
            ProductionSelector::Nuclear,
            ItemProductionSelector::NuclearProjects,
            50,
        ),
    ] {
        assert_eq!(
            rules.policies[policy].effects[0],
            PolicyEffect::ItemProduction(ItemProductionModifier {
                selector: typed_selector,
                operation: Operation::AddPercent(Value::Production(bonus)),
            })
        );
        let mut legacy = rules.clone();
        legacy.policies.get_mut(policy).unwrap().effects[0] =
            PolicyEffect::Production(selector, bonus);
        game.players.get_mut(actor).unwrap().policies = [policy.into()].into();
        let displayed = query::city_yields(&rules, &game, city).production;
        for (item, expected_percent) in [
            (Production::Project("manhattan_project".into()), bonus),
            (Production::Project("operation_ivy".into()), bonus),
            (Production::Project("build_nuclear_device".into()), bonus),
            (
                Production::Project("build_thermonuclear_device".into()),
                bonus,
            ),
            (
                Production::Project("campus_research_grants".into()),
                if policy == "automated_workforce" {
                    bonus
                } else {
                    0
                },
            ),
            (Production::Unit("warrior".into()), 0),
            (Production::Building("monument".into()), 0),
            (wonder_order("pyramids", plot), 0),
        ] {
            game.cities.get_mut(city).unwrap().production = Some(item.clone());
            let amount = query::production_yield(&rules, &game, city, 103);
            assert_eq!(
                amount,
                103 * (100 + expected_percent) / 100,
                "{policy}: {item:?}"
            );
            assert_eq!(amount, query::production_yield(&legacy, &game, city, 103));
            assert_eq!(
                query::city_yields(&rules, &game, city).production,
                displayed
            );
        }
    }
    game.cities.get_mut(city).unwrap().production = initial_production;
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("nuclear_fission".into());
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    for command in [
        Command::SetProduction {
            city,
            production: Production::Project("manhattan_project".into()),
        },
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    ] {
        sim.execute(actor, command).unwrap();
    }
    let base = query::city_yields(&sim.rules, &sim.game, city).production;
    let before = c6_sim::production::progress(&sim.game, city);
    next_activation(&mut sim, actor);
    assert!(base > 0);
    assert_eq!(
        c6_sim::production::progress(&sim.game, city) - before,
        base * 150 / 100
    );
}

#[test]
fn integrated_space_cell_requires_operating_building_families() {
    use c6_sim::civilization::{ContentKind, UniqueContent};

    let (mut rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    let player = game.players.get_mut(actor).unwrap();
    player.civics.insert("space_race".into());
    player.policies = ["integrated_space_cell".into()].into();
    let replacement = "custom_military_academy";
    rules.buildings.insert(
        replacement.into(),
        rules.buildings["military_academy"].clone(),
    );
    rules.unique_content.insert(
        replacement.into(),
        UniqueContent {
            constructible: true,
            kind: ContentKind::Building,
            civilization: None,
            leader: None,
            replaces: Some("military_academy".into()),
        },
    );
    let space = Production::Project("launch_earth_satellite".into());
    let other = Production::Project("campus_research_grants".into());
    let percent = |game: &Game, item: &Production| {
        ordinary_content::production_percent(&rules, game, city, item)
    };
    assert_eq!(percent(&game, &space), 0);
    for (kind, building) in [
        ("encampment", "military_academy"),
        ("harbor", "seaport"),
        ("encampment", replacement),
    ] {
        let district = game.districts.insert(District {
            city,
            kind: kind.into(),
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        game.districts
            .get_mut(district)
            .unwrap()
            .buildings
            .install(building.into());
        assert_eq!(percent(&game, &space), 15, "{building}");
        assert_eq!(percent(&game, &other), 0);

        game.districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged(building, true);
        assert_eq!(percent(&game, &space), 0);
        let district = game.districts.get_mut(district).unwrap();
        district.buildings.set_pillaged(building, false);
        district.pillaged = true;
        assert_eq!(percent(&game, &space), 0);
    }
}

#[test]
fn installed_item_operations_quantize_each_effect_and_read_edited_definitions() {
    let mut rules = Ruleset::stock();
    let custom = "custom_item_rate";
    rules.policies.insert(
        custom.into(),
        PolicyDef {
            effects: vec![PolicyEffect::ItemProduction(ItemProductionModifier {
                selector: ItemProductionSelector::Buildings(vec!["monument".into()]),
                operation: Operation::AddPercent(Value::Production(15)),
            })],
            ..Default::default()
        },
    );
    rules.policies.insert(
        "legacy_item_rate".into(),
        PolicyDef {
            slot: PolicySlot::Military,
            effects: vec![PolicyEffect::Production(
                ProductionSelector::DistrictsAndBuildings(vec!["city_center".into()]),
                15,
            )],
            ..Default::default()
        },
    );
    let (rules, game, city) = fixture(rules);
    let rules: Ruleset = serde_json::from_str(&serde_json::to_string(&rules).unwrap()).unwrap();
    let actor = game.active_player;
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    sim.execute(
        actor,
        Command::SetPolicies {
            policies: vec![custom.into(), "legacy_item_rate".into()],
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Building("monument".into()),
        },
    )
    .unwrap();
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, 104),
        q8_amount(104, &[15, 15])
    );
    let mut edited = (*sim.rules).clone();
    let PolicyEffect::ItemProduction(modifier) =
        &mut edited.policies.get_mut(custom).unwrap().effects[0]
    else {
        panic!("item operation expected")
    };
    modifier.operation = Operation::AddPercent(Value::Production(35));
    assert_eq!(
        query::production_yield(&edited, &sim.game, city, 104),
        q8_amount(104, &[35, 15])
    );
    // Named building selectors inherit the installed replacement relationship.
    let mut replacement = edited.buildings["monument"].clone();
    replacement.name = "Custom Monument".into();
    edited
        .buildings
        .insert("custom_monument".into(), replacement);
    edited.unique_content.insert(
        "custom_monument".into(),
        c6_sim::civilization::UniqueContent {
            constructible: true,
            kind: c6_sim::civilization::ContentKind::Building,
            civilization: None,
            leader: None,
            replaces: Some("monument".into()),
        },
    );
    sim.game.cities.get_mut(city).unwrap().production =
        Some(Production::Building("custom_monument".into()));
    assert_eq!(
        query::production_yield(&edited, &sim.game, city, 104),
        q8_amount(104, &[35, 15])
    );
    sim.game.cities.get_mut(city).unwrap().production =
        Some(Production::Building("monument".into()));
    for command in [
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    ] {
        sim.execute(actor, command).unwrap();
    }
    let base = query::city_yields(&sim.rules, &sim.game, city).production;
    let before = c6_sim::production::progress(&sim.game, city);
    next_activation(&mut sim, actor);
    assert_eq!(
        c6_sim::production::progress(&sim.game, city) - before,
        q8_amount(base, &[15, 15])
    );
}

#[test]
fn invalid_item_selectors_and_operations_are_rejected() {
    let (mut rules, game, _) = fixture(Ruleset::stock());
    for (selector, operation) in [
        (
            ItemProductionSelector::DefensiveBuildings,
            Operation::Add(Value::Production(10)),
        ),
        (
            ItemProductionSelector::DefensiveBuildings,
            Operation::AddPercent(Value::Gold(10)),
        ),
        (
            ItemProductionSelector::Buildings(vec![]),
            Operation::AddPercent(Value::Production(10)),
        ),
        (
            ItemProductionSelector::Buildings(vec!["missing_building".into()]),
            Operation::AddPercent(Value::Production(10)),
        ),
        (
            ItemProductionSelector::Districts(vec![]),
            Operation::AddPercent(Value::Production(10)),
        ),
        (
            ItemProductionSelector::DistrictsAndBuildings(vec!["barracks".into()]),
            Operation::AddPercent(Value::Production(10)),
        ),
        (
            ItemProductionSelector::Wonders {
                from: Era::Classical,
                through: Era::Ancient,
            },
            Operation::AddPercent(Value::Production(10)),
        ),
    ] {
        rules.policies.get_mut("limes").unwrap().effects =
            vec![PolicyEffect::ItemProduction(ItemProductionModifier {
                selector,
                operation,
            })];
        let Err(error) = Simulator::new(Arc::new(rules.clone()), game.clone()) else {
            panic!("invalid item modifier accepted")
        };
        assert!(error.to_string().contains("invalid policy effect: limes"));
    }
}
