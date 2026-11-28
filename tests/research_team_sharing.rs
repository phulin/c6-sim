use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use std::sync::Arc;

use c6_sim::{
    Simulator,
    civilization::CivilizationSelection,
    diplomacy::{self, Alliance, AllianceKind},
    engine::{Command, GameEvent, grant_research},
    environment::{Age, Dedication},
    ids::PlayerId,
    model::Diplomacy,
    research::{self, ResearchKind, ResearchKind::*},
    rules::Ruleset,
    setup::{GameConfig, new_game_with_roster},
};

const ACTOR: PlayerId = PlayerId(0);

fn simulator(major_players: u32) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let identity = CivilizationSelection {
        civilization: CivilizationKind::Rome,
        leader: LeaderKind::Trajan,
    };
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            seed: 37,
            width: 36,
            height: 24,
            major_players,
            city_states: 1,
            barbarians: false,
            ..GameConfig::default()
        },
        &vec![identity; major_players as usize],
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn join_team(sim: &mut Simulator, ids: &[PlayerId]) {
    for &id in ids {
        sim.game.players.get_mut(id).unwrap().team = Some(1);
    }
}

fn completion_actors(sim: &Simulator, kind: ResearchKind, key: &ResearchKey) -> Vec<PlayerId> {
    sim.game
        .flow
        .pending_events
        .iter()
        .filter_map(|event| match event {
            GameEvent::ResearchCompleted {
                actor,
                key: completed,
                civic,
            } if completed == key && *civic == kind.is_civic() => Some(*actor),
            _ => None,
        })
        .collect()
}

#[test]
fn grant_shares_with_living_teammates_regardless_of_contact_or_prerequisites() {
    let mut sim = simulator(6);
    let teammate = PlayerId(1);
    let defeated = PlayerId(2);
    let known = PlayerId(3);
    let boosted = PlayerId(4);
    let ally = PlayerId(5);
    let city_state = PlayerId(6);
    let key = &ResearchKey::Technology(TechnologyId::Archery);
    join_team(
        &mut sim,
        &[ACTOR, teammate, defeated, known, boosted, city_state],
    );
    sim.game.players.get_mut(defeated).unwrap().alive = false;
    sim.game
        .players
        .get_mut(known)
        .unwrap()
        .technologies
        .insert(key.technology().unwrap());
    sim.game.players.get_mut(ally).unwrap().team = Some(2);
    sim.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(ACTOR, ally),
        Alliance {
            a: ACTOR,
            b: ally,
            kind: AllianceKind::Research,
            experience: 0,
            until: sim.game.turn + 10,
            boost_elapsed: 0,
        },
    );
    assert!(diplomacy::alliance(&sim.game, ACTOR, ally).is_some());
    let teammate_state = sim.game.players.get(teammate).unwrap();
    assert!(!teammate_state.met.contains(&ACTOR));
    assert!(!Technology.available(&sim.rules, &sim.game, teammate_state, key));
    assert!(research::grant_boost(&sim.rules, &mut sim.game, boosted, key, Technology).unwrap());

    assert!(grant_research(&sim.rules, &mut sim.game, ACTOR, key, false).unwrap());
    assert!(!grant_research(&sim.rules, &mut sim.game, ACTOR, key, false).unwrap());

    for id in [teammate, boosted] {
        let player = sim.game.players.get(id).unwrap();
        assert!(Technology.boosted(player, key));
        assert!(!Technology.completed(player, key));
        assert_eq!(player.research.invested(key), 1900);
        assert_eq!(player.research.selected, None);
    }
    for id in [ACTOR, defeated, known, ally, city_state] {
        let player = sim.game.players.get(id).unwrap();
        assert!(!Technology.boosted(player, key));
        assert_eq!(player.research.invested(key), 0);
    }
    assert_eq!(completion_actors(&sim, Technology, key), [ACTOR]);

    let key = &ResearchKey::Technology(TechnologyId::Astrology);
    sim.game.players.get_mut(ACTOR).unwrap().team = None;
    sim.game.players.get_mut(teammate).unwrap().team = None;
    assert!(grant_research(&sim.rules, &mut sim.game, ACTOR, key, false).unwrap());
    assert!(!Technology.boosted(sim.game.players.get(teammate).unwrap(), key));
}

#[test]
fn earned_civic_completion_credits_teammates_inspiration_and_lifetime_culture() {
    let mut sim = simulator(3);
    let teammate = PlayerId(1);
    let key = &ResearchKey::Civic(CivicId::Craftsmanship);
    join_team(&mut sim, &[ACTOR, teammate]);
    let era = sim
        .game
        .systems
        .environment
        .eras
        .entry(teammate)
        .or_default();
    era.age = Age::Golden;
    era.dedications.insert(Dedication::PenBrushVoice);
    assert!(
        grant_research(
            &sim.rules,
            &mut sim.game,
            ACTOR,
            &ResearchKey::Civic(CivicId::CodeOfLaws),
            true
        )
        .unwrap()
    );
    let price = research::full_cost(&sim.rules, &sim.game, Civic, key).unwrap();
    let previous = sim
        .game
        .systems
        .culture
        .lifetime_culture
        .get(&teammate)
        .copied()
        .unwrap_or_default();

    research::select(&sim.rules, &mut sim.game, ACTOR, Civic, *key).unwrap();
    research::credit_income(&sim.rules, &mut sim.game, ACTOR, Civic, price).unwrap();

    let player = sim.game.players.get(teammate).unwrap();
    let credit = 1900;
    assert!(Civic.boosted(player, key));
    assert_eq!(player.civic_research.invested(key), credit);
    assert_eq!(player.civic_research.overflow, 0);
    assert_eq!(
        sim.game.systems.culture.lifetime_culture[&teammate].hundredths(),
        previous.hundredths() + i64::from(credit)
    );
    assert_eq!(completion_actors(&sim, Civic, key), [ACTOR]);
}

#[test]
fn boosts_that_finish_research_publish_nested_completions_in_replay_order() {
    let mut sim = simulator(4);
    let first = PlayerId(1);
    let second = PlayerId(2);
    let city_state = PlayerId(4);
    let key = &ResearchKey::Technology(TechnologyId::Archery);
    assert!(
        grant_research(
            &sim.rules,
            &mut sim.game,
            first,
            &ResearchKey::Technology(TechnologyId::AnimalHusbandry),
            false
        )
        .unwrap()
    );
    research::select(&sim.rules, &mut sim.game, first, Technology, *key).unwrap();
    let price = research::full_cost(&sim.rules, &sim.game, Technology, key).unwrap();
    research::credit_income(&sim.rules, &mut sim.game, first, Technology, price - 1).unwrap();
    let player = sim.game.players.get(second).unwrap();
    assert!(!Technology.available(&sim.rules, &sim.game, player, key));
    let player = sim.game.players.get_mut(second).unwrap();
    player.research.investments.insert(*key, price - 1);
    join_team(&mut sim, &[ACTOR, first, second]);
    assert!(grant_research(&sim.rules, &mut sim.game, ACTOR, key, false).unwrap());
    assert_eq!(
        completion_actors(&sim, Technology, key),
        [second, first, ACTOR]
    );
    for id in [first, second] {
        let player = sim.game.players.get(id).unwrap();
        assert!(Technology.boosted(player, key));
        assert!(Technology.completed(player, key));
        assert_eq!(player.research.selected, None);
        assert_eq!(player.research.invested(key), 0);
        assert_eq!(player.research.overflow, 0);
    }

    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(
        completion_actors(&replay, Technology, key),
        [second, first, ACTOR]
    );
    for sim in [&mut sim, &mut replay] {
        let report = sim
            .execute(
                ACTOR,
                Command::ChooseResearch {
                    technology: TechnologyId::Mining,
                },
            )
            .unwrap();
        assert_eq!(
            report
                .events
                .iter()
                .filter(|event| event.as_str() == "Researched archery")
                .count(),
            3
        );
        let player = sim.game.players.get(city_state).unwrap();
        let price = research::full_cost(&sim.rules, &sim.game, Technology, key).unwrap();
        assert_eq!(player.research.invested(key), price - 100);
        assert!(!Technology.boosted(player, key));
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

#[test]
fn absent_boost_rows_only_mark_the_one_time_trigger() {
    let mut sim = simulator(3);
    let recipient = PlayerId(1);
    let defeated_donor = PlayerId(2);
    let city_state_donor = PlayerId(3);
    let custom_key = &ResearchKey::Technology(TechnologyId::Mining);
    let rules = Arc::make_mut(&mut sim.rules);
    rules.technologies.insert(
        *custom_key,
        rules.technologies[&ResearchKey::Technology(TechnologyId::Pottery)].clone(),
    );
    join_team(&mut sim, &[recipient, defeated_donor, city_state_donor]);
    sim.game.players.get_mut(defeated_donor).unwrap().alive = false;

    let culture = sim.game.systems.culture.lifetime_culture.clone();
    let moment_count = sim.game.systems.environment.events.len();
    for (donor, key, kind) in [
        (
            city_state_donor,
            &ResearchKey::Technology(TechnologyId::Pottery),
            Technology,
        ),
        (defeated_donor, custom_key, Technology),
        (
            defeated_donor,
            &ResearchKey::Civic(CivicId::CodeOfLaws),
            Civic,
        ),
        (
            city_state_donor,
            &ResearchKey::Technology(TechnologyId::FutureTech),
            Technology,
        ),
        (
            city_state_donor,
            &ResearchKey::Civic(CivicId::FutureCivic),
            Civic,
        ),
    ] {
        assert!(grant_research(&sim.rules, &mut sim.game, donor, key, kind.is_civic()).unwrap());
        let player = sim.game.players.get(recipient).unwrap();
        assert!(kind.boosted(player, key));
        assert!(!kind.completed(player, key));
        assert_eq!(kind.track(player).invested(key), 0);
        assert_eq!(completion_actors(&sim, kind, key), [donor]);
    }
    assert_eq!(sim.game.systems.culture.lifetime_culture, culture);
    assert_eq!(sim.game.systems.environment.events.len(), moment_count);

    let snapshot = sim.snapshot_json().unwrap();
    let replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let player = replay.game.players.get(recipient).unwrap();
    assert!(Technology.boosted(player, &ResearchKey::Technology(TechnologyId::FutureTech)));
    assert!(Civic.boosted(player, &ResearchKey::Civic(CivicId::FutureCivic)));
}
