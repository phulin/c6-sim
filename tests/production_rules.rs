//! Domain integration checks for the approximate simulator, not native parity.
use c6_sim::{
    engine::{Command, Simulator},
    ids::{CityId, PlotId},
    model::{City, Era, Player, Production},
    modifier::Context,
    production_rules::{
        self, ActivatedSource, ProductionContext, ProductionRuleSource as Source, ProductionScope,
        UnitProductionRule, UnitSelector,
    },
    query,
    rules::{PolicyDef, Ruleset, UnitClass, UnitDef},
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
    (rules, sim.game, city)
}

#[test]
fn origins_share_one_evaluator_with_additive_stack_and_one_rounding() {
    let rules = Ruleset {
        unit_production_rules: vec![
            declaration("policy", Source::Policy("arbitrary_policy".into()), 25),
            declaration(
                "civilization",
                Source::Civilization("arbitrary_civ".into()),
                25,
            ),
        ],
        ..Default::default()
    };
    let player = Player {
        civilization: "arbitrary_civ".into(),
        policies: ["arbitrary_policy".into()].into(),
        ..Default::default()
    };
    let city = City::default();
    let unit = UnitDef::default();
    let context = ProductionContext {
        rules: &rules,
        player: &player,
        city: &city,
        unit_key: "anything",
        unit: &unit,
        activated: &[],
        facts: &[],
        modifiers: &[],
        modifier_context: Context::default(),
    };
    let rate = production_rules::evaluate(&context, 103);
    assert_eq!((rate.percent, rate.amount), (50, 154));
    assert_eq!(rate.contributions.len(), 2);
    assert_eq!(rate.contributions[0].percent, rate.contributions[1].percent);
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
        era: Era::Medieval,
        ..unit.clone()
    };
    context.unit = &medieval;
    assert_eq!(production_rules::evaluate(&context, 100).amount, 100);
    let ranged = UnitDef {
        class: UnitClass::Ranged,
        ..Default::default()
    };
    context.unit = &ranged;
    assert_eq!(production_rules::evaluate(&context, 100).amount, 100);
}

#[test]
fn ruleset_json_and_custom_ids_control_real_production_query() {
    let key = "user_policy_that_has_no_global_catalog_entry";
    let mut rules = Ruleset::stock();
    rules.policies.insert(key.into(), PolicyDef::default());
    rules.unit_production_rules = vec![declaration("custom", Source::Policy(key.into()), 33)];
    let (rules, mut game, city) = fixture(rules);
    let actor = game.active_player;
    game.players.get_mut(actor).unwrap().policies = [key.into()].into();
    let json = serde_json::to_string(&rules).unwrap();
    let mut restored: Ruleset = serde_json::from_str(&json).unwrap();
    assert_eq!(query::production_yield(&restored, &game, city, 101), 134);
    restored.unit_production_rules[0].percent = 75;
    assert_eq!(query::production_yield(&restored, &game, city, 101), 176);
    restored.unit_production_rules.clear();
    assert_eq!(query::production_yield(&restored, &game, city, 101), 101);
}

#[test]
fn end_turn_accrues_using_the_compiled_rate_instead_of_catalog_lookup() {
    let key = "external_content_production_policy";
    let mut rules = Ruleset::stock();
    rules.policies.insert(key.into(), PolicyDef::default());
    rules.unit_production_rules =
        vec![declaration("runtime-proof", Source::Policy(key.into()), 75)];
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
fn stock_policy_rules_are_serialized_and_do_not_double_count_bounded_modifiers() {
    let (rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    game.players.get_mut(actor).unwrap().policies = ["agoge".into()].into();
    let rate =
        production_rules::adapter::unit_production_breakdown(&rules, &game, city, "warrior", 100)
            .unwrap();
    assert_eq!(rate.amount, 150);
    assert_eq!(
        rate.contributions
            .iter()
            .filter(|c| c.source == Source::Policy("agoge".into()))
            .count(),
        1
    );
    let restored: Ruleset = serde_json::from_str(&serde_json::to_string(&rules).unwrap()).unwrap();
    assert_eq!(query::production_yield(&restored, &game, city, 100), 150);
}
