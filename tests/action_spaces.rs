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
        maximum_cards: 6,
        quote: free_quote(),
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
        price: Default::default(),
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
        cities: Knowledge::Known(vec![]),
        ceded_cities: Knowledge::Known(vec![]),
        great_works: Knowledge::Known(vec![]),
        work_options: None,
        prisoners: Knowledge::Known(vec![]),
        joint_wars: vec![],
        delegation: false,
        embassy: false,
        open_borders: false,
        friendship: false,
        alliances: vec![],
        peace: false,
        budget: Knowledge::Unknown,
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
        stock_ongoing_terms: false,
        peace_required: false,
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
fn hidden_world_changes_do_not_change_the_players_choices() {
    let rules = std::sync::Arc::new(c6_sim::content::stock_ruleset());
    let game = c6_sim::setup::new_game(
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
    let mut sim = c6_sim::Simulator::new(rules, game).unwrap();
    let view = sim.player_view().unwrap();
    let first = view.action_space().unwrap();
    let hidden = sim
        .game
        .board
        .ids()
        .find(|&id| {
            !view.is_visible(id)
                && sim.game.board.get(id).unwrap().terrain != c6_sim::model::Terrain::Mountain
        })
        .unwrap();
    sim.game.board.get_mut(hidden).unwrap().terrain = c6_sim::model::Terrain::Mountain;
    sim.game.rng.gameplay.next_u64();
    let second = sim.player_view().unwrap().action_space().unwrap();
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

fn policy_fixture() -> c6_sim::Simulator {
    let rules = std::sync::Arc::new(c6_sim::content::stock_ruleset());
    let game = c6_sim::setup::new_game(
        &rules,
        c6_sim::GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    c6_sim::Simulator::new(rules, game).unwrap()
}

#[test]
fn dedication_family_requires_actual_pending_choice_and_omits_consumed_choices() {
    use c6_sim::{
        engine::Obligation,
        environment::{self, Age, Command as E, PlayerEra},
        model::Era,
        systems::SystemCommand as S,
    };

    let mut sim = policy_fixture();
    let actor = sim.game.active_player;
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
    sim.game.world.era = Era::Classical;
    let dedication = environment::available_dedications(Era::Classical)[0];
    let command = Command::System(S::Environment(E::ChooseDedication { dedication }));
    sim.game.systems.environment.eras.insert(
        actor,
        PlayerEra {
            age: Age::Heroic,
            remaining_dedications: 3,
            ..PlayerEra::default()
        },
    );
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&command).unwrap());
    assert!(view.dedication_options().is_none());

    sim.game
        .systems
        .environment
        .eras
        .get_mut(&actor)
        .unwrap()
        .pending_dedication = true;
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.dedication_options().unwrap().resolves,
        [Obligation::Dedication]
    );
    let pending = view.action_space().unwrap();
    assert!(pending.contains(&command));
    for seed in 0..20 {
        assert!(matches!(
            pending.sample(&mut Rng::new(seed)),
            Some(Command::System(S::Environment(E::ChooseDedication { .. })))
        ));
    }

    sim.execute(actor, command.clone()).unwrap();
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&command).unwrap());
    assert!(
        !view
            .dedication_options()
            .unwrap()
            .choices
            .contains(&command)
    );
}

#[test]
fn promotion_families_require_xp_or_saved_credit_and_a_ready_owned_unit() {
    use c6_sim::{
        MovementPoints,
        systems::SystemCommand as S,
        tactics::{self, Command as T},
    };
    let mut sim = policy_fixture();
    let view = sim.player_view().unwrap();
    let (unit, promotion) = view
        .owned_units()
        .find_map(|(id, unit)| {
            tactics::promotion_choices(&sim.rules, unit)
                .first()
                .map(|&key| (id, key))
        })
        .unwrap();
    let command = Command::System(S::Tactics(T::Promote {
        unit,
        promotion: promotion.into(),
    }));
    let owned = sim.game.units.get_mut(unit).unwrap();
    owned.experience = 0;
    owned.movement = MovementPoints::from_whole(2);
    sim.game.systems.tactics.free_promotions.remove(&unit);
    let selectable = |sim: &c6_sim::Simulator| {
        let view = sim.player_view().unwrap();
        let allowed = view.allows(&command).unwrap();
        assert_eq!(view.can_promote(unit, promotion), allowed);
        assert_eq!(view.action_space().unwrap().contains(&command), allowed);
        allowed
    };
    assert!(!selectable(&sim));

    sim.game.units.get_mut(unit).unwrap().experience = 15;
    assert!(selectable(&sim));

    sim.game.units.get_mut(unit).unwrap().experience = 0;
    sim.game.systems.tactics.free_promotions.insert(unit, 1);
    assert!(selectable(&sim));

    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(0);
    assert!(!selectable(&sim));
}

#[test]
fn negotiated_gold_and_installments_share_the_owned_budget() {
    use c6_sim::diplomacy::{Command as D, Terms};
    let mut give = terms(100_000);
    give.gold_per_turn = Amount {
        maximum: Knowledge::Known(10_000),
    };
    give.budget = Knowledge::Known(TermsBudget {
        treasury: 100_000,
        net_income: 1_000,
        turn: 5,
        installments: vec![InstallmentCommitment {
            gold_per_turn: 300,
            until: 25,
        }],
        gold_per_turn_limit: None,
    });
    let options = DealOptions {
        target: PlayerId(2),
        give,
        receive: TermsOptions::default(),
        duration: Quantity { min: 10, max: 30 },
        stock_ongoing_terms: false,
        peace_required: false,
    };
    let offer = |gold, gold_per_turn| D::Propose {
        target: PlayerId(2),
        give: Terms {
            gold,
            gold_per_turn,
            ..Terms::default()
        },
        receive: Terms::default(),
        duration: 20,
    };
    assert!(options.contains(&offer(100_000, 800)));
    assert!(!options.contains(&offer(100_000, 801)));
    assert!(options.contains(&offer(0, 4_133)));
    assert!(!options.contains(&offer(0, 4_134)));
    let mut rng = Rng::new(611);
    for _ in 0..500 {
        let c = options.sample(&mut rng).unwrap();
        assert!(options.contains(&c));
        if let D::Propose { give, duration, .. } = c
            && give.gold_per_turn > 0
        {
            assert_eq!(duration, 30);
        }
    }
}
#[test]
fn negotiated_mutual_terms_and_unknown_asset_domains_remain_explicit() {
    use c6_sim::diplomacy::{Command as D, Terms};
    let mut give = terms(10_000);
    give.friendship = true;
    give.peace = true;
    let mut receive = terms(10_000);
    receive.friendship = true;
    receive.peace = true;
    receive.cities = Knowledge::Unknown;
    let mut options = DealOptions {
        target: PlayerId(2),
        give,
        receive,
        duration: Quantity { min: 10, max: 30 },
        stock_ongoing_terms: false,
        peace_required: false,
    };
    let asymmetric = D::Propose {
        target: PlayerId(2),
        give: Terms {
            friendship: true,
            ..Terms::default()
        },
        receive: Terms::default(),
        duration: 30,
    };
    assert!(!options.contains(&asymmetric));
    let unknown_city = D::Propose {
        target: PlayerId(2),
        give: Terms::default(),
        receive: Terms {
            cities: vec![CityId(31)],
            ..Terms::default()
        },
        duration: 30,
    };
    assert!(options.contains(&unknown_city));
    options.peace_required = true;
    let mut rng = Rng::new(13);
    for _ in 0..100 {
        let c = options.sample(&mut rng).unwrap();
        assert!(options.contains(&c));
        if let D::Propose { give, receive, .. } = c {
            assert!(give.peace && receive.peace);
            assert!(!give.friendship);
            assert!(receive.cities.is_empty());
        }
    }
}

#[test]
fn work_identity_and_receiving_slot_knowledge_are_independent() {
    use c6_sim::{
        culture::Slot,
        diplomacy::{Terms, WorkTransfer},
    };
    let slot = Slot {
        city: CityId(9),
        building: "museum".into(),
        index: 0,
    };
    let other_slot = Slot {
        city: CityId(9),
        building: "museum".into(),
        index: 1,
    };
    let giving = TermsOptions {
        great_works: Knowledge::Unknown,
        work_options: Some(WorkOptions {
            sources: Knowledge::Known(vec![4]),
            destinations: Knowledge::Unknown,
        }),
        ..TermsOptions::default()
    };
    let transfer = |work, destination| Terms {
        great_works: vec![WorkTransfer { work, destination }],
        ..Terms::default()
    };
    assert!(giving.contains(&transfer(4, slot.clone())));
    assert!(!giving.contains(&transfer(5, slot.clone())));
    let receiving = TermsOptions {
        great_works: Knowledge::Unknown,
        work_options: Some(WorkOptions {
            sources: Knowledge::Unknown,
            destinations: Knowledge::Known(vec![slot.clone()]),
        }),
        ..TermsOptions::default()
    };
    assert!(receiving.contains(&transfer(5, slot)));
    assert!(!receiving.contains(&transfer(5, other_slot)));
}
#[test]
fn parameterized_congress_emergencies_and_unicode_band_names_are_complete() {
    use c6_sim::{
        congress::{Command as C, EmergencyCommand as E},
        rock_bands::Command as B,
        systems::SystemCommand as S,
    };
    let aid = ActionFamily::CongressAid(c6_sim::congress::AidOptions {
        competition: 3,
        min_gold: 1,
        max_gold: 1_000_000,
    });
    assert!(
        aid.contains(&Command::System(S::Congress(C::Emergency(E::SendAid {
            competition: 3,
            gold: 734_221
        }))))
    );
    let invitation = ActionFamily::CongressInvitation(c6_sim::congress::InvitationOptions {
        required_approval: None,
        competition: 4,
        max_votes: 100,
        price: Default::default(),
    });
    assert!(
        invitation.contains(&Command::System(S::Congress(C::Emergency(E::Vote {
            competition: 4,
            approve: false,
            votes: 73
        }))))
    );
    let naming = ActionFamily::RockBandName(RockBandNameOptions {
        unit: UnitId(2),
        name: BandNameConstraint { max_characters: 80 },
        suggested_name: "Example".into(),
    });
    assert!(naming.contains(&Command::System(S::RockBand(B::Name {
        unit: UnitId(2),
        name: "🎸".repeat(80)
    }))));
    assert!(!naming.contains(&Command::System(S::RockBand(B::Name {
        unit: UnitId(2),
        name: "🎸".repeat(81)
    }))));
    assert!(!naming.contains(&Command::System(S::RockBand(B::Name {
        unit: UnitId(2),
        name: "Control\n".into()
    }))));
}

#[test]
fn compatibility_preserves_every_finite_choice_without_expanding_compounds() {
    let mut space = ActionSpace::default();
    let first = Command::ChooseResearch {
        technology: "a".into(),
    };
    let second = Command::ChooseResearch {
        technology: "b".into(),
    };
    space.extend_finite(vec![first.clone(), second.clone()], &[]);
    space.push(
        ActionFamily::Navigation(NavigationOptions {
            unit: UnitId(4),
            destinations: vec![PlotId(1), PlotId(2), PlotId(3)],
        }),
        Availability::Known,
        vec![],
    );
    space.push(
        ActionFamily::PolicyLoadout(PolicyLoadoutOptions {
            slots: [0, 0, 0, 6],
            maximum_cards: 6,
            quote: free_quote(),
            cards: (0..120)
                .map(|i| PolicyOption {
                    key: format!("p{i}"),
                    slot: PolicySlot::Wildcard,
                })
                .collect(),
            current: BTreeSet::new(),
        }),
        Availability::Known,
        vec![],
    );
    let commands = space.representative_commands();
    assert!(commands.contains(&first) && commands.contains(&second));
    assert_eq!(
        commands
            .iter()
            .filter(|c| matches!(c, Command::MoveUnit { .. }))
            .count(),
        3
    );
    assert_eq!(
        commands
            .iter()
            .filter(|c| matches!(c, Command::SetPolicies { .. }))
            .count(),
        1
    );
    assert_eq!(commands.len(), 6);
}
#[test]
fn culture_set_selections_accept_semantically_equal_orders() {
    use c6_sim::{culture::Command as C, systems::SystemCommand as S};
    let family = ActionFamily::Culture(vec![
        C::SwapWorks {
            first: 1,
            second: 2,
        },
        C::FoundPark {
            unit: UnitId(3),
            city: CityId(4),
            plots: [PlotId(1), PlotId(2), PlotId(3), PlotId(4)],
        },
    ]);
    assert!(family.contains(&Command::System(S::Culture(C::SwapWorks {
        first: 2,
        second: 1
    }))));
    assert!(family.contains(&Command::System(S::Culture(C::FoundPark {
        unit: UnitId(3),
        city: CityId(4),
        plots: [PlotId(4), PlotId(2), PlotId(1), PlotId(3)]
    }))));
    assert!(!family.contains(&Command::System(S::Culture(C::FoundPark {
        unit: UnitId(3),
        city: CityId(4),
        plots: [PlotId(1), PlotId(2), PlotId(3), PlotId(3)]
    }))));
}

#[test]
fn city_economy_choices_from_owned_facts_pass_authoritative_preflight() {
    use c6_sim::{engine::Simulator, systems::SystemCommand as S};
    use std::sync::Arc;
    let rules = Arc::new(c6_sim::content::stock_ruleset());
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
    let actor = game.active_player;
    game.players.get_mut(actor).unwrap().gold.set_cents(100_000);
    let settler = game
        .units
        .iter()
        .find(|(_, u)| {
            u.owner == actor && rules.units.get(u.kind.as_str()).is_some_and(|d| d.can_found)
        })
        .unwrap()
        .0;
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Policy City".into(),
        },
    )
    .unwrap();
    let space = sim.player_view().unwrap().action_space().unwrap();
    let choices = space
        .families
        .iter()
        .filter(|f| f.availability == Availability::Known)
        .flat_map(|f| match &f.choices {
            ActionFamily::CityEconomy(cs) => cs.clone(),
            _ => vec![],
        })
        .collect::<Vec<_>>();
    assert!(
        choices
            .iter()
            .any(|c| matches!(c, c6_sim::city_economy::Command::BuyTile { .. }))
    );
    assert!(
        choices
            .iter()
            .any(|c| matches!(c, c6_sim::city_economy::Command::LockTile { .. }))
    );
    for c in choices {
        sim.validate(actor, &Command::System(S::CityEconomy(c)))
            .unwrap();
    }
}

#[test]
fn escort_orders_check_the_visible_stacking_layer_of_both_units() {
    use c6_sim::{
        GameConfig, Simulator,
        model::{Terrain, Unit},
        rules::Ruleset,
        systems::SystemCommand,
        tactics::Command as Tactics,
    };
    use std::sync::Arc;

    let rules = Arc::new(Ruleset::stock());
    let game = c6_sim::setup::new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let (civilian, settler) = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == "settler")
        .unwrap();
    let from = settler.plot;
    let military = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == "warrior")
        .unwrap()
        .0;
    sim.game.units.get_mut(military).unwrap().plot = from;
    let to = sim
        .game
        .board
        .neighbors(from)
        .into_iter()
        .find(|plot| {
            sim.game
                .board
                .get(*plot)
                .is_some_and(c6_sim::query::is_passable_land)
                && c6_sim::geography::passable(&sim.game, *plot)
                && !sim.game.units.iter().any(|(_, unit)| unit.plot == *plot)
        })
        .unwrap();
    sim.execute(
        actor,
        Command::System(SystemCommand::Tactics(Tactics::LinkEscort {
            military,
            civilian,
        })),
    )
    .unwrap();

    let order = Command::MoveUnit { unit: civilian, to };
    let blocker = sim.game.units.insert(Unit {
        owner: actor,
        kind: "slinger".into(),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(1),
        plot: to,
        ..Unit::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(blocker);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(c6_sim::query::can_enter(
        &sim.rules, &sim.game, civilian, to
    ));
    assert!(!c6_sim::query::can_enter(
        &sim.rules, &sim.game, military, to
    ));
    assert!(!sim.player_view().unwrap().allows(&order).unwrap());
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, order.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    sim.game.units.remove(blocker).unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .units
        .retain(|id| *id != blocker);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(sim.player_view().unwrap().allows(&order).unwrap());

    let player = sim.game.players.get_mut(actor).unwrap();
    player.visible.remove(&to);
    let mut mountain = player.known_plots.remove(&to).unwrap();
    mountain.terrain = Terrain::Mountain;
    player.known_plots.insert(to, mountain);
    assert!(!sim.player_view().unwrap().allows(&order).unwrap());

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .remove(&to);
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    sim.execute(actor, order).unwrap();
    assert_eq!(sim.game.units.get(civilian).unwrap().plot, to);
    assert_eq!(sim.game.units.get(military).unwrap().plot, to);
}

fn free_quote() -> c6_sim::government::ConfigurationQuote {
    c6_sim::government::ConfigurationQuote {
        gold_cost: 0,
        affordable: true,
        free_opportunity: true,
        repair_required: false,
    }
}
