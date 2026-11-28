use c6_sim::model::GovernmentKind;
use c6_sim::{
    GameConfig,
    engine::AttackTarget,
    environment::Age,
    ids::{DistrictId, PlayerId, PlotId, ReligionId, UnitId},
    model::{City, Era, Game, PlayerKind, Unit},
    modifier::{
        CombatModifier, CombatPolicyModifier, CombatRecipientCondition, Operation, Value,
        combat_policy_modifiers,
    },
    ordinary_content::{CombatCondition, PolicyEffect},
    rules::{Ruleset, UnitClass},
    setup::new_game,
    tactics::{AttackMethod, CombatContext, policy_combat_modifier},
    validation::validate_game,
};

const OWNER: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);

fn fixture(rules: &Ruleset) -> Game {
    new_game(
        rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap()
}

fn unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        ..Default::default()
    })
}

fn legacy_rules(rules: &Ruleset) -> Ruleset {
    use CombatCondition::*;
    use PolicyEffect::{ClassCombat, Combat};
    let mut legacy = rules.clone();
    for (key, index, effect) in [
        (
            "cyber_warfare",
            0,
            Combat(EnemyEraAtLeast(Era::Information), 10),
        ),
        ("discipline", 0, Combat(Barbarians, 5)),
        ("finest_hour", 0, Combat(HomeOrAdjacent, 5)),
        ("future_counter_domination", 0, Combat(FriendlyTerritory, 7)),
        ("gov_fascism", 0, Combat(All, 5)),
        (
            "gov_oligarchy",
            0,
            ClassCombat(
                vec![
                    UnitClass::Melee,
                    UnitClass::AntiCavalry,
                    UnitClass::NavalMelee,
                ],
                4,
            ),
        ),
        ("military_industrial_complex", 1, Combat(All, 5)),
        ("soft_targets", 0, Combat(Cities, 10)),
        ("soft_targets", 1, Combat(Units, -3)),
        ("wars_of_religion", 0, Combat(OtherReligion, 4)),
        ("twilight_valor", 0, Combat(MeleeAttack, 5)),
    ] {
        let effects = &mut legacy.policies.get_mut(key).unwrap().effects;
        assert!(matches!(effects[index], PolicyEffect::CombatModifier(_)));
        effects[index] = effect;
    }
    legacy
}

fn slot(game: &mut Game, cards: &[&str], era: Era) {
    game.world.era = era;
    game.systems.environment.eras.entry(OWNER).or_default().age = Age::Dark;
    let player = game.players.get_mut(OWNER).unwrap();
    player.government = Some(GovernmentKind::Democracy);
    player.civics.extend([
        "code_of_laws".into(),
        "democracy".into(),
        "reformed_church".into(),
        "smart_power_doctrine".into(),
    ]);
    player.policies = cards.iter().map(|key| (*key).into()).collect();
    game.systems
        .ordinary_content
        .legacy_cards
        .insert(OWNER, ["gov_fascism".into(), "gov_oligarchy".into()].into());
}

#[test]
fn stock_combat_policy_conditions_match_legacy_encounters() {
    use AttackMethod::*;
    let stock = Ruleset::stock();
    let mut rules = stock.clone();
    // Relax the optional game mode requirement to exercise both signed effects.
    rules
        .policies
        .get_mut("soft_targets")
        .unwrap()
        .eligibility
        .dramatic_age_only = false;
    let legacy = legacy_rules(&rules);
    let mut game = fixture(&rules);
    let battle = game.board.ids().next().unwrap();
    let adjacent = game.board.neighbors(battle)[0];
    let far = game
        .board
        .ids()
        .find(|plot| game.board.distance(battle, *plot) == Some(2))
        .unwrap();
    for tile in &mut game.board.plots {
        tile.owner = None;
    }
    game.board.get_mut(battle).unwrap().owner = Some(OWNER);
    let warrior = unit(&mut game, OWNER, "warrior", far);
    let archer = unit(&mut game, OWNER, "archer", far);
    let recon = unit(&mut game, OWNER, "skirmisher", far);
    let monk = unit(&mut game, OWNER, "warrior_monk", far);
    let rival = unit(&mut game, RIVAL, "warrior", battle);
    let robot = unit(&mut game, RIVAL, "giant_death_robot", battle);
    let city = game.cities.insert(City {
        owner: RIVAL,
        plot: battle,
        ..Default::default()
    });
    let ctx = CombatContext {
        attacking: true,
        method: Melee,
        opponent: Some(AttackTarget::Unit(rival)),
        from: far,
        to: battle,
    };
    let check = |game: &Game, unit, context: CombatContext, expected| {
        assert_eq!(
            policy_combat_modifier(&rules, game, unit, &context),
            expected
        );
        assert_eq!(
            combat_policy_modifiers(&rules, game, unit, &context).collect::<Vec<_>>(),
            combat_policy_modifiers(&legacy, game, unit, &context).collect::<Vec<_>>()
        );
    };

    slot(&mut game, &["twilight_valor"], Era::Classical);
    check(&game, warrior, ctx, 5);
    check(&game, monk, ctx, 0);
    check(
        &game,
        warrior,
        CombatContext {
            attacking: false,
            ..ctx
        },
        0,
    );
    check(
        &game,
        recon,
        CombatContext {
            method: Ranged,
            ..ctx
        },
        5,
    );
    check(
        &game,
        archer,
        CombatContext {
            method: Ranged,
            ..ctx
        },
        0,
    );
    check(
        &game,
        recon,
        CombatContext {
            method: AirRanged,
            ..ctx
        },
        0,
    );

    slot(&mut game, &["gov_oligarchy"], Era::Classical);
    check(&game, warrior, ctx, 4);
    check(&game, archer, ctx, 0);

    slot(
        &mut game,
        &["finest_hour", "future_counter_domination"],
        Era::Information,
    );
    check(&game, warrior, ctx, 12);
    check(
        &game,
        warrior,
        CombatContext {
            to: adjacent,
            ..ctx
        },
        5,
    );
    check(&game, warrior, CombatContext { to: far, ..ctx }, 0);

    slot(&mut game, &["cyber_warfare"], Era::Information);
    check(&game, warrior, ctx, 0);
    check(
        &game,
        warrior,
        CombatContext {
            opponent: Some(AttackTarget::Unit(robot)),
            ..ctx
        },
        10,
    );
    let city_combat = CombatContext {
        opponent: Some(AttackTarget::City(city)),
        ..ctx
    };
    check(&game, warrior, city_combat, 0);

    slot(&mut game, &["discipline"], Era::Classical);
    check(&game, warrior, ctx, 0);
    game.players.get_mut(RIVAL).unwrap().kind = PlayerKind::Barbarian;
    check(&game, warrior, ctx, 5);
    check(&game, warrior, city_combat, 5);
    game.players.get_mut(RIVAL).unwrap().kind = PlayerKind::Major;

    slot(&mut game, &["wars_of_religion"], Era::Renaissance);
    game.players.get_mut(OWNER).unwrap().religion = Some(ReligionId(0));
    check(&game, warrior, ctx, 0);
    game.players.get_mut(RIVAL).unwrap().religion = Some(ReligionId(0));
    check(&game, warrior, ctx, 0);
    game.players.get_mut(RIVAL).unwrap().religion = Some(ReligionId(1));
    check(&game, warrior, ctx, 4);
    check(&game, warrior, city_combat, 4);

    slot(
        &mut game,
        &["gov_fascism", "soft_targets", "wars_of_religion"],
        Era::Industrial,
    );
    assert_eq!(policy_combat_modifier(&stock, &game, warrior, &ctx), 9);
    assert_eq!(
        policy_combat_modifier(&stock, &game, warrior, &city_combat),
        9
    );
    check(&game, warrior, ctx, 6);
    check(&game, warrior, city_combat, 19);
    let district_combat = CombatContext {
        opponent: Some(AttackTarget::District(DistrictId(0))),
        ..ctx
    };
    check(&game, warrior, district_combat, 5);
    assert_eq!(
        combat_policy_modifiers(&rules, &game, warrior, &ctx).collect::<Vec<_>>(),
        [
            CombatPolicyModifier {
                policy: "gov_fascism",
                owner: OWNER,
                effect_index: 0,
                strength: 5
            },
            CombatPolicyModifier {
                policy: "soft_targets",
                owner: OWNER,
                effect_index: 1,
                strength: -3
            },
            CombatPolicyModifier {
                policy: "wars_of_religion",
                owner: OWNER,
                effect_index: 0,
                strength: 4
            },
        ]
    );

    slot(
        &mut game,
        &["military_industrial_complex"],
        Era::Information,
    );
    check(&game, warrior, ctx, 0);
    slot(&mut game, &["inquisition"], Era::Classical);
    check(&game, warrior, ctx, 0);
}

#[test]
fn combat_policy_definitions_validate_and_round_trip() {
    let rules = Ruleset::stock();
    let game = fixture(&rules);
    let legacy = legacy_rules(&rules);
    for rules in [&rules, &legacy] {
        let serialized = serde_json::to_string(rules).unwrap();
        let admitted: Ruleset = serde_json::from_str(&serialized).unwrap();
        validate_game(&admitted, &game).unwrap();
        for key in [
            "gov_oligarchy",
            "soft_targets",
            "twilight_valor",
            "inquisition",
        ] {
            assert_eq!(admitted.policies[key].effects, rules.policies[key].effects);
        }
    }
    assert_eq!(
        serde_json::from_str::<PolicyEffect>(r#"{"ClassCombat":[["Melee"],4]}"#).unwrap(),
        PolicyEffect::ClassCombat(vec![UnitClass::Melee], 4)
    );
    assert_eq!(
        serde_json::from_str::<PolicyEffect>(r#"{"Combat":["Units",-3]}"#).unwrap(),
        PolicyEffect::Combat(CombatCondition::Units, -3)
    );

    let mut custom = rules.clone();
    custom.policies.get_mut("discipline").unwrap().effects =
        vec![PolicyEffect::CombatModifier(CombatModifier {
            conditions: vec![CombatRecipientCondition::ExcludesUnit("absent_unit".into())],
            operation: Operation::Add(Value::CombatStrength(5)),
        })];
    validate_game(&custom, &game).unwrap();

    for (conditions, operation) in [
        (vec![], Operation::AddPercent(Value::CombatStrength(5))),
        (vec![], Operation::Add(Value::ReligiousStrength(5))),
        (
            vec![CombatRecipientCondition::UnitClasses(vec![])],
            Operation::Add(Value::CombatStrength(5)),
        ),
        (
            vec![CombatRecipientCondition::ExcludesUnit(String::new())],
            Operation::Add(Value::CombatStrength(5)),
        ),
    ] {
        let mut rules = rules.clone();
        rules.policies.get_mut("discipline").unwrap().effects =
            vec![PolicyEffect::CombatModifier(CombatModifier {
                conditions,
                operation,
            })];
        assert_eq!(
            validate_game(&rules, &game),
            Err("invalid policy effect: discipline".into())
        );
    }
}
