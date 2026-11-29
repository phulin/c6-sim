use c6_sim::model::GovernmentKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::UnitKind;
use c6_sim::research::membership::CivicId;
use c6_sim::{
    GameConfig,
    engine::AttackTarget,
    environment::Age,
    ids::{DistrictId, PlayerId, PlotId, ReligionId, UnitId},
    model::{City, Era, Game, PlayerKind, Unit},
    modifier::{
        CombatPolicyModifier, CombatRecipientCondition, combat_policy_modifiers,
        recipient::{Adjustment, Modifier, UnitCombatCondition, UnitModifier},
    },
    rules::Ruleset,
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

fn unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    game.units.insert(Unit {
        owner,
        kind,
        plot,
        ..Default::default()
    })
}

fn slot(game: &mut Game, cards: &[PolicyKind], era: Era) {
    game.world.era = era;
    game.systems.environment.eras.entry(OWNER).or_default().age = Age::Dark;
    let player = game.players.get_mut(OWNER).unwrap();
    player.government = Some(GovernmentKind::Democracy);
    player.civics.extend([
        CivicId::CodeOfLaws,
        CivicId::Democracy,
        CivicId::ReformedChurch,
        CivicId::SmartPowerDoctrine,
    ]);
    player.policies = cards.iter().copied().collect();
    game.systems.ordinary_content.legacy_cards.insert(
        OWNER,
        [PolicyKind::GovFascism, PolicyKind::GovOligarchy].into(),
    );
}

#[test]
fn stock_combat_policy_conditions_match_the_encounter() {
    use AttackMethod::*;
    let stock = Ruleset::stock();
    let mut rules = stock.clone();
    // Relax the optional game mode requirement to exercise both signed effects.
    rules
        .policies
        .get_mut(PolicyKind::SoftTargets)
        .unwrap()
        .eligibility
        .dramatic_age_only = false;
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
    let warrior = unit(&mut game, OWNER, UnitKind::Warrior, far);
    let archer = unit(&mut game, OWNER, UnitKind::Archer, far);
    let recon = unit(&mut game, OWNER, UnitKind::Skirmisher, far);
    let monk = unit(&mut game, OWNER, UnitKind::WarriorMonk, far);
    let rival = unit(&mut game, RIVAL, UnitKind::Warrior, battle);
    let robot = unit(&mut game, RIVAL, UnitKind::GiantDeathRobot, battle);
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
    };

    slot(&mut game, &[PolicyKind::TwilightValor], Era::Classical);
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

    slot(&mut game, &[PolicyKind::GovOligarchy], Era::Classical);
    check(&game, warrior, ctx, 4);
    check(&game, archer, ctx, 0);

    slot(
        &mut game,
        &[PolicyKind::FinestHour, PolicyKind::FutureCounterDomination],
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

    slot(&mut game, &[PolicyKind::CyberWarfare], Era::Information);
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

    slot(&mut game, &[PolicyKind::Discipline], Era::Classical);
    check(&game, warrior, ctx, 0);
    game.players.get_mut(RIVAL).unwrap().kind = PlayerKind::Barbarian;
    check(&game, warrior, ctx, 5);
    check(&game, warrior, city_combat, 5);
    game.players.get_mut(RIVAL).unwrap().kind = PlayerKind::Major;

    slot(&mut game, &[PolicyKind::WarsOfReligion], Era::Renaissance);
    game.players.get_mut(OWNER).unwrap().religion = Some(ReligionId(0));
    check(&game, warrior, ctx, 0);
    game.players.get_mut(RIVAL).unwrap().religion = Some(ReligionId(0));
    check(&game, warrior, ctx, 0);
    game.players.get_mut(RIVAL).unwrap().religion = Some(ReligionId(1));
    check(&game, warrior, ctx, 4);
    check(&game, warrior, city_combat, 4);

    slot(
        &mut game,
        &[
            PolicyKind::GovFascism,
            PolicyKind::SoftTargets,
            PolicyKind::WarsOfReligion,
        ],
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
                policy: PolicyKind::GovFascism,
                owner: OWNER,
                effect_index: 0,
                strength: 5
            },
            CombatPolicyModifier {
                policy: PolicyKind::SoftTargets,
                owner: OWNER,
                effect_index: 1,
                strength: -3
            },
            CombatPolicyModifier {
                policy: PolicyKind::WarsOfReligion,
                owner: OWNER,
                effect_index: 0,
                strength: 4
            },
        ]
    );

    slot(
        &mut game,
        &[PolicyKind::MilitaryIndustrialComplex],
        Era::Information,
    );
    check(&game, warrior, ctx, 0);
    slot(&mut game, &[PolicyKind::Inquisition], Era::Classical);
    check(&game, warrior, ctx, 0);
}

#[test]
fn combat_policy_definitions_validate_and_round_trip() {
    let rules = Ruleset::stock();
    let game = fixture(&rules);
    let serialized = serde_json::to_string(&rules).unwrap();
    let admitted: Ruleset = serde_json::from_str(&serialized).unwrap();
    validate_game(&admitted, &game).unwrap();
    for key in [
        PolicyKind::GovOligarchy,
        PolicyKind::SoftTargets,
        PolicyKind::TwilightValor,
        PolicyKind::Inquisition,
    ] {
        assert_eq!(
            admitted.policies[key].modifiers,
            rules.policies[key].modifiers
        );
    }

    let combat = |condition| {
        Modifier::Unit(UnitModifier::CombatStrength(Adjustment {
            conditions: vec![UnitCombatCondition::Encounter(condition)],
            value: 5,
        }))
    };
    let mut custom = rules.clone();
    custom
        .policies
        .get_mut(PolicyKind::Discipline)
        .unwrap()
        .modifiers = vec![combat(CombatRecipientCondition::ExcludesUnit(
        UnitKind::GreatScientist,
    ))];
    validate_game(&custom, &game).unwrap();

    assert!(serde_json::from_str::<CombatRecipientCondition>(r#"{"ExcludesUnit":""}"#).is_err());

    custom
        .policies
        .get_mut(PolicyKind::Discipline)
        .unwrap()
        .modifiers = vec![combat(CombatRecipientCondition::UnitClasses(vec![]))];
    let error = validate_game(&custom, &game).unwrap_err();
    assert!(
        error.contains("invalid or unsupported recipient modifier"),
        "{error}"
    );
}
