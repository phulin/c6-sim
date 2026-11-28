use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::{PolicyKind, ProjectKind, ResourceKind};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::model::UnitKind;
use std::sync::Arc;

use c6_sim::{
    Simulator,
    civilization::CivilizationSelection,
    engine::{Command, Error, GameEvent, Obligation, grant_research},
    ids::{CityId, Id, PlayerId},
    model::{Era, PlayerKind},
    query,
    research::{self, ResearchKind, ResearchKind::*},
    rules::Ruleset,
    setup::{GameConfig, new_game_with_roster},
};

fn simulator() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let identity = CivilizationSelection {
        civilization: CivilizationKind::Rome,
        leader: LeaderKind::Trajan,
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

fn choose_tech(sim: &mut Simulator, actor: PlayerId, key: &ResearchKey) {
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: key.technology().unwrap(),
        },
    )
    .unwrap();
}

fn destination(kind: ResearchKind, key: &ResearchKey) -> Command {
    Command::ChooseResearchDestination {
        kind,
        destination: *key,
    }
}

fn append_destination(kind: ResearchKind, key: &ResearchKey) -> Command {
    Command::AppendResearchDestination {
        kind,
        destination: *key,
    }
}

#[test]
fn engine_and_standalone_choices_defer_banked_research_until_allocation() {
    for (kind, key, command, unavailable) in [
        (
            Technology,
            &ResearchKey::Technology(TechnologyId::Pottery),
            Command::ChooseResearch {
                technology: TechnologyId::Pottery,
            },
            "technology unavailable",
        ),
        (
            Civic,
            &ResearchKey::Civic(CivicId::CodeOfLaws),
            Command::ChooseCivic {
                civic: CivicId::CodeOfLaws,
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
        research::select(&sim.rules, &mut standalone, actor, kind, *key).unwrap();
        let player = sim.game.players.get(actor).unwrap();
        assert!(!kind.completed(player, key));
        assert_eq!(kind.track(player).selected.as_ref(), Some(key));
        assert_eq!(kind.track(player).overflow, price + 17);
        assert!(
            report
                .events
                .iter()
                .all(|event| !event.ends_with(key.as_str()))
        );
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
                    policies: vec![PolicyKind::Discipline, PolicyKind::GodKing],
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
            research::select(&sim.rules, &mut standalone, actor, kind, *key),
            Err("research unavailable".into()),
        );
    }
}

#[test]
fn destination_survives_snapshot_and_advances_at_the_next_ordinary_credit() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    let pottery = sim.rules.technologies[&ResearchKey::Technology(TechnologyId::Pottery)].cost;
    let writing = sim.rules.technologies[&ResearchKey::Technology(TechnologyId::Writing)].cost;
    research::credit_income(
        &sim.rules,
        &mut sim.game,
        actor,
        Technology,
        pottery + writing + 17,
    )
    .unwrap();

    let report = sim
        .execute(
            actor,
            destination(Technology, &ResearchKey::Technology(TechnologyId::Writing)),
        )
        .unwrap();
    assert!(
        report
            .events
            .iter()
            .all(|event| !event.starts_with("Researched"))
    );
    let track = &sim.game.players.get(actor).unwrap().research;
    assert_eq!(
        track.selected,
        Some(ResearchKey::Technology(TechnologyId::Pottery))
    );
    assert_eq!(track.overflow, pottery + writing + 17);
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 0).unwrap();
    let track = &sim.game.players.get(actor).unwrap().research;
    assert_eq!(
        track.destination,
        Some(ResearchKey::Technology(TechnologyId::Writing))
    );
    assert_eq!(
        track.selected,
        Some(ResearchKey::Technology(TechnologyId::Writing))
    );
    assert_eq!(
        track.invested(&ResearchKey::Technology(TechnologyId::Writing)),
        0
    );
    assert_eq!(track.overflow, writing + 17);
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .technologies
            .contains(&TechnologyId::Writing)
    );

    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for run in [&mut sim, &mut replay] {
        research::credit_income(&run.rules, &mut run.game, actor, Technology, 0).unwrap();
        let report = run
            .execute(
                actor,
                destination(
                    Technology,
                    &ResearchKey::Technology(TechnologyId::BronzeWorking),
                ),
            )
            .unwrap();
        let track = &run.game.players.get(actor).unwrap().research;
        assert_eq!(
            track.invested(&ResearchKey::Technology(TechnologyId::Mining)),
            0
        );
        assert_eq!(track.overflow, 17);
        research::credit_income(&run.rules, &mut run.game, actor, Technology, 0).unwrap();
        let track = &run.game.players.get(actor).unwrap().research;
        assert_eq!(
            track.destination,
            Some(ResearchKey::Technology(TechnologyId::BronzeWorking))
        );
        assert_eq!(
            track.selected,
            Some(ResearchKey::Technology(TechnologyId::Mining))
        );
        assert_eq!(
            track.invested(&ResearchKey::Technology(TechnologyId::Mining)),
            17
        );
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
fn append_keeps_the_current_queue_allocations_and_deduplicates_shared_tasks() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    let start = append_destination(
        Technology,
        &ResearchKey::Technology(TechnologyId::BronzeWorking),
    );
    assert!(c6_sim::action_space::resolves(
        &Obligation::Research,
        &start
    ));
    sim.execute(actor, start).unwrap();
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 537).unwrap();

    let append = append_destination(Technology, &ResearchKey::Technology(TechnologyId::Masonry));
    let view = sim.player_view().unwrap();
    let quote = view
        .research_append_quote(Technology, &ResearchKey::Technology(TechnologyId::Masonry))
        .unwrap();
    let expected = [
        ResearchKey::Technology(TechnologyId::Mining),
        ResearchKey::Technology(TechnologyId::BronzeWorking),
        ResearchKey::Technology(TechnologyId::Masonry),
    ];
    assert!(quote.steps.iter().map(|step| step.key).eq(expected));
    assert_eq!(
        quote.steps[0].remaining_cost,
        sim.rules.technologies[&ResearchKey::Technology(TechnologyId::Mining)].cost - 537
    );
    assert!(view.allows(&append).unwrap());
    assert!(view.action_space().unwrap().contains(&append));
    assert!(
        view.research_append_quote(
            Technology,
            &ResearchKey::Technology(TechnologyId::BronzeWorking)
        )
        .is_none()
    );

    let mut session = sim.decision_session();
    assert_eq!(
        session
            .player_view()
            .unwrap()
            .research_append_quote(Technology, &ResearchKey::Technology(TechnologyId::Masonry)),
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

    choose_tech(
        &mut sim,
        actor,
        &ResearchKey::Technology(TechnologyId::Mining),
    );
    assert_eq!(
        sim.player_view().unwrap().research_queue(Technology),
        [ResearchKey::Technology(TechnologyId::Mining)]
    );
    let track = &sim.game.players.get(actor).unwrap().research;
    assert_eq!(
        track.invested(&ResearchKey::Technology(TechnologyId::Mining)),
        537
    );
    assert!(track.destination.is_none());
}

#[test]
fn snapshots_restore_legacy_schedule_and_reject_invalid_persisted_tasks() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.execute(
        actor,
        destination(
            Technology,
            &ResearchKey::Technology(TechnologyId::Machinery),
        ),
    )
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
            ResearchKey::Technology(TechnologyId::Mining),
            ResearchKey::Technology(TechnologyId::BronzeWorking),
            ResearchKey::Technology(TechnologyId::IronWorking),
            ResearchKey::Technology(TechnologyId::Wheel),
            ResearchKey::Technology(TechnologyId::Engineering),
            ResearchKey::Technology(TechnologyId::Machinery)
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
fn changing_research_preserves_paused_work_and_replays_after_snapshot() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    choose_tech(
        &mut sim,
        actor,
        &ResearchKey::Technology(TechnologyId::Pottery),
    );
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 500).unwrap();
    choose_tech(
        &mut sim,
        actor,
        &ResearchKey::Technology(TechnologyId::Mining),
    );
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 300).unwrap();

    let state = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &state).unwrap();
    for run in [&mut sim, &mut replay] {
        choose_tech(run, actor, &ResearchKey::Technology(TechnologyId::Pottery));
        let track = &run.game.players.get(actor).unwrap().research;
        assert_eq!(
            track.selected,
            Some(ResearchKey::Technology(TechnologyId::Pottery))
        );
        assert_eq!(
            track.invested(&ResearchKey::Technology(TechnologyId::Pottery)),
            500
        );
        assert_eq!(
            track.invested(&ResearchKey::Technology(TechnologyId::Mining)),
            300
        );
        assert_eq!(track.overflow, 0);
        assert_eq!(
            query::research_cost(
                &run.rules,
                &run.game,
                actor,
                &ResearchKey::Technology(TechnologyId::Pottery),
                false
            ),
            Some(
                run.rules.technologies[&ResearchKey::Technology(TechnologyId::Pottery)].cost - 500
            ),
        );
        choose_tech(run, actor, &ResearchKey::Technology(TechnologyId::Mining));
        research::credit_income(&run.rules, &mut run.game, actor, Technology, 100).unwrap();
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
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
    let civics = [
        ResearchKey::Civic(CivicId::CodeOfLaws),
        ResearchKey::Civic(CivicId::ForeignTrade),
    ];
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
        research::select(&sim.rules, &mut sim.game, actor, Civic, key).unwrap();
        research::credit_income(&sim.rules, &mut sim.game, actor, Civic, 0).unwrap();
        let player = sim.game.players.get(actor).unwrap();
        assert!(player.civics.contains(&key.civic().unwrap()));
        assert!(player.civic_research.selected.is_none());
        assert_eq!(player.civic_research.invested(&key), 0);
    }
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.civic_research.overflow, 137);
    assert_eq!(
        sim.game.systems.culture.lifetime_culture[&actor].hundredths(),
        opening_culture.hundredths() + i64::from(remaining),
    );
}

#[test]
fn late_stock_boosts_use_the_live_price_and_their_stock_rows() {
    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.game.world.era = Era::Future;

    for (kind, key, price, credit) in [
        (
            Technology,
            &ResearchKey::Technology(TechnologyId::OffworldMission),
            250_000,
            99_600,
        ),
        (
            Civic,
            &ResearchKey::Civic(CivicId::NearFutureGovernance),
            248_000,
            222_800,
        ),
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
fn future_tech_requires_a_new_choice_and_stacks_project_production() {
    use c6_sim::{
        model::{City, Production},
        space_race::SpaceProject,
    };

    let mut sim = simulator();
    let actor = sim.game.active_player;
    sim.game.world.era = Era::Future;
    let key = &ResearchKey::Technology(TechnologyId::FutureTech);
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
                .filter(|item| *item != key)
                .filter_map(|key| key.technology()),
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
                technology: key.technology().unwrap(),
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
                .filter(|event| matches!(event, GameEvent::ResearchCompleted { key, .. } if key == &ResearchKey::Technology(TechnologyId::FutureTech)))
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
    assert_eq!(player.research.selected.as_ref(), Some(key));
    assert_eq!(player.research.invested(key), 0);
    assert_eq!(player.research.overflow, 19);
    research::credit_income(&sim.rules, &mut sim.game, actor, Technology, 0).unwrap();
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.research.invested(key), 19);

    let city = sim.game.cities.insert(City {
        owner: actor,
        production: Some(Production::Project(ProjectKind::CampusResearchGrants)),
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
    sim.game.cities.get_mut(city).unwrap().production =
        Some(Production::Project(SpaceProject::EarthSatellite.kind()));
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, 100),
        124
    );
    sim.game.cities.get_mut(city).unwrap().production =
        Some(Production::Building(c6_sim::model::BuildingKind::Monument));
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, 100),
        100
    );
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
    tile.resource = Some(ResourceKind::Wheat);
    let builder = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Builder,
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 1,
        ..Default::default()
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.units.push(builder);
    player.technologies.insert(
        sim.rules.resources[ResourceKind::Wheat]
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
        for id in [
            CivicId::EarlyEmpire,
            CivicId::CivilService,
            CivicId::Urbanization,
        ] {
            assert_eq!(
                player.boosted_civics.contains(&id),
                expected.contains(&id.as_str())
            );
        }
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
    assert!(
        grant_research(
            &sim.rules,
            &mut sim.game,
            actor,
            &ResearchKey::Civic(CivicId::CodeOfLaws),
            true
        )
        .unwrap()
    );
    sim.execute(
        actor,
        Command::SetPolicies {
            policies: vec![PolicyKind::Discipline, PolicyKind::GodKing],
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    )
    .unwrap();
    for owner in [actor, rival] {
        let player = sim.game.players.get_mut(owner).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    let key = &ResearchKey::Civic(CivicId::EarlyEmpire);
    let price = research::full_cost(&sim.rules, &sim.game, Civic, key).unwrap();
    let prerequisites = sim.rules.civics[key].prerequisites.clone();
    let player = sim.game.players.get_mut(actor).unwrap();
    player
        .civics
        .extend(prerequisites.into_iter().filter_map(ResearchKey::civic));
    player.civic_research.selected = Some(*key);
    player
        .civic_research
        .investments
        .insert(*key, price - 1_000);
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
