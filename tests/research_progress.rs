use std::sync::Arc;

use c6_sim::{
    Simulator,
    civilization::CivilizationSelection,
    engine::{Command, Error, GameEvent, Obligation, grant_research},
    environment::{Age, Dedication},
    ids::{CityId, Id, PlayerId},
    model::{Era, PlayerKind},
    query,
    research::{self, ResearchKind, ResearchKind::*, ResearchWork},
    rules::{ResearchDef, Ruleset},
    setup::{GameConfig, new_game_with_roster},
    systems::PendingCapture,
};

fn simulator() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let identity = CivilizationSelection {
        civilization: "rome".into(),
        leader: "trajan".into(),
    };
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            seed: 37,
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
        &[identity.clone(), identity],
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn choose_tech(sim: &mut Simulator, actor: PlayerId, key: &str) {
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: key.into(),
        },
    )
    .unwrap();
}

fn destination(kind: ResearchKind, key: &str) -> Command {
    Command::ChooseResearchDestination {
        kind,
        destination: key.into(),
    }
}

fn append_destination(kind: ResearchKind, key: &str) -> Command {
    Command::AppendResearchDestination {
        kind,
        destination: key.into(),
    }
}

fn managed_research_matches_live(sim: &mut Simulator) -> [Vec<Command>; 2] {
    let live = sim.player_view().unwrap();
    let choices = ResearchKind::ALL.map(|kind| live.research_options(kind));
    let session = sim.decision_session();
    let managed = session.player_view().unwrap();
    assert_eq!(
        choices,
        ResearchKind::ALL.map(|kind| managed.research_options(kind)),
    );
    choices
}

#[test]
fn engine_and_standalone_choices_defer_banked_research_until_allocation() {
    for (kind, key, command, unavailable) in [
        (
            Technology,
            "pottery",
            Command::ChooseResearch {
                technology: "pottery".into(),
            },
            "technology unavailable",
        ),
        (
            Civic,
            "code_of_laws",
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
            },
            "civic unavailable",
        ),
    ] {
        let mut sim = simulator();
        let actor = sim.game.active_player;
        if kind == Civic {
            sim.game
                .players
                .get_mut(actor)
                .unwrap()
                .civic_research
                .selected = None;
        }
        let price = research::full_cost(&sim.rules, &sim.game, kind, key).unwrap();
        research::credit_income(&sim.rules, &mut sim.game, actor, kind, price + 17).unwrap();
        let mut standalone = sim.game.clone();

        assert!(sim.player_view().unwrap().allows(&command).unwrap());
        let report = sim.execute(actor, command.clone()).unwrap();
        research::select(&sim.rules, &mut standalone, actor, kind, key.into()).unwrap();
        let player = sim.game.players.get(actor).unwrap();
        assert!(!kind.completed(player, key));
        assert_eq!(kind.track(player).selected.as_deref(), Some(key));
        assert_eq!(kind.track(player).overflow, price + 17);
        assert!(report.events.iter().all(|event| !event.ends_with(key)));
        for game in [&mut sim.game, &mut standalone] {
            research::credit_income(&sim.rules, game, actor, kind, 0).unwrap();
        }
        let player = sim.game.players.get(actor).unwrap();
        let standalone_player = standalone.players.get(actor).unwrap();
        assert!(kind.completed(player, key) && kind.completed(standalone_player, key));
        assert_eq!(kind.track(player), kind.track(standalone_player));
        assert_eq!(kind.track(player).overflow, 17);
        assert!(sim.game.flow.pending_events.iter().any(|event| {
            matches!(event, GameEvent::ResearchCompleted { key: completed, .. } if completed == key)
        }));

        if kind == Civic {
            assert!(player.free_configuration);
            sim.execute(
                actor,
                Command::SetPolicies {
                    policies: vec!["discipline".into(), "god_king".into()],
                },
            )
            .unwrap();
        }
        assert!(!sim.player_view().unwrap().allows(&command).unwrap());
        assert_eq!(
            sim.validate(actor, &command),
            Err(Error::Invalid(unavailable.into()))
        );
        assert_eq!(
            research::select(&sim.rules, &mut standalone, actor, kind, key.into()),
            Err("research unavailable".into()),
        );
    }
}

#[test]
fn destination_preview_shares_prerequisites_and_quotes_banked_work() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 123).unwrap();
    research::grant_boost(&sim.rules, &mut sim.game, actor, "wheel", Technology).unwrap();

    let plan = sim
        .player_view()
        .unwrap()
        .research_destination_quote(Technology, "machinery")
        .unwrap();
    let keys = [
        "mining",
        "wheel",
        "bronze_working",
        "engineering",
        "iron_working",
        "machinery",
    ];
    assert!(plan.steps.iter().map(|step| step.key.as_str()).eq(keys));
    let cost: i64 = keys
        .into_iter()
        .map(|key| {
            i64::from(
                research::remaining_cost(&sim.rules, &sim.game, actor, Technology, key).unwrap(),
            )
        })
        .sum();
    assert_eq!(plan.remaining_ordinary_cost, cost - 123);
    assert_eq!(
        plan.steps[1].remaining_cost,
        sim.rules.technologies["wheel"].cost - 3100
    );
    let choose_destination = destination(Technology, "machinery");
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&choose_destination)
            .unwrap()
    );
    assert!(c6_sim::action_space::resolves(
        &Obligation::Research,
        &choose_destination
    ));
    assert!(!c6_sim::action_space::resolves(
        &Obligation::Civic,
        &choose_destination
    ));
    assert!(sim.validate(actor, &choose_destination).is_ok());
    assert!(
        sim.validate(
            actor,
            &Command::ChooseResearch {
                technology: "machinery".into(),
            },
        )
        .is_err()
    );
}

#[test]
fn research_tree_prunes_unreachable_custom_research_and_preserves_prerequisite_order() {
    let mut sim = simulator();
    let rules = Arc::make_mut(&mut sim.rules);
    rules.technologies.clear();
    rules.future_layout.technologies = None;
    sim.game.research_layout.technologies.clear();
    for (key, prerequisites) in [
        ("a_branch", &["m_root"][..]),
        ("blocked", &["dangling", "m_root"]),
        ("cycle_a", &["cycle_b"]),
        ("cycle_b", &["cycle_a", "m_root"]),
        ("dangling", &["undefined"]),
        ("downstream", &["cycle_b"]),
        (
            "goal",
            &[
                "z_root",
                "completed_elsewhere",
                "a_branch",
                "m_root",
                "z_root",
            ],
        ),
        ("m_root", &[]),
        ("self_cycle", &["self_cycle"]),
        ("z_root", &["completed_elsewhere"]),
    ]
    .into_iter()
    .rev()
    {
        rules.technologies.insert(
            key.into(),
            ResearchDef {
                era: Era::Classical,
                cost: 137,
                prerequisites: prerequisites.iter().map(|key| (*key).into()).collect(),
                ..ResearchDef::default()
            },
        );
    }
    sim.game.world.era = Era::Ancient;
    sim.game.systems.environment.speed_percent = 150;
    let actor = sim.game.active_player;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert("completed_elsewhere".into());
    player.research.investments.insert("z_root".into(), 33);
    player.research.overflow = 281.into();

    let [technologies, _] = managed_research_matches_live(&mut sim);
    assert!(technologies.contains(&destination(Technology, "goal")));
    let view = sim.player_view().unwrap();
    for key in ["a_branch", "goal", "m_root", "z_root"] {
        assert!(
            view.research_destination_quote(Technology, key).is_some(),
            "{key}"
        );
    }
    for key in [
        "blocked",
        "cycle_a",
        "cycle_b",
        "dangling",
        "downstream",
        "self_cycle",
        "undefined",
        "completed_elsewhere",
    ] {
        assert!(
            view.research_destination_quote(Technology, key).is_none(),
            "{key}"
        );
    }
    let root = view
        .research_destination_quote(Technology, "z_root")
        .unwrap();
    assert_eq!(root.steps.len(), 1);
    assert_eq!(root.steps[0].remaining_cost, 200 - 33);

    let plan = view.research_destination_quote(Technology, "goal").unwrap();
    assert!(
        plan.steps
            .iter()
            .map(|step| step.key.as_str())
            .eq(["m_root", "a_branch", "z_root", "goal"]),
    );
    assert_eq!(plan.remaining_ordinary_cost, 4 * 200 - 33 - 281);
    let mut managed = sim.decision_session();
    assert_eq!(
        managed
            .player_view()
            .unwrap()
            .research_destination_quote(Technology, "goal"),
        Some(plan),
    );
    for key in ["cycle_b", "undefined", "dangling", "self_cycle"] {
        assert_eq!(
            managed
                .execute(actor, destination(Technology, key))
                .unwrap_err(),
            Error::Invalid("research destination unavailable".into()),
        );
    }
    managed
        .execute(actor, destination(Technology, "goal"))
        .unwrap();
    let player = managed.game().players.get(actor).unwrap();
    assert!(!player.technologies.contains("m_root"));
    assert_eq!(player.research.selected.as_deref(), Some("m_root"));
    assert_eq!(player.research.overflow.hundredths(), 281);
}

#[test]
fn managed_destination_continues_through_banked_income_and_owner_activation() {
    let mut managed = simulator();
    let actor = managed.game.active_player;
    let amount = ["mining", "bronze_working"]
        .into_iter()
        .map(|key| research::full_cost(&managed.rules, &managed.game, Technology, key).unwrap())
        .sum();
    research::credit_income(&managed.rules, &mut managed.game, actor, Technology, amount).unwrap();
    let snapshot = managed.snapshot_json().unwrap();
    let mut live = Simulator::from_snapshot_json(managed.rules.clone(), &snapshot).unwrap();
    {
        let mut session = managed.decision_session();
        let [other, free_cities] = [PlayerKind::Major, PlayerKind::FreeCities].map(|kind| {
            session
                .game()
                .players
                .iter()
                .find_map(|(id, p)| (id != actor && p.kind == kind).then_some(id))
                .unwrap()
        });
        for (player, command) in [
            (actor, destination(Technology, "iron_working")),
            (actor, Command::EndTurn),
            (
                other,
                Command::ChooseResearch {
                    technology: "pottery".into(),
                },
            ),
            (other, Command::EndTurn),
            (free_cities, Command::EndTurn),
        ] {
            let managed = session.execute(player, command.clone()).unwrap();
            let live = live.execute(player, command).unwrap();
            assert_eq!(
                serde_json::to_value(managed).unwrap(),
                serde_json::to_value(live).unwrap()
            );
        }
        let player = session.game().players.get(actor).unwrap();
        assert!(player.technologies.contains("mining"));
        assert!(!player.technologies.contains("bronze_working"));
        assert_eq!(player.research.selected.as_deref(), Some("bronze_working"));
        for player in [actor, other, free_cities] {
            let managed = session.execute(player, Command::EndTurn).unwrap();
            let live = live.execute(player, Command::EndTurn).unwrap();
            assert_eq!(
                serde_json::to_value(managed).unwrap(),
                serde_json::to_value(live).unwrap()
            );
        }
        let player = session.game().players.get(actor).unwrap();
        assert!(player.technologies.contains("bronze_working"));
        assert_eq!(player.research.selected.as_deref(), Some("iron_working"));
    }
    assert_eq!(
        managed.snapshot_json().unwrap(),
        live.snapshot_json().unwrap()
    );
}

#[test]
fn destination_survives_snapshot_and_advances_at_the_next_ordinary_credit() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    let pottery = sim.rules.technologies["pottery"].cost;
    let writing = sim.rules.technologies["writing"].cost;
    research::credit_income(
        &sim.rules,
        &mut sim.game,
        actor,
        Technology,
        pottery + writing + 17,
    )
    .unwrap();

    let report = sim
        .execute(actor, destination(Technology, "writing"))
        .unwrap();
    assert!(
        report
            .events
            .iter()
            .all(|event| !event.starts_with("Researched"))
    );
    let track = &sim.game.players.get(actor).unwrap().research;
    assert_eq!(track.selected.as_deref(), Some("pottery"));
    assert_eq!(track.overflow, pottery + writing + 17);
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 0).unwrap();
    let track = &sim.game.players.get(actor).unwrap().research;
    assert_eq!(track.destination.as_deref(), Some("writing"));
    assert_eq!(track.selected.as_deref(), Some("writing"));
    assert_eq!(track.invested("writing"), 0);
    assert_eq!(track.overflow, writing + 17);
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .technologies
            .contains("writing")
    );

    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for run in [&mut sim, &mut replay] {
        research::credit_income(&run.rules, &mut run.game, actor, Technology, 0).unwrap();
        let report = run
            .execute(actor, destination(Technology, "bronze_working"))
            .unwrap();
        let track = &run.game.players.get(actor).unwrap().research;
        assert_eq!(track.invested("mining"), 0);
        assert_eq!(track.overflow, 17);
        research::credit_income(&run.rules, &mut run.game, actor, Technology, 0).unwrap();
        let track = &run.game.players.get(actor).unwrap().research;
        assert_eq!(track.destination.as_deref(), Some("bronze_working"));
        assert_eq!(track.selected.as_deref(), Some("mining"));
        assert_eq!(track.invested("mining"), 17);
        assert_eq!(track.overflow, 0);
        assert!(
            report
                .events
                .iter()
                .any(|event| event == "Researched writing")
        );
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

#[test]
fn replacing_cancelling_and_switching_destinations_preserves_item_work() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.execute(actor, destination(Technology, "writing"))
        .unwrap();
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 600).unwrap();
    sim.execute(actor, destination(Technology, "archery"))
        .unwrap();
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 700).unwrap();

    let cancel = Command::CancelResearchDestination { kind: Technology };
    let view = sim.player_view().unwrap();
    assert!(view.allows(&cancel).unwrap());
    let current = destination(Technology, "archery");
    assert!(!view.allows(&current).unwrap());
    assert_eq!(
        sim.validate(actor, &current),
        Err(Error::Invalid("research destination unavailable".into())),
    );
    sim.execute(actor, cancel.clone()).unwrap();
    assert!(!sim.player_view().unwrap().allows(&cancel).unwrap());
    assert_eq!(
        sim.validate(actor, &cancel),
        Err(Error::Invalid("no research destination to cancel".into())),
    );
    let track = &sim.game.players.get(actor).unwrap().research;
    assert!(track.destination.is_none());
    assert_eq!(track.selected.as_deref(), Some("animal_husbandry"));
    assert_eq!(track.invested("animal_husbandry"), 700);
    assert_eq!(track.invested("pottery"), 600);

    sim.execute(actor, destination(Technology, "writing"))
        .unwrap();
    assert_eq!(
        sim.game
            .players
            .get(actor)
            .unwrap()
            .research
            .selected
            .as_deref(),
        Some("pottery")
    );
    choose_tech(&mut sim, actor, "mining");
    let track = &sim.game.players.get(actor).unwrap().research;
    assert!(track.destination.is_none());
    assert_eq!(track.selected.as_deref(), Some("mining"));
    assert_eq!(track.invested("pottery"), 600);
    assert_eq!(track.invested("animal_husbandry"), 700);
}

#[test]
fn completion_by_eureka_advances_and_scripted_grants_stay_queued_until_the_head() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.execute(actor, destination(Technology, "machinery"))
        .unwrap();
    let mining = sim.rules.technologies["mining"].cost;
    research::credit_income(
        &sim.rules,
        &mut sim.game,
        actor,
        Technology,
        mining * 60 / 100,
    )
    .unwrap();
    research::grant_boost(&sim.rules, &mut sim.game, actor, "mining", Technology).unwrap();
    let track = &sim.game.players.get(actor).unwrap().research;
    assert_eq!(track.selected.as_deref(), Some("wheel"));

    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 500).unwrap();
    grant_research(&sim.rules, &mut sim.game, actor, "engineering", false).unwrap();
    let plan = sim
        .player_view()
        .unwrap()
        .research_destination_quote(Technology, "machinery")
        .unwrap();
    assert!(plan.steps.iter().map(|step| step.key.as_str()).eq([
        "wheel",
        "bronze_working",
        "iron_working",
        "machinery"
    ]));

    grant_research(&sim.rules, &mut sim.game, actor, "machinery", false).unwrap();
    let track = &sim.game.players.get(actor).unwrap().research;
    assert_eq!(track.destination.as_deref(), Some("machinery"));
    assert_eq!(track.selected.as_deref(), Some("wheel"));
    assert_eq!(track.invested("wheel"), 500);
    assert_eq!(
        sim.player_view().unwrap().research_queue(Technology),
        [
            "wheel",
            "bronze_working",
            "engineering",
            "iron_working",
            "machinery"
        ]
    );
    let saved = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    for key in ["wheel", "bronze_working", "iron_working"] {
        grant_research(&replay.rules, &mut replay.game, actor, key, false).unwrap();
    }
    let track = &replay.game.players.get(actor).unwrap().research;
    assert!(track.destination.is_none());
    assert!(track.selected.is_none());
    assert!(track.queue.is_none());
}

#[test]
fn stock_tree_reverses_prerequisite_vectors_without_progress_or_boost_priority() {
    for (kind, destination_key, parents) in [
        (
            Technology,
            "military_science",
            ["siege_tactics", "printing"],
        ),
        (Civic, "reformed_church", ["guilds", "divine_right"]),
    ] {
        let mut sim = simulator();
        let actor = sim.game.active_player;
        let player = sim.game.players.get_mut(actor).unwrap();
        let owned = kind
            .definitions(&sim.rules)
            .keys()
            .filter(|key| key.as_str() != destination_key && !parents.contains(&key.as_str()));
        match kind {
            Technology => {
                player.technologies.extend(owned.cloned());
                player.boosted_techs.insert(parents[1].into());
                player.research.selected = Some(parents[1].into());
                player.research.investments.insert(parents[1].into(), 500);
            }
            Civic => {
                player.civics.extend(owned.cloned());
                player.boosted_civics.insert(parents[1].into());
                player.civic_research.selected = Some(parents[1].into());
                player
                    .civic_research
                    .investments
                    .insert(parents[1].into(), 500);
                player.policies.insert("levee_en_masse".into());
                player.policies.insert("public_works".into());
            }
        }
        let expected = [parents[0], parents[1], destination_key];
        let plan = sim
            .player_view()
            .unwrap()
            .research_destination_quote(kind, destination_key)
            .unwrap();
        assert!(plan.steps.iter().map(|step| step.key.as_str()).eq(expected));
        let mut session = sim.decision_session();
        session
            .execute(actor, destination(kind, destination_key))
            .unwrap();
        assert_eq!(
            session.player_view().unwrap().research_queue(kind),
            expected
        );
        let track = kind.track(session.game().players.get(actor).unwrap());
        assert_eq!(track.invested(parents[1]), 500);
    }
}

#[test]
fn append_keeps_the_current_queue_allocations_and_deduplicates_shared_tasks() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    let start = append_destination(Technology, "bronze_working");
    assert!(c6_sim::action_space::resolves(
        &Obligation::Research,
        &start
    ));
    sim.execute(actor, start).unwrap();
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 537).unwrap();

    let append = append_destination(Technology, "masonry");
    let view = sim.player_view().unwrap();
    let quote = view.research_append_quote(Technology, "masonry").unwrap();
    let expected = ["mining", "bronze_working", "masonry"];
    assert!(
        quote
            .steps
            .iter()
            .map(|step| step.key.as_str())
            .eq(expected)
    );
    assert_eq!(
        quote.steps[0].remaining_cost,
        sim.rules.technologies["mining"].cost - 537
    );
    assert!(view.allows(&append).unwrap());
    assert!(view.action_space().unwrap().contains(&append));
    assert!(
        view.research_append_quote(Technology, "bronze_working")
            .is_none()
    );

    let mut session = sim.decision_session();
    assert_eq!(
        session
            .player_view()
            .unwrap()
            .research_append_quote(Technology, "masonry"),
        Some(quote)
    );
    session.execute(actor, append.clone()).unwrap();
    assert_eq!(
        session.player_view().unwrap().research_queue(Technology),
        expected
    );
    assert!(!session.player_view().unwrap().allows(&append).unwrap());
    assert!(session.execute(actor, append).is_err());
    drop(session);

    choose_tech(&mut sim, actor, "mining");
    assert_eq!(
        sim.player_view().unwrap().research_queue(Technology),
        ["mining"]
    );
    let track = &sim.game.players.get(actor).unwrap().research;
    assert_eq!(track.invested("mining"), 537);
    assert!(track.destination.is_none());
}

#[test]
fn snapshots_restore_legacy_schedule_and_reject_invalid_persisted_tasks() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.execute(actor, destination(Technology, "machinery"))
        .unwrap();
    let snapshot: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let path = format!("/game/players/slots/{}/research/queue", actor.index());
    for invalid in [
        serde_json::json!(["mining", "machinery"]),
        serde_json::json!(["engineering", "machinery"]),
        serde_json::json!(["unknown_technology", "machinery"]),
        serde_json::json!(["wheel"]),
    ] {
        let mut malformed = snapshot.clone();
        *malformed.pointer_mut(&path).unwrap() = invalid;
        assert!(Simulator::from_snapshot_json(sim.rules.clone(), &malformed.to_string()).is_err());
    }
    let mut legacy = snapshot;
    let (track, field) = path.rsplit_once('/').unwrap();
    legacy
        .pointer_mut(track)
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove(field);
    let legacy = Simulator::from_snapshot_json(sim.rules.clone(), &legacy.to_string()).unwrap();
    assert_eq!(
        legacy.player_view().unwrap().research_queue(Technology),
        [
            "mining",
            "bronze_working",
            "iron_working",
            "wheel",
            "engineering",
            "machinery"
        ]
    );
    assert!(
        legacy
            .game
            .players
            .get(actor)
            .unwrap()
            .research
            .queue
            .is_some()
    );
}

#[test]
fn civic_destination_uses_the_existing_free_civic_credit() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civic_research
        .selected = None;
    let civic = destination(Civic, "early_empire");
    assert!(sim.player_view().unwrap().allows(&civic).unwrap());
    assert!(c6_sim::action_space::resolves(&Obligation::Civic, &civic));
    assert!(!c6_sim::action_space::resolves(
        &Obligation::Research,
        &civic
    ));
    assert!(
        sim.player_view()
            .unwrap()
            .research_destination_quote(Civic, "early_empire")
            .unwrap()
            .steps
            .iter()
            .map(|step| step.key.as_str())
            .eq(["code_of_laws", "foreign_trade", "early_empire"])
    );
    let bank = sim.rules.civics["early_empire"].cost + 19;
    research::credit_income(&sim.rules, &mut sim.game, actor, Civic, bank).unwrap();
    sim.game
        .systems
        .congress
        .prize_credits
        .entry(actor)
        .or_default()
        .free_civics = 2;

    let mut live = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    sim.decision_session()
        .execute(actor, civic.clone())
        .unwrap();
    live.execute(actor, civic).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), live.snapshot_json().unwrap());
    let player = sim.game.players.get(actor).unwrap();
    assert!(player.civics.contains("code_of_laws"));
    assert!(!player.civics.contains("foreign_trade"));
    assert_eq!(
        player.civic_research.selected.as_deref(),
        Some("foreign_trade")
    );
    assert_eq!(player.civic_research.overflow, bank);
    assert!(player.research.destination.is_none());

    research::credit_income(&sim.rules, &mut sim.game, actor, Civic, 0).unwrap();
    let player = sim.game.players.get(actor).unwrap();
    assert!(player.civics.contains("foreign_trade"));
    assert!(!player.civics.contains("early_empire"));
    assert_eq!(player.civic_research.overflow, bank);
    assert_eq!(
        sim.game.systems.congress.prize_credits[&actor].free_civics,
        0
    );

    let remaining =
        research::remaining_cost(&sim.rules, &sim.game, actor, Civic, "early_empire").unwrap();
    research::credit_income(&sim.rules, &mut sim.game, actor, Civic, 0).unwrap();
    let player = sim.game.players.get(actor).unwrap();
    assert!(player.civics.contains("early_empire"));
    assert!(player.civic_research.selected.is_none());
    assert!(player.civic_research.destination.is_none());
    assert_eq!(player.civic_research.overflow, bank - remaining);
}

#[test]
fn future_tree_destination_requires_all_unfinished_prerequisites_to_be_disclosed() {
    let initial = simulator();
    let snapshot = initial.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(initial.rules.clone(), &snapshot).unwrap();
    let actor = sim.game.active_player;
    let rng = sim.game.rng.clone();
    let key = "offworld_mission";
    let command = destination(Technology, key);
    let parents = sim.game.research_layout.technologies[key]
        .prerequisites
        .clone();
    let hidden_ancestors: std::collections::BTreeSet<_> = parents
        .iter()
        .flat_map(|key| {
            sim.game.research_layout.technologies[key]
                .prerequisites
                .clone()
        })
        .collect();
    assert!(!hidden_ancestors.is_empty());

    let [technologies, _] = managed_research_matches_live(&mut sim);
    assert!(!technologies.contains(&command));
    assert!(
        sim.player_view()
            .unwrap()
            .research_destination_quote(Technology, key)
            .is_none()
    );
    assert!(sim.validate(actor, &command).is_err());
    research::grant_boost(&sim.rules, &mut sim.game, actor, key, Technology).unwrap();
    for parent in &parents {
        research::grant_boost(&sim.rules, &mut sim.game, actor, parent, Technology).unwrap();
    }
    let [technologies, _] = managed_research_matches_live(&mut sim);
    assert!(!technologies.contains(&command));
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.future_research_node(Technology, key)
            .unwrap()
            .prerequisites,
        parents
    );
    for blocked in [key].into_iter().chain(parents.iter().map(String::as_str)) {
        let node = view.future_research_node(Technology, blocked).unwrap();
        assert!(
            view.research_destination_quote(Technology, blocked)
                .is_none()
        );
        for hidden in &hidden_ancestors {
            assert!(!node.prerequisites.contains(hidden));
        }
    }
    for hidden in &hidden_ancestors {
        assert!(view.future_research_node(Technology, hidden).is_none());
        assert!(
            view.research_destination_quote(Technology, hidden)
                .is_none()
        );
    }
    assert!(
        sim.decision_session()
            .player_view()
            .unwrap()
            .research_destination_quote(Technology, key)
            .is_none()
    );
    let error = sim.validate(actor, &command).unwrap_err();
    assert_eq!(
        sim.decision_session()
            .execute(actor, command.clone())
            .unwrap_err(),
        error,
    );

    for ancestor in &hidden_ancestors {
        research::grant_boost(&sim.rules, &mut sim.game, actor, ancestor, Technology).unwrap();
    }
    let [technologies, _] = managed_research_matches_live(&mut sim);
    assert!(technologies.contains(&command));
    let view = sim.player_view().unwrap();
    let plan = view.research_destination_quote(Technology, key).unwrap();
    assert_eq!(plan.steps.last().unwrap().key, key);
    for required in parents.iter().chain(&hidden_ancestors) {
        let step = plan
            .steps
            .iter()
            .find(|step| step.key == *required)
            .unwrap();
        assert_eq!(
            step.remaining_cost,
            research::remaining_cost(&sim.rules, &sim.game, actor, Technology, required).unwrap(),
        );
    }
    let node = view.future_research_node(Technology, key).unwrap();
    let loaded =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    let replay = loaded.player_view().unwrap();
    assert_eq!(
        replay.future_research_node(Technology, key),
        Some(node.clone())
    );
    assert_eq!(
        replay.research_destination_quote(Technology, key),
        Some(plan.clone())
    );

    let other = sim.game.players.ids().find(|&id| id != actor).unwrap();
    sim.game.active_player = other;
    let other_view = sim.player_view().unwrap();
    assert!(other_view.future_research_node(Technology, key).is_none());
    assert!(
        other_view
            .research_destination_quote(Technology, key)
            .is_none()
    );
    sim.game.active_player = actor;

    // A stock capture leaves research selection and both readouts available.
    let captured = CityId::from_index(0);
    sim.game.systems.pending_captures.insert(
        captured,
        PendingCapture {
            captor: actor,
            previous_owner: other,
        },
    );
    assert!(sim.player_view().unwrap().allows(&command).unwrap());
    assert!(sim.validate(actor, &command).is_ok());
    {
        let managed = sim.decision_session();
        let view = managed.player_view().unwrap();
        assert_eq!(view.future_research_node(Technology, key), Some(node));
        assert_eq!(
            view.research_destination_quote(Technology, key),
            Some(plan.clone())
        );
    }
    sim.game.systems.pending_captures.remove(&captured);
    sim.decision_session().execute(actor, command).unwrap();
    assert_eq!(sim.game.rng, rng);
    assert_eq!(
        sim.game
            .players
            .get(actor)
            .unwrap()
            .research
            .selected
            .as_deref(),
        Some(plan.steps[0].key.as_str())
    );
}

#[test]
fn changing_research_preserves_paused_work_and_replays_after_snapshot() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    choose_tech(&mut sim, actor, "pottery");
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 500).unwrap();
    choose_tech(&mut sim, actor, "mining");
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 300).unwrap();

    let state = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &state).unwrap();
    for run in [&mut sim, &mut replay] {
        choose_tech(run, actor, "pottery");
        let track = &run.game.players.get(actor).unwrap().research;
        assert_eq!(track.selected.as_deref(), Some("pottery"));
        assert_eq!(track.invested("pottery"), 500);
        assert_eq!(track.invested("mining"), 300);
        assert_eq!(track.overflow, 0);
        assert_eq!(
            query::research_cost(&run.rules, &run.game, actor, "pottery", false),
            Some(run.rules.technologies["pottery"].cost - 500),
        );
        choose_tech(run, actor, "mining");
        research::credit_income(&run.rules, &mut run.game, actor, Technology, 100).unwrap();
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

#[test]
fn unselected_boost_keeps_its_credit_when_the_world_era_changes() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    choose_tech(&mut sim, actor, "mining");
    let rng = serde_json::to_string(&sim.game.rng).unwrap();
    let base = sim.rules.technologies["writing"].cost;
    assert!(
        research::grant_boost(&sim.rules, &mut sim.game, actor, "writing", Technology).unwrap()
    );
    assert!(
        !research::grant_boost(&sim.rules, &mut sim.game, actor, "writing", Technology).unwrap()
    );

    sim.game.world.era = Era::Classical;
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.research.selected.as_deref(), Some("mining"));
    assert_eq!(player.research.invested("mining"), 0);
    assert_eq!(player.research.invested("writing"), 1900);
    assert!(player.boosted_techs.contains("writing"));
    assert!(!player.technologies.contains("writing"));
    assert_eq!(
        research::full_cost(&sim.rules, &sim.game, Technology, "writing"),
        Some(base * 80 / 100),
    );
    assert_eq!(
        research::remaining_cost(&sim.rules, &sim.game, actor, Technology, "writing"),
        Some(base * 80 / 100 - 1900),
    );
    assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
}

#[test]
fn full_grant_removes_only_the_granted_work_and_emits_once() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    choose_tech(&mut sim, actor, "pottery");
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 500).unwrap();
    choose_tech(&mut sim, actor, "mining");
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 100).unwrap();
    research::grant_boost(&sim.rules, &mut sim.game, actor, "pottery", Technology).unwrap();

    assert!(grant_research(&sim.rules, &mut sim.game, actor, "pottery", false).unwrap());
    assert!(!grant_research(&sim.rules, &mut sim.game, actor, "pottery", false).unwrap());
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.research.selected.as_deref(), Some("mining"));
    assert_eq!(player.research.invested("pottery"), 0);
    assert_eq!(player.research.invested("mining"), 100);
    assert_eq!(player.research.overflow, 0);
    assert!(player.boosted_techs.contains("pottery"));
    assert_eq!(
        sim.game
            .flow
            .pending_events
            .iter()
            .filter(|event| matches!(event, GameEvent::ResearchCompleted { key, .. } if key == "pottery"))
            .count(),
        1,
    );

    assert!(grant_research(&sim.rules, &mut sim.game, actor, "mining", false).unwrap());
    let player = sim.game.players.get(actor).unwrap();
    assert!(player.research.selected.is_none());
    assert!(player.research.investments.is_empty());
}

#[test]
fn babylon_discovers_unselected_technology_without_moving_other_work() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civilization = "babylon".into();
    player.leader = "hammurabi".into();
    choose_tech(&mut sim, actor, "mining");
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 500).unwrap();

    assert!(
        research::grant_boost(&sim.rules, &mut sim.game, actor, "irrigation", Technology).unwrap()
    );
    assert!(
        !research::grant_boost(&sim.rules, &mut sim.game, actor, "irrigation", Technology).unwrap()
    );
    let player = sim.game.players.get(actor).unwrap();
    assert!(player.technologies.contains("irrigation"));
    assert!(player.boosted_techs.contains("irrigation"));
    assert!(!player.technologies.contains("pottery"));
    assert_eq!(player.research.selected.as_deref(), Some("mining"));
    assert_eq!(player.research.invested("mining"), 500);
    assert_eq!(player.research.invested("irrigation"), 0);
    assert_eq!(player.research.overflow, 0);
}

#[test]
fn civic_overflow_remains_a_decision_and_counts_only_when_spent() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civic_research
        .selected = None;
    let civics = ["code_of_laws", "foreign_trade"];
    let remaining: i32 = civics
        .iter()
        .map(|key| research::remaining_cost(&sim.rules, &sim.game, actor, Civic, key).unwrap())
        .sum();
    let opening_culture = sim
        .game
        .systems
        .culture
        .lifetime_culture
        .get(&actor)
        .copied()
        .unwrap_or_default();
    let total = remaining + 137;
    research::credit_income(&sim.rules, &mut sim.game, actor, Civic, total).unwrap();
    assert_eq!(
        sim.game
            .systems
            .culture
            .lifetime_culture
            .get(&actor)
            .copied()
            .unwrap_or_default(),
        opening_culture
    );

    for key in civics {
        research::select(&sim.rules, &mut sim.game, actor, Civic, key.into()).unwrap();
        research::credit_income(&sim.rules, &mut sim.game, actor, Civic, 0).unwrap();
        let player = sim.game.players.get(actor).unwrap();
        assert!(player.civics.contains(key));
        assert!(player.civic_research.selected.is_none());
        assert_eq!(player.civic_research.invested(key), 0);
    }
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.civic_research.overflow, 137);
    assert_eq!(
        sim.game.systems.culture.lifetime_culture[&actor].hundredths(),
        opening_culture.hundredths() + i64::from(remaining),
    );
}

#[test]
fn signed_stock_overflow_survives_snapshot_and_reaches_the_selected_item() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.game.players.get_mut(actor).unwrap().research.overflow =
        ResearchWork::from_raw_q8(i32::MAX);
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 25).unwrap();
    let wrapped = ResearchWork::from_raw_q8(i32::MIN + 63);
    assert_eq!(
        sim.game.players.get(actor).unwrap().research.overflow,
        wrapped
    );

    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
    choose_tech(&mut sim, actor, "pottery");
    assert_eq!(
        sim.game.players.get(actor).unwrap().research.overflow,
        wrapped
    );
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 0).unwrap();
    let track = &sim.game.players.get(actor).unwrap().research;
    assert_eq!(track.invested_work("pottery"), wrapped);
    assert_eq!(track.overflow, ResearchWork::ZERO);
    let snapshot = sim.snapshot_json().unwrap();
    let replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(replay.game.players.get(actor).unwrap().research, *track);
}

#[test]
fn fractional_civic_work_survives_snapshot_and_accumulates_toward_domestic_tourists() {
    use c6_sim::culture::{domestic_tourists, record_culture};

    let mut sim = simulator();
    let actor = sim.game.active_player;
    let key = "code_of_laws";

    // Opening Inspirations can already contribute to lifetime Culture.
    let opening_culture = sim
        .game
        .systems
        .culture
        .lifetime_culture
        .get(&actor)
        .copied()
        .unwrap_or_default()
        .hundredths();
    let top_up = i32::try_from(9_999 - opening_culture).unwrap();
    record_culture(&mut sim.game, actor, top_up);
    assert_eq!(
        sim.game.systems.culture.lifetime_culture[&actor].hundredths(),
        9_999
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civic_research
        .overflow = ResearchWork::from_raw_q8(2);
    research::credit_income(&sim.rules, &mut sim.game, actor, Civic, 0).unwrap();
    assert_eq!(domestic_tourists(&sim.game, actor), 0);

    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civic_research
        .overflow = ResearchWork::from_raw_q8(1);
    research::credit_income(&sim.rules, &mut sim.game, actor, Civic, 0).unwrap();
    let track = &sim.game.players.get(actor).unwrap().civic_research;
    assert_eq!(track.invested_work(key), ResearchWork::from_raw_q8(3));
    assert_eq!(domestic_tourists(&sim.game, actor), 1);
}

#[test]
fn stock_inspiration_applies_the_dedication_modifier_before_final_rounding() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    let key = "military_tradition";
    let era = sim.game.systems.environment.eras.entry(actor).or_default();
    era.age = Age::Golden;
    era.dedications.insert(Dedication::PenBrushVoice);

    assert_eq!(
        research::full_cost(&sim.rules, &sim.game, Civic, key),
        Some(5000)
    );
    assert!(research::grant_boost(&sim.rules, &mut sim.game, actor, key, Civic).unwrap());
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.civic_research.invested(key), 2400);
}

#[test]
fn late_stock_boosts_use_the_live_price_and_their_stock_rows() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.game.world.era = Era::Future;

    for (kind, key, price, credit) in [
        (Technology, "offworld_mission", 250_000, 99_600),
        (Civic, "near_future_governance", 248_000, 222_800),
    ] {
        assert_eq!(
            research::full_cost(&sim.rules, &sim.game, kind, key),
            Some(price)
        );
        assert!(research::grant_boost(&sim.rules, &mut sim.game, actor, key, kind).unwrap());
        let player = sim.game.players.get(actor).unwrap();
        assert!(!kind.completed(player, key));
        assert_eq!(kind.track(player).invested(key), credit);
        assert_eq!(
            research::remaining_cost(&sim.rules, &sim.game, actor, kind, key),
            Some(price - credit),
        );
    }
}

#[test]
fn explicit_grant_for_a_custom_item_uses_its_whole_price() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    let key = "custom_research";
    let rules = Arc::make_mut(&mut sim.rules);
    let mut definition = rules.technologies["pottery"].clone();
    definition.cost = 5049;
    rules.technologies.insert(key.into(), definition);

    assert!(research::grant_boost(&sim.rules, &mut sim.game, actor, key, Technology).unwrap());
    let player = sim.game.players.get(actor).unwrap();
    assert!(Technology.boosted(player, key));
    assert_eq!(player.research.invested(key), 2000);
}

#[test]
fn a_boost_without_a_stock_row_requires_prerequisites_to_complete() {
    for (key, completes) in [("irrigation", true), ("scenario_research", false)] {
        let mut sim = simulator();
        let actor = sim.game.active_player;
        if !completes {
            let rules = Arc::make_mut(&mut sim.rules);
            let definition = rules.technologies["irrigation"].clone();
            rules.technologies.insert(key.into(), definition);
        }
        let price = research::full_cost(&sim.rules, &sim.game, Technology, key).unwrap();
        let player = sim.game.players.get_mut(actor).unwrap();
        assert!(!player.technologies.contains("pottery"));
        player.research.investments.insert(key.into(), price - 100);

        assert!(research::grant_boost(&sim.rules, &mut sim.game, actor, key, Technology).unwrap());
        let player = sim.game.players.get(actor).unwrap();
        assert!(Technology.boosted(player, key));
        assert_eq!(Technology.completed(player, key), completes);
        assert_eq!(
            player.research.invested(key),
            if completes { 0 } else { price }
        );
    }
}

#[test]
fn a_deferred_free_civic_preserves_banked_culture() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civic_research
        .selected = None;
    let amount = sim.rules.civics["code_of_laws"].cost + 19;
    research::credit_income(&sim.rules, &mut sim.game, actor, Civic, amount).unwrap();
    sim.game
        .systems
        .congress
        .prize_credits
        .entry(actor)
        .or_default()
        .free_civics = 1;

    sim.execute(
        actor,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
    let player = sim.game.players.get(actor).unwrap();
    assert!(player.civics.contains("code_of_laws"));
    assert_eq!(player.civic_research.overflow, amount);
    assert_eq!(
        sim.game.systems.congress.prize_credits[&actor].free_civics,
        0
    );
}

#[test]
fn future_tech_requires_a_new_choice_and_stacks_project_production() {
    use c6_sim::{
        model::{City, Production},
        space_race::SpaceProject,
    };

    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.game.world.era = Era::Future;
    let key = "future_tech";
    let price = sim.rules.technologies[key].cost;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(
            sim.rules
                .technologies
                .keys()
                .filter(|item| item.as_str() != key)
                .cloned(),
        );

    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 2 * price + 19).unwrap();
    assert!(!research::grant_boost(&sim.rules, &mut sim.game, actor, key, Technology).unwrap());

    let first_cycle = destination(Technology, key);
    sim.execute(actor, first_cycle.clone()).unwrap();
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 0).unwrap();
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(Technology.repeatable_completions(player), 1);
    assert!(player.research.selected.is_none());
    assert!(player.research.destination.is_none());
    assert_eq!(player.research.overflow, price + 19);
    assert!(sim.validate(actor, &first_cycle).is_err());
    assert!(
        sim.validate(actor, &append_destination(Technology, key))
            .is_err()
    );
    assert_eq!(
        research::remaining_cost(&sim.rules, &sim.game, actor, Technology, key),
        Some(price),
    );

    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for run in [&mut sim, &mut replay] {
        run.execute(
            actor,
            Command::ChooseResearch {
                technology: key.into(),
            },
        )
        .unwrap();
        research::credit_income(&run.rules, &mut run.game, actor, Technology, 0).unwrap();
        let player = run.game.players.get(actor).unwrap();
        assert_eq!(Technology.repeatable_completions(player), 2);
        assert!(player.research.selected.is_none());
        assert_eq!(player.research.overflow, 19);
        assert_eq!(
            run.game.flow.pending_events
                .iter()
                .filter(|event| matches!(event, GameEvent::ResearchCompleted { key, .. } if key == "future_tech"))
                .count(),
            1,
        );
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );

    choose_tech(&mut sim, actor, key);
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(Technology.repeatable_completions(player), 2);
    assert_eq!(player.research.selected.as_deref(), Some(key));
    assert_eq!(player.research.invested(key), 0);
    assert_eq!(player.research.overflow, 19);
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 0).unwrap();
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.research.invested(key), 19);

    let city = sim.game.cities.insert(City {
        owner: actor,
        production: Some(Production::Project("campus_research_grants".into())),
        ..City::default()
    });
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, 100),
        109
    );
    sim.game
        .systems
        .congress
        .bonuses
        .entry(actor)
        .or_default()
        .space_production_percent = 15;
    sim.game.cities.get_mut(city).unwrap().production = Some(Production::Project(
        SpaceProject::EarthSatellite.key().into(),
    ));
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, 100),
        124
    );
    sim.game.cities.get_mut(city).unwrap().production =
        Some(Production::Building("monument".into()));
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, 100),
        100
    );
}

#[test]
fn each_future_civic_completion_grants_title_and_favor_and_contributes_score() {
    let mut sim = simulator();
    let actor = PlayerId(1);
    let player = sim.game.players.get(actor).unwrap();
    let titles = player.governor_titles;
    let favor = player.diplomatic_favor;
    sim.game.turn = sim.game.world.turn_limit;
    let rival = PlayerId(0);
    assert!(grant_research(&sim.rules, &mut sim.game, actor, "pottery", false).unwrap());
    assert!(grant_research(&sim.rules, &mut sim.game, actor, "code_of_laws", true).unwrap());
    sim.game.players.get_mut(rival).unwrap().era_score = 4;
    assert_eq!(
        c6_sim::systems::victories(&sim.rules, &sim.game)[0].player,
        actor
    );
    sim.game.players.get_mut(rival).unwrap().era_score = 5;
    assert_eq!(
        c6_sim::systems::victories(&sim.rules, &sim.game)[0].player,
        rival
    );

    for cycle in 1..=2 {
        assert!(grant_research(&sim.rules, &mut sim.game, actor, "future_civic", true).unwrap());
        let player = sim.game.players.get(actor).unwrap();
        assert_eq!(Civic.repeatable_completions(player), u64::from(cycle));
        assert_eq!(player.governor_titles, titles + cycle);
        assert_eq!(player.diplomatic_favor, favor + 50 * cycle as i32);
    }
    sim.game.players.get_mut(rival).unwrap().era_score = 10;
    assert_eq!(
        c6_sim::systems::victories(&sim.rules, &sim.game)[0].player,
        actor
    );
    sim.game.players.get_mut(rival).unwrap().era_score = 11;
    assert_eq!(
        c6_sim::systems::victories(&sim.rules, &sim.game)[0].player,
        rival
    );

    for _ in 0..2 {
        assert!(grant_research(&sim.rules, &mut sim.game, actor, "future_tech", false).unwrap());
    }
    sim.game.players.get_mut(rival).unwrap().era_score = 14;
    assert_eq!(
        c6_sim::systems::victories(&sim.rules, &sim.game)[0].player,
        actor
    );
    sim.game.players.get_mut(rival).unwrap().era_score = 15;
    assert_eq!(
        c6_sim::systems::victories(&sim.rules, &sim.game)[0].player,
        rival
    );
}

#[test]
fn future_civic_spends_one_cycle_per_allocation() {
    use c6_sim::congress::{ScoredCompetition, ScoredKind};

    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.game.world.era = Era::Future;
    sim.game.systems.congress.scored.push(ScoredCompetition {
        kind: ScoredKind::NobelPeace,
        opened: sim.game.turn,
        deadline: sim.game.turn + 30,
        members: vec![actor],
        scores: [(actor, 0)].into(),
        last_scored_turn: sim.game.turn,
        resolved: false,
    });
    let key = "future_civic";
    let definition = &sim.rules.civics[key];
    let price = definition.cost;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civic_research.selected = None;
    player
        .civics
        .extend(sim.game.research_layout.civics[key].prerequisites.clone());
    research::credit_income(&sim.rules, &mut sim.game, actor, Civic, 2 * price + 13).unwrap();
    let favor = sim.game.players.get(actor).unwrap().diplomatic_favor;
    for cycle in 1..=2 {
        sim.execute(actor, Command::ChooseCivic { civic: key.into() })
            .unwrap();
        research::credit_income(&sim.rules, &mut sim.game, actor, Civic, 0).unwrap();
        let player = sim.game.players.get(actor).unwrap();
        assert_eq!(Civic.repeatable_completions(player), cycle as u64);
        assert!(player.civic_research.selected.is_none());
        assert_eq!(player.civic_research.overflow, (2 - cycle) * price + 13);
        assert_eq!(player.diplomatic_favor, favor + cycle * 50);
        assert_eq!(sim.game.systems.congress.scored[0].scores[&actor], 0);
        assert_eq!(
            sim.game.flow.pending_events
                .iter()
                .filter(|event| matches!(event, GameEvent::ResearchCompleted { key, civic: true, .. } if key == "future_civic"))
                .count(),
            1
        );
    }
}

fn opening_foundation(sim: &Simulator) -> (PlayerId, Command) {
    let actor = sim.game.active_player;
    let option = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .unwrap();
    (
        actor,
        Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        },
    )
}

#[test]
fn sailing_requires_passable_water_next_to_the_city_in_a_body_of_at_least_ten_tiles() {
    use c6_sim::model::{Feature, Terrain};

    for (water_tiles, shore_ice, expected) in
        [(9, false, false), (10, true, false), (10, false, true)]
    {
        let mut sim = simulator();
        let (actor, command) = opening_foundation(&sim);
        let Command::FoundCity { settler, .. } = &command else {
            unreachable!();
        };
        let center = sim.game.units.get(*settler).unwrap().plot;
        let board = &mut sim.game.board;
        let old_water: Vec<_> = board
            .ids()
            .filter(|&plot| board.get(plot).is_some_and(query::is_water))
            .collect();
        for plot in old_water {
            let tile = board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Grassland;
            tile.feature = None;
            tile.resource = None;
        }
        let shore = board.neighbors(center)[0];
        let mut water = vec![shore];
        let mut next = 0;
        while water.len() < water_tiles {
            for plot in board.neighbors(water[next]) {
                if board.distance(center, plot).unwrap() >= 2 && !water.contains(&plot) {
                    water.push(plot);
                    if water.len() == water_tiles {
                        break;
                    }
                }
            }
            next += 1;
        }
        let offshore_ice = *water.last().unwrap();
        for plot in water {
            let tile = board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Coast;
            tile.feature =
                (plot == offshore_ice || (plot == shore && shore_ice)).then_some(Feature::Ice);
            tile.resource = None;
            tile.hills = false;
        }

        let report = sim.execute(actor, command).unwrap();
        assert_eq!(
            Technology.boosted(sim.game.players.get(actor).unwrap(), "sailing"),
            expected
        );
        assert_eq!(
            report
                .events
                .iter()
                .any(|event| event == "Research boost: sailing"),
            expected
        );
    }
}

fn harvest_for_growth(sim: &mut Simulator, actor: PlayerId, city: CityId) -> Command {
    use c6_sim::{
        MovementPoints,
        city_economy::{FoodBank, growth_threshold_for_game},
        model::{Terrain, Unit},
    };

    let state = sim.game.cities.get(city).unwrap();
    let plot = *state
        .territory
        .iter()
        .find(|&&plot| {
            plot != state.plot
                && sim.game.board.get(plot).unwrap().district.is_none()
                && !sim.game.units.iter().any(|(_, unit)| unit.plot == plot)
        })
        .unwrap();
    let threshold = growth_threshold_for_game(&sim.game, state.population);
    sim.game.cities.get_mut(city).unwrap().food = FoodBank::from_hundredths(threshold);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.feature = None;
    tile.improvement = None;
    tile.resource = Some("wheat".into());
    let builder = sim.game.units.insert(Unit {
        owner: actor,
        kind: "builder".into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 1,
        ..Default::default()
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.units.push(builder);
    player.technologies.insert(
        sim.rules.resources["wheat"]
            .harvest
            .as_ref()
            .unwrap()
            .technology
            .clone(),
    );
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    Command::HarvestResource {
        builder,
        city: Some(city),
    }
}

#[test]
fn food_harvest_dispatches_population_inspirations_in_stock_order() {
    for (before, expected) in [
        (4, &[][..]),
        (5, &["early_empire"][..]),
        (9, &["early_empire", "civil_service"][..]),
        (14, &["early_empire", "civil_service", "urbanization"][..]),
    ] {
        let mut sim = simulator();
        let (actor, command) = opening_foundation(&sim);
        sim.execute(actor, command).unwrap();
        let city = sim.game.players.get(actor).unwrap().cities[0];
        sim.game.cities.get_mut(city).unwrap().population = before;
        let harvest = harvest_for_growth(&mut sim, actor, city);
        let report = sim.execute(actor, harvest).unwrap();
        let keys = ["early_empire", "civil_service", "urbanization"];
        assert_eq!(sim.game.cities.get(city).unwrap().population, before + 1);
        assert!(
            report
                .events
                .iter()
                .filter_map(|event| event.strip_prefix("Research boost: "))
                .filter(|key| keys.contains(key))
                .eq(expected.iter().copied()),
            "{:?}",
            report.events
        );
        let player = sim.game.players.get(actor).unwrap();
        for key in keys {
            assert_eq!(Civic.boosted(player, key), expected.contains(&key));
        }
    }
}

#[test]
fn population_inspiration_completes_unselected_early_empire_without_foreign_trade() {
    let mut sim = simulator();
    let (actor, command) = opening_foundation(&sim);
    sim.execute(actor, command).unwrap();
    let key = "early_empire";
    let price = research::full_cost(&sim.rules, &sim.game, Civic, key).unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    let city = player.cities[0];
    player.civic_research.selected = Some("code_of_laws".into());
    player.civic_research.overflow = 13.into();
    player
        .civic_research
        .investments
        .insert("code_of_laws".into(), 125);
    let expected_research = player.civic_research.clone();
    // Seed a saved balance to test the completion rule with a missing prerequisite.
    player
        .civic_research
        .investments
        .insert(key.into(), price - 1000);
    let saved = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();

    let choose = Command::ChooseCivic { civic: key.into() };
    assert_eq!(
        sim.validate(actor, &choose),
        Err(Error::Invalid("civic unavailable".into()))
    );
    sim.game.cities.get_mut(city).unwrap().population = 5;
    let harvest = harvest_for_growth(&mut sim, actor, city);
    let culture = sim
        .game
        .systems
        .culture
        .lifetime_culture
        .get(&actor)
        .copied()
        .unwrap_or_default();
    let report = sim.decision_session().execute(actor, harvest).unwrap();

    let player = sim.game.players.get(actor).unwrap();
    assert!(Civic.boosted(player, key));
    assert!(Civic.completed(player, key));
    assert!(!Civic.completed(player, "foreign_trade"));
    assert_eq!(player.civic_research, expected_research);
    assert_eq!(
        sim.game.systems.culture.lifetime_culture[&actor].hundredths(),
        culture.hundredths() + 1000
    );
    let expected_events = [
        "Research boost: early_empire",
        "Completed civic early_empire",
    ];
    assert!(
        report
            .events
            .iter()
            .map(String::as_str)
            .filter(|event| expected_events.contains(event))
            .eq(expected_events)
    );
}

#[test]
fn city_foundation_uses_total_population_without_replaying_larger_cities() {
    use c6_sim::{MovementPoints, model::Unit};

    let mut sim = simulator();
    let (actor, command) = opening_foundation(&sim);
    sim.execute(actor, command).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    sim.game.cities.get_mut(city).unwrap().population = 15;
    choose_tech(&mut sim, actor, "pottery");
    let player = sim.game.players.get(actor).unwrap();
    assert!(!Civic.boosted(player, "early_empire"));
    assert!(!Civic.boosted(player, "civil_service"));
    assert!(!Civic.boosted(player, "urbanization"));
    let plot = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.owner.is_none()
                && query::is_passable_land(tile)
                && sim.game.board.distance(center, plot) == Some(4)
                && c6_sim::geography::natural_wonder_at(&sim.game, plot).is_none()
                && !sim.game.units.iter().any(|(_, unit)| unit.plot == plot)
        })
        .unwrap();
    let settler = sim.game.units.insert(Unit {
        owner: actor,
        kind: "settler".into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(settler);
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Second city".into(),
        },
    )
    .unwrap();
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.cities.len(), 2);
    assert!(Civic.boosted(player, "early_empire"));
    assert!(!Civic.boosted(player, "civil_service"));
    assert!(!Civic.boosted(player, "urbanization"));
}

#[test]
fn city_transfer_checks_initial_placement_and_restored_population() {
    use c6_sim::{engine::transfer_city, setup::StartEra};

    for (start, original, expected) in [
        (
            StartEra::Modern,
            4,
            ["early_empire", "civil_service"].as_slice(),
        ),
        (
            StartEra::Ancient,
            15,
            ["early_empire", "civil_service", "urbanization"].as_slice(),
        ),
    ] {
        let mut sim = simulator();
        let (owner, command) = opening_foundation(&sim);
        sim.execute(owner, command).unwrap();
        let city = sim.game.players.get(owner).unwrap().cities[0];
        let recipient = sim
            .game
            .players
            .iter()
            .find_map(|(id, player)| {
                (id != owner && player.kind == PlayerKind::Major).then_some(id)
            })
            .unwrap();
        sim.game.world.start_era = start;
        sim.game.cities.get_mut(city).unwrap().population = original;

        transfer_city(&sim.rules, &mut sim.game, city, recipient).unwrap();

        let state = sim.game.cities.get(city).unwrap();
        assert_eq!(state.owner, recipient);
        assert_eq!(state.population, original);
        let player = sim.game.players.get(recipient).unwrap();
        for key in ["early_empire", "civil_service", "urbanization"] {
            assert_eq!(Civic.boosted(player, key), expected.contains(&key));
        }
        assert!(!Technology.boosted(player, "sailing"));
    }
}

#[test]
fn population_inspiration_can_complete_research_before_city_border_growth() {
    use c6_sim::{
        city_economy::{BorderCulture, FoodBank, growth_threshold_for_game},
        model::Production,
    };

    let mut sim = simulator();
    let (actor, command) = opening_foundation(&sim);
    sim.execute(actor, command).unwrap();
    let [rival, free_cities] = [PlayerKind::Major, PlayerKind::FreeCities].map(|kind| {
        sim.game
            .players
            .iter()
            .find_map(|(id, player)| (id != actor && player.kind == kind).then_some(id))
            .unwrap()
    });
    let city = sim.game.players.get(actor).unwrap().cities[0];
    assert!(grant_research(&sim.rules, &mut sim.game, actor, "code_of_laws", true).unwrap());
    sim.execute(
        actor,
        Command::SetPolicies {
            policies: vec!["discipline".into(), "god_king".into()],
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
    )
    .unwrap();
    for owner in [actor, rival] {
        let player = sim.game.players.get_mut(owner).unwrap();
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    let key = "early_empire";
    let price = research::full_cost(&sim.rules, &sim.game, Civic, key).unwrap();
    let prerequisites = sim.rules.civics[key].prerequisites.clone();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civics.extend(prerequisites);
    player.civic_research.selected = Some(key.into());
    player
        .civic_research
        .investments
        .insert(key.into(), price - 1_000);
    let growth_threshold = growth_threshold_for_game(&sim.game, 5);
    let state = sim.game.cities.get_mut(city).unwrap();
    state.population = 5;
    state.food = FoodBank::from_hundredths(growth_threshold + 3_000);
    sim.game
        .systems
        .city_economy
        .cities
        .entry(city)
        .or_default()
        .border_culture = BorderCulture::from_hundredths(10_000);

    sim.execute(actor, Command::EndTurn).unwrap();
    sim.execute(rival, Command::EndTurn).unwrap();
    let report = sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().population, 6);
    let boost = report
        .events
        .iter()
        .position(|event| event == "Research boost: early_empire");
    let completed = report
        .events
        .iter()
        .position(|event| event == "Completed civic early_empire");
    let expanded = report
        .events
        .iter()
        .position(|event| event.starts_with(&format!("City {} expanded to plot ", city.0)));
    assert!(
        matches!((boost, completed, expanded), (Some(a), Some(b), Some(c)) if a < b && b < c),
        "{:?}",
        report.events
    );
}

#[test]
fn field_upgrade_dispatches_unit_creation_before_restoring_its_formation() {
    use c6_sim::{MovementPoints, model::Unit, tactics};

    let mut sim = simulator();
    let (actor, command) = opening_foundation(&sim);
    sim.execute(actor, command).unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    let city = player.cities[0];
    let warrior = player.units[0];
    player.technologies.insert("archery".into());
    player.gold.set_cents(100_000);
    let center = sim.game.cities.get(city).unwrap().plot;
    let other_plots: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&plot| {
            plot != center
                && query::is_passable_land(sim.game.board.get(plot).unwrap())
                && !sim.game.units.iter().any(|(_, state)| state.plot == plot)
        })
        .take(5)
        .collect();
    let (slinger, second_corps) = {
        let mut place = |kind: &str, plot| {
            let id = sim.game.units.insert(Unit {
                owner: actor,
                kind: kind.into(),
                plot,
                hp: 100,
                movement: MovementPoints::from_whole(2),
                ..Default::default()
            });
            sim.game.players.get_mut(actor).unwrap().units.push(id);
            id
        };
        let slinger = place("slinger", center);
        place("archer", other_plots[0]);
        let second_corps = place("warrior", other_plots[1]);
        place("archer", other_plots[2]);
        for &plot in &other_plots[3..] {
            place("warrior", plot);
        }
        (slinger, second_corps)
    };
    for id in [warrior, slinger, second_corps] {
        sim.game
            .systems
            .tactics
            .units
            .entry(id)
            .or_default()
            .formation = 2;
    }
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let report = sim
        .execute(actor, Command::UpgradeUnit { unit: slinger })
        .unwrap();
    assert!(
        report
            .events
            .iter()
            .filter_map(|event| event.strip_prefix("Research boost: "))
            .eq(["machinery", "mobilization"]),
        "{:?}",
        report.events
    );
    let player = sim.game.players.get(actor).unwrap();
    assert!(Technology.boosted(player, "machinery"));
    assert!(Civic.boosted(player, "mobilization"));
    assert!(!Civic.boosted(player, "mercenaries"));
    assert!(player.units.iter().copied().any(|id| {
        sim.game
            .units
            .get(id)
            .is_some_and(|unit| unit.kind == "archer")
            && tactics::formation(&sim.game, id) == 2
    }));
}

#[test]
fn unit_transfer_checks_the_recipient_roster_immediately() {
    use c6_sim::engine::transfer_unit;

    let mut sim = simulator();
    let recipient = sim.game.active_player;
    let player = sim.game.players.get_mut(recipient).unwrap();
    player.civilization = "babylon".into();
    player.leader = "hammurabi".into();
    let source = sim
        .game
        .players
        .ids()
        .find(|&actor| actor != recipient)
        .unwrap();
    let [owned, foreign] = [recipient, source].map(|actor| {
        let id = sim
            .game
            .players
            .get(actor)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|&id| sim.game.units.get(id).unwrap().kind == "warrior")
            .unwrap();
        sim.game.units.get_mut(id).unwrap().kind = "archer".into();
        id
    });

    let mut second_archer = sim.game.units.get(owned).unwrap().clone();
    second_archer.plot = sim.game.board.neighbors(second_archer.plot)[0];
    let second_archer = sim.game.units.insert(second_archer);
    sim.game
        .players
        .get_mut(recipient)
        .unwrap()
        .units
        .push(second_archer);
    assert!(!Technology.boosted(sim.game.players.get(recipient).unwrap(), "machinery"));
    transfer_unit(&sim.rules, &mut sim.game, foreign, recipient).unwrap();
    let player = sim.game.players.get(recipient).unwrap();
    assert!(player.units.contains(&owned) && player.units.contains(&foreign));
    assert!(Technology.boosted(player, "machinery"));
    assert!(Technology.completed(player, "machinery"));
    assert!(sim.game.flow.pending_events.iter().any(|event| {
        matches!(event, GameEvent::ResearchCompleted { actor, key, civic: false }
            if *actor == recipient && key == "machinery")
    }));
    assert!(!Technology.boosted(sim.game.players.get(source).unwrap(), "machinery"));
}
