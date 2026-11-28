use c6_sim::model::DistrictKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::model::UnitKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;

use std::sync::Arc;

use c6_sim::{
    Command, Simulator,
    diplomacy::{Command as DiplomaticCommand, GovernorKind, Promotion},
    engine::grant_research,
    ids::{PlayerId, PlotId},
    model::{City, District, Game, Player, PlayerKind, VictoryKind},
    production::ConstructionStatus,
    research::{self, ResearchKind},
    research_boosts,
    rules::{ResearchCompletionReward, Ruleset},
    setup::{GameConfig, StartEra, new_game},
    systems::SystemCommand,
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
            .any(|boost| boost.civic && boost.key == ResearchKey::Civic(CivicId::StateWorkforce))
    };

    for (plot, (kind, construction)) in [
        (DistrictKind::CityCenter, ConstructionStatus::Complete),
        (DistrictKind::Aqueduct, ConstructionStatus::Complete),
        (DistrictKind::Thanh, ConstructionStatus::Complete),
        (DistrictKind::Campus, ConstructionStatus::Placed),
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
    district.kind = DistrictKind::Lavra;
    district.pillaged = true;
    assert!(eligible(&game));

    assert!(
        research_boosts::apply(&rules, &mut game, ACTOR)
            .iter()
            .any(|boost| boost.civic && boost.key == ResearchKey::Civic(CivicId::StateWorkforce))
    );
    assert!(!eligible(&game));
}

#[test]
fn cultural_income_and_inspiration_award_the_same_completion_rewards_as_direct_grants() {
    let rules = Ruleset::stock();
    let mut game = game(&rules, StartEra::Ancient);
    let kind = ResearchKind::Civic;

    assert!(
        grant_research(
            &rules,
            &mut game,
            ACTOR,
            &ResearchKey::Civic(CivicId::Craftsmanship),
            true
        )
        .unwrap()
    );
    assert!(
        grant_research(
            &rules,
            &mut game,
            ACTOR,
            &ResearchKey::Civic(CivicId::ForeignTrade),
            true
        )
        .unwrap()
    );
    research::select(
        &rules,
        &mut game,
        ACTOR,
        kind,
        ResearchKey::Civic(CivicId::StateWorkforce),
    )
    .unwrap();
    let workforce_cost = research::full_cost(
        &rules,
        &game,
        kind,
        &ResearchKey::Civic(CivicId::StateWorkforce),
    )
    .unwrap();
    research::credit_income(&rules, &mut game, ACTOR, kind, workforce_cost).unwrap();
    assert_eq!(game.players.get(ACTOR).unwrap().governor_titles, 1);

    research::select(
        &rules,
        &mut game,
        ACTOR,
        kind,
        ResearchKey::Civic(CivicId::Mysticism),
    )
    .unwrap();
    let mysticism_cost =
        research::full_cost(&rules, &game, kind, &ResearchKey::Civic(CivicId::Mysticism)).unwrap();
    research::credit_income(&rules, &mut game, ACTOR, kind, mysticism_cost - 1850).unwrap();
    let culture_before_boost = game.systems.culture.lifetime_culture[&ACTOR].hundredths();
    assert_eq!(game.players.get(ACTOR).unwrap().unassigned_envoys, 0);
    assert!(
        research::grant_boost(
            &rules,
            &mut game,
            ACTOR,
            &ResearchKey::Civic(CivicId::Mysticism),
            kind
        )
        .unwrap()
    );
    assert_eq!(game.players.get(ACTOR).unwrap().unassigned_envoys, 1);
    assert_eq!(
        game.systems.culture.lifetime_culture[&ACTOR].hundredths(),
        culture_before_boost + 1850
    );

    assert!(
        grant_research(
            &rules,
            &mut game,
            ACTOR,
            &ResearchKey::Civic(CivicId::Colonialism),
            true
        )
        .unwrap()
    );
    assert!(
        grant_research(
            &rules,
            &mut game,
            ACTOR,
            &ResearchKey::Civic(CivicId::NearFutureGovernance),
            true
        )
        .unwrap()
    );
    for civic in [
        &ResearchKey::Civic(CivicId::StateWorkforce),
        &ResearchKey::Civic(CivicId::Mysticism),
        &ResearchKey::Civic(CivicId::Colonialism),
        &ResearchKey::Civic(CivicId::NearFutureGovernance),
    ] {
        assert!(!grant_research(&rules, &mut game, ACTOR, civic, true).unwrap());
    }
    for civic in [
        &ResearchKey::Civic(CivicId::Capitalism),
        &ResearchKey::Civic(CivicId::NuclearProgram),
    ] {
        assert!(grant_research(&rules, &mut game, ACTOR, civic, true).unwrap());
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
    for (key, civic) in [
        (&ResearchKey::Technology(TechnologyId::Seasteads), false),
        (&ResearchKey::Civic(CivicId::GlobalWarmingMitigation), true),
    ] {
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
    assert!(player.civics.contains(&CivicId::StateWorkforce));
    assert!(player.civics.contains(&CivicId::Mysticism));
    assert_eq!(player.governor_titles, 6);
    assert_eq!(player.unassigned_envoys, 5);
    assert_eq!(player.diplomatic_victory_points, 4);

    assert!(
        grant_research(
            &rules,
            &mut game,
            ACTOR,
            &ResearchKey::Civic(CivicId::Conservation),
            true
        )
        .unwrap()
    );
    let sim = Simulator::new(Arc::clone(&rules), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
    assert!(!restored.game.flow.pending_events.is_empty());
    configuration_fixture::repair(&mut restored, ACTOR);
    assert!(restored.game.flow.pending_events.is_empty());
    for civic in [
        &ResearchKey::Civic(CivicId::StateWorkforce),
        &ResearchKey::Civic(CivicId::Mysticism),
        &ResearchKey::Civic(CivicId::Conservation),
    ] {
        assert!(!grant_research(&restored.rules, &mut restored.game, ACTOR, civic, true).unwrap());
    }
    let player = restored.game.players.get(ACTOR).unwrap();
    assert_eq!(player.governor_titles, 6);
    assert_eq!(player.unassigned_envoys, 8);
    assert_eq!(player.diplomatic_victory_points, 4);
}

#[test]
fn editable_rewards_are_scoped_to_their_research_tree() {
    let mut rules = Ruleset::stock();
    rules.research_completion_rewards.civics.insert(
        ResearchKey::Civic(CivicId::Mysticism),
        ResearchCompletionReward {
            envoys: 4,
            ..Default::default()
        },
    );
    let mut game = game(&rules, StartEra::Ancient);
    assert_eq!(
        grant_research(
            &rules,
            &mut game,
            ACTOR,
            &ResearchKey::Civic(CivicId::Mysticism),
            false,
        ),
        Err("research belongs to the other tree".into())
    );

    assert!(
        grant_research(
            &rules,
            &mut game,
            ACTOR,
            &ResearchKey::Technology(TechnologyId::Pottery),
            false
        )
        .unwrap()
    );
    assert_eq!(game.players.get(ACTOR).unwrap().unassigned_envoys, 0);
    assert!(
        grant_research(
            &rules,
            &mut game,
            ACTOR,
            &ResearchKey::Civic(CivicId::Mysticism),
            true
        )
        .unwrap()
    );
    assert_eq!(game.players.get(ACTOR).unwrap().unassigned_envoys, 4);
}

#[test]
fn lifetime_governor_title_cap_survives_spending_and_reload() {
    let mut rules = Ruleset::stock();
    rules
        .research_completion_rewards
        .civics
        .get_mut(&ResearchKey::Civic(CivicId::Guilds))
        .unwrap()
        .governor_titles = 3;
    let rules = Arc::new(rules);
    let mut sim = Simulator::new(rules.clone(), game(&rules, StartEra::Ancient)).unwrap();
    let settler = sim
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == ACTOR && unit.kind == UnitKind::Settler)
        .unwrap()
        .0;
    sim.execute(
        ACTOR,
        Command::FoundCity {
            settler,
            name: "Capital".into(),
        },
    )
    .unwrap();
    let city = sim.game.players.get(ACTOR).unwrap().capital.unwrap();

    assert!(
        grant_research(
            &rules,
            &mut sim.game,
            ACTOR,
            &ResearchKey::Civic(CivicId::StateWorkforce),
            true
        )
        .unwrap()
    );
    for _ in 0..46 {
        assert!(
            grant_research(
                &rules,
                &mut sim.game,
                ACTOR,
                &ResearchKey::Civic(CivicId::FutureCivic),
                true
            )
            .unwrap()
        );
    }
    assert_eq!(sim.game.players.get(ACTOR).unwrap().governor_titles, 47);
    assert!(
        grant_research(
            &rules,
            &mut sim.game,
            ACTOR,
            &ResearchKey::Civic(CivicId::Guilds),
            true
        )
        .unwrap()
    );
    assert_eq!(sim.game.players.get(ACTOR).unwrap().governor_titles, 48);

    configuration_fixture::repair(&mut sim, ACTOR);
    let kind = GovernorKind::Pingala;
    for command in [
        DiplomaticCommand::AppointGovernor { kind, city },
        DiplomaticCommand::PromoteGovernor {
            kind,
            promotion: Promotion::Researcher,
        },
        DiplomaticCommand::AssignGovernor { kind, city: None },
    ] {
        sim.execute(ACTOR, Command::System(SystemCommand::Diplomacy(command)))
            .unwrap();
    }
    let player = sim.game.players.get(ACTOR).unwrap();
    assert_eq!(
        (player.governor_titles, player.governor_titles_spent),
        (46, Some(2))
    );
    let favor = player.diplomatic_favor;
    let rules = sim.rules.clone();
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();

    assert!(
        grant_research(
            &rules,
            &mut restored.game,
            ACTOR,
            &ResearchKey::Civic(CivicId::EarlyEmpire),
            true
        )
        .unwrap()
    );
    assert!(
        grant_research(
            &rules,
            &mut restored.game,
            ACTOR,
            &ResearchKey::Civic(CivicId::FutureCivic),
            true
        )
        .unwrap()
    );
    let player = restored.game.players.get(ACTOR).unwrap();
    assert_eq!(
        (player.governor_titles, player.governor_titles_spent),
        (46, Some(2))
    );
    assert_eq!(player.diplomatic_favor, favor + 50);
    assert_eq!(ResearchKind::Civic.repeatable_completions(player), 47);
}

#[test]
fn older_snapshot_keeps_unspent_titles_without_inventing_spending_history() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = game(&rules, StartEra::Ancient);
    let player = game.players.get_mut(ACTOR).unwrap();
    player.governor_titles = 48;
    player.governors.push(c6_sim::model::Governor {
        promotions: [Promotion::Researcher].into(),
        ..c6_sim::model::Governor::new(GovernorKind::Pingala)
    });
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let player = snapshot["game"]["players"]["slots"][0]
        .as_object_mut()
        .unwrap();
    assert_eq!(player.remove("governor_titles_spent"), Some(0.into()));

    let mut restored = Simulator::from_snapshot_json(rules.clone(), &snapshot.to_string()).unwrap();
    let player = restored.game.players.get(ACTOR).unwrap();
    assert_eq!(
        (player.governor_titles, player.governor_titles_spent),
        (48, None)
    );
    assert_eq!(player.governors.len(), 1);

    assert!(
        grant_research(
            &rules,
            &mut restored.game,
            ACTOR,
            &ResearchKey::Civic(CivicId::FutureCivic),
            true
        )
        .unwrap()
    );
    let player = restored.game.players.get(ACTOR).unwrap();
    assert_eq!(
        (player.governor_titles, player.governor_titles_spent),
        (49, None)
    );
}

#[test]
fn a_large_research_reward_respects_the_lifetime_governor_title_cap() {
    let mut rules = Ruleset::stock();
    rules
        .research_completion_rewards
        .civics
        .get_mut(&ResearchKey::Civic(CivicId::StateWorkforce))
        .unwrap()
        .governor_titles = 50;
    let mut game = game(&rules, StartEra::Ancient);

    assert!(
        grant_research(
            &rules,
            &mut game,
            ACTOR,
            &ResearchKey::Civic(CivicId::StateWorkforce),
            true
        )
        .unwrap()
    );
    let player = game.players.get(ACTOR).unwrap();
    assert_eq!(
        (player.governor_titles, player.governor_titles_spent),
        (48, Some(0))
    );
}

#[test]
fn stock_nonmajor_research_checks_title_eligibility_independently() {
    let rules = Ruleset::stock();
    let mut game = game(&rules, StartEra::Ancient);
    let city_state = game.players.insert(Player {
        alive: true,
        kind: PlayerKind::CityState,
        ..Player::default()
    });

    for civic in [
        &ResearchKey::Civic(CivicId::NearFutureGovernance),
        &ResearchKey::Civic(CivicId::GlobalWarmingMitigation),
        &ResearchKey::Civic(CivicId::FutureCivic),
    ] {
        assert!(grant_research(&rules, &mut game, city_state, civic, true).unwrap());
    }
    let player = game.players.get(city_state).unwrap();
    assert_eq!(player.unassigned_envoys, 6);
    assert_eq!(player.diplomatic_victory_points, 1);
    assert_eq!(player.diplomatic_favor, 50);
    assert_eq!(player.governor_titles, 0);
}
