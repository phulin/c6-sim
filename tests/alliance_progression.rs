use c6_sim::{
    Simulator,
    action_space::ActionFamily,
    content::stock_ruleset,
    diplomacy::{self as d, Alliance, AllianceKind, Command, Terms},
    engine::GameEvent,
    ids::{CityId, PlayerId},
    model::{City, Diplomacy, Game, TradeRoute, Unit},
    query::recurring_science_percent,
    research::{self, ResearchKind},
    research_boosts::Historical,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const C: PlayerId = PlayerId(2);
const STOCK_SPEEDS: [(GameSpeed, u32, u32, u32); 5] = [
    (GameSpeed::Online, 20, 4000, 12000),
    (GameSpeed::Quick, 25, 5350, 16075),
    (GameSpeed::Standard, 30, 8000, 24000),
    (GameSpeed::Epic, 40, 12000, 36000),
    (GameSpeed::Marathon, 60, 24000, 72000),
];

fn fixture(game_speed: GameSpeed) -> Simulator {
    fixture_with_rules(stock_ruleset(), game_speed)
}

fn fixture_with_rules(rules: Ruleset, game_speed: GameSpeed) -> Simulator {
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

fn form(sim: &mut Simulator, kind: AllianceKind) {
    negotiate(
        sim,
        Terms {
            friendship: true,
            ..Default::default()
        },
    );
    negotiate(
        sim,
        Terms {
            alliance: Some(kind),
            ..Default::default()
        },
    );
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

fn add_city(game: &mut Game, owner: PlayerId) -> CityId {
    game.cities.insert(City {
        owner,
        population: 1,
        ..Default::default()
    })
}

fn add_trade_route(game: &mut Game, owner: PlayerId, origin: CityId, destination: CityId) {
    let trader = game.units.insert(Unit {
        owner,
        kind: "trader".into(),
        hp: 100,
        ..Default::default()
    });
    game.trade_routes.insert(TradeRoute {
        owner,
        origin,
        destination,
        trader,
        path: vec![],
        path_domains: vec![],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: Some(game.turn),
    });
}

#[test]
fn stock_alliance_points_count_trade_directions_and_skip_unrelated_routes() {
    let mut sim = fixture(GameSpeed::Standard);
    seed_alliance(&mut sim.game, AllianceKind::Economic, 0);
    let city_a = add_city(&mut sim.game, A);
    let city_b = add_city(&mut sim.game, B);
    let city_c = add_city(&mut sim.game, C);
    add_trade_route(&mut sim.game, A, city_a, city_c);
    add_trade_route(&mut sim.game, C, city_c, city_b);
    advance(&mut sim);
    assert_eq!(record(&sim.game).experience, 100);

    add_trade_route(&mut sim.game, A, city_a, city_b);
    add_trade_route(&mut sim.game, A, city_a, city_b);
    advance(&mut sim);
    assert_eq!(record(&sim.game).experience, 225);

    add_trade_route(&mut sim.game, B, city_b, city_a);
    advance(&mut sim);
    assert_eq!(record(&sim.game).experience, 375);

    sim.game.diplomacy.relation_mut(A, C).at_war = true;
    sim.game.diplomacy.relation_mut(B, C).at_war = true;
    advance(&mut sim);
    assert_eq!(record(&sim.game).experience, 525);
}

fn negotiate(sim: &mut Simulator, terms: Terms) {
    let offer = sim.game.systems.diplomacy.offers.len() as u32;
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), A);
    let deal = view
        .diplomatic_peer_options(B)
        .into_iter()
        .find_map(|family| match family.choices {
            ActionFamily::NegotiatedDeal(deal) => Some(deal),
            _ => None,
        })
        .expect("the partner has a deal family");
    let proposal = Command::Propose {
        target: B,
        give: terms.clone(),
        receive: terms,
        duration: deal.duration.max,
    };
    assert!(deal.contains(&proposal));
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
    for (speed, _, level_two, level_three) in STOCK_SPEEDS {
        let mut sim = fixture(speed);
        seed_alliance(&mut sim.game, AllianceKind::Military, level_two - 101);
        assert!(!d::alliance_shared_visibility(&sim.game, A, B));
        advance(&mut sim);
        assert_eq!(record(&sim.game).experience, level_two - 1);
        sim.game.active_player = A;
        let before = sim.player_view().unwrap().alliance_progress(B).unwrap();
        assert_eq!(before.level, 1);
        assert_eq!(before.next_level_threshold, Some(level_two));
        assert!(!d::alliance_shared_visibility(&sim.game, A, B));
        advance(&mut sim);
        assert!(d::alliance_shared_visibility(&sim.game, A, B));
        assert!(d::alliance_shared_visibility(&sim.game, B, A));
        advance(&mut sim);
        for (actor, partner) in [(A, B), (B, A)] {
            sim.game.active_player = actor;
            let view = sim.player_view().unwrap();
            assert_eq!(
                view.diplomatic_alliance(partner).unwrap().experience,
                level_two + 199
            );
            let progress = view.alliance_progress(partner).unwrap();
            assert_eq!(progress.level, 2);
            assert_eq!(progress.next_level_threshold, Some(level_three));
            assert_eq!(progress.eureka_interval, None);
            assert_eq!(
                sim.game.systems.research_boosts.players[&actor].counters
                    [&Historical::AllianceLevelTwo],
                1
            );
        }
        sim.game.active_player = C;
        let other = sim.player_view().unwrap();
        assert!(other.alliance_progress(A).is_none());
        assert!(other.alliance_progress(B).is_none());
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

        let warrior = sim
            .game
            .units
            .iter()
            .find(|(_, unit)| unit.owner == A && unit.kind == "warrior")
            .unwrap()
            .0;
        sim.game.units.get_mut(warrior).unwrap().experience = 7;
        record_mut(&mut sim.game).experience = level_three - 1;
        assert!(!d::alliance_free_promotion(&sim.game, A));
        advance(&mut sim);
        assert!(d::alliance_free_promotion(&sim.game, A));
        assert_eq!(sim.game.units.get(warrior).unwrap().experience, 7);
        sim.game.active_player = A;
        let progress = sim.player_view().unwrap().alliance_progress(B).unwrap();
        assert_eq!(progress.level, 3);
        assert_eq!(progress.next_level_threshold, None);
    }
}

#[test]
fn successful_ownership_change_preserves_the_predecessors_experience() {
    let mut sim = fixture(GameSpeed::Standard);
    seed_alliance(&mut sim.game, AllianceKind::Military, 24000);
    let warrior = sim
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == C && unit.kind == "warrior")
        .unwrap()
        .0;
    sim.game.units.get_mut(warrior).unwrap().experience = 7;
    c6_sim::engine::transfer_unit(&sim.rules, &mut sim.game, warrior, A).unwrap();
    let received = sim.game.units.get(warrior).unwrap();
    assert_eq!(received.owner, A);
    assert_eq!(received.experience, 7);
    assert!(!received.promotion_ready);
}

#[test]
fn eureka_opportunities_follow_speed_and_check_eligible_donors_in_both_directions() {
    for (speed, interval, level_two, _) in STOCK_SPEEDS {
        let mut sim = fixture(speed);
        super::configuration_fixture::repair(&mut sim, A);
        form(&mut sim, AllianceKind::Research);
        let declared = sim.game.turn;
        assert_eq!(record(&sim.game).until, declared + interval + 1);
        record_mut(&mut sim.game).experience = level_two - interval * 100;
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
        let starting_rng = sim.game.rng.clone();

        for elapsed in 1..interval {
            advance(&mut sim);
            assert_eq!(
                record(&sim.game).experience,
                level_two - (interval - elapsed) * 100
            );
            assert_eq!(record(&sim.game).level_at(&sim.game), 1);
        }
        let relation = sim.game.diplomacy.relation(A, B).unwrap();
        assert!(relation.friendship && relation.alliance);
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
        assert_eq!(sim.game.rng, starting_rng);
        let progress = sim.player_view().unwrap().alliance_progress(B).unwrap();
        assert_eq!(progress.level, 2);
        assert_eq!(progress.eureka_interval, Some(interval));
        for (actor, tech) in [(A, "mining"), (B, "pottery")] {
            let player = sim.game.players.get(actor).unwrap();
            assert!(player.boosted_techs.contains(tech));
            assert_eq!(player.research.invested(tech), 0);
        }
    }
}

#[test]
fn stock_eurekas_use_critical_priority_definition_order_and_ascending_recipients() {
    let mut sim = fixture(GameSpeed::Standard);
    seed_alliance(&mut sim.game, AllianceKind::Research, 8000);
    let record = record_mut(&mut sim.game);
    (record.a, record.b) = (B, A);
    record.boost_elapsed = 29;
    for (actor, techs) in [
        (A, &["irrigation", "iron_working"][..]),
        (
            B,
            &[
                "rocketry",
                "nuclear_fission",
                "lasers",
                "robotics",
                "future_tech",
            ][..],
        ),
    ] {
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .extend(techs.iter().map(|key| (*key).into()));
    }
    for (recipient, key) in [(A, "lasers"), (B, "iron_working")] {
        let cost =
            research::full_cost(&sim.rules, &sim.game, ResearchKind::Technology, key).unwrap();
        let player = sim.game.players.get_mut(recipient).unwrap();
        player
            .technologies
            .extend(sim.rules.technologies[key].prerequisites.iter().cloned());
        player.research.investments.insert(key.into(), cost - 100);
    }
    let rng = sim.game.rng.clone();
    advance(&mut sim);
    assert_eq!(sim.game.rng, rng);
    let completed: Vec<_> = sim
        .game
        .flow
        .pending_events
        .iter()
        .filter_map(|event| match event {
            GameEvent::ResearchCompleted {
                actor,
                key,
                civic: false,
            } => Some((*actor, key.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(completed, [(A, "lasers"), (B, "iron_working")]);
}

#[test]
fn research_alliance_uses_standard_duration_for_a_nonstandard_speed() {
    let rules = stock_ruleset();
    let mut sim = fixture_with_rules(rules, GameSpeed::Standard);
    sim.game.systems.environment.speed_percent = 1;
    seed_alliance(&mut sim.game, AllianceKind::Research, 8000);
    record_mut(&mut sim.game).boost_elapsed = 4;
    assert_eq!(d::research_alliance_eureka_interval(&sim.game), 30);
    let starting_rng = serde_json::to_value(&sim.game.rng).unwrap();
    advance(&mut sim);
    assert_eq!(record(&sim.game).boost_elapsed, 5);
    assert_eq!(serde_json::to_value(&sim.game.rng).unwrap(), starting_rng);
}

#[test]
fn older_stock_save_without_a_deal_uses_the_saved_elapsed_clock() {
    let mut sim = fixture(GameSpeed::Online);
    seed_alliance(&mut sim.game, AllianceKind::Research, 4000);
    record_mut(&mut sim.game).boost_elapsed = 19;
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .technologies
        .insert("pottery".into());
    let saved = sim.snapshot_json().unwrap();
    assert!(!saved.contains("stock_alliance_declarations"));
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    let rng = restored.game.rng.clone();
    advance(&mut restored);
    assert_eq!(record(&restored.game).boost_elapsed, 0);
    assert_eq!(restored.game.rng, rng);
    assert!(
        restored
            .game
            .players
            .get(B)
            .unwrap()
            .boosted_techs
            .contains("pottery")
    );
}

#[test]
fn older_stock_save_with_a_matching_deal_recovers_the_declaration_and_keeps_its_end() {
    let mut sim = fixture(GameSpeed::Standard);
    super::configuration_fixture::repair(&mut sim, A);
    form(&mut sim, AllianceKind::Research);
    let old_until = sim
        .game
        .systems
        .diplomacy
        .treaties
        .iter()
        .find(|treaty| treaty.terms.alliance.is_some())
        .unwrap()
        .until;
    let record = record_mut(&mut sim.game);
    record.until = old_until;
    record.experience = 8000;
    record.boost_elapsed = 29;
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .technologies
        .insert("pottery".into());
    let mut saved: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    saved["game"]["systems"]["diplomacy"]
        .as_object_mut()
        .unwrap()
        .remove("stock_alliance_declarations")
        .unwrap();
    let mut restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &saved.to_string()).unwrap();
    advance(&mut restored);
    assert_eq!(
        restored.game.systems.diplomacy.alliances[&Diplomacy::key(A, B)].until,
        old_until
    );
    assert!(
        !restored
            .game
            .players
            .get(B)
            .unwrap()
            .boosted_techs
            .contains("pottery")
    );
}

#[test]
fn expiry_awards_final_points_and_reformation_keeps_rank_with_a_new_clock() {
    let mut sim = fixture(GameSpeed::Online);
    super::configuration_fixture::repair(&mut sim, A);
    form(&mut sim, AllianceKind::Military);
    let expiry = record(&sim.game).until;
    sim.game.turn = expiry - 2;
    record_mut(&mut sim.game).experience = 3800;
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .technologies
        .insert("pottery".into());
    advance(&mut sim);
    assert!(record(&sim.game).active(&sim.game));
    assert_eq!(record(&sim.game).experience, 3900);
    assert!(sim.game.diplomacy.relation(A, B).unwrap().friendship);
    advance(&mut sim);
    let progress = sim.player_view().unwrap().alliance_progress(B).unwrap();
    assert!(!progress.active);
    assert_eq!(progress.level, 2);
    assert_eq!(progress.eureka_interval, None);
    assert_eq!(record(&sim.game).experience, 4000);
    assert!(!sim.game.diplomacy.relation(A, B).unwrap().friendship);
    for _ in 0..3 {
        advance(&mut sim);
        assert_eq!(record(&sim.game).experience, 4000);
    }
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
        form(run, AllianceKind::Research);
        let progress = run.player_view().unwrap().alliance_progress(B).unwrap();
        assert!(progress.active);
        assert_eq!(progress.level, 2);
        for _ in 1..20 {
            advance(run);
            assert!(
                !run.game
                    .players
                    .get(B)
                    .unwrap()
                    .boosted_techs
                    .contains("pottery")
            );
        }
        advance(run);
        assert_eq!(record(&run.game).experience, 6000);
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
}

#[test]
fn level_three_science_applies_when_partners_share_research_or_catch_up() {
    let mut sim = fixture(GameSpeed::Epic);
    seed_alliance(&mut sim.game, AllianceKind::Research, 35999);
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
    for actor in [A, B] {
        sim.game.players.get_mut(actor).unwrap().research.selected = None;
    }
    assert_eq!(d::alliance_science_percent(&sim.game, A), 10);
    assert_eq!(d::alliance_science_percent(&sim.game, B), 10);

    sim.game.diplomacy.relation_mut(A, B).at_war = true;
    assert_eq!(d::alliance_science_percent(&sim.game, A), 0);
    assert_eq!(d::alliance_science_percent(&sim.game, B), 0);
}
