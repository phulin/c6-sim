//! Domain integration checks for the approximate simulator, not native parity.
use c6_sim::{
    engine::{Command, Simulator},
    ids::{CityId, PlotId},
    model::{
        City, DistrictLayout, Era, OriginalVegetation, Player, Production, Terrain, WonderLayout,
    },
    modifier::{
        Context, ItemProductionModifier, ItemProductionSelector, Operation, Value,
        WonderProductionModifier,
    },
    ordinary_content::{PolicyEffect, ProductionSelector},
    production_rules::{
        self, ActivatedSource, ProductionContext, ProductionFact, ProductionFactKind as Fact,
        ProductionRuleSource as Source, ProductionScope, UnitProductionModifier,
        UnitProductionRule, UnitSelector,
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
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::SetPolicies { .. }))
    {
        sim.execute(actor, command).unwrap();
    }
    let command = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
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
    sim.game.players.get_mut(actor).unwrap().policies.clear();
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
    let mut context = ProductionContext {
        rules: &rules,
        player: &player,
        eligible_policies: &player.policies,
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
    let mut context = ProductionContext {
        rules: &rules,
        player: &player,
        eligible_policies: &player.policies,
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
        134
    );
    let rules_json = serde_json::to_string(&*sim.rules).unwrap();
    let mut restored: Ruleset = serde_json::from_str(&rules_json).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(Arc::new(restored.clone()), &snapshot).unwrap();
    assert_eq!(
        query::production_yield(&replay.rules, &replay.game, city, 101),
        134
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
    replay.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(
        c6_sim::production::progress(&replay.game, city) - before,
        base * 133 / 100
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
fn end_turn_accrues_using_installed_policy_effects() {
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
    sim.execute(actor, Command::EndTurn).unwrap();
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
        Command::EndTurn,
    ] {
        sim.execute(actor, command).unwrap();
    }
    assert_eq!(
        c6_sim::production::progress(&sim.game, city) - before,
        displayed * 175 / 100
    );
}

#[test]
fn invalid_unit_production_modifiers_are_rejected() {
    let (mut rules, game, _) = fixture(Ruleset::stock());
    for (selector, operation) in [
        (UnitSelector::All, Operation::Add(Value::Production(50))),
        (UnitSelector::All, Operation::AddPercent(Value::Gold(50))),
        (
            UnitSelector::Key("unknown_unit".into()),
            Operation::AddPercent(Value::Production(50)),
        ),
    ] {
        rules.policies.get_mut("agoge").unwrap().effects =
            vec![PolicyEffect::UnitProduction(UnitProductionModifier {
                selector,
                operation,
                requires: None,
                scale: None,
            })];
        let Err(error) = Simulator::new(Arc::new(rules.clone()), game.clone()) else {
            panic!("invalid unit production modifier was accepted");
        };
        assert!(error.to_string().contains("invalid policy effect: agoge"));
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
        135
    );

    let mut edited = (*sim.rules).clone();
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
    assert_eq!(query::production_yield(&edited, &sim.game, city, 104), 156);

    let base = query::city_yields(&sim.rules, &sim.game, city).production;
    assert!(base > 0);
    let before = c6_sim::production::progress(&sim.game, city);
    sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(
        c6_sim::production::progress(&sim.game, city) - before,
        base * 130 / 100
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
    for (policy, civic, items) in [
        (
            "limes",
            "defensive_tactics",
            vec![
                (Production::Building("ancient_walls".into()), 206),
                (Production::Building("medieval_walls".into()), 206),
                (Production::Building("barracks".into()), 103),
            ],
        ),
        (
            "veterancy",
            "military_training",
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
            assert_eq!(query::city_yields(&rules, &game, city), displayed);
        }
    }
}

#[test]
fn installed_item_operations_stack_round_once_and_read_edited_definitions() {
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
        135
    );
    let mut edited = (*sim.rules).clone();
    let PolicyEffect::ItemProduction(modifier) =
        &mut edited.policies.get_mut(custom).unwrap().effects[0]
    else {
        panic!("item operation expected")
    };
    modifier.operation = Operation::AddPercent(Value::Production(35));
    assert_eq!(query::production_yield(&edited, &sim.game, city, 104), 156);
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
    assert_eq!(query::production_yield(&edited, &sim.game, city, 104), 156);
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
    sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(
        c6_sim::production::progress(&sim.game, city) - before,
        base * 130 / 100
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
