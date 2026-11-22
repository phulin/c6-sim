#[path = "support/policy_configuration.rs"]
mod configuration_fixture;

use std::sync::Arc;

use c6_sim::{
    Simulator,
    engine::grant_research,
    ids::{PlayerId, PlotId},
    model::{City, District, Game, VictoryKind},
    production::ConstructionStatus,
    research::{self, ResearchKind},
    research_boosts,
    rules::{ResearchCompletionReward, Ruleset},
    setup::{GameConfig, StartEra, new_game},
};

const ACTOR: PlayerId = PlayerId(0);

fn game(rules: &Ruleset, start_era: StartEra) -> Game {
    new_game(
        rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            start_era,
            ..GameConfig::default()
        },
    )
    .unwrap()
}

#[test]
fn state_workforce_requires_a_completed_specialty_district() {
    let rules = Ruleset::stock();
    let mut game = game(&rules, StartEra::Ancient);
    let city = game.cities.insert(City {
        owner: ACTOR,
        founder: ACTOR,
        population: 1,
        ..City::default()
    });
    game.players.get_mut(ACTOR).unwrap().cities.push(city);
    let eligible = |game: &Game| {
        research_boosts::eligible(&rules, game, ACTOR)
            .iter()
            .any(|boost| boost.civic && boost.key == "state_workforce")
    };

    for (plot, (kind, construction)) in [
        ("city_center", ConstructionStatus::Complete),
        ("aqueduct", ConstructionStatus::Complete),
        ("thanh", ConstructionStatus::Complete),
        ("campus", ConstructionStatus::Placed),
    ]
    .into_iter()
    .enumerate()
    {
        let id = game.districts.insert(District {
            city,
            kind: kind.into(),
            plot: PlotId(plot as u32),
            construction,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(id);
    }
    assert!(!eligible(&game));

    let specialty = game.cities.get(city).unwrap().districts[3];
    let district = game.districts.get_mut(specialty).unwrap();
    district.construction = ConstructionStatus::Complete;
    assert!(eligible(&game));

    let district = game.districts.get_mut(specialty).unwrap();
    district.kind = "lavra".into();
    district.pillaged = true;
    assert!(eligible(&game));

    assert!(
        research_boosts::apply(&rules, &mut game, ACTOR)
            .iter()
            .any(|boost| boost.civic && boost.key == "state_workforce")
    );
    assert!(!eligible(&game));
}

#[test]
fn cultural_income_and_inspiration_award_the_same_completion_rewards_as_direct_grants() {
    let rules = Ruleset::stock();
    let mut game = game(&rules, StartEra::Ancient);
    let kind = ResearchKind::Civic;

    assert!(grant_research(&rules, &mut game, ACTOR, "craftsmanship", true).unwrap());
    assert!(grant_research(&rules, &mut game, ACTOR, "foreign_trade", true).unwrap());
    research::select(&rules, &mut game, ACTOR, kind, "state_workforce".into()).unwrap();
    let workforce_cost = research::full_cost(&rules, &game, kind, "state_workforce").unwrap();
    research::credit_income(&rules, &mut game, ACTOR, kind, workforce_cost).unwrap();
    assert_eq!(game.players.get(ACTOR).unwrap().governor_titles, 1);

    research::select(&rules, &mut game, ACTOR, kind, "mysticism".into()).unwrap();
    let mysticism_cost = research::full_cost(&rules, &game, kind, "mysticism").unwrap();
    research::credit_income(&rules, &mut game, ACTOR, kind, mysticism_cost - 1850).unwrap();
    let culture_before_boost = game.systems.culture.lifetime_culture[&ACTOR];
    assert_eq!(game.players.get(ACTOR).unwrap().unassigned_envoys, 0);
    assert!(research::grant_boost(&rules, &mut game, ACTOR, "mysticism", kind).unwrap());
    assert_eq!(game.players.get(ACTOR).unwrap().unassigned_envoys, 1);
    assert_eq!(
        game.systems.culture.lifetime_culture[&ACTOR],
        culture_before_boost + 1850
    );

    assert!(grant_research(&rules, &mut game, ACTOR, "colonialism", true).unwrap());
    assert!(grant_research(&rules, &mut game, ACTOR, "near_future_governance", true).unwrap());
    for civic in [
        "state_workforce",
        "mysticism",
        "colonialism",
        "near_future_governance",
    ] {
        assert!(!grant_research(&rules, &mut game, ACTOR, civic, true).unwrap());
    }
    let player = game.players.get(ACTOR).unwrap();
    assert_eq!(player.unassigned_envoys, 6);
    assert_eq!(player.governor_titles, 2);
    assert_eq!(player.diplomatic_favor, 0);
}

#[test]
fn late_research_points_use_the_existing_diplomatic_victory_total() {
    let rules = Ruleset::stock();
    let mut game = game(&rules, StartEra::Ancient);
    game.players
        .get_mut(ACTOR)
        .unwrap()
        .diplomatic_victory_points = 18;
    for (key, civic) in [("seasteads", false), ("global_warming_mitigation", true)] {
        assert!(grant_research(&rules, &mut game, ACTOR, key, civic).unwrap());
        assert!(!grant_research(&rules, &mut game, ACTOR, key, civic).unwrap());
    }
    let player = game.players.get(ACTOR).unwrap();
    assert_eq!(player.diplomatic_victory_points, 20);
    assert_eq!(player.unassigned_envoys, 3);
    assert!(
        c6_sim::systems::victories(&rules, &game)
            .iter()
            .any(|victory| victory.player == ACTOR && victory.kind == VictoryKind::Diplomacy)
    );
}

#[test]
fn era_freebies_and_saved_completions_preserve_existing_reward_totals() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = game(&rules, StartEra::Industrial);
    let player = game.players.get(ACTOR).unwrap();
    assert!(player.civics.contains("state_workforce"));
    assert!(player.civics.contains("mysticism"));
    assert_eq!(player.governor_titles, 4);
    assert_eq!(player.unassigned_envoys, 5);
    assert_eq!(player.diplomatic_victory_points, 4);

    assert!(grant_research(&rules, &mut game, ACTOR, "conservation", true).unwrap());
    let sim = Simulator::new(Arc::clone(&rules), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
    assert!(!restored.game.flow.pending_events.is_empty());
    configuration_fixture::repair(&mut restored, ACTOR);
    assert!(restored.game.flow.pending_events.is_empty());
    for civic in ["state_workforce", "mysticism", "conservation"] {
        assert!(!grant_research(&restored.rules, &mut restored.game, ACTOR, civic, true).unwrap());
    }
    let player = restored.game.players.get(ACTOR).unwrap();
    assert_eq!(player.governor_titles, 4);
    assert_eq!(player.unassigned_envoys, 8);
    assert_eq!(player.diplomatic_victory_points, 4);
}

#[test]
fn editable_rewards_are_scoped_to_their_research_tree() {
    let mut rules = Ruleset::stock();
    rules
        .technologies
        .insert("mysticism".into(), rules.civics["mysticism"].clone());
    rules.research_completion_rewards.civics.insert(
        "mysticism".into(),
        ResearchCompletionReward {
            envoys: 4,
            ..Default::default()
        },
    );
    let mut game = game(&rules, StartEra::Ancient);

    assert!(grant_research(&rules, &mut game, ACTOR, "mysticism", false).unwrap());
    assert_eq!(game.players.get(ACTOR).unwrap().unassigned_envoys, 0);
    assert!(grant_research(&rules, &mut game, ACTOR, "mysticism", true).unwrap());
    assert_eq!(game.players.get(ACTOR).unwrap().unassigned_envoys, 4);
}
