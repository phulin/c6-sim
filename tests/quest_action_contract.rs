use c6_sim::{
    Command, Simulator, action_space,
    action_space::Availability,
    content::stock_ruleset,
    diplomacy::{self as d, Quest},
    ids::PlayerId,
    model::{Era, Religion},
    religion,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};

const MAJOR: PlayerId = PlayerId(0);
const OTHER: PlayerId = PlayerId(1);
const ISSUER: PlayerId = PlayerId(2);

fn fixture() -> Simulator {
    fixture_with_issuer(1, ISSUER)
}

fn fixture_with_issuer(city_states: u32, issuer: PlayerId) -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    // The manual quest contracts start after contact, without first-meet rewards or quests.
    for a in [MAJOR, OTHER, issuer] {
        for b in [MAJOR, OTHER, issuer] {
            if a != b {
                game.players.get_mut(a).unwrap().met.insert(b);
            }
        }
    }
    game.active_player = issuer;
    let (settler, _) = game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == issuer && unit.kind == "settler")
        .expect("city-state starting Settler");
    let name = game.players.get(issuer).unwrap().name.clone();
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.execute(issuer, Command::FoundCity { settler, name })
        .unwrap();
    sim
}

fn issue(target: PlayerId, quest: Quest) -> Command {
    Command::System(SystemCommand::Diplomacy(d::Command::IssueQuest {
        target,
        quest,
    }))
}
fn space(sim: &Simulator) -> action_space::ActionSpace {
    sim.player_view().unwrap().action_space().unwrap()
}
fn offers(sim: &Simulator) -> Vec<Command> {
    let view = sim.player_view().unwrap();
    [MAJOR, OTHER]
        .into_iter()
        .flat_map(|target| view.diplomatic_quest_options(target))
        .flat_map(|family| {
            let action_space::ActionFamily::Diplomacy(choices) = family.choices else {
                panic!("expected a quest choice");
            };
            choices
                .into_iter()
                .map(|choice| Command::System(SystemCommand::Diplomacy(choice)))
        })
        .collect()
}

#[test]
fn city_state_advertises_only_executable_owned_quest_offers() {
    let mut sim = fixture();
    // Actual replay failure: a religion conversion request for a recipient with no religion.
    assert!(sim.game.players.get(MAJOR).unwrap().religion.is_none());
    let impossible = issue(MAJOR, Quest::ConvertReligion);
    let available = space(&sim);
    assert!(!available.contains(&impossible));
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ISSUER, impossible.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let choices = offers(&sim);
    assert!(!choices.is_empty());
    let available = space(&sim);
    for command in choices {
        assert_eq!(available.availability(&command), Some(&Availability::Known));
        if let Command::System(SystemCommand::Diplomacy(ref q)) = command {
            d::validate(&sim.rules, &sim.game, ISSUER, q).unwrap();
        }
    }
    let command = issue(MAJOR, Quest::TrainUnit("archer".into()));
    assert!(space(&sim).contains(&command));
    {
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert!(view.allows(&command).unwrap());
        assert!(!view.allows(&impossible).unwrap());
        assert!(view.diplomatic_quest_options(ISSUER).is_empty());
        let named = view.diplomatic_quest_options(MAJOR);
        assert!(named.iter().any(|family| family.choices.contains(&command)));
        for family in named {
            let action_space::ActionFamily::Diplomacy(choices) = family.choices else {
                panic!("expected a quest choice");
            };
            for choice in choices {
                assert!(matches!(
                    choice,
                    d::Command::IssueQuest { target: MAJOR, .. }
                ));
                assert_eq!(
                    view.diplomatic_availability(&choice),
                    Some(Availability::Known)
                );
                assert_eq!(
                    available.availability(&Command::System(SystemCommand::Diplomacy(choice))),
                    Some(&Availability::Known)
                );
            }
        }
    }
    sim.execute(ISSUER, command).unwrap();
    assert!(!offers(&sim).iter().any(|command| matches!(command,
        Command::System(SystemCommand::Diplomacy(d::Command::IssueQuest { target, .. })) if *target == MAJOR)));
}

#[test]
fn stale_offer_cannot_replace_a_pending_quest() {
    let mut sim = fixture();
    let pending = Quest::TrainUnit("archer".into());
    let stale = issue(MAJOR, Quest::BoostTechnology("pottery".into()));
    assert!(space(&sim).contains(&stale));

    let report = sim.execute(ISSUER, issue(MAJOR, pending.clone())).unwrap();
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "Diplomatic action completed")
    );
    assert!(!space(&sim).contains(&stale));
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ISSUER, stale.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    let Command::System(SystemCommand::Diplomacy(stale)) = stale else {
        unreachable!();
    };
    assert_eq!(
        d::apply_checked(&sim.rules, &mut sim.game, ISSUER, stale.clone()).unwrap_err(),
        "city-state quest prerequisites unmet"
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert_eq!(
        d::apply(&sim.rules, &mut sim.game, ISSUER, stale),
        ["quest issue rejected: city-state quest prerequisites unmet"]
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert_eq!(
        sim.game.systems.diplomacy.city_states[&ISSUER].quests[&MAJOR],
        pending
    );
}

#[test]
fn quest_issue_backfills_the_issuer_at_its_roster_position() {
    let issuer = PlayerId(3);
    let mut sim = fixture_with_issuer(2, issuer);
    for actor in [ISSUER, issuer] {
        let p = sim.game.players.get_mut(actor).unwrap();
        p.name = "Legacy City-State".into();
        p.civilization = "city_state".into();
        p.met.insert(MAJOR);
        sim.game.systems.diplomacy.city_states.remove(&actor);
    }
    let quest = Quest::TrainUnit("archer".into());
    sim.execute(issuer, issue(MAJOR, quest.clone())).unwrap();

    let roster_entry = &d::CITY_STATE_ROSTER[1];
    let p = sim.game.players.get(issuer).unwrap();
    assert_eq!(p.name, roster_entry.name);
    assert_eq!(p.civilization, roster_entry.key);
    let city_states = &sim.game.systems.diplomacy.city_states;
    assert_eq!(city_states[&issuer].identity.key(), roster_entry.key);
    assert_eq!(city_states[&issuer].category, roster_entry.category);
    assert_eq!(city_states[&issuer].quests[&MAJOR], quest);
    assert!(!city_states.contains_key(&ISSUER));
    assert_eq!(
        sim.game.players.get(ISSUER).unwrap().civilization,
        "city_state"
    );
}

#[test]
fn conversion_offers_exclude_the_city_states_current_religion() {
    let mut sim = fixture();
    let [faith, _] = [MAJOR, OTHER].map(|founder| {
        let faith = sim.game.world.religions.insert(Religion {
            founder,
            name: format!("Faith {}", founder.0),
            ..Default::default()
        });
        sim.game.players.get_mut(founder).unwrap().religion = Some(faith);
        faith
    });
    let satisfied = issue(MAJOR, Quest::ConvertReligion);
    let replacement = issue(OTHER, Quest::ConvertReligion);
    assert!(space(&sim).contains(&satisfied));

    let city = sim.game.players.get(ISSUER).unwrap().cities[0];
    religion::force_majority(&mut sim.game, city, faith);
    let available = space(&sim);
    assert!(!available.contains(&satisfied));
    assert!(available.contains(&replacement));
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ISSUER, satisfied).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.execute(ISSUER, replacement).unwrap();
    assert_eq!(
        sim.game.systems.diplomacy.city_states[&ISSUER]
            .quests
            .get(&OTHER),
        Some(&Quest::ConvertReligion)
    );
}

#[test]
fn researched_and_boosted_targets_are_absent_and_stale_orders_reject_atomically() {
    let mut sim = fixture();
    let key = "pottery";
    let stale = issue(MAJOR, Quest::BoostTechnology(key.into()));
    assert!(space(&sim).contains(&stale));
    sim.game
        .players
        .get_mut(MAJOR)
        .unwrap()
        .technologies
        .insert(key.into());
    assert!(!space(&sim).contains(&stale));
    assert!(!space(&sim).contains(&issue(MAJOR, Quest::Research(key.into()))));
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ISSUER, stale).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.game
        .players
        .get_mut(MAJOR)
        .unwrap()
        .boosted_civics
        .insert("craftsmanship".into());
    assert!(!space(&sim).contains(&issue(MAJOR, Quest::BoostCivic("craftsmanship".into()))));
}

#[test]
fn pending_quest_survives_old_game_snapshot_and_completes_once() {
    let mut sim = fixture();
    let quest = Quest::Research("pottery".into());
    sim.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&ISSUER)
        .unwrap()
        .quests
        .insert(MAJOR, quest);
    // The new field belongs to observations only; no new field is required in a persisted Game.
    let old = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &old).unwrap();
    assert!(!offers(&sim).iter().any(|command| matches!(command,
        Command::System(SystemCommand::Diplomacy(d::Command::IssueQuest { target, .. })) if *target == MAJOR)));
    let before = d::effective_envoys(&sim.game, MAJOR, ISSUER);
    sim.game
        .players
        .get_mut(MAJOR)
        .unwrap()
        .technologies
        .insert("pottery".into());
    d::on_round(&sim.rules, &mut sim.game);
    assert_eq!(d::effective_envoys(&sim.game, MAJOR, ISSUER), before + 1);
    d::on_round(&sim.rules, &mut sim.game);
    assert_eq!(d::effective_envoys(&sim.game, MAJOR, ISSUER), before + 1);
    assert!(sim.game.systems.diplomacy.quest_completed_era.contains(&(
        ISSUER,
        MAJOR,
        sim.game.world.era
    )));
}

#[test]
fn same_kind_can_be_reissued_next_era_but_not_after_completion_in_current_era() {
    let mut sim = fixture();
    let command = d::Command::IssueQuest {
        target: MAJOR,
        quest: Quest::TrainUnit("archer".into()),
    };
    let mut expected_rng = sim.game.rng.clone();
    for era in [Era::Ancient, Era::Classical] {
        sim.game.world.era = era;
        assert!(space(&sim).contains(&issue(MAJOR, Quest::TrainUnit("archer".into()))));
        d::apply_checked(&sim.rules, &mut sim.game, ISSUER, command.clone()).unwrap();
        d::on_unit_acquired(&sim.rules, &mut sim.game, MAJOR, "archer");
        let expected = if era == Era::Ancient { 1 } else { 2 };
        assert_eq!(d::effective_envoys(&sim.game, MAJOR, ISSUER), expected);
        if era == Era::Classical {
            expected_rng.gameplay.next_u64(); // The second Envoy expands the city-state's borders.
        }
        d::on_unit_acquired(&sim.rules, &mut sim.game, MAJOR, "archer");
        assert_eq!(d::effective_envoys(&sim.game, MAJOR, ISSUER), expected);
        assert!(d::validate(&sim.rules, &sim.game, ISSUER, &command).is_err());
        assert!(!space(&sim).contains(&issue(MAJOR, Quest::TrainUnit("archer".into()))));
        assert_eq!(sim.game.rng, expected_rng);
    }
}

#[test]
fn major_diplomacy_does_not_disclose_issuer_grants_or_other_recipients_quests() {
    let mut sim = fixture();
    sim.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&ISSUER)
        .unwrap()
        .quests
        .insert(OTHER, Quest::Research("private_recipient_quest".into()));
    sim.game
        .players
        .get_mut(OTHER)
        .unwrap()
        .technologies
        .insert("private_recipient_research".into());
    sim.game.active_player = MAJOR;
    let view = sim.player_view().unwrap();
    assert!(view.city_state_quest(ISSUER).is_none());
    assert!(view.issued_city_state_quest(OTHER).is_none());
    assert!(view.diplomatic_quest_options(MAJOR).is_empty());
    assert!(view.diplomatic_quest_options(OTHER).is_empty());
    assert!(
        !view
            .allows(&issue(
                OTHER,
                Quest::Research("private_recipient_quest".into())
            ))
            .unwrap()
    );
    let families: Vec<_> = view
        .diplomatic_scopes()
        .flat_map(|scope| view.diplomatic_scope_options(scope))
        .collect();
    let json = serde_json::to_string(&families).unwrap();
    assert!(!json.contains("private_recipient_quest"));
    assert!(!json.contains("private_recipient_research"));

    sim.game.active_player = ISSUER;
    let issuer = sim.player_view().unwrap();
    assert!(!issuer.diplomatic_quest_options(MAJOR).is_empty());
    assert_eq!(
        issuer.issued_city_state_quest(OTHER),
        Some(&Quest::Research("private_recipient_quest".into()))
    );

    sim.game.active_player = OTHER;
    assert_eq!(
        sim.player_view().unwrap().city_state_quest(ISSUER),
        Some(&Quest::Research("private_recipient_quest".into()))
    );
}
