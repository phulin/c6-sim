//! Independent public-rule profile; these are simulator regressions, not native parity.
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    Command, MovementPoints, Simulator, action_space,
    diplomacy::{self as d, Quest},
    ids::{PlayerId, PlotId, UnitId},
    model::{Era, Player, PlayerKind, Terrain, Unit},
    npc,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
    tactics::{Command as Tactical, PillageTarget},
    visibility,
};
const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const CS: PlayerId = PlayerId(2);
const CENTER: PlotId = PlotId(100);
fn unit(s: &mut Simulator, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = s.game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(4),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn fixture() -> Simulator {
    let rules = std::sync::Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment.hazards.clear();
    game.board.cliff_edges.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.visible.clear();
        p.discovered.clear();
        p.known_plots.clear();
        p.known_cliff_edges.clear();
    }
    for t in &mut game.board.plots {
        t.terrain = Terrain::Grassland;
        t.hills = false;
        t.feature = None;
        t.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        t.resource = None;
    }
    let mut s = Simulator { rules, game };
    unit(&mut s, A, "warrior", PlotId(359));
    unit(&mut s, B, "warrior", PlotId(350));
    // Test-only founding fixture: the public FoundCity command is major-only.
    s.game.players.get_mut(CS).unwrap().kind = PlayerKind::Major;
    let settler = unit(&mut s, CS, "settler", CENTER);
    s.game.active_player = CS;
    s.execute(
        CS,
        Command::FoundCity {
            settler,
            name: "Issuer".into(),
        },
    )
    .unwrap();
    s.game.players.get_mut(CS).unwrap().kind = PlayerKind::CityState;
    let barbarian = s.game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        civilization: "barbarian".into(),
        ..Default::default()
    });
    c6_sim::district_pricing::refresh(&s.rules, &mut s.game, barbarian);
    for a in [A, B, CS] {
        for b in [A, B, CS] {
            if a != b {
                s.game.players.get_mut(a).unwrap().met.insert(b);
            }
        }
    }
    for (_, p) in s.game.players.iter_mut() {
        p.envoys.clear();
    }
    s
}
fn target(s: &Simulator, distance: u32) -> PlotId {
    s.game
        .board
        .ids()
        .find(|&p| {
            s.game.board.distance(CENTER, p) == Some(distance)
                && s.game.board.get(p).unwrap().owner.is_none()
        })
        .unwrap()
}
fn issue(s: &mut Simulator, recipient: PlayerId, plot: PlotId) {
    s.game.active_player = CS;
    let command = order(recipient, plot);
    assert!(
        s.decision_frame()
            .unwrap()
            .action_space()
            .contains(&command)
    );
    s.execute(CS, command).unwrap();
}
fn order(recipient: PlayerId, plot: PlotId) -> Command {
    Command::System(SystemCommand::Diplomacy(d::Command::IssueQuest {
        target: recipient,
        quest: Quest::DestroyBarbarianOutpost(plot),
    }))
}
fn prepare_clear(s: &mut Simulator, actor: PlayerId, plot: PlotId, coastal: bool) -> Command {
    let from = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| {
            s.game.board.get(*p).unwrap().owner.is_none()
                && !s.game.units.iter().any(|(_, u)| u.plot == *p)
        })
        .unwrap();
    if coastal {
        s.game.board.get_mut(from).unwrap().terrain = Terrain::Coast;
    }
    let id = unit(
        s,
        actor,
        if coastal { "privateer" } else { "warrior" },
        from,
    );
    s.game.units.get_mut(id).unwrap().movement = MovementPoints::from_whole(4);
    s.game.active_player = actor;
    visibility::refresh_visibility(&s.rules, &mut s.game);
    if coastal {
        Command::System(SystemCommand::Tactics(Tactical::CoastalRaid {
            unit: id,
            plot,
            target: PillageTarget::Outpost,
        }))
    } else {
        Command::MoveUnit { unit: id, to: plot }
    }
}
fn pending(s: &Simulator, actor: PlayerId) -> bool {
    s.game.systems.diplomacy.city_states[&CS]
        .quests
        .contains_key(&actor)
}
fn failed(s: &Simulator, actor: PlayerId) -> bool {
    s.game
        .systems
        .diplomacy
        .quest_failed_era
        .contains(&(CS, actor, s.game.world.era))
}
#[test]
fn actual_move_and_coastal_raid_award_once_and_change_suzerainty() {
    for coastal in [false, true] {
        let mut s = fixture();
        let plot = target(&s, 4);
        npc::place_camp(&mut s.game, plot).unwrap();
        issue(&mut s, A, plot);
        issue(&mut s, B, plot);
        s.game.players.get_mut(A).unwrap().envoys.insert(CS, 3);
        s.game.players.get_mut(B).unwrap().envoys.insert(CS, 3);
        assert_eq!(d::suzerain(&s.game, CS), None);
        s.game.diplomacy.relation_mut(A, B).at_war = true;
        let command = prepare_clear(&mut s, A, plot, coastal);
        assert!(
            s.decision_frame()
                .unwrap()
                .action_space()
                .contains(&command)
        );
        let mut expected_rng = s.game.rng.clone();
        let gold = s.game.players.get(A).unwrap().gold;
        s.execute(A, command.clone()).unwrap();
        assert_eq!(d::effective_envoys(&s.game, A, CS), 4);
        assert_eq!(d::suzerain(&s.game, CS), Some(A));
        assert!(c6_sim::systems::is_at_war(&s.game, CS, B));
        assert_eq!(d::effective_envoys(&s.game, B, CS), 3);
        assert!(failed(&s, B));
        assert!(!failed(&s, A));
        assert!(!pending(&s, A));
        assert!(!pending(&s, B));
        assert!(s.game.players.get(A).unwrap().gold > gold);
        // Finishing the quest grants one Envoy and resolves a tied border expansion.
        expected_rng.gameplay.next_u64();
        assert_eq!(s.game.rng, expected_rng);
        assert!(s.execute(A, command).is_err());
        d::on_round(&s.rules, &mut s.game);
        assert_eq!(d::effective_envoys(&s.game, A, CS), 4);
        assert!(
            !s.game
                .systems
                .diplomacy
                .quest_completed_era
                .contains(&(CS, B, s.game.world.era))
        );
    }
}
#[test]
fn pending_snapshot_replays_clear_and_failed_snapshot_blocks_only_current_era() {
    let mut s = fixture();
    let plot = target(&s, 4);
    npc::place_camp(&mut s.game, plot).unwrap();
    issue(&mut s, A, plot);
    let command = prepare_clear(&mut s, B, plot, false);
    let snapshot = s.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    s.execute(B, command.clone()).unwrap();
    replay.execute(B, command).unwrap();
    assert_eq!(s.snapshot_json().unwrap(), replay.snapshot_json().unwrap());
    assert!(failed(&s, A));
    let snapshot = s.snapshot_json().unwrap();
    s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    let new = target(&s, 5);
    npc::place_camp(&mut s.game, new).unwrap();
    s.game.active_player = CS;
    assert!(s.execute(CS, order(A, new)).is_err());
    s.game.world.era = Era::Classical;
    issue(&mut s, A, new);
}
#[test]
fn neutral_remove_replace_cannot_revive_old_target_and_does_not_award() {
    let mut s = fixture();
    let plot = target(&s, 4);
    npc::place_camp(&mut s.game, plot).unwrap();
    issue(&mut s, A, plot);
    let rng = s.game.rng.clone();
    assert!(npc::remove_camp(&mut s.game, plot));
    assert!(!npc::remove_camp(&mut s.game, plot));
    npc::place_camp(&mut s.game, plot).unwrap();
    assert!(failed(&s, A));
    assert!(!pending(&s, A));
    let cmd = prepare_clear(&mut s, A, plot, false);
    s.execute(A, cmd).unwrap();
    assert_eq!(d::effective_envoys(&s.game, A, CS), 0);
    assert_eq!(s.game.rng, rng);
}
#[test]
fn invalid_terrain_and_annexed_camp_reconcile_through_neutral_removal() {
    for annex in [false, true] {
        let mut s = fixture();
        let plot = target(&s, 4);
        npc::place_camp(&mut s.game, plot).unwrap();
        issue(&mut s, A, plot);
        if annex {
            s.game.board.get_mut(plot).unwrap().owner = Some(A);
        } else {
            s.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        npc::on_round(&s.rules, &mut s.game);
        assert!(!s.game.world.camps.contains_key(&plot));
        assert!(failed(&s, A));
        assert!(!pending(&s, A));
        assert_eq!(d::effective_envoys(&s.game, A, CS), 0);
    }
}
#[test]
fn admission_distance_contact_ownership_and_hidden_target_projection() {
    let mut s = fixture();
    let near = target(&s, 5);
    let far = target(&s, 6);
    npc::place_camp(&mut s.game, near).unwrap();
    npc::place_camp(&mut s.game, far).unwrap();
    s.game.players.get_mut(A).unwrap().visible.clear();
    s.game.players.get_mut(A).unwrap().discovered.clear();
    let before = s.snapshot_json().unwrap();
    let rng = s.game.rng.clone();
    let view = visibility::observe_with_rules(&s.rules, &s.game, CS).unwrap();
    let space = action_space::from_observation(&s.rules, &view);
    assert!(space.contains(&order(A, near)));
    assert!(!space.contains(&order(A, far)));
    assert!(
        d::legal_commands(&s.rules, &s.game, CS).contains(&d::Command::IssueQuest {
            target: A,
            quest: Quest::DestroyBarbarianOutpost(near)
        })
    );
    let major = d::observe(&s.rules, &s.game, A);
    assert!(major.eligibility.quest_offers.is_empty());
    assert!(
        major
            .governors_citystates
            .city_states
            .iter()
            .all(|cs| cs.quest.is_none())
    );
    assert_eq!(s.snapshot_json().unwrap(), before);
    assert_eq!(s.game.rng, rng);
    s.game.players.get_mut(CS).unwrap().met.remove(&A);
    assert!(s.execute(CS, order(A, near)).is_err());
    s.game.players.get_mut(CS).unwrap().met.insert(A);
    s.game.board.get_mut(near).unwrap().owner = Some(B);
    assert!(s.execute(CS, order(A, near)).is_err());
    s.game.board.get_mut(near).unwrap().owner = None;
    issue(&mut s, A, near);
    let major = d::observe(&s.rules, &s.game, A);
    assert_eq!(
        major
            .governors_citystates
            .city_states
            .iter()
            .find(|cs| cs.player == CS)
            .unwrap()
            .quest,
        Some(Quest::DestroyBarbarianOutpost(near))
    );
    assert!(!s.game.players.get(A).unwrap().discovered.contains(&near));
    assert!(
        d::observe(&s.rules, &s.game, B)
            .governors_citystates
            .city_states
            .iter()
            .all(|cs| cs.quest.is_none())
    );
}
#[test]
fn ordinary_npc_generation_produces_issuable_nearby_camps() {
    let mut s = fixture();
    s.game.systems.npc.spawn_new_camps = true;
    for (_, p) in s.game.players.iter_mut() {
        p.visible.clear();
    }
    s.game.players.get_mut(A).unwrap().visible = s
        .game
        .board
        .ids()
        .filter(|&plot| {
            s.game
                .board
                .distance(CENTER, plot)
                .is_none_or(|distance| !(4..=5).contains(&distance))
        })
        .collect();
    for _ in 0..100 {
        npc::on_round(&s.rules, &mut s.game);
        if s.game.world.camps.keys().any(|p| {
            s.game
                .board
                .distance(CENTER, *p)
                .is_some_and(|d| (4..=5).contains(&d))
        }) {
            break;
        }
    }
    let plot = *s
        .game
        .world
        .camps
        .keys()
        .find(|p| {
            s.game
                .board
                .distance(CENTER, **p)
                .is_some_and(|d| (4..=5).contains(&d))
        })
        .expect("deterministic fixture generates a near camp");
    issue(&mut s, A, plot);
}

#[test]
fn climate_submergence_fails_quest_without_clear_reward() {
    let mut s = fixture();
    let plot = target(&s, 4);
    npc::place_camp(&mut s.game, plot).unwrap();
    issue(&mut s, A, plot);
    s.game.systems.environment.co2_per_point = 250_000;
    vegetation_fixture::neutral_climate(&mut s.game);
    s.game
        .systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .lowland = Some(1);
    s.game.world.co2 = 1_250_000;
    let gold = s.game.players.get(A).unwrap().gold;
    c6_sim::environment::on_round(&s.rules, &mut s.game);
    assert!(s.game.systems.environment.hazards[&plot].submerged);
    assert!(!s.game.world.camps.contains_key(&plot));
    assert!(failed(&s, A));
    assert_eq!(d::effective_envoys(&s.game, A, CS), 0);
    assert_eq!(s.game.players.get(A).unwrap().gold, gold);
}
#[test]
fn malformed_pending_target_snapshot_is_rejected() {
    let mut s = fixture();
    let plot = target(&s, 4);
    npc::place_camp(&mut s.game, plot).unwrap();
    issue(&mut s, A, plot);
    // Deliberate corruption bypasses the authoritative removal API.
    s.game.world.camps.remove(&plot);
    assert!(Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).is_err());
}

#[test]
fn successful_snapshot_continuation_awards_and_renews_next_era() {
    let mut s = fixture();
    let plot = target(&s, 4);
    npc::place_camp(&mut s.game, plot).unwrap();
    issue(&mut s, A, plot);
    let cmd = prepare_clear(&mut s, A, plot, false);
    let mut restored =
        Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    s.execute(A, cmd.clone()).unwrap();
    restored.execute(A, cmd).unwrap();
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(d::effective_envoys(&s.game, A, CS), 1);
    let new = target(&s, 5);
    npc::place_camp(&mut s.game, new).unwrap();
    s.game.active_player = CS;
    assert!(s.execute(CS, order(A, new)).is_err());
    s.game.world.era = Era::Classical;
    issue(&mut s, A, new);
}

#[test]
fn initiation_rites_scales_faith_and_fully_heals_the_clearing_unit() {
    for (speed, coastal, faith_reward) in [
        (GameSpeed::Online, false, 2500),
        (GameSpeed::Marathon, true, 15000),
    ] {
        let mut s = fixture();
        s.game.systems.environment.speed_percent = speed.percent();
        s.game.players.get_mut(A).unwrap().pantheon = Some("initiation_rites".into());
        let plot = target(&s, 4);
        npc::place_camp(&mut s.game, plot).unwrap();
        let command = prepare_clear(&mut s, A, plot, coastal);
        let id = match &command {
            Command::MoveUnit { unit, .. }
            | Command::System(SystemCommand::Tactics(Tactical::CoastalRaid { unit, .. })) => *unit,
            _ => unreachable!(),
        };
        s.game.units.get_mut(id).unwrap().hp = 50;
        let [a_faith, b_faith] = [A, B].map(|p| s.game.players.get(p).unwrap().faith);

        s.execute(A, command).unwrap();

        assert!(!s.game.world.camps.contains_key(&plot));
        assert_eq!(s.game.players.get(A).unwrap().faith, a_faith + faith_reward);
        assert_eq!(s.game.players.get(B).unwrap().faith, b_faith);
        assert_eq!(s.game.units.get(id).unwrap().hp, 100);
    }
}

#[test]
fn clearing_producer_preserves_callback_state_and_research_event_fifo() {
    use c6_sim::{
        engine::GameEvent,
        research::{self, ResearchKind},
    };
    let mut s = fixture();
    let plot = target(&s, 4);
    npc::place_camp(&mut s.game, plot).unwrap();
    issue(&mut s, A, plot);
    let command = prepare_clear(&mut s, A, plot, false);
    let Command::MoveUnit { unit: id, .. } = command else {
        unreachable!()
    };
    let p = s.game.players.get_mut(A).unwrap();
    p.pantheon = Some("initiation_rites".into());
    p.era = Era::Classical;
    p.technologies.insert("pottery".into());
    p.civics.insert("code_of_laws".into());
    p.civics.insert("craftsmanship".into());
    configuration_fixture::repair(&mut s, A);
    let price =
        research::full_cost(&s.rules, &s.game, ResearchKind::Civic, "military_tradition").unwrap();
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .civic_research
        .investments
        .insert("military_tradition".into(), price - 1);
    let tech_price =
        research::full_cost(&s.rules, &s.game, ResearchKind::Technology, "irrigation").unwrap();
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .research
        .investments
        .insert("irrigation".into(), tech_price - 1);
    // A real previously queued completion must retain its place before dispersal.
    research::grant_boost(
        &s.rules,
        &mut s.game,
        A,
        "irrigation",
        ResearchKind::Technology,
    )
    .unwrap();
    // CampCleared's historical trigger is intentionally evaluated in the later
    // research phase, not by the record() callback itself.
    let gold = s.game.players.get(A).unwrap().gold;
    let faith = s.game.players.get(A).unwrap().faith;
    let rng = s.game.rng.clone();
    s.game.units.get_mut(id).unwrap().hp = 50;
    assert!(c6_sim::tactics::clear_outpost(
        &s.rules,
        &mut s.game,
        id,
        plot
    ));
    assert_eq!(
        s.game.players.get(A).unwrap().gold,
        gold + 50 * c6_sim::environment::speed_percent(&s.game) as i32
    );
    assert_eq!(s.game.players.get(A).unwrap().faith, faith + 5000);
    assert_eq!(s.game.units.get(id).unwrap().hp, 100);
    assert_eq!(s.game.units.get(id).unwrap().movement, MovementPoints::ZERO);
    assert_eq!(
        s.game.systems.research_boosts.players[&A].counters
            [&c6_sim::research_boosts::Historical::CampCleared],
        1
    );
    assert!(
        matches!(s.game.flow.pending_events.back(),Some(GameEvent::OutpostCleared{actor,plot:p,..}) if *actor==A && *p==plot)
    );
    assert_eq!(d::effective_envoys(&s.game, A, CS), 0);
    c6_sim::research_boosts::apply(&s.rules, &mut s.game, A);
    let events: Vec<_> = s.game.flow.pending_events.iter().collect();
    let clearing = events
        .iter()
        .position(|e| matches!(e, GameEvent::OutpostCleared { .. }))
        .unwrap();
    let completed=events.iter().position(|e|matches!(e,GameEvent::ResearchCompleted{key,civic:true,..} if key=="military_tradition")).unwrap();
    let predecessor = events
        .iter()
        .position(
            |e| matches!(e,GameEvent::ResearchCompleted{key,civic:false,..} if key=="irrigation"),
        )
        .unwrap();
    assert!(predecessor < clearing && clearing < completed);
    // The archaeology hook consumes the era captured before deferred effects.
    s.game.players.get_mut(A).unwrap().era = Era::Medieval;
    // Any normal Simulator command settles trusted queued hooks before publishing.
    let spare = s
        .game
        .players
        .get(A)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|u| *u != id)
        .unwrap();
    s.execute(A, Command::SkipUnit { unit: spare }).unwrap();
    assert_eq!(d::effective_envoys(&s.game, A, CS), 1);
    let history = s.game.systems.culture.site_history[&plot];
    assert_eq!(history.actor_era, Some(Era::Classical));
    let site = c6_sim::culture::Site::from(history);
    let provenance = site.provenance.unwrap();
    assert_eq!(
        provenance.artifact_type,
        c6_sim::culture::ArtifactType::BarbarianOutpost
    );
    assert_eq!(provenance.actor.civilization, A);
    assert!(provenance.target.is_none());
    assert!(!c6_sim::tactics::clear_outpost(
        &s.rules,
        &mut s.game,
        id,
        plot
    ));
    assert_eq!(
        s.game.players.get(A).unwrap().gold,
        gold + 50 * c6_sim::environment::speed_percent(&s.game) as i32
    );
    assert_eq!(s.game.rng, rng);
    assert!(s.game.flow.pending_events.is_empty());
}
