use c6_sim::{
    Simulator,
    content::stock_ruleset,
    diplomacy::{self as d, Alliance, AllianceKind, Command, Terms},
    ids::PlayerId,
    model::{Diplomacy, Game},
    query::recurring_science_percent,
    research::{self, ResearchKind},
    research_boosts::Historical,
    setup::{GameConfig, GameSpeed, new_game},
};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const C: PlayerId = PlayerId(2);
const ALL_SPEEDS: [(GameSpeed, u32); 5] = [
    (GameSpeed::Online, 15),
    (GameSpeed::Quick, 20),
    (GameSpeed::Standard, 30),
    (GameSpeed::Epic, 45),
    (GameSpeed::Marathon, 90),
];

fn fixture(game_speed: GameSpeed) -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            game_speed,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() {
        player.civilization = "rome".into();
        player.leader = "trajan".into();
        player.met.extend([A, B, C]);
        player.civics.insert("civil_service".into());
    }
    Simulator::new(rules.into(), game).unwrap()
}

fn record(game: &Game) -> &Alliance {
    &game.systems.diplomacy.alliances[&Diplomacy::key(A, B)]
}

fn record_mut(game: &mut Game) -> &mut Alliance {
    game.systems
        .diplomacy
        .alliances
        .get_mut(&Diplomacy::key(A, B))
        .unwrap()
}

fn seed_alliance(game: &mut Game, kind: AllianceKind, experience: u32) {
    game.systems.diplomacy.alliances.insert(
        Diplomacy::key(A, B),
        Alliance {
            a: A,
            b: B,
            kind,
            experience,
            until: game.turn + 100,
            boost_elapsed: 0,
        },
    );
}

fn advance(sim: &mut Simulator) {
    sim.game.turn += 1;
    d::on_round(&sim.rules, &mut sim.game);
}

fn negotiate(sim: &mut Simulator, terms: Terms) {
    let offer = sim.game.systems.diplomacy.offers.len() as u32;
    let proposal = d::legal_commands(&sim.rules, &sim.game, A)
        .into_iter()
        .find(|command| {
            matches!(command, Command::Propose { target: B, give, receive, .. }
                if *give == terms && *receive == terms)
        })
        .expect("the treaty can be proposed at the current Game Speed");
    d::apply_checked(&sim.rules, &mut sim.game, A, proposal).unwrap();
    d::apply_checked(
        &sim.rules,
        &mut sim.game,
        B,
        Command::Respond {
            offer,
            accept: true,
        },
    )
    .unwrap();
}

#[test]
fn shared_point_thresholds_drive_visibility_history_and_participant_progress() {
    let key = Diplomacy::key(A, B);
    for (speed, _) in ALL_SPEEDS {
        let mut sim = fixture(speed);
        seed_alliance(&mut sim.game, AllianceKind::Military, 7899);
        assert!(!d::alliance_shared_visibility(&sim.game, A, B));
        advance(&mut sim);
        assert_eq!(record(&sim.game).experience, 7999);
        let before = d::observe(&sim.rules, &sim.game, A);
        assert_eq!(before.alliance_progress[&key].level, 1);
        assert_eq!(
            before.alliance_progress[&key].next_level_threshold,
            Some(8000)
        );
        assert!(!d::alliance_shared_visibility(&sim.game, A, B));
        advance(&mut sim);
        assert!(d::alliance_shared_visibility(&sim.game, A, B));
        assert!(d::alliance_shared_visibility(&sim.game, B, A));
        advance(&mut sim);
        for actor in [A, B] {
            let view = d::observe(&sim.rules, &sim.game, actor);
            assert_eq!(view.alliances[&key].experience, 8199);
            assert_eq!(view.alliance_progress[&key].level, 2);
            assert_eq!(
                view.alliance_progress[&key].next_level_threshold,
                Some(24000)
            );
            assert_eq!(view.alliance_progress[&key].eureka_interval, None);
            assert_eq!(
                sim.game.systems.research_boosts.players[&actor].counters
                    [&Historical::AllianceLevelTwo],
                1
            );
        }
        assert!(
            d::observe(&sim.rules, &sim.game, C)
                .alliance_progress
                .is_empty()
        );
        assert!(
            sim.game
                .systems
                .research_boosts
                .players
                .get(&C)
                .is_none_or(|history| !history
                    .counters
                    .contains_key(&Historical::AllianceLevelTwo))
        );

        record_mut(&mut sim.game).experience = 23999;
        assert!(!d::alliance_free_promotion(&sim.game, A));
        advance(&mut sim);
        assert!(d::alliance_free_promotion(&sim.game, A));
        let progress = d::observe(&sim.rules, &sim.game, A).alliance_progress[&key];
        assert_eq!(progress.level, 3);
        assert_eq!(progress.next_level_threshold, None);
    }
}

#[test]
fn eureka_opportunities_follow_speed_and_check_eligible_donors_in_both_directions() {
    for (speed, interval) in ALL_SPEEDS {
        let mut sim = fixture(speed);
        seed_alliance(&mut sim.game, AllianceKind::Research, 7900);
        sim.game
            .players
            .get_mut(A)
            .unwrap()
            .technologies
            .insert("pottery".into());
        research::grant_boost(
            &sim.rules,
            &mut sim.game,
            B,
            "mining",
            ResearchKind::Technology,
        )
        .unwrap();
        assert_eq!(d::research_alliance_eureka_interval(&sim.game), interval);
        assert_eq!(record(&sim.game).progress(&sim.game).eureka_interval, None);
        let starting_rng = serde_json::to_value(&sim.game.rng).unwrap();

        for elapsed in 1..interval {
            advance(&mut sim);
            assert_eq!(record(&sim.game).boost_elapsed, elapsed);
        }
        let key = Diplomacy::key(A, B);
        let view = d::observe(&sim.rules, &sim.game, A);
        assert_eq!(view.alliance_progress[&key].eureka_interval, Some(interval));
        assert_eq!(serde_json::to_value(&sim.game.rng).unwrap(), starting_rng);
        assert!(
            !sim.game
                .players
                .get(A)
                .unwrap()
                .boosted_techs
                .contains("mining")
        );
        assert!(
            !sim.game
                .players
                .get(B)
                .unwrap()
                .boosted_techs
                .contains("pottery")
        );
        advance(&mut sim);
        assert_eq!(record(&sim.game).boost_elapsed, 0);
        for (actor, tech) in [(A, "mining"), (B, "pottery")] {
            let player = sim.game.players.get(actor).unwrap();
            assert!(player.boosted_techs.contains(tech));
            let cost =
                research::full_cost(&sim.rules, &sim.game, ResearchKind::Technology, tech).unwrap();
            assert_eq!(player.research.invested(tech), cost * 40 / 100);
        }
    }

    let mut sim = fixture(GameSpeed::Standard);
    sim.game.systems.environment.speed_percent = 1;
    seed_alliance(&mut sim.game, AllianceKind::Research, 8000);
    assert_eq!(d::research_alliance_eureka_interval(&sim.game), 1);
    let starting_rng = serde_json::to_value(&sim.game.rng).unwrap();
    advance(&mut sim);
    assert_eq!(record(&sim.game).boost_elapsed, 0);
    assert_eq!(serde_json::to_value(&sim.game.rng).unwrap(), starting_rng);
}

#[test]
fn expired_alliance_resumes_experience_and_clock_after_checked_renewal_and_snapshot() {
    let mut sim = fixture(GameSpeed::Online);
    let friendship = Terms {
        friendship: true,
        ..Default::default()
    };
    let research_alliance = Terms {
        alliance: Some(AllianceKind::Research),
        ..Default::default()
    };
    negotiate(&mut sim, friendship.clone());
    negotiate(&mut sim, research_alliance.clone());
    let expiry = record(&sim.game).until;
    sim.game.turn = expiry - 1;
    let alliance = record_mut(&mut sim.game);
    alliance.experience = 8100;
    alliance.boost_elapsed = 14;
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .technologies
        .insert("pottery".into());
    advance(&mut sim);
    let progress = record(&sim.game).progress(&sim.game);
    assert!(!progress.active);
    assert_eq!(progress.level, 2);
    assert_eq!(progress.eureka_interval, None);
    assert_eq!(record(&sim.game).boost_elapsed, 14);
    assert!(
        !sim.game
            .players
            .get(B)
            .unwrap()
            .boosted_techs
            .contains("pottery")
    );

    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for run in [&mut sim, &mut restored] {
        assert_eq!(record(&run.game).experience, 8100);
        assert_eq!(record(&run.game).boost_elapsed, 14);
        negotiate(run, friendship.clone());
        negotiate(run, research_alliance.clone());
        advance(run);
        assert_eq!(record(&run.game).experience, 8200);
        assert_eq!(record(&run.game).boost_elapsed, 0);
        assert!(
            run.game
                .players
                .get(B)
                .unwrap()
                .boosted_techs
                .contains("pottery")
        );
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );

    let mut view = serde_json::to_value(d::observe(&sim.rules, &sim.game, A)).unwrap();
    view.as_object_mut().unwrap().remove("alliance_progress");
    let old_view: d::Observation = serde_json::from_value(view).unwrap();
    assert!(old_view.alliance_progress.is_empty());
}

#[test]
fn level_three_science_applies_when_partners_share_research_or_catch_up() {
    let mut sim = fixture(GameSpeed::Epic);
    seed_alliance(&mut sim.game, AllianceKind::Research, 23999);
    for actor in [A, B] {
        sim.game.players.get_mut(actor).unwrap().research.selected = Some("pottery".into());
        assert_eq!(d::alliance_science_percent(&sim.game, actor), 0);
    }
    let base = [A, B].map(|actor| recurring_science_percent(&sim.rules, &sim.game, actor));
    advance(&mut sim);
    for (actor, percent) in [A, B].into_iter().zip(base) {
        assert_eq!(
            recurring_science_percent(&sim.rules, &sim.game, actor),
            percent + 10
        );
    }

    let a = sim.game.players.get_mut(A).unwrap();
    a.research.selected = Some("mining".into());
    assert_eq!(d::alliance_science_percent(&sim.game, A), 0);
    assert_eq!(d::alliance_science_percent(&sim.game, B), 0);
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .technologies
        .insert("pottery".into());
    assert_eq!(d::alliance_science_percent(&sim.game, B), 10);

    sim.game.diplomacy.relation_mut(A, B).at_war = true;
    assert_eq!(d::alliance_science_percent(&sim.game, A), 0);
    assert_eq!(d::alliance_science_percent(&sim.game, B), 0);
}
