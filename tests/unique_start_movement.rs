#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use c6_sim::model::WonderKind;
use c6_sim::{
    Command, MovementPoints as Mp, Simulator,
    air::{Aircraft, Base},
    content::stock_ruleset,
    diplomacy::{Alliance, AllianceKind, Terms, Treaty},
    engine,
    environment::Age,
    ids::{PlayerId, PlotId, UnitId},
    model::{City, Diplomacy, Era, Feature, Improvement, PlayerKind, Terrain, Unit},
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value},
    ordinary_content::{
        PolicyEffect, WonderEffect, turn_start_movement_bonus, unit_movement_bonus,
    },
    query, readiness,
    rules::{Domain, Ruleset, StartMovementBonus, StartMovementCondition, UnitClass},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::Command as Tactical,
    visibility,
};
use std::sync::Arc;

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);

fn fixture() -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.npc.villages.clear();
    game.systems.geography = Default::default();
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.known_cliff_edges.clear();
        p.visible.extend(game.board.ids());
        p.discovered = (*p.visible).clone();
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
    }
    for tile in &mut game.board.plots {
        *tile = Default::default();
    }
    Simulator {
        rules: Arc::new(rules),
        game,
    }
}
fn add(s: &mut Simulator, kind: &str) -> UnitId {
    add_at(s, A, kind, PlotId(0))
}
fn add_at(s: &mut Simulator, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = s.game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: Mp::ZERO,
        movement_start: Some(Mp::ZERO),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn activate(s: &mut Simulator) {
    s.execute(A, Command::EndTurn).unwrap();
    finish_round(s);
}
fn finish_round(s: &mut Simulator) {
    let free_cities = s
        .game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap();
    s.execute(B, Command::EndTurn).unwrap();
    s.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(s.game.active_player, A);
}
fn budget(s: &Simulator, id: UnitId) -> Mp {
    s.game.units.get(id).unwrap().movement
}
fn step(s: &mut Simulator, id: UnitId, to: PlotId) {
    visibility::refresh_visibility(&s.rules, &mut s.game);
    let cmd = Command::MoveUnit { unit: id, to };
    assert!(
        s.player_view()
            .unwrap()
            .move_unit_destinations(id)
            .contains(&to)
    );
    s.execute(A, cmd).unwrap();
}
fn no_step(s: &mut Simulator, id: UnitId, to: PlotId) {
    let cmd = Command::MoveUnit { unit: id, to };
    assert!(
        !s.player_view()
            .unwrap()
            .move_unit_destinations(id)
            .contains(&to)
    );
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(A, cmd).is_err());
    assert_eq!(before, s.snapshot_json().unwrap());
}

#[test]
fn continuous_movement_policies_match_legacy_class_and_exact_unit_selectors() {
    let cases = [
        (
            "exodus_of_the_evangelists",
            vec![(RecipientCondition::UnitClass(UnitClass::Religious), 2)],
            vec![PolicyEffect::MovementClass(UnitClass::Religious, 2)],
            [("missionary", 2), ("guru", 2), ("warrior", 0)],
        ),
        (
            "monumentality",
            vec![
                (RecipientCondition::UnitKind("builder".into()), 2),
                (RecipientCondition::UnitKind("settler".into()), 2),
            ],
            vec![
                PolicyEffect::MovementUnit("builder".into(), 2),
                PolicyEffect::MovementUnit("settler".into(), 2),
            ],
            [("builder", 2), ("settler", 2), ("trader", 0)],
        ),
    ];
    for (policy, conditions, legacy_effects, recipients) in cases {
        let mut s = fixture();
        s.game.world.era = Era::Classical;
        let rules = Arc::make_mut(&mut s.rules);
        configuration_fixture::neutral_government(rules, &mut s.game, A, [0, 0, 0, 1]);
        s.game.players.get_mut(A).unwrap().policies = [policy.into()].into();
        let expected: Vec<_> = conditions
            .into_iter()
            .map(|(condition, amount)| {
                PolicyEffect::UnitMovementModifier(Rule {
                    recipient: RecipientKind::Unit,
                    conditions: vec![RecipientCondition::SameOwner, condition],
                    operations: vec![Operation::Add(Value::Movement(amount))],
                })
            })
            .collect();
        assert_eq!(
            &s.rules.policies[policy].effects[..expected.len()],
            expected
        );

        let units = recipients.map(|(kind, amount)| (add(&mut s, kind), amount));
        for (unit, _) in units {
            assert_eq!(unit_movement_bonus(&s.rules, &s.game, unit), 0);
        }

        let card = Arc::make_mut(&mut s.rules)
            .policies
            .get_mut(policy)
            .unwrap();
        card.eligibility.golden_age = false;
        card.eligibility.dramatic_age_only = false;
        let typed: Ruleset =
            serde_json::from_value(serde_json::to_value(&*s.rules).unwrap()).unwrap();
        let mut legacy = serde_json::to_value(&typed).unwrap();
        legacy["policies"][policy]["effects"] = serde_json::to_value(legacy_effects).unwrap();
        let legacy: Ruleset = serde_json::from_value(legacy).unwrap();
        for (unit, amount) in units {
            assert_eq!(unit_movement_bonus(&typed, &s.game, unit), amount);
            assert_eq!(unit_movement_bonus(&legacy, &s.game, unit), amount);
            assert_eq!(
                query::unit_stats(&typed, &s.game, unit).unwrap().movement,
                query::unit_stats(&legacy, &s.game, unit).unwrap().movement,
            );
        }
    }
}

#[test]
fn great_lighthouse_movement_stacks_with_letters_of_marque_and_follows_current_owner() {
    let mut s = fixture();
    s.game.world.era = Era::Modern;
    s.game.systems.environment.eras.entry(A).or_default().age = Age::Dark;
    let rules = Arc::make_mut(&mut s.rules);
    configuration_fixture::neutral_government(rules, &mut s.game, A, [0, 0, 0, 1]);
    s.game.players.get_mut(A).unwrap().policies = ["letters_of_marque".into()].into();
    let privateer = add(&mut s, "privateer");
    let galley = add(&mut s, "galley");
    let warrior = add(&mut s, "warrior");
    let rival = add_at(&mut s, B, "galley", PlotId(3));
    let port = s.game.cities.insert(City {
        owner: A,
        plot: PlotId(2),
        ..Default::default()
    });
    let bonuses = |rules: &Ruleset, s: &Simulator| {
        [privateer, galley, warrior, rival].map(|unit| unit_movement_bonus(rules, &s.game, unit))
    };
    assert_eq!(bonuses(&s.rules, &s), [2, 0, 0, 0]);
    s.game
        .world
        .wonders
        .insert(WonderKind::GreatLighthouse, port);
    assert_eq!(bonuses(&s.rules, &s), [3, 1, 0, 0]);
    let base = s.rules.units["privateer"].movement;
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, privateer)
            .unwrap()
            .movement,
        Mp::from_whole(base + 3)
    );
    assert_eq!(
        readiness::movement_allowance(&s.rules, &s.game, privateer),
        Mp::from_whole(base + 3)
    );
    assert_eq!(budget(&s, privateer), Mp::ZERO);

    let mut legacy = (*s.rules).clone();
    let wonder = legacy.wonders.get_mut(WonderKind::GreatLighthouse).unwrap();
    let rule_count = wonder.modifier_rules.len();
    wonder.modifier_rules.retain(|rule| {
        rule.recipient != RecipientKind::Unit
            || rule.operations != [Operation::Add(Value::Movement(1))]
    });
    assert_eq!(wonder.modifier_rules.len() + 1, rule_count);
    wonder.effects.push(WonderEffect::NavalMovement(1));
    legacy
        .policies
        .get_mut("letters_of_marque")
        .unwrap()
        .effects = vec![PolicyEffect::MovementClass(UnitClass::NavalRaider, 2)];
    let legacy: Ruleset = serde_json::from_value(serde_json::to_value(legacy).unwrap()).unwrap();
    assert_eq!(bonuses(&legacy, &s), [3, 1, 0, 0]);

    s.game.cities.get_mut(port).unwrap().owner = B;
    assert_eq!(bonuses(&s.rules, &s), [2, 0, 0, 1]);
    assert_eq!(bonuses(&legacy, &s), [2, 0, 0, 1]);
    s.game.systems.environment.eras.get_mut(&A).unwrap().age = Age::Normal;
    assert_eq!(bonuses(&s.rules, &s), [0, 0, 0, 1]);
}

#[test]
fn movement_rules_reject_wrong_values_and_non_unit_conditions() {
    let s = fixture();
    let naval_movement_requirement =
        "additive Movement with an explicit Sea domain and supported recipient conditions";
    let valid = Rule {
        recipient: RecipientKind::Unit,
        conditions: vec![
            RecipientCondition::SameOwner,
            RecipientCondition::UnitDomain(Domain::Sea),
        ],
        operations: vec![Operation::Add(Value::Movement(1))],
    };
    let activation = Rule {
        recipient: RecipientKind::Unit,
        conditions: vec![
            RecipientCondition::SameOwner,
            RecipientCondition::UnitInFriendlyTerritory,
        ],
        operations: vec![Operation::Add(Value::ActivationMovement(1))],
    };
    for rule in [
        Rule {
            operations: vec![Operation::AddPercent(Value::Movement(1))],
            ..valid.clone()
        },
        Rule {
            conditions: vec![
                RecipientCondition::SameOwner,
                RecipientCondition::UnitDomain(Domain::Sea),
                RecipientCondition::WithinRadius(2),
            ],
            ..valid.clone()
        },
        Rule {
            conditions: vec![
                RecipientCondition::SameOwner,
                RecipientCondition::UnitDomain(Domain::Sea),
                RecipientCondition::UnitKind("missing".into()),
            ],
            ..valid.clone()
        },
        Rule {
            operations: vec![Operation::Add(Value::ActivationMovement(1))],
            ..valid.clone()
        },
        Rule {
            operations: vec![Operation::AddPercent(Value::ActivationMovement(1))],
            ..activation.clone()
        },
        Rule {
            operations: vec![Operation::Add(Value::Movement(1))],
            ..activation.clone()
        },
        Rule {
            operations: vec![
                Operation::Add(Value::ActivationMovement(1)),
                Operation::Add(Value::Movement(1)),
            ],
            ..activation.clone()
        },
        Rule {
            operations: vec![Operation::Add(Value::StartMovement(1))],
            ..activation.clone()
        },
        Rule {
            conditions: vec![RecipientCondition::UnitInFriendlyTerritory],
            ..activation.clone()
        },
        Rule {
            conditions: vec![
                RecipientCondition::SameOwner,
                RecipientCondition::UnitInFriendlyTerritory,
                RecipientCondition::UnitInEnemyTerritory,
            ],
            ..activation.clone()
        },
    ] {
        let mut rules = (*s.rules).clone();
        rules.policies.get_mut("letters_of_marque").unwrap().effects =
            vec![PolicyEffect::UnitMovementModifier(rule.clone())];
        let err = c6_sim::validation::validate_game(&rules, &s.game).unwrap_err();
        assert_eq!(err, "invalid policy effect: letters_of_marque");

        let mut rules = (*s.rules).clone();
        rules
            .wonders
            .get_mut(WonderKind::GreatLighthouse)
            .unwrap()
            .modifier_rules = vec![rule];
        let err = c6_sim::validation::validate_game(&rules, &s.game).unwrap_err();
        assert!(err.contains(naval_movement_requirement), "{err}");
    }
    for rule in [
        activation,
        Rule {
            conditions: vec![
                RecipientCondition::SameOwner,
                RecipientCondition::UnitDomain(Domain::Land),
            ],
            ..valid
        },
    ] {
        let mut rules = (*s.rules).clone();
        rules
            .wonders
            .get_mut(WonderKind::GreatLighthouse)
            .unwrap()
            .modifier_rules = vec![rule];
        let err = c6_sim::validation::validate_game(&rules, &s.game).unwrap_err();
        assert!(err.contains(naval_movement_requirement), "{err}");
    }

    let mut rules = (*s.rules).clone();
    rules.policies.get_mut("logistics").unwrap().effects = vec![PolicyEffect::CityModifier(Rule {
        recipient: RecipientKind::City,
        conditions: vec![
            RecipientCondition::SameOwner,
            RecipientCondition::UnitInFriendlyTerritory,
        ],
        operations: vec![Operation::Add(Value::Food(100))],
    })];
    let err = c6_sim::validation::validate_game(&rules, &s.game).unwrap_err();
    assert_eq!(err, "invalid policy effect: logistics");
}

#[test]
fn supply_convoy_covers_its_own_and_adjacent_hexes_without_stacking() {
    let mut s = fixture();
    let convoy = add(&mut s, "supply_convoy");
    let warrior = add(&mut s, "warrior");
    let builder = add_at(&mut s, A, "builder", PlotId(1));
    let airstrip = PlotId(1);
    s.game.board.get_mut(airstrip).unwrap().improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    let fighter = add_at(&mut s, A, "fighter", airstrip);
    s.game.systems.air.aircraft.insert(
        fighter,
        Aircraft {
            base: Base::Airstrip(airstrip),
            patrol: None,
        },
    );
    let fighter_allowance = readiness::movement_allowance(&s.rules, &s.game, fighter);
    let second_convoy = add_at(&mut s, A, "supply_convoy", PlotId(2));
    let foreign = add_at(&mut s, B, "warrior", PlotId(3));
    add_at(&mut s, A, "medic", PlotId(4));
    let distant = add_at(&mut s, A, "warrior", PlotId(5));

    s.execute(A, Command::EndTurn).unwrap();
    assert_eq!(budget(&s, foreign), Mp::from_whole(2));
    finish_round(&mut s);

    assert_eq!(budget(&s, convoy), Mp::from_whole(5));
    assert_eq!(budget(&s, second_convoy), Mp::from_whole(5));
    assert_eq!(budget(&s, warrior), Mp::from_whole(3));
    assert_eq!(budget(&s, builder), Mp::from_whole(3));
    assert_eq!(budget(&s, fighter), fighter_allowance);
    assert_eq!(budget(&s, distant), Mp::from_whole(2));
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, warrior)
            .unwrap()
            .movement,
        Mp::from_whole(2)
    );
}

#[test]
fn supply_convoy_movement_uses_the_largest_installed_or_legacy_bonus() {
    for (legacy, expected) in [(2, 3), (4, 4)] {
        let mut s = fixture();
        let rules = Arc::make_mut(&mut s.rules);
        let convoy = rules.units.get_mut("supply_convoy").unwrap();
        assert_eq!(convoy.adjacent_start_movement_bonus, 0);
        convoy.adjacent_start_movement_bonus = legacy;
        let modifier = convoy.support_modifier.as_mut().unwrap();
        modifier.conditions.reverse();
        assert_eq!(
            modifier.operations,
            [
                Operation::Add(Value::Healing(20)),
                Operation::Add(Value::StartMovement(1)),
            ]
        );
        modifier.operations[1] = Operation::Add(Value::StartMovement(3));
        let medic = rules.units.get_mut("medic").unwrap();
        medic.adjacent_start_movement_bonus = 2;
        *medic = serde_json::from_value(serde_json::to_value(&*medic).unwrap()).unwrap();
        add(&mut s, "supply_convoy");
        add_at(&mut s, A, "medic", PlotId(2));
        let under_both = add_at(&mut s, A, "warrior", PlotId(1));
        let under_legacy = add_at(&mut s, A, "warrior", PlotId(3));
        let mut s = Simulator::new(s.rules, s.game).unwrap();

        activate(&mut s);
        assert_eq!(budget(&s, under_both), Mp::from_whole(2 + expected));
        assert_eq!(budget(&s, under_legacy), Mp::from_whole(4));
    }
}

#[test]
fn supply_convoy_movement_rejects_unsupported_operations_and_conditions() {
    let mut s = fixture();
    let rules = Arc::make_mut(&mut s.rules);
    let valid = rules.units["supply_convoy"]
        .support_modifier
        .clone()
        .unwrap();
    let mut invalid = Vec::new();
    for conditions in [
        vec![RecipientCondition::WithinRadius(1)],
        vec![
            RecipientCondition::SameOwner,
            RecipientCondition::WithinRadius(2),
        ],
        vec![
            RecipientCondition::SameOwner,
            RecipientCondition::WithinRadius(1),
            RecipientCondition::OtherUnit,
        ],
        vec![
            RecipientCondition::SameOwner,
            RecipientCondition::WithinRadius(1),
            RecipientCondition::UnitDomain(Domain::Land),
        ],
    ] {
        invalid.push(Rule {
            conditions,
            ..valid.clone()
        });
    }
    for operations in [
        vec![Operation::AddPercent(Value::StartMovement(1))],
        vec![Operation::Add(Value::StartMovement(0))],
        vec![
            Operation::Add(Value::StartMovement(1)),
            Operation::Add(Value::StartMovement(2)),
        ],
    ] {
        invalid.push(Rule {
            operations,
            ..valid.clone()
        });
    }
    for rule in invalid {
        rules
            .units
            .get_mut("supply_convoy")
            .unwrap()
            .support_modifier = Some(rule);
        let error = Simulator::new(Arc::new(rules.clone()), s.game.clone())
            .err()
            .expect("unsupported start Movement support rule must be rejected");
        assert!(
            error.to_string().contains("unit support modifier"),
            "{error}"
        );
    }
}

#[test]
fn supply_convoy_movement_is_sampled_at_activation_and_survives_source_loss() {
    let mut s = fixture();
    let convoy = add(&mut s, "supply_convoy");
    let early = add_at(&mut s, A, "warrior", PlotId(1));
    let late = add_at(&mut s, A, "warrior", PlotId(4));
    activate(&mut s);
    assert_eq!(budget(&s, early), Mp::from_whole(3));
    assert_eq!(budget(&s, late), Mp::from_whole(2));

    for to in [PlotId(1), PlotId(2), PlotId(3)] {
        step(&mut s, convoy, to);
    }
    assert_eq!(budget(&s, early), Mp::from_whole(3));
    assert_eq!(budget(&s, late), Mp::from_whole(2));

    activate(&mut s);
    assert_eq!(budget(&s, early), Mp::from_whole(2));
    assert_eq!(budget(&s, late), Mp::from_whole(3));
    s.execute(A, Command::DisbandUnit { unit: convoy }).unwrap();
    let saved = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &saved).unwrap();
    assert_eq!(budget(&restored, late), Mp::from_whole(3));
    assert_eq!(
        restored.game.units.get(late).unwrap().movement_start,
        Some(Mp::from_whole(3))
    );
    for to in [PlotId(5), PlotId(6), PlotId(7)] {
        step(&mut restored, late, to);
    }
    no_step(&mut restored, late, PlotId(8));
    activate(&mut restored);
    assert_eq!(budget(&restored, late), Mp::from_whole(2));
}

#[test]
fn embarked_supply_convoy_grants_naval_escort_movement_through_detachment() {
    let mut s = fixture();
    s.game.board.get_mut(PlotId(0)).unwrap().terrain = Terrain::Coast;
    let convoy = add(&mut s, "supply_convoy");
    s.game.units.get_mut(convoy).unwrap().embarked = true;
    let ship = add(&mut s, "ironclad");
    let base_ship = readiness::movement_allowance(&s.rules, &s.game, ship);
    let base_convoy = readiness::movement_allowance(&s.rules, &s.game, convoy);
    let link = Tactical::LinkEscort {
        military: ship,
        civilian: convoy,
    };
    s.execute(A, Command::System(SystemCommand::Tactics(link)))
        .unwrap();

    activate(&mut s);
    assert_eq!(budget(&s, ship), base_ship.with_whole_bonus(1));
    assert_eq!(budget(&s, convoy), base_convoy.with_whole_bonus(1));
    let unlink = Tactical::UnlinkEscort { unit: ship };
    s.execute(A, Command::System(SystemCommand::Tactics(unlink)))
        .unwrap();
    for (id, base) in [(ship, base_ship), (convoy, base_convoy)] {
        let boosted = base.with_whole_bonus(1);
        assert_eq!(budget(&s, id), boosted);
        assert_eq!(s.game.units.get(id).unwrap().movement_start, Some(boosted));
    }
}

#[test]
fn maryannu_four_actual_steps_then_exhaustion_and_snapshot_continuation() {
    let mut s = fixture();
    let id = add(&mut s, "maryannu_chariot_archer");
    assert_eq!(s.rules.units["maryannu_chariot_archer"].movement, 2);
    activate(&mut s);
    assert_eq!(budget(&s, id), Mp::from_whole(4));
    // Leaving open land never retracts the assigned allowance.
    s.game.board.get_mut(PlotId(1)).unwrap().feature = Some(Feature::Floodplains);
    step(&mut s, id, PlotId(1));
    s.game.board.get_mut(PlotId(1)).unwrap().feature = Some(Feature::Woods);
    let json = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    let rng = s.game.rng.clone();
    for to in [PlotId(2), PlotId(3), PlotId(4)] {
        step(&mut s, id, to);
        step(&mut restored, id, to);
    }
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(budget(&s, id), Mp::ZERO);
    no_step(&mut s, id, PlotId(5));
    assert_eq!(s.game.rng, rng);
}

#[test]
fn maryannu_closed_starts_do_not_gain_budget_on_entering_open_land() {
    for (feature, hills) in [
        (Some(Feature::Woods), false),
        (Some(Feature::Rainforest), false),
        (Some(Feature::Marsh), false),
        (None, true),
    ] {
        let mut s = fixture();
        let id = add(&mut s, "maryannu_chariot_archer");
        let tile = s.game.board.get_mut(PlotId(0)).unwrap();
        tile.feature = feature;
        tile.hills = hills;
        activate(&mut s);
        assert_eq!(budget(&s, id), Mp::from_whole(2));
        step(&mut s, id, PlotId(1));
        step(&mut s, id, PlotId(2));
        no_step(&mut s, id, PlotId(3));
    }
}

#[test]
fn berserker_enemy_start_four_steps_and_no_bonus_for_own_neutral_or_peace() {
    for (owner, war, expected) in [
        (Some(B), true, 4),
        (Some(A), true, 2),
        (None, true, 2),
        (Some(B), false, 2),
    ] {
        let mut s = fixture();
        let id = add(&mut s, "berserker");
        s.game.board.get_mut(PlotId(0)).unwrap().owner = owner;
        s.game.diplomacy.relation_mut(A, B).at_war = war;
        s.game.diplomacy.relation_mut(A, B).open_borders = true;
        activate(&mut s);
        assert_eq!(budget(&s, id), Mp::from_whole(expected));
        for i in 1..=expected {
            step(&mut s, id, PlotId(i as u32));
        }
        no_step(&mut s, id, PlotId(expected as u32 + 1));
    }
    let mut s = fixture();
    let id = add(&mut s, "berserker");
    s.game.diplomacy.relation_mut(A, B).at_war = true;
    s.game.board.get_mut(PlotId(1)).unwrap().owner = Some(B);
    activate(&mut s);
    step(&mut s, id, PlotId(1));
    assert_eq!(budget(&s, id), Mp::from_whole(1));
    step(&mut s, id, PlotId(2));
    no_step(&mut s, id, PlotId(3));
}

#[test]
fn installed_capability_removal_custom_units_and_land_feature_contract() {
    let mut s = fixture();
    let id = add(&mut s, "maryannu_chariot_archer");
    let rng = s.game.rng.clone();
    for feature in [
        None,
        Some(Feature::Floodplains),
        Some(Feature::Oasis),
        Some(Feature::Geothermal),
    ] {
        s.game.board.get_mut(PlotId(0)).unwrap().feature = feature;
        assert_eq!(
            readiness::movement_allowance(&s.rules, &s.game, id),
            Mp::from_whole(4)
        );
    }
    // The continuous statistic stays at base movement despite eligible terrain.
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, id).unwrap().movement,
        Mp::from_whole(2)
    );
    Arc::make_mut(&mut s.rules)
        .units
        .get_mut("maryannu_chariot_archer")
        .unwrap()
        .start_movement_bonus = None;
    assert_eq!(
        readiness::movement_allowance(&s.rules, &s.game, id),
        Mp::from_whole(2)
    );
    let mut custom = s.rules.units["warrior"].clone();
    custom.start_movement_bonus = Some(StartMovementBonus {
        condition: StartMovementCondition::OpenTerrain,
        amount: 3,
    });
    Arc::make_mut(&mut s.rules)
        .units
        .insert("custom".into(), custom);
    s.game.units.get_mut(id).unwrap().kind = "custom".into();
    assert_eq!(
        readiness::movement_allowance(&s.rules, &s.game, id),
        Mp::from_whole(5)
    );
    s.game.units.get_mut(id).unwrap().embarked = true;
    assert_eq!(
        readiness::movement_allowance(&s.rules, &s.game, id),
        Mp::from_whole(2)
    );
    s.game.units.get_mut(id).unwrap().embarked = false;
    for terrain in [Terrain::Coast, Terrain::Ocean, Terrain::Mountain] {
        s.game.board.get_mut(PlotId(0)).unwrap().terrain = terrain;
        assert_eq!(
            readiness::movement_allowance(&s.rules, &s.game, id),
            Mp::from_whole(2)
        );
    }
    assert_eq!(s.game.rng, rng);
}

fn slot_territory_policy(s: &mut Simulator, policy: &str) {
    let rules = Arc::make_mut(&mut s.rules);
    configuration_fixture::neutral_government(rules, &mut s.game, A, [1, 0, 0, 1]);
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .civics
        .insert(rules.policies[policy].requirements.civic.clone().unwrap());
    configuration_fixture::select(s, A, &[policy]);
}

#[test]
fn logistics_uses_active_alliances_and_current_suzerainty() {
    let rules = Arc::new(stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = Simulator::new(rules, game).unwrap();
    slot_territory_policy(&mut s, "logistics");
    let city_state = s
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::CityState)
        .unwrap()
        .0;
    let unit = add(&mut s, "builder");
    let base = Mp::from_whole(s.rules.units["builder"].movement);
    let mut legacy = (*s.rules).clone();
    legacy.policies.get_mut("logistics").unwrap().effects = vec![PolicyEffect::MovementFriendly(1)];
    let check_bonus = |s: &Simulator, bonus| {
        assert_eq!(
            readiness::movement_allowance(&s.rules, &s.game, unit),
            base.with_whole_bonus(bonus)
        );
        assert_eq!(readiness::movement_allowance(&legacy, &s.game, unit), base);
    };

    s.game.board.get_mut(PlotId(0)).unwrap().owner = Some(B);
    s.game.diplomacy.relation_mut(A, B).friendship = true;
    check_bonus(&s, 0);
    s.game.systems.diplomacy.treaties.push(Treaty {
        agreement: 0,
        from: B,
        to: A,
        terms: Terms {
            open_borders: true,
            ..Default::default()
        },
        until: s.game.turn + 30,
    });
    assert!(c6_sim::systems::has_open_borders(&s.rules, &s.game, B, A));
    check_bonus(&s, 0);
    let alliance_key = Diplomacy::key(A, B);
    s.game.systems.diplomacy.alliances.insert(
        alliance_key,
        Alliance {
            a: A,
            b: B,
            kind: AllianceKind::Economic,
            experience: 24_000,
            until: s.game.turn + 30,
            boost_elapsed: 0,
        },
    );
    check_bonus(&s, 1);

    s.game.diplomacy.relation_mut(A, B).at_war = true;
    check_bonus(&s, 0);
    s.game.diplomacy.relation_mut(A, B).at_war = false;

    s.game.board.get_mut(PlotId(0)).unwrap().owner = Some(city_state);
    s.game
        .players
        .get_mut(B)
        .unwrap()
        .envoys
        .insert(city_state, 3);
    assert!(c6_sim::diplomacy::alliance_shared_suzerain(
        &s.game, A, city_state
    ));
    check_bonus(&s, 0);
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .envoys
        .insert(city_state, 4);
    check_bonus(&s, 1);
    s.game
        .players
        .get_mut(B)
        .unwrap()
        .envoys
        .insert(city_state, 4);
    check_bonus(&s, 0);

    s.game.board.get_mut(PlotId(0)).unwrap().owner = Some(B);
    s.game
        .systems
        .diplomacy
        .alliances
        .get_mut(&alliance_key)
        .unwrap()
        .until = s.game.turn;
    check_bonus(&s, 0);
}

#[test]
fn territory_policies_sample_readiness_and_read_legacy_effects() {
    for (policy, condition, legacy_effect, eligible_owner) in [
        (
            "logistics",
            RecipientCondition::UnitInFriendlyTerritory,
            PolicyEffect::MovementFriendly(1),
            A,
        ),
        (
            "future_victory_domination",
            RecipientCondition::UnitInEnemyTerritory,
            PolicyEffect::MovementEnemy(1),
            B,
        ),
    ] {
        let mut s = fixture();
        slot_territory_policy(&mut s, policy);
        let expected = PolicyEffect::UnitMovementModifier(Rule {
            recipient: RecipientKind::Unit,
            conditions: vec![RecipientCondition::SameOwner, condition],
            operations: vec![Operation::Add(Value::ActivationMovement(1))],
        });
        assert_eq!(s.rules.policies[policy].effects[0], expected);

        let typed: Ruleset =
            serde_json::from_value(serde_json::to_value(&*s.rules).unwrap()).unwrap();
        let typed = Arc::new(typed);
        s.rules = typed.clone();
        let mut legacy = serde_json::to_value(&*typed).unwrap();
        legacy["policies"][policy]["effects"][0] = serde_json::to_value(legacy_effect).unwrap();
        let legacy: Ruleset = serde_json::from_value(legacy).unwrap();
        let unit = add(&mut s, "builder");
        let base = Mp::from_whole(s.rules.units["builder"].movement);
        for (owner, at_war, same_team, typed_bonus, legacy_bonus) in [
            (None, false, false, 0, 0),
            (
                Some(A),
                false,
                false,
                i32::from(eligible_owner == A),
                i32::from(eligible_owner == A),
            ),
            (Some(B), false, false, i32::from(eligible_owner == B), 0),
            (Some(B), false, true, i32::from(eligible_owner == B), 0),
            (
                Some(B),
                true,
                false,
                i32::from(eligible_owner == B),
                i32::from(eligible_owner == B),
            ),
        ] {
            s.game.board.get_mut(PlotId(0)).unwrap().owner = owner;
            s.game.diplomacy.relation_mut(A, B).at_war = at_war;
            for player in [A, B] {
                s.game.players.get_mut(player).unwrap().team = same_team.then_some(1);
            }
            for (rules, bonus) in [(&*typed, typed_bonus), (&legacy, legacy_bonus)] {
                assert_eq!(turn_start_movement_bonus(rules, &s.game, unit), bonus);
                assert_eq!(
                    readiness::movement_allowance(rules, &s.game, unit),
                    base.with_whole_bonus(bonus)
                );
                assert_eq!(unit_movement_bonus(rules, &s.game, unit), 0);
                assert_eq!(
                    query::unit_stats(rules, &s.game, unit).unwrap().movement,
                    base
                );
            }
        }

        s.game.board.get_mut(PlotId(0)).unwrap().owner = None;
        s.game.board.get_mut(PlotId(1)).unwrap().owner = Some(eligible_owner);
        activate(&mut s);
        assert_eq!(budget(&s, unit), base);
        step(&mut s, unit, PlotId(1));
        assert_eq!(budget(&s, unit), base.spend(Mp::ONE));
        assert_eq!(s.game.units.get(unit).unwrap().movement_start, Some(base));

        activate(&mut s);
        let boosted = base.with_whole_bonus(1);
        assert_eq!(budget(&s, unit), boosted);
        step(&mut s, unit, PlotId(2));
        let saved = s.snapshot_json().unwrap();
        let mut restored = Simulator::from_snapshot_json(typed, &saved).unwrap();
        assert_eq!(budget(&restored, unit), base);
        assert_eq!(
            restored.game.units.get(unit).unwrap().movement_start,
            Some(boosted)
        );
        activate(&mut restored);
        assert_eq!(budget(&restored, unit), base);
    }
}

#[test]
fn conditional_readiness_stacks_with_friendly_and_enemy_policy_bonuses() {
    for (kind, policy, owner, expected) in [
        ("maryannu_chariot_archer", "logistics", A, 5),
        ("berserker", "future_victory_domination", B, 5),
    ] {
        let mut s = fixture();
        let id = add(&mut s, kind);
        slot_territory_policy(&mut s, policy);
        s.game.board.get_mut(PlotId(0)).unwrap().owner = Some(owner);
        s.game.diplomacy.relation_mut(A, B).at_war = true;
        activate(&mut s);
        assert_eq!(budget(&s, id), Mp::from_whole(expected));
    }
}

#[test]
fn escorts_limit_readiness_and_mobility_provider_lends_conditional_budget() {
    for mobility in [false, true] {
        let mut s = fixture();
        Arc::make_mut(&mut s.rules)
            .units
            .get_mut("maryannu_chariot_archer")
            .unwrap()
            .escort_mobility = mobility;
        let id = add(&mut s, "maryannu_chariot_archer");
        let peer = add(&mut s, "builder");
        s.execute(
            A,
            Command::System(SystemCommand::Tactics(Tactical::LinkEscort {
                military: id,
                civilian: peer,
            })),
        )
        .unwrap();
        activate(&mut s);
        let expected = if mobility { 4 } else { 2 };
        assert_eq!(budget(&s, id), Mp::from_whole(4));
        assert_eq!(budget(&s, peer), Mp::from_whole(2));
        for i in 1..=expected {
            step(&mut s, id, PlotId(i as u32));
        }
        assert_eq!(budget(&s, peer), Mp::ZERO);
        assert_eq!(
            s.game.units.get(peer).unwrap().plot,
            PlotId(expected as u32)
        );
        no_step(&mut s, id, PlotId(expected as u32 + 1));
        let unlink = Tactical::UnlinkEscort { unit: peer };
        s.execute(A, Command::System(SystemCommand::Tactics(unlink)))
            .unwrap();
        assert_eq!(budget(&s, id), Mp::from_whole(4 - expected));
        assert_eq!(budget(&s, peer), Mp::ZERO);
        if !mobility {
            step(&mut s, id, PlotId(expected as u32 + 1));
        }
    }
}

#[test]
fn ownership_transfer_exhausts_without_fresh_bonus_and_next_activation_reevaluates() {
    let mut s = fixture();
    let id = add(&mut s, "berserker");
    add_at(&mut s, A, "settler", PlotId(12));
    activate(&mut s);
    s.game.board.get_mut(PlotId(0)).unwrap().owner = Some(A);
    s.game.diplomacy.relation_mut(A, B).at_war = true;
    engine::transfer_unit(&s.rules, &mut s.game, id, B).unwrap();
    assert_eq!(budget(&s, id), Mp::ZERO);
    s.execute(A, Command::EndTurn).unwrap();
    assert_eq!(budget(&s, id), Mp::from_whole(4));
}

#[test]
fn fresh_production_and_purchase_record_the_same_initial_movement_allowance() {
    use c6_sim::{engine::Currency, model::Production, production};
    for purchase in [false, true] {
        let mut s = fixture();
        let settler = add(&mut s, "settler");
        let unit = s.game.units.get_mut(settler).unwrap();
        unit.movement = Mp::from_whole(2);
        unit.movement_start = Some(Mp::from_whole(2));
        s.execute(
            A,
            Command::FoundCity {
                settler,
                name: "Readiness".into(),
            },
        )
        .unwrap();
        let city = s.game.players.get(A).unwrap().cities[0];
        add_at(&mut s, A, "supply_convoy", PlotId(1));
        let p = s.game.players.get_mut(A).unwrap();
        p.civilization = "egypt".into();
        p.leader = "cleopatra".into();
        p.technologies.insert("wheel".into());
        p.gold.set_cents(1_000_000);
        p.civics.insert("mercantilism".into());
        p.policies.insert("logistics".into());
        configuration_fixture::repair(&mut s, A);
        let item = Production::Unit("maryannu_chariot_archer".into());
        if purchase {
            s.execute(
                A,
                Command::Purchase {
                    city,
                    item,
                    currency: Currency::Gold,
                },
            )
            .unwrap();
        } else {
            let cost = query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
            production::select(&s.rules, &mut s.game, city, item).unwrap();
            production::add(&s.rules, &mut s.game, city, cost).unwrap();
            assert!(engine::complete_city_production(
                &s.rules,
                &mut s.game,
                city,
                &mut Vec::new()
            ));
        }
        let id = s
            .game
            .players
            .get(A)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|id| s.game.units.get(*id).unwrap().kind == "maryannu_chariot_archer")
            .unwrap();
        let initial_movement = if purchase {
            Mp::ZERO
        } else {
            Mp::from_whole(5)
        };
        assert_eq!(budget(&s, id), initial_movement);
        assert_eq!(
            s.game.units.get(id).unwrap().movement_start,
            Some(Mp::from_whole(5))
        );
        s.execute(
            A,
            Command::SetProduction {
                city,
                production: Production::Building("monument".into()),
            },
        )
        .unwrap();
        activate(&mut s);
        assert_eq!(budget(&s, id), Mp::from_whole(6));
    }
}

#[test]
fn upgrading_exhausts_current_orders_and_does_not_carry_the_old_capability() {
    let mut s = fixture();
    let id = add(&mut s, "maryannu_chariot_archer");
    // The reserve keeps the unfounded player alive through the upgrade.
    let reserve = s.game.board.ids().last().unwrap();
    add_at(&mut s, A, "warrior", reserve);
    activate(&mut s);
    s.game.board.get_mut(PlotId(0)).unwrap().owner = Some(A);
    let p = s.game.players.get_mut(A).unwrap();
    p.gold.set_cents(1_000_000);
    p.technologies.insert("stirrups".into());
    p.resources.insert("iron".into(), 1000);
    let id = upgrade_replacement::upgrade(&mut s, A, id);
    assert_eq!(s.game.units.get(id).unwrap().kind, "knight");
    assert_eq!(budget(&s, id), Mp::ZERO);
    no_step(&mut s, id, PlotId(1));
    activate(&mut s);
    // Preserve this simulator's installed upgrade chain, including its current
    // approximate Maryannu-to-Knight inheritance.
    assert!(s.rules.units["knight"].start_movement_bonus.is_none());
    assert_eq!(budget(&s, id), Mp::from_whole(4));
}

#[test]
fn rules_admission_rejects_malformed_start_movement_capabilities() {
    use c6_sim::rules::Domain;
    for (domain, amount) in [
        (Domain::Land, 0),
        (Domain::Land, -2),
        (Domain::Land, i32::MAX),
        (Domain::Sea, 2),
        (Domain::Air, 2),
    ] {
        let mut s = fixture();
        let definition = Arc::make_mut(&mut s.rules)
            .units
            .get_mut("warrior")
            .unwrap();
        definition.domain = domain;
        definition.start_movement_bonus = Some(StartMovementBonus {
            condition: StartMovementCondition::OpenTerrain,
            amount,
        });
        let error = Simulator::new(s.rules, s.game).err().unwrap().to_string();
        assert!(
            error.contains("invalid unit start movement bonus: warrior"),
            "{error}"
        );
    }
}
