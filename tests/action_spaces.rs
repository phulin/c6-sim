use c6_sim::{action_space::*, engine::Command, ids::*, rng::Rng, rules::PolicySlot};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn six_card_loadouts_are_lazy_complete_subsets() {
    let cards = (0..120)
        .map(|i| PolicyOption {
            key: format!("card_{i:03}"),
            slot: match i % 3 {
                0 => PolicySlot::Military,
                1 => PolicySlot::Economic,
                _ => PolicySlot::Diplomatic,
            },
        })
        .collect();
    let options = PolicyLoadoutOptions {
        slots: [2, 2, 1, 1],
        cards,
        current: BTreeSet::new(),
    };
    assert!(
        options.contains(
            &[
                "card_000", "card_003", "card_001", "card_004", "card_002", "card_005"
            ]
            .map(str::to_owned)
        )
    );
    assert!(
        !options.contains(&["card_000", "card_003", "card_006", "card_009"].map(str::to_owned))
    );
    assert!(!options.contains(&["card_000", "card_000"].map(str::to_owned)));
    let mut rng = Rng::new(19);
    let mut six = false;
    for _ in 0..1000 {
        let choice = options.sample(&mut rng).unwrap();
        assert!(options.contains(&choice));
        six |= choice.len() == 6;
    }
    assert!(six);
    // Storage follows card count, not choose(120,6).
    assert!(serde_json::to_vec(&options).unwrap().len() < 10_000);
}
#[test]
fn ballot_all_sides_targets_and_affordable_vote_counts() {
    use c6_sim::congress::{Command as C, Side, Target};
    let options = BallotOptions {
        agenda: 3,
        targets: vec![Target::Player(PlayerId(7)), Target::Player(PlayerId(8))],
        votes: Quantity { min: 1, max: 101 },
        favor: 50_500,
        abstain: true,
    };
    assert!(options.contains(&C::Vote {
        agenda: 3,
        side: Side::B,
        target: Target::Player(PlayerId(8)),
        votes: 101
    }));
    assert!(!options.contains(&C::Vote {
        agenda: 3,
        side: Side::A,
        target: Target::Player(PlayerId(8)),
        votes: 102
    }));
    let mut rng = Rng::new(7);
    let mut large = false;
    for _ in 0..1000 {
        let c = options.sample(&mut rng).unwrap();
        assert!(options.contains(&c));
        if let C::Vote { votes, .. } = c {
            large |= votes > 75;
        }
    }
    assert!(large);
}
fn terms(max: i32) -> TermsOptions {
    TermsOptions {
        gold: Amount {
            maximum: Knowledge::Known(max),
        },
        gold_per_turn: Amount {
            maximum: Knowledge::Known(0),
        },
        diplomatic_favor: Amount {
            maximum: Knowledge::Known(max),
        },
        resources: BTreeMap::from([(
            "iron".into(),
            Amount {
                maximum: Knowledge::Known(800),
            },
        )]),
        luxuries: BTreeMap::new(),
        cities: vec![],
        great_works: vec![],
        prisoners: vec![],
        joint_wars: vec![],
        delegation: false,
        embassy: false,
        open_borders: false,
        friendship: false,
        alliances: vec![],
        peace: false,
    }
}
#[test]
fn negotiations_allow_large_amounts_and_both_sides() {
    use c6_sim::diplomacy::{Command as D, Terms};
    let options = DealOptions {
        target: PlayerId(2),
        give: terms(2_000_000),
        receive: terms(3_000_000),
        duration: Quantity { min: 10, max: 30 },
    };
    let c = D::Propose {
        target: PlayerId(2),
        give: Terms {
            gold: 1_234_567,
            diplomatic_favor: 211,
            resources: BTreeMap::from([("iron".into(), 311)]),
            ..Terms::default()
        },
        receive: Terms {
            gold: 2_345_678,
            ..Terms::default()
        },
        duration: 27,
    };
    assert!(options.contains(&c));
    let mut rng = Rng::new(123);
    for _ in 0..100 {
        let c = options.sample(&mut rng).unwrap();
        assert!(options.contains(&c));
    }
    assert!(serde_json::to_vec(&options).unwrap().len() < 4000);
    assert!(
        Amount {
            maximum: Knowledge::Unknown
        }
        .contains(1_000_000)
    );
}
#[test]
fn custom_names_and_conditional_orders_are_members_not_literal_samples() {
    let names = ActionFamily::FoundCity(FoundCityOptions {
        settler: UnitId(1),
        name: NameConstraint {
            max_bytes: 128,
            excluded: vec![],
        },
        suggested_name: "Suggestion".into(),
    });
    assert!(names.contains(&Command::FoundCity {
        settler: UnitId(1),
        name: "An external policy's own name".into()
    }));
    assert!(!names.contains(&Command::FoundCity {
        settler: UnitId(1),
        name: " ".into()
    }));
    let mut space = ActionSpace::default();
    space.push(
        ActionFamily::Navigation(NavigationOptions {
            unit: UnitId(1),
            destinations: vec![PlotId(8)],
        }),
        Availability::Conditional {
            reason: "Unexplored".into(),
        },
        vec![],
    );
    assert!(space.contains(&Command::MoveUnit {
        unit: UnitId(1),
        to: PlotId(8)
    }));
    let mut policy_rng = Rng::new(4);
    let gameplay_rng = Rng::new(77);
    let before = gameplay_rng.clone();
    let _ = space.sample(&mut policy_rng);
    assert_eq!(gameplay_rng, before);
}
#[test]
fn only_mandatory_families_are_sampled_when_a_decision_is_pending() {
    let mut space = ActionSpace::default();
    space.push(
        ActionFamily::Base(vec![Command::EndTurn]),
        Availability::Known,
        vec![],
    );
    space.push(
        ActionFamily::Base(vec![Command::ChooseResearch {
            technology: "pottery".into(),
        }]),
        Availability::Known,
        vec![c6_sim::engine::Obligation::Research],
    );
    for seed in 0..20 {
        assert!(matches!(
            space.sample(&mut Rng::new(seed)),
            Some(Command::ChooseResearch { .. })
        ));
    }
}
#[test]
fn identical_observations_produce_identical_spaces_despite_hidden_world_changes() {
    let rules = c6_sim::content::stock_ruleset();
    let mut game = c6_sim::setup::new_game(
        &rules,
        c6_sim::GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = game.active_player;
    let observation = c6_sim::visibility::observe_with_rules(&rules, &game, actor).unwrap();
    let first = from_observation(&rules, &observation);
    let hidden = game
        .board
        .ids()
        .find(|id| !observation.visible.contains(id))
        .unwrap();
    game.board.get_mut(hidden).unwrap().terrain = c6_sim::model::Terrain::Mountain;
    game.rng.gameplay.next_u64();
    let second_observation = c6_sim::visibility::observe_with_rules(&rules, &game, actor).unwrap();
    assert_eq!(
        serde_json::to_value(&observation).unwrap(),
        serde_json::to_value(&second_observation).unwrap()
    );
    let second = from_observation(&rules, &second_observation);
    assert_eq!(
        serde_json::to_value(first).unwrap(),
        serde_json::to_value(second).unwrap()
    );
}

#[test]
fn missing_required_family_never_falls_back_to_an_optional_order() {
    let mut space = ActionSpace {
        obligations: vec![c6_sim::engine::Obligation::CapturedCity(CityId(9))],
        ..ActionSpace::default()
    };
    space.push(
        ActionFamily::Base(vec![Command::EndTurn]),
        Availability::Known,
        vec![],
    );
    assert!(space.sample(&mut Rng::new(1)).is_none());
    space.push(
        ActionFamily::CapturedCity {
            city: CityId(9),
            dispositions: vec![c6_sim::systems::CaptureDisposition::Keep],
        },
        Availability::Known,
        space.obligations.clone(),
    );
    space.push(
        ActionFamily::Base(vec![Command::ChooseResearch {
            technology: "pottery".into(),
        }]),
        Availability::Known,
        vec![c6_sim::engine::Obligation::Research],
    );
    assert!(matches!(
        space.sample(&mut Rng::new(1)),
        Some(Command::System(
            c6_sim::systems::SystemCommand::ResolveCapturedCity { .. }
        ))
    ));
}

fn observation_fixture() -> (c6_sim::rules::Ruleset, c6_sim::visibility::Observation) {
    let rules = c6_sim::content::stock_ruleset();
    let mut game = c6_sim::setup::new_game(
        &rules,
        c6_sim::GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.world.era = c6_sim::model::Era::Classical;
    let observation =
        c6_sim::visibility::observe_with_rules(&rules, &game, game.active_player).unwrap();
    (rules, observation)
}
#[test]
fn dedication_family_requires_actual_pending_choice_and_omits_consumed_choices() {
    use c6_sim::{
        engine::Obligation,
        environment::{Command as E, PlayerEra},
        systems::SystemCommand as S,
    };
    let (rules, mut o) = observation_fixture();
    let environment = o.domains.environment.as_mut().unwrap();
    assert!(!environment.available_dedications.is_empty());
    environment.era = Some(PlayerEra {
        remaining_dedications: 1,
        ..PlayerEra::default()
    });
    let dedication = environment.available_dedications[0];
    let command = Command::System(S::Environment(E::ChooseDedication { dedication }));
    assert!(!from_observation(&rules, &o).contains(&command));
    assert!(
        !from_observation(&rules, &o)
            .families
            .iter()
            .any(|f| f.resolves.contains(&Obligation::Dedication))
    );
    o.domains
        .environment
        .as_mut()
        .unwrap()
        .era
        .as_mut()
        .unwrap()
        .pending_dedication = true;
    let pending = from_observation(&rules, &o);
    assert!(pending.contains(&command));
    for seed in 0..20 {
        assert!(matches!(
            pending.sample(&mut Rng::new(seed)),
            Some(Command::System(S::Environment(E::ChooseDedication { .. })))
        ));
    }
    o.domains
        .environment
        .as_mut()
        .unwrap()
        .era
        .as_mut()
        .unwrap()
        .dedications
        .insert(dedication);
    assert!(!from_observation(&rules, &o).contains(&command));
}
#[test]
fn promotion_families_require_xp_or_saved_credit_and_a_ready_owned_unit() {
    use c6_sim::{systems::SystemCommand as S, tactics::Command as T};
    let (rules, mut o) = observation_fixture();
    let (unit, choices) = o
        .domains
        .tactics
        .as_ref()
        .unwrap()
        .promotion_choices
        .iter()
        .find(|(_, choices)| !choices.is_empty())
        .unwrap();
    let unit = *unit;
    let command = Command::System(S::Tactics(T::Promote {
        unit,
        promotion: choices[0].clone(),
    }));
    let owned = o
        .units
        .iter_mut()
        .find(|(id, _)| *id == unit)
        .unwrap()
        .1
        .owned
        .as_mut()
        .unwrap();
    owned.experience = 0;
    owned.movement = 2;
    o.domains
        .tactics
        .as_mut()
        .unwrap()
        .free_promotions
        .remove(&unit);
    assert!(!from_observation(&rules, &o).contains(&command));
    o.units
        .iter_mut()
        .find(|(id, _)| *id == unit)
        .unwrap()
        .1
        .owned
        .as_mut()
        .unwrap()
        .experience = 15;
    assert!(from_observation(&rules, &o).contains(&command));
    let owned = o
        .units
        .iter_mut()
        .find(|(id, _)| *id == unit)
        .unwrap()
        .1
        .owned
        .as_mut()
        .unwrap();
    owned.experience = 0;
    o.domains
        .tactics
        .as_mut()
        .unwrap()
        .free_promotions
        .insert(unit, 1);
    assert!(from_observation(&rules, &o).contains(&command));
    o.units
        .iter_mut()
        .find(|(id, _)| *id == unit)
        .unwrap()
        .1
        .owned
        .as_mut()
        .unwrap()
        .movement = 0;
    assert!(!from_observation(&rules, &o).contains(&command));
}
