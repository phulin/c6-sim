use std::sync::Arc;

use c6_sim::{
    Simulator,
    civilization::CivilizationSelection,
    engine::{Command, GameEvent, grant_research},
    ids::PlayerId,
    model::Era,
    query,
    research::{self, ResearchKind::*},
    rules::Ruleset,
    setup::{GameConfig, new_game_with_roster},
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
    assert_eq!(player.research.invested("writing"), base * 40 / 100);
    assert!(player.boosted_techs.contains("writing"));
    assert!(!player.technologies.contains("writing"));
    assert_eq!(
        research::full_cost(&sim.rules, &sim.game, Technology, "writing"),
        Some(base * 80 / 100),
    );
    assert_eq!(
        research::remaining_cost(&sim.rules, &sim.game, actor, Technology, "writing"),
        Some(base * 80 / 100 - base * 40 / 100),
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
    let code_cost = sim.rules.civics["code_of_laws"].cost;
    let foreign_cost = sim.rules.civics["foreign_trade"].cost;
    let total = code_cost + foreign_cost + 137;
    research::credit_income(&sim.rules, &mut sim.game, actor, Civic, total).unwrap();
    assert_eq!(
        sim.game
            .systems
            .culture
            .lifetime_culture
            .get(&actor)
            .copied()
            .unwrap_or(0),
        0
    );

    for key in ["code_of_laws", "foreign_trade"] {
        research::select(&sim.rules, &mut sim.game, actor, Civic, key.into()).unwrap();
        let player = sim.game.players.get(actor).unwrap();
        assert!(player.civics.contains(key));
        assert!(player.civic_research.selected.is_none());
        assert!(player.civic_research.investments.is_empty());
    }
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.civic_research.overflow, 137);
    assert_eq!(
        sim.game.systems.culture.lifetime_culture[&actor],
        i64::from(total - 137),
    );
}

#[test]
fn near_future_governance_uses_ninety_percent_of_the_current_price() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    let key = "near_future_governance";
    let base = sim.rules.civics[key].cost;
    sim.game.world.era = Era::Future;
    let price = base * 80 / 100;

    assert!(research::grant_boost(&sim.rules, &mut sim.game, actor, key, Civic).unwrap());
    let player = sim.game.players.get(actor).unwrap();
    assert!(!player.civics.contains(key));
    assert_eq!(player.civic_research.invested(key), price * 90 / 100);
    assert_eq!(
        research::remaining_cost(&sim.rules, &sim.game, actor, Civic, key),
        Some(price - price * 90 / 100),
    );
}

#[test]
fn a_deferred_free_civic_preserves_banked_culture() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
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
        .insert("offworld_mission".into());

    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 2 * price + 19).unwrap();
    assert!(!research::grant_boost(&sim.rules, &mut sim.game, actor, key, Technology).unwrap());

    choose_tech(&mut sim, actor, key);
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(Technology.repeatable_completions(player), 1);
    assert!(player.research.selected.is_none());
    assert_eq!(player.research.overflow, price + 19);
    assert_eq!(
        research::remaining_cost(&sim.rules, &sim.game, actor, Technology, key),
        Some(price),
    );

    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for run in [&mut sim, &mut replay] {
        let report = run
            .execute(
                actor,
                Command::ChooseResearch {
                    technology: key.into(),
                },
            )
            .unwrap();
        let player = run.game.players.get(actor).unwrap();
        assert_eq!(Technology.repeatable_completions(player), 2);
        assert!(player.research.selected.is_none());
        assert_eq!(player.research.overflow, 19);
        assert_eq!(
            report
                .events
                .iter()
                .filter(|line| line.as_str() == "Researched future_tech")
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
    assert_eq!(player.research.invested(key), 19);

    let city = sim.game.cities.insert(City {
        owner: actor,
        production: Some(Production::Project("campus_research_grants".into())),
        ..City::default()
    });
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, 100),
        110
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
        125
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
    sim.game.players.get_mut(rival).unwrap().era_score = 5;
    assert_eq!(
        c6_sim::systems::victories(&sim.rules, &sim.game)[0].player,
        actor
    );
    sim.game.players.get_mut(rival).unwrap().era_score = 6;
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
    sim.game.players.get_mut(rival).unwrap().era_score = 11;
    assert_eq!(
        c6_sim::systems::victories(&sim.rules, &sim.game)[0].player,
        actor
    );
    sim.game.players.get_mut(rival).unwrap().era_score = 12;
    assert_eq!(
        c6_sim::systems::victories(&sim.rules, &sim.game)[0].player,
        rival
    );

    for _ in 0..2 {
        assert!(grant_research(&sim.rules, &mut sim.game, actor, "future_tech", false).unwrap());
    }
    sim.game.players.get_mut(rival).unwrap().era_score = 15;
    assert_eq!(
        c6_sim::systems::victories(&sim.rules, &sim.game)[0].player,
        actor
    );
    sim.game.players.get_mut(rival).unwrap().era_score = 16;
    assert_eq!(
        c6_sim::systems::victories(&sim.rules, &sim.game)[0].player,
        rival
    );
}

#[test]
fn future_civic_spends_one_cycle_per_selection() {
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
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .extend(sim.game.research_layout.civics[key].prerequisites.clone());
    research::credit_income(&sim.rules, &mut sim.game, actor, Civic, 2 * price + 13).unwrap();
    for cycle in 1..=2 {
        let report = sim
            .execute(actor, Command::ChooseCivic { civic: key.into() })
            .unwrap();
        let player = sim.game.players.get(actor).unwrap();
        assert_eq!(Civic.repeatable_completions(player), cycle as u64);
        assert!(player.civic_research.selected.is_none());
        assert_eq!(player.civic_research.overflow, (2 - cycle) * price + 13);
        assert_eq!(
            sim.game.systems.congress.scored[0].scores[&actor],
            i64::from(cycle) * 50_000,
        );
        assert_eq!(
            report
                .events
                .iter()
                .filter(|line| line.as_str() == "Completed civic future_civic")
                .count(),
            1
        );
    }
}
