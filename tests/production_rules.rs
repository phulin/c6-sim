//! Domain integration checks for the approximate simulator, not native parity.
use super::owner_activation::next_activation;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::PolicyKind;
use c6_sim::model::ProjectKind;
use c6_sim::model::UnitKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::religion::BeliefId;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    engine::{Command, Simulator},
    ids::{CityId, PlotId},
    model::{
        City, District, DistrictLayout, Era, Game, Player, Production, UnitFormation, UnitOrder,
        WonderLayout,
    },
    modifier::{
        Condition, Context, Effect, ItemProductionSelector, Modifier, Target,
        recipient::{
            self, CityModifier, OrderProductionRate, ProductionOrderModifier,
            ProductionOrderSelector,
        },
    },
    ordinary_content::{self, WonderEffect},
    production_rules::{
        self, ActivatedSource, ProductionContext, ProductionFact, ProductionFactKind as Fact,
        ProductionRuleSource as Source, ProductionScope, UnitProductionRule, UnitSelector,
        adapter::{
            unit_order_production_breakdown, unit_order_production_rate, unit_production_rate,
        },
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
    rules.units.get_mut(UnitKind::Warrior).unwrap().cost = 1_000_000;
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
    crate::founding::found_first_city(&mut sim, actor);
    let city = sim.game.players.get(actor).unwrap().cities[0];
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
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

fn unit_policy_modifier(selector: UnitSelector, rate: i32) -> recipient::Modifier {
    recipient::Modifier::City(CityModifier::ProductionOrderPercent(
        ProductionOrderModifier {
            conditions: Vec::new(),
            selector: ProductionOrderSelector::Units(selector),
            rate: OrderProductionRate(rate),
        },
    ))
}

#[test]
fn origins_share_one_evaluator_with_additive_stack_and_one_rounding() {
    let rules = Ruleset {
        policies: [(
            PolicyKind::Survey,
            PolicyDef {
                modifiers: vec![unit_policy_modifier(UnitSelector::CombatStrength, 25)],
                ..Default::default()
            },
        )]
        .into(),
        unit_production_rules: vec![UnitProductionRule {
            requires: Some(Fact::TrainingFormation),
            scale: Some(Fact::PersistentMilitaryProductionGrant),
            ..declaration(
                "civilization",
                Source::Civilization(CivilizationKind::Rome),
                5,
            )
        }],
        ..Default::default()
    };
    let player = Player {
        civilization: Some(PlayerCivilization::Major(CivilizationKind::Rome)),
        policies: [PolicyKind::Survey].into(),
        ..Default::default()
    };
    let city = City::default();
    let unit = UnitDef {
        worker: Default::default(),
        melee: 10,
        ..Default::default()
    };
    let eligible_policies = player.policies.iter().collect();
    let mut context = ProductionContext {
        rules: &rules,
        player: &player,
        eligible_policies: &eligible_policies,
        city: &city,
        unit_key: UnitKind::Warrior,
        unit: &unit,
        activated: &[],
        facts: &[],
        modifiers: &[],
        modifier_context: Context::default(),
        order_conditions: &|conditions, _| conditions.is_empty(),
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
    assert_eq!(rate.contributions[0].rule, "policy:survey:0");
    assert_eq!(rate.contributions[0].percent, 25);
    assert_eq!(rate.contributions[1].rule, "civilization");
    assert_eq!(rate.contributions[1].percent, 25);
}

#[test]
fn signed_unit_production_rates_match_stock_breakdowns() {
    let (mut rules, mut game, city) = fixture(Ruleset::stock());
    let player = game.players.get_mut(game.active_player).unwrap();
    player
        .civics
        .extend([CivicId::CodeOfLaws, CivicId::Craftsmanship]);
    player.policies.insert(PolicyKind::Agoge);
    player.modifiers = [0, -15]
        .into_iter()
        .map(|percent| Modifier {
            target: Target::City,
            condition: Condition::UnitClass(UnitClass::AntiCavalry.into()),
            effect: Effect::ProductionPercent(percent),
        })
        .collect();
    player.modifiers.push(Modifier {
        target: Target::City,
        condition: serde_json::from_value(serde_json::json!({ "UnitClass": "AntiCavalry" }))
            .unwrap(),
        effect: Effect::ProductionPercent(100),
    });
    let government = player.government.unwrap();
    let set_government_percent = |rules: &mut Ruleset, percent| {
        rules
            .governments
            .get_mut(government)
            .unwrap()
            .abilities
            .unit_production_percent = percent;
    };
    set_government_percent(&mut rules, -125);
    game.world.wonders.insert(WonderKind::StatueOfZeus, city);
    let city_state = game.cities.get_mut(city).unwrap();
    city_state.districts.push(game.districts.insert(District {
        city,
        kind: DistrictKind::Encampment,
        plot: city_state.plot,
        ..Default::default()
    }));
    let source = Source::District(DistrictKind::Encampment);
    let mut rule = declaration("custom_formation", source.clone(), -75);
    rule.scope = ProductionScope::City;
    rule.requires = Some(Fact::TrainingFormation);
    rules.unit_production_rules.push(rule);
    rules
        .unit_production_rules
        .push(declaration("custom_zero", source.clone(), 0));

    let order = UnitOrder::new(UnitKind::Spearman, UnitFormation::CorpsOrFleet);
    city_state.production = Some(Production::Unit(order.clone()));
    assert_eq!(
        unit_production_rate(&rules, &game, city, UnitKind::Spearman, 103),
        -47
    );
    let check = |rules: &Ruleset, base| {
        let rate = unit_order_production_breakdown(rules, &game, city, &order, base).unwrap();
        assert_eq!(rate.base, base);

        assert_eq!(
            unit_order_production_rate(rules, &game, city, &order, base),
            rate.amount
        );
        assert_eq!(
            query::production_yield(rules, &game, city, base),
            rate.amount
        );
        rate
    };
    let rate = check(&rules, 103);
    assert!(rate.amount < 0);
    let contributions = rate.contributions;
    assert_eq!(
        contributions
            .iter()
            .map(|c| (c.rule.as_str(), c.source.clone(), c.percent))
            .collect::<Vec<_>>(),
        [
            (
                format!("government:{government}:units").as_str(),
                Source::Government(government),
                -125
            ),
            ("policy:agoge:0", Source::Policy(PolicyKind::Agoge), 50),
            (
                "wonder:statue_of_zeus:production:0",
                Source::Wonder(WonderKind::StatueOfZeus),
                50
            ),
            ("custom_formation", source, -75),
            ("modifier:0", Source::Modifier(0), 0),
            ("modifier:1", Source::Modifier(1), -15),
        ],
    );
    assert!(check(&rules, -103).amount > 0);
    assert_eq!(check(&rules, 0).amount, 0);
    for percent in [i32::MAX, i32::MIN] {
        set_government_percent(&mut rules, percent);
        let formation_rule_index = rules.unit_production_rules.len() - 2;
        rules.unit_production_rules[formation_rule_index].percent = percent;
        check(&rules, 1);
        check(&rules, i32::MAX);
    }
}

#[test]
fn selectors_respect_class_era_and_city_source_scope() {
    let mut rule = declaration("local", Source::Building(BuildingKind::Workshop), 50);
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
        source: Source::Building(BuildingKind::Workshop),
        city_plot: PlotId(4),
        quantity: 1,
    }];
    let eligible_policies = player.policies.iter().collect();
    let mut context = ProductionContext {
        rules: &rules,
        player: &player,
        eligible_policies: &eligible_policies,
        city: &city,
        unit_key: UnitKind::Warrior,
        unit: &unit,
        activated: &activated,
        facts: &[],
        modifiers: &[],
        modifier_context: Context::default(),
        order_conditions: &|conditions, _| conditions.is_empty(),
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
    let key = PolicyKind::Colonization;
    let stock = Ruleset::stock();
    let mut custom = stock.clone();
    custom.policies.insert(
        key,
        PolicyDef {
            name: "Custom Colonization".into(),
            modifiers: vec![unit_policy_modifier(
                UnitSelector::Key(UnitKind::Warrior),
                33,
            )],
            ..Default::default()
        },
    );
    let (custom, game, city) = fixture(custom);
    let actor = game.active_player;
    let command = Command::SetPolicies {
        policies: vec![key],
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
                technology: TechnologyId::Pottery,
            },
        )
        .unwrap();
    next_activation(&mut replay, actor);
    assert_eq!(
        c6_sim::production::progress(&replay.game, city) - before,
        q8_amount(base, &[33])
    );
    restored.policies.get_mut(key).unwrap().modifiers = vec![unit_policy_modifier(
        UnitSelector::Key(UnitKind::Warrior),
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
    let key = PolicyKind::UrbanPlanning;
    let mut rules = Ruleset::stock();
    rules.policies.insert(
        key,
        PolicyDef {
            modifiers: vec![unit_policy_modifier(
                UnitSelector::Key(UnitKind::Warrior),
                75,
            )],
            ..Default::default()
        },
    );
    let (rules, mut game, city) = fixture(rules);
    let actor = game.active_player;
    game.players.get_mut(actor).unwrap().policies = [key].into();
    let base = query::city_yields(&rules, &game, city).production;
    assert!(base > 0);
    let expected = base * 175 / 100;
    assert!(expected > base);
    let before = c6_sim::production::progress(&game, city);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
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
    player.civics.insert(CivicId::CodeOfLaws);
    player.civic_research.selected = None;
    player.policies = [PolicyKind::Agoge, PolicyKind::GodKing].into();
    assert_eq!(breakdown(&rules, &game, UnitKind::Warrior).amount, 103);
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::Craftsmanship);
    for key in [
        UnitKind::Warrior,
        UnitKind::Swordsman,
        UnitKind::Archer,
        UnitKind::Spearman,
    ] {
        let rate = breakdown(&rules, &game, key);
        assert_eq!((rate.percent, rate.amount), (50, 154), "{key}");
        assert_eq!(
            rate.contributions,
            [production_rules::ProductionContribution {
                rule: "policy:agoge:0".into(),
                source: Source::Policy(PolicyKind::Agoge),
                percent: 50,
            }]
        );
    }
    for key in [
        UnitKind::Builder,
        UnitKind::HeavyChariot,
        UnitKind::ManAtArms,
    ] {
        let rate = breakdown(&rules, &game, key);
        assert_eq!(rate.amount, 103, "{key}");
        assert!(rate.contributions.is_empty());
    }
    assert_eq!(
        query::city_yields(&rules, &game, city).production,
        displayed
    );
    assert_eq!(query::production_yield(&rules, &game, city, 103), 154);
    game.cities.get_mut(city).unwrap().production =
        Some(Production::Building(BuildingKind::Monument));
    assert_eq!(query::production_yield(&rules, &game, city, 103), 103);
    game.cities.get_mut(city).unwrap().production =
        Some(Production::Unit(UnitKind::Warrior.into()));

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
    let [recipient::Modifier::City(CityModifier::ProductionOrderPercent(modifier))] = restored
        .policies
        .get_mut(PolicyKind::Agoge)
        .unwrap()
        .modifiers
        .as_mut_slice()
    else {
        panic!("Agoge must declare exactly one unit production modifier");
    };
    assert_eq!(modifier.rate, OrderProductionRate(50));
    modifier.rate = OrderProductionRate(75);
    let current_population = game.cities.get(city).unwrap().population;
    modifier.conditions = vec![recipient::CityCondition::City(
        ordinary_content::CityCondition::PopulationAtMost(current_population),
    )];
    assert_eq!(query::production_yield(&restored, &game, city, 103), 180);
    game.cities.get_mut(city).unwrap().population += 1;
    assert_eq!(query::production_yield(&restored, &game, city, 103), 103);
    game.cities.get_mut(city).unwrap().population = current_population;

    let mut sim = Simulator::new(Arc::new(restored), game).unwrap();
    let before = c6_sim::production::progress(&sim.game, city);
    for command in [
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
        Command::ChooseCivic {
            civic: CivicId::ForeignTrade,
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
        unboosted.world.wonders.remove(&WonderKind::KilwaKisiwani);
        for (order, expected) in [
            (Production::Unit(UnitKind::Builder.into()), unit),
            (
                Production::Unit(UnitOrder::new(
                    UnitKind::Warrior,
                    UnitFormation::CorpsOrFleet,
                )),
                unit,
            ),
            (Production::Building(BuildingKind::Monument), infrastructure),
            (
                Production::District {
                    kind: DistrictKind::Campus,
                    plot,
                    layout: DistrictLayout::SinglePlot,
                },
                infrastructure,
            ),
            (wonder_order(WonderKind::Pyramids, plot), infrastructure),
            (Production::Project(ProjectKind::CampusResearchGrants), 100),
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
        CityStateIdentity::Auckland,
        CityStateCategory::Industrial,
    );
    let kabul = add_suzerainty(
        &mut game,
        CityStateIdentity::Kabul,
        CityStateCategory::Militaristic,
    );
    check_rates(&rules, &mut game, host, 100, 100);
    let mut custom_rules = rules.clone();
    let fact = Fact::LiveSuzerainties(CityStateCategory::Militaristic);
    let mut custom_rule = declaration("custom_suzerainty", Source::Mechanic(fact), 20);
    custom_rule.requires = Some(fact);
    custom_rules.unit_production_rules.push(custom_rule);
    assert_eq!(
        production_rules::adapter::unit_production_rate(
            &custom_rules,
            &game,
            host,
            UnitKind::Builder,
            103
        ),
        123
    );
    game.cities.get_mut(host).unwrap().production =
        Some(Production::Unit(UnitKind::Builder.into()));
    game.world.wonders.insert(WonderKind::KilwaKisiwani, host);
    check_rates(&rules, &mut game, host, 115, 115);
    check_rates(&rules, &mut game, other_city, 100, 100);

    let valletta = add_suzerainty(
        &mut game,
        CityStateIdentity::Valletta,
        CityStateCategory::Militaristic,
    );
    check_rates(&rules, &mut game, host, 130, 115);
    check_rates(&rules, &mut game, other_city, 115, 100);

    let mut custom_rules = rules.clone();
    let custom_wonder = custom_rules
        .wonders
        .get_mut(WonderKind::KilwaKisiwani)
        .unwrap();
    custom_wonder.production_modifiers.clear();
    custom_wonder.effects = vec![WonderEffect::SuzerainYieldPercent(15)];
    check_rates(&custom_rules, &mut game, host, 100, 100);
    let rate = production_rules::adapter::unit_production_breakdown(
        &rules,
        &game,
        host,
        UnitKind::Builder,
        103,
    )
    .unwrap();
    assert_eq!(
        rate.contributions,
        [2, 3].map(|index| production_rules::ProductionContribution {
            rule: format!("wonder:kilwa_kisiwani:production:{index}"),
            source: Source::Wonder(WonderKind::KilwaKisiwani),
            percent: 15,
        })
    );

    let rival_envoys = &mut game.players.get_mut(rival).unwrap().envoys;
    rival_envoys.insert(valletta, 3);
    check_rates(&rules, &mut game, host, 115, 115);
    check_rates(&rules, &mut game, other_city, 100, 100);
    game.players.get_mut(rival).unwrap().envoys.insert(kabul, 4);
    check_rates(&rules, &mut game, host, 100, 115);

    add_suzerainty(
        &mut game,
        CityStateIdentity::Cardiff,
        CityStateCategory::Industrial,
    );
    check_rates(&rules, &mut game, host, 100, 130);
    check_rates(&rules, &mut game, other_city, 100, 115);

    game.world
        .pillaged_wonders
        .insert(WonderKind::KilwaKisiwani);
    check_rates(&rules, &mut game, host, 100, 100);
    game.world
        .pillaged_wonders
        .remove(&WonderKind::KilwaKisiwani);
    game.cities.get_mut(host).unwrap().owner = rival;
    check_rates(&rules, &mut game, host, 115, 100);
}

fn wonder_order(kind: WonderKind, plot: PlotId) -> Production {
    Production::Wonder {
        kind,
        plot,
        layout: WonderLayout::SinglePlot,
    }
}

#[test]
fn monument_to_the_gods_uses_the_wonders_latest_prerequisite_era() {
    let (mut rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    let plot = game.cities.get(city).unwrap().plot;
    let displayed = query::city_yields(&rules, &game, city).production;
    let mut prerequisite_free = rules.wonders[WonderKind::Pyramids].clone();
    prerequisite_free.requirements = Default::default();
    rules
        .wonders
        .insert(WonderKind::HangingGardens, prerequisite_free);
    let mut mixed_eras = rules.wonders[WonderKind::Pyramids].clone();
    mixed_eras.requirements.civic = Some(CivicId::DivineRight);
    rules.wonders.insert(WonderKind::Oracle, mixed_eras);
    let player = game.players.get_mut(actor).unwrap();
    player.pantheon = Some(BeliefId::MonumentToTheGods);
    player.civics.insert(CivicId::StateWorkforce);
    player.policies.insert(PolicyKind::Corvee);
    let mut legacy = rules.clone();
    legacy
        .beliefs
        .get_mut(BeliefId::MonumentToTheGods)
        .unwrap()
        .item_production_modifiers
        .clear();

    for (kind, expected) in [
        (WonderKind::Pyramids, q8_amount(104, &[15, 15])),
        (WonderKind::Apadana, q8_amount(104, &[15, 15])),
        (WonderKind::ForbiddenCity, 104),
        (WonderKind::Oracle, 104),
        (WonderKind::HangingGardens, 119),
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
    legacy.beliefs.remove(BeliefId::MonumentToTheGods);
    assert_eq!(query::production_yield(&legacy, &game, city, 104), 119);

    game.cities.get_mut(city).unwrap().production =
        Some(Production::Building(BuildingKind::Monument));
    assert_eq!(query::production_yield(&rules, &game, city, 104), 104);
    assert_eq!(
        query::city_yields(&rules, &game, city).production,
        displayed
    );
}

#[test]
fn authored_pantheon_production_uses_live_city_conditions_at_activation() {
    use c6_sim::{
        modifier::recipient::CityCondition as OrderCityCondition, ordinary_content::CityCondition,
        religion, systems::SystemCommand,
    };

    let (mut rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    let plot = game.cities.get(city).unwrap().plot;
    let displayed = query::city_yields(&rules, &game, city).production;
    let rule = ProductionOrderModifier {
        conditions: vec![OrderCityCondition::City(CityCondition::PopulationAtMost(1))],
        selector: ProductionOrderSelector::Items(ItemProductionSelector::Buildings(vec![
            BuildingKind::Monument,
        ])),
        rate: OrderProductionRate(35),
    };
    rules
        .beliefs
        .get_mut(BeliefId::CityPatronGoddess)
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
            belief: BeliefId::CityPatronGoddess,
        })),
        Command::SetProduction {
            city,
            production: Production::Building(BuildingKind::Monument),
        },
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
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
        kind: DistrictKind::Campus,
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
fn pantheon_item_production_validation_rejects_invalid_selectors_and_conditions() {
    use c6_sim::{modifier::recipient::CityCondition, validation::validate_game};

    let (rules, game, _) = fixture(Ruleset::stock());
    let stock = &rules.beliefs[BeliefId::CityPatronGoddess].item_production_modifiers[0];
    for (selector, conditions) in [
        (
            ProductionOrderSelector::Items(ItemProductionSelector::Districts(vec![])),
            stock.conditions.clone(),
        ),
        (
            ProductionOrderSelector::Units(UnitSelector::All),
            stock.conditions.clone(),
        ),
        (
            stock.selector.clone(),
            vec![CityCondition::SourceCityPowered],
        ),
    ] {
        let mut invalid = rules.clone();
        let modifier = &mut invalid
            .beliefs
            .get_mut(BeliefId::CityPatronGoddess)
            .unwrap()
            .item_production_modifiers[0];
        modifier.selector = selector;
        modifier.conditions = conditions;
        let error = validate_game(&invalid, &game).unwrap_err();
        assert!(
            error.contains("valid item selector and supported city conditions"),
            "{error}"
        );
    }
    let mut invalid = rules.clone();
    invalid
        .beliefs
        .get_mut(BeliefId::FeedTheWorld)
        .unwrap()
        .item_production_modifiers = vec![stock.clone()];
    assert!(
        validate_game(&invalid, &game)
            .unwrap_err()
            .contains("item production modifiers require a catalog Pantheon")
    );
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
    player.civics.insert(CivicId::StateWorkforce);
    player.policies.insert(PolicyKind::Corvee);
    let c = game.cities.get_mut(city).unwrap();
    c.production = Some(wonder_order(WonderKind::Pyramids, c.plot));
    assert_eq!(query::production_yield(&rules, &game, city, 2_000), 2_632);
}

#[test]
fn two_future_tech_completions_add_separately_quantized_project_production() {
    let (rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    game.cities.get_mut(city).unwrap().production =
        Some(Production::Project(ProjectKind::CampusResearchGrants));
    for expected in [2_093, 2_187] {
        c6_sim::engine::grant_research(
            &rules,
            &mut game,
            actor,
            &ResearchKey::Technology(TechnologyId::FutureTech),
            false,
        )
        .unwrap();
        assert_eq!(
            query::production_yield(&rules, &game, city, 2_000),
            expected
        );
    }
}

#[test]
fn integrated_space_cell_requires_operating_building_families() {
    let (mut rules, mut game, city) = fixture(Ruleset::stock());
    let actor = game.active_player;
    let player = game.players.get_mut(actor).unwrap();
    player.civics.insert(CivicId::SpaceRace);
    player.policies = [PolicyKind::IntegratedSpaceCell].into();
    let replacement = BuildingKind::Armory;
    rules.buildings.insert(
        replacement.into(),
        rules.buildings[BuildingKind::MilitaryAcademy].clone(),
    );
    rules.unique_content.buildings.insert(
        replacement.into(),
        c6_sim::civilization::UniqueBuilding {
            constructible: true,
            civilization: None,
            leader: None,
            replaces: Some(BuildingKind::MilitaryAcademy),
        },
    );
    let space = Production::Project(ProjectKind::LaunchEarthSatellite);
    let other = Production::Project(ProjectKind::CampusResearchGrants);
    let percent = |game: &Game, item: &Production| {
        ordinary_content::production_percent(&rules, game, city, item)
    };
    assert_eq!(percent(&game, &space), 0);
    for (kind, building) in [
        (DistrictKind::Encampment, BuildingKind::MilitaryAcademy),
        (DistrictKind::Harbor, BuildingKind::Seaport),
        (DistrictKind::Encampment, replacement),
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
