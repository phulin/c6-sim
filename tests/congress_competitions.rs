//! Scored competition scheduling, ballots, scoring, and prize integration.
use c6_sim::model::DistrictKind;
use c6_sim::{
    congress::{self as c, Agenda, Resolution, ScoredKind, Session, Side, Target},
    content::stock_ruleset,
    culture::{self, Class},
    engine::{self},
    ids::*,
    model::*,
    production, query,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
};
use std::{collections::BTreeMap, sync::Arc};

fn fixture() -> (Ruleset, Game) {
    fixture_with_speed(GameSpeed::Standard)
}

fn fixture_with_speed(game_speed: GameSpeed) -> (Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            game_speed,
            width: 24,
            height: 16,
            major_players: 4,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.turn = 30;
    game.world.era = Era::Information;
    for actor in [PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3)] {
        let plot = game
            .units
            .get(game.players.get(actor).unwrap().units[0])
            .unwrap()
            .plot;
        let city = game.cities.insert(City {
            owner: actor,
            founder: actor,
            plot,
            population: 4,
            hp: 200,
            loyalty: 100,
            territory: [plot].into(),
            ..Default::default()
        });
        let player = game.players.get_mut(actor).unwrap();
        player.cities.push(city);
        player.capital = Some(city);
        player.era = Era::Information;
        player.diplomatic_favor = 1000;
        player
            .met
            .extend([PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3)]);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.city = Some(city);
        district(&mut game, city, DistrictKind::CityCenter, &[]);
    }
    game.players.get_mut(PlayerId(0)).unwrap().civilization = "sweden".into();
    (rules, game)
}

fn district(game: &mut Game, city: CityId, kind: DistrictKind, buildings: &[&str]) -> DistrictId {
    let center = game.cities.get(city).unwrap().plot;
    let plot = if kind == DistrictKind::CityCenter {
        center
    } else {
        game.board
            .neighbors(center)
            .into_iter()
            .find(|plot| {
                let tile = game.board.get(*plot).unwrap();
                tile.city.is_none() && tile.district.is_none()
            })
            .unwrap()
    };
    let owner = game.cities.get(city).unwrap().owner;
    let district = game.districts.insert(District {
        city,
        plot,
        kind: kind,
        buildings: buildings.iter().map(|key| (*key).into()).collect(),
        ..Default::default()
    });
    let c = game.cities.get_mut(city).unwrap();
    c.districts.push(district);
    c.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.district = Some(district);
    tile.terrain = Terrain::Grassland;
    tile.feature = None;
    district
}

fn vote(rules: &Ruleset, game: &mut Game, actor: PlayerId, command: c::Command) {
    c::validate(rules, game, actor, &command).unwrap();
    c::apply(rules, game, actor, command);
}

/// Find this category via ordinary scheduling.
fn open_session_for(rules: &Ruleset, game: &mut Game, kind: ScoredKind) {
    assert!(try_open_session_for(rules, game, kind));
}

fn try_open_session_for(rules: &Ruleset, game: &mut Game, kind: ScoredKind) -> bool {
    match kind {
        ScoredKind::WorldsFair => game.world.era = Era::Modern,
        ScoredKind::InternationalSpaceStation => game.world.era = Era::Future,
        _ => {}
    }
    let initial = game.clone();
    for seed in 0..256 {
        *game = initial.clone();
        game.rng.gameplay = c6_sim::rng::Rng::new(seed);
        c::on_round(rules, game);
        assert!(c::open_voting(rules, game, &mut Vec::new()));
        if game
            .systems
            .congress
            .session
            .as_ref()
            .unwrap()
            .agenda
            .iter()
            .any(|agenda| agenda.resolution == Resolution::ScoredCompetition(kind))
        {
            return true;
        }
    }
    false
}

fn approve_competition(rules: &Ruleset, game: &mut Game, kind: ScoredKind) {
    let participants = game
        .systems
        .congress
        .session
        .as_ref()
        .unwrap()
        .participants
        .clone();
    for actor in participants {
        for option in c::ballot_options(rules, game, actor) {
            let command = c::Command::Vote {
                agenda: option.agenda,
                // Keep Player 0's ordinary-resolution votes on the losing side so the
                // victory-point assertions measure only the competition prizes.
                side: if (option.resolution == Resolution::ScoredCompetition(kind)
                    && actor != PlayerId(3))
                    || (option.resolution != Resolution::ScoredCompetition(kind)
                        && actor == PlayerId(0))
                {
                    Side::A
                } else {
                    Side::B
                },
                target: option.targets.last().unwrap().clone(),
                votes: 1,
            };
            vote(rules, game, actor, command);
        }
    }
    assert!(game.systems.congress.session.is_none());
}

fn start(rules: &Ruleset, game: &mut Game, kind: ScoredKind) {
    let normal_actor = game.active_player;
    open_session_for(rules, game, kind);
    approve_competition(rules, game, kind);
    game.active_player = normal_actor;
    assert_eq!(
        game.systems.congress.scored.last().unwrap().members,
        [PlayerId(0), PlayerId(1), PlayerId(2)]
    );
}

fn finish(rules: &Ruleset, game: &mut Game) {
    game.turn = game.systems.congress.scored.last().unwrap().deadline;
    c::on_round(rules, game);
}

fn complete_project(rules: &Ruleset, game: &mut Game, city: CityId, project: &str) {
    production::select(rules, game, city, Production::Project(project.into())).unwrap();
    let cost = rules.projects[project].cost;
    production::add(rules, game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        rules,
        game,
        city,
        &mut vec![]
    ));
}

fn complete(rules: &Ruleset, game: &mut Game, city: CityId, project: &str) {
    complete_project(rules, game, city, project);
    let actor = game.cities.get(city).unwrap().owner;
    let mut sim = c6_sim::Simulator {
        rules: std::sync::Arc::new(rules.clone()),
        game: game.clone(),
    };
    // A normal policy command drains the shared semantic-event checkpoint.
    sim.execute(
        actor,
        engine::Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    *game = sim.game;
}

#[test]
fn every_ordinary_category_schedules_and_waits_for_external_ballots() {
    for kind in ScoredKind::ALL {
        let (rules, mut game) = fixture();
        start(&rules, &mut game, kind);
        assert_eq!(
            game.players
                .get(PlayerId(0))
                .unwrap()
                .diplomatic_victory_points,
            0
        );
        let saved = serde_json::to_string(&game).unwrap();
        let restored: Game = serde_json::from_str(&saved).unwrap();
        c::validate_state(&rules, &restored).unwrap();
        let rng = serde_json::to_string(&game.rng).unwrap();
        game.active_player = PlayerId(3);
        let sim = c6_sim::Simulator {
            rules: Arc::new(rules),
            game,
        };
        let view = sim.player_view().unwrap();
        let mut competitions = view.congress_competitions();
        let competition = competitions.next().unwrap();
        assert_eq!(competition.kind, kind);
        assert_eq!(competition.deadline, view.turn() + 30);
        assert_eq!(competition.opened, view.turn());
        assert!(!competition.resolved);
        assert_eq!(competition.members, [PlayerId(0), PlayerId(1), PlayerId(2)]);
        assert!(!competition.scores.contains_key(&view.player()));
        assert!(competition.scores.values().all(|&score| score == 0));
        assert!(competitions.next().is_none());
        assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
    }
    let (rules, mut game) = fixture();
    game.world.era = Era::Industrial;
    game.players.get_mut(PlayerId(0)).unwrap().civilization = "rome".into();
    c::on_round(&rules, &mut game);
    assert!(c::open_voting(&rules, &mut game, &mut Vec::new()));
    assert!(
        game.systems
            .congress
            .session
            .as_ref()
            .unwrap()
            .agenda
            .iter()
            .all(|agenda| !matches!(agenda.resolution, Resolution::ScoredCompetition(_)))
    );
    for kind in [
        ScoredKind::NobelPeace,
        ScoredKind::NobelPhysics,
        ScoredKind::NobelLiterature,
    ] {
        assert!(!kind.available_in(Era::Industrial, false));
        assert!(kind.available_in(Era::Industrial, true));
    }
    assert!(!ScoredKind::WorldsFair.available_in(Era::Industrial, true));
    assert!(!ScoredKind::WorldGames.available_in(Era::Modern, true));
    assert!(!ScoredKind::InternationalSpaceStation.available_in(Era::Atomic, true));
}

#[test]
fn competition_awards_before_completion_round_contributions_at_every_speed() {
    for (speed, interval, ballot_delay) in [
        (GameSpeed::Online, 20, 0),
        (GameSpeed::Quick, 25, 2),
        (GameSpeed::Standard, 30, 0),
        (GameSpeed::Epic, 40, 0),
        (GameSpeed::Marathon, 60, 0),
    ] {
        let (rules, mut game) = fixture_with_speed(speed);
        game.turn = 100;
        let actor = PlayerId(0);
        let city = game.players.get(actor).unwrap().cities[0];
        let kind = ScoredKind::WorldGames;
        district(
            &mut game,
            city,
            DistrictKind::EntertainmentComplex,
            &["stadium"],
        );
        open_session_for(&rules, &mut game, kind);
        let opened = game.systems.congress.session.as_ref().unwrap().opened;
        assert_eq!(opened, game.turn);
        for _ in 0..ballot_delay {
            game.turn += 1;
            c::on_round(&rules, &mut game);
        }
        approve_competition(&rules, &mut game, kind);
        assert_eq!(
            game.systems.congress.scored[0].opened,
            opened + ballot_delay
        );
        let deadline = opened + ballot_delay + interval;
        assert_eq!(game.systems.congress.scored[0].deadline, deadline);
        while game.turn < opened + interval - 1 {
            game.turn += 1;
            c::on_round(&rules, &mut game);
        }
        assert!(game.systems.congress.session.is_none());
        assert!(!game.systems.congress.scored[0].resolved);
        assert!(c::competition_project_allowed(
            &game,
            actor,
            "train_athletes"
        ));
        assert_eq!(
            game.players.get(actor).unwrap().diplomatic_victory_points,
            0
        );

        if ballot_delay > 0 {
            game.turn += 1;
            c::on_round(&rules, &mut game);
            let mut overlapping = game.clone();
            assert!(c::open_voting(&rules, &mut overlapping, &mut Vec::new()));
            assert!(overlapping.systems.congress.session.is_some());
            assert!(!overlapping.systems.congress.scored[0].resolved);
        }
        while game.turn < deadline - 1 {
            game.turn += 1;
            c::on_round(&rules, &mut game);
        }
        assert!(!game.systems.congress.scored[0].resolved);
        let expected_score = i64::from(interval - 1) * 1000;
        assert_eq!(
            game.systems.congress.scored[0].scores[&actor],
            expected_score
        );
        game.turn += 1;
        let events = c::on_round(&rules, &mut game);
        assert!(
            events
                .iter()
                .any(|event| event == "Scored competition World Games completed")
        );
        assert!(game.systems.congress.session.is_none());
        assert!(game.systems.congress.scored[0].resolved);
        assert_eq!(game.systems.congress.scored[0].deadline, deadline - 1);
        assert_eq!(
            game.systems.congress.scored[0].last_scored_turn,
            deadline - 1
        );
        assert_eq!(
            game.systems.congress.scored[0].scores[&actor],
            expected_score
        );
        assert!(!c::competition_project_allowed(
            &game,
            actor,
            "train_athletes"
        ));
        assert_eq!(
            game.players.get(actor).unwrap().diplomatic_victory_points,
            1
        );

        let mut opening_events = events;
        assert!(c::open_voting(&rules, &mut game, &mut opening_events));
        assert_eq!(
            opening_events.last().unwrap(),
            "World Congress session opened"
        );
        assert_eq!(
            game.systems.congress.session.as_ref().unwrap().opened,
            deadline
        );
        assert_eq!(
            game.players.get(actor).unwrap().diplomatic_victory_points,
            1
        );
    }
}

#[test]
fn authored_agenda_and_late_ballots_respect_the_competition_cutoff() {
    let (rules, mut game) = fixture();
    let opened = game.turn;
    let kind = ScoredKind::WorldGames;
    game.phase = Phase::WorldCongress(c6_sim::congress::VotingSession::Regular);
    game.systems.congress.session = Some(Session {
        opened,
        participants: vec![PlayerId(0)],
        agenda: vec![Agenda {
            resolution: Resolution::ScoredCompetition(kind),
            ballots: BTreeMap::new(),
        }],
    });
    let mut no_calendar = game.clone();
    game.systems.congress.last_session = opened;
    let mut late = game.clone();
    game.turn = opened + 1;
    approve_competition(&rules, &mut game, kind);
    assert_eq!(game.systems.congress.scored[0].deadline, opened + 29);
    c::validate_state(&rules, &game).unwrap();

    approve_competition(&rules, &mut no_calendar, kind);
    assert!(no_calendar.systems.congress.scored.is_empty());
    no_calendar.turn += 1;
    c::on_round(&rules, &mut no_calendar);
    assert!(c::open_voting(&rules, &mut no_calendar, &mut Vec::new()));
    assert!(no_calendar.systems.congress.session.is_some());

    late.turn = opened + 29;
    approve_competition(&rules, &mut late, kind);
    assert_eq!(late.systems.congress.history[0].side, Side::A);
    assert!(late.systems.congress.scored.is_empty());
    assert!(!c::competition_project_allowed(
        &late,
        PlayerId(0),
        "train_athletes"
    ));
    late.turn += 1;
    c::on_round(&rules, &mut late);
    assert!(c::open_voting(&rules, &mut late, &mut Vec::new()));
    assert_eq!(
        late.systems.congress.session.as_ref().unwrap().opened,
        late.turn
    );
}

#[test]
fn rejection_and_unanswered_ballots_never_enroll_or_start() {
    let (rules, mut game) = fixture();
    game.phase = Phase::WorldCongress(c6_sim::congress::VotingSession::Regular);
    game.systems.congress.session = Some(Session {
        opened: game.turn,
        participants: vec![PlayerId(0), PlayerId(1)],
        agenda: vec![Agenda {
            resolution: Resolution::ScoredCompetition(ScoredKind::WorldGames),
            ballots: BTreeMap::new(),
        }],
    });
    vote(
        &rules,
        &mut game,
        PlayerId(0),
        c::Command::Vote {
            agenda: 0,
            side: Side::B,
            target: Target::Competition(ScoredKind::WorldGames),
            votes: 1,
        },
    );
    game.turn += 100;
    c::on_round(&rules, &mut game);
    assert!(game.systems.congress.scored.is_empty());
    assert!(c::pending_decision(&rules, &game, PlayerId(1)).is_some());
    vote(
        &rules,
        &mut game,
        PlayerId(1),
        c::Command::Vote {
            agenda: 0,
            side: Side::B,
            target: Target::Competition(ScoredKind::WorldGames),
            votes: 1,
        },
    );
    assert!(game.systems.congress.scored.is_empty());
}

#[test]
fn world_games_projects_passive_scores_and_tourism_use_real_consumers() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let city = game.players.get(actor).unwrap().cities[0];
    let campus = district(&mut game, city, DistrictKind::Observatory, &[]);
    let stadium = district(
        &mut game,
        city,
        DistrictKind::EntertainmentComplex,
        &["stadium"],
    );
    assert!(!c::competition_project_allowed(
        &game,
        actor,
        "train_athletes"
    ));
    assert!(
        query::can_produce(
            &rules,
            &game,
            city,
            &Production::Project("train_athletes".into())
        )
        .is_err()
    );
    start(&rules, &mut game, ScoredKind::WorldGames);
    assert!(
        query::can_produce(
            &rules,
            &game,
            city,
            &Production::Project("train_athletes".into())
        )
        .is_err()
    );
    game.districts
        .get_mut(stadium)
        .unwrap()
        .buildings
        .set_pillaged("stadium", true);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 1_000);
    assert!(
        query::can_produce(
            &rules,
            &game,
            city,
            &Production::Project("train_athletes".into())
        )
        .is_ok()
    );
    assert!(
        query::can_produce(
            &rules,
            &game,
            game.players.get(PlayerId(3)).unwrap().cities[0],
            &Production::Project("train_athletes".into())
        )
        .is_err()
    );
    complete(&rules, &mut game, city, "train_athletes");
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 51_000);
    c::on_round(&rules, &mut game);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 51_000);
    let before = culture::tourism_sources_in_city(&rules, &game, actor, city).secular;
    finish(&rules, &mut game);
    assert_eq!(
        culture::tourism_sources_in_city(&rules, &game, actor, city).secular - before,
        200
    );
    game.districts
        .get_mut(stadium)
        .unwrap()
        .buildings
        .set_pillaged("stadium", false);
    assert_eq!(c::competition_tourism(&rules, &game, city), 400);
    let aquatic_center = district(
        &mut game,
        city,
        DistrictKind::WaterPark,
        &["aquatic_center"],
    );
    assert_eq!(c::competition_tourism(&rules, &game, city), 600);
    game.districts
        .get_mut(aquatic_center)
        .unwrap()
        .buildings
        .set_pillaged("aquatic_center", true);
    assert_eq!(c::competition_tourism(&rules, &game, city), 400);
    game.districts.get_mut(campus).unwrap().pillaged = true;
    assert_eq!(c::competition_tourism(&rules, &game, city), 200);
    assert!(!c::competition_project_allowed(
        &game,
        actor,
        "train_athletes"
    ));
    let snapshot = serde_json::to_string(&game).unwrap();
    c::on_round(&rules, &mut game);
    assert_eq!(serde_json::to_string(&game).unwrap(), snapshot);
    assert_eq!(
        game.players.get(actor).unwrap().diplomatic_victory_points,
        1
    );
    let mut sim = c6_sim::Simulator {
        rules: Arc::new(rules),
        game,
    };
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), actor);
    assert_eq!(view.congress_competition_bonuses().athletic_tourism, 2);
    let competition = view.congress_competitions().next().unwrap();
    assert!(competition.resolved);
    assert_eq!(competition.scores[&actor], 51_000);

    sim.game.active_player = PlayerId(3);
    let view = sim.player_view().unwrap();
    assert_eq!(view.congress_competition_bonuses(), Default::default());
    assert_eq!(
        view.congress_competitions().next().unwrap().scores[&actor],
        51_000
    );
}

#[test]
fn stock_world_games_counts_installed_replacements_only_when_exact_base_is_absent() {
    use c6_sim::civilization::{ContentKind, UniqueContent};

    let (mut rules, mut game) = fixture();
    for (key, base) in [
        ("test_stadium_a", "stadium"),
        ("test_stadium_b", "stadium"),
        ("test_aquatic_center", "aquatic_center"),
    ] {
        rules
            .buildings
            .insert(key.into(), rules.buildings[base].clone());
        rules.unique_content.insert(
            key.into(),
            UniqueContent {
                constructible: true,
                kind: ContentKind::Building,
                civilization: Some("korea".into()),
                leader: None,
                replaces: Some(base.into()),
            },
        );
    }
    let [first, second, third, _] = [PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3)]
        .map(|actor| game.players.get(actor).unwrap().cities[0]);
    let stadium = district(
        &mut game,
        first,
        DistrictKind::EntertainmentComplex,
        &["stadium"],
    );
    district(
        &mut game,
        first,
        DistrictKind::EntertainmentComplex,
        &["test_stadium_a", "test_stadium_b"],
    );
    district(
        &mut game,
        first,
        DistrictKind::WaterPark,
        &["test_aquatic_center"],
    );
    let replacements = district(
        &mut game,
        second,
        DistrictKind::EntertainmentComplex,
        &["test_stadium_a", "test_stadium_b"],
    );
    district(
        &mut game,
        second,
        DistrictKind::WaterPark,
        &["aquatic_center"],
    );
    let incomplete = district(
        &mut game,
        third,
        DistrictKind::EntertainmentComplex,
        &["stadium"],
    );
    game.districts.get_mut(incomplete).unwrap().construction =
        production::ConstructionStatus::Placed;
    let stadium = game.districts.get_mut(stadium).unwrap();
    stadium.pillaged = true;
    stadium.buildings.set_pillaged("stadium", true);
    game.districts
        .get_mut(replacements)
        .unwrap()
        .buildings
        .set_pillaged("test_stadium_b", true);
    start(&rules, &mut game, ScoredKind::WorldGames);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(
        game.systems.congress.scored[0].scores,
        [(PlayerId(0), 2_000), (PlayerId(1), 3_000), (PlayerId(2), 0)].into()
    );
}

#[test]
fn stock_climate_uses_signed_round_changes_from_all_living_majors() {
    let (rules, mut game) = fixture();
    let [first, second, third, outsider] = [PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3)];
    let city = game.players.get(third).unwrap().cities[0];
    game.systems.environment.emissions.extend([
        (first, 90_000),
        (second, 20_000),
        (third, 60_000),
        (outsider, 100_000),
    ]);
    start(&rules, &mut game, ScoredKind::ClimateAccords);
    game.systems.environment.emissions.insert(first, 94_000);
    c6_sim::environment::project_completed(&mut game, third, city, "carbon_recapture");
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(
        c6_sim::environment::carbon_round_sample(&game)
            .unwrap()
            .changes,
        [(first, 4), (second, 0), (third, -50), (outsider, 0)].into()
    );
    assert_eq!(
        game.systems.congress.scored[0].scores,
        [(first, 0), (second, 4_000), (third, 54_000)].into()
    );
    let saved = serde_json::to_string(&game).unwrap();
    let mut restored: Game = serde_json::from_str(&saved).unwrap();
    for state in [&mut game, &mut restored] {
        // Repeating a scored round cannot reuse its sample.
        c::on_round(&rules, state);
        assert_eq!(state.systems.congress.scored[0].scores[&third], 54_000);

        // This round's largest source is not enrolled, so it affects the
        // benchmark without receiving any points.
        state
            .systems
            .environment
            .emissions
            .insert(outsider, 108_000);
        c6_sim::environment::project_completed(state, third, city, "carbon_recapture");
        state.turn += 1;
        c::on_round(&rules, state);
        assert_eq!(
            state.systems.congress.scored[0].scores,
            [(first, 8_000), (second, 12_000), (third, 112_000)].into()
        );

        // A dead major's emissions are excluded. With every living
        // change negative, the benchmark is zero.
        state.players.get_mut(outsider).unwrap().alive = false;
        state.systems.environment.emissions.extend([
            (first, 91_000),
            (second, 18_000),
            (outsider, 200_000),
        ]);
        c6_sim::environment::project_completed(state, third, city, "carbon_recapture");
        state.turn += 1;
        c::on_round(&rules, state);
        assert_eq!(
            state.systems.congress.scored[0].scores,
            [(first, 11_000), (second, 14_000), (third, 162_000)].into()
        );
    }
    assert_eq!(
        serde_json::to_string(&game).unwrap(),
        serde_json::to_string(&restored).unwrap()
    );
}

#[test]
fn stock_project_credit_is_available_after_approval_before_project_admission() {
    for (kind, project, points) in [
        (ScoredKind::WorldGames, "train_athletes", 50_000),
        (
            ScoredKind::InternationalSpaceStation,
            "train_astronauts",
            30_000,
        ),
        (
            ScoredKind::ClimateAccords,
            "decommission_coal_power_plant",
            100_000,
        ),
        (
            ScoredKind::ClimateAccords,
            "decommission_oil_power_plant",
            100_000,
        ),
        (
            ScoredKind::ClimateAccords,
            "decommission_nuclear_power_plant",
            100_000,
        ),
    ] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let outsider = PlayerId(3);
        start(&rules, &mut game, kind);
        assert!(!c::competition_project_allowed(&game, actor, project));
        c::on_competition_project(&mut game, outsider, project);
        c::on_competition_project(&mut game, actor, "carbon_recapture");
        assert!(
            !game.systems.congress.scored[0]
                .scores
                .contains_key(&outsider)
        );
        assert_eq!(game.systems.congress.scored[0].scores[&actor], 0);
        c::on_competition_project(&mut game, actor, project);
        assert_eq!(game.systems.congress.scored[0].scores[&actor], points);
        game.turn += 1;
        c::on_round(&rules, &mut game);
        assert!(c::competition_project_allowed(&game, actor, project));
        finish(&rules, &mut game);
        c::on_competition_project(&mut game, actor, project);
        assert_eq!(game.systems.congress.scored[0].scores[&actor], points);
    }
}

#[test]
fn climate_decommission_scores_and_removes_the_installed_plant() {
    for plant in ["coal_power_plant", "oil_power_plant", "nuclear_power_plant"] {
        let (rules, mut game) = fixture();
        let actor = PlayerId(0);
        let city = game.players.get(actor).unwrap().cities[0];
        let project = format!("decommission_{plant}");
        start(&rules, &mut game, ScoredKind::ClimateAccords);
        assert!(
            query::can_produce(
                &rules,
                &game,
                city,
                &Production::Project(project.clone().into())
            )
            .is_err()
        );
        game.turn += 1;
        c::on_round(&rules, &mut game);
        assert!(
            query::can_produce(
                &rules,
                &game,
                city,
                &Production::Project(project.clone().into())
            )
            .is_err()
        );
        let zone = district(&mut game, city, DistrictKind::IndustrialZone, &[plant]);
        game.systems.environment.reactor_age.insert(zone, 12);
        complete(&rules, &mut game, city, &project);
        assert!(
            !game
                .districts
                .get(zone)
                .unwrap()
                .buildings
                .is_installed(plant)
        );
        assert!(!game.systems.environment.reactor_age.contains_key(&zone));
        assert_eq!(game.systems.congress.scored[0].scores[&actor], 100_000);
        assert!(
            query::can_produce(
                &rules,
                &game,
                city,
                &Production::Project(project.clone().into())
            )
            .is_err()
        );
        game.systems.environment.emissions.insert(PlayerId(3), 1234);
        game.turn += 1;
        c::on_round(&rules, &mut game);
        assert_eq!(game.systems.congress.scored[0].scores[&actor], 101_000);
        let mut replay: Game =
            serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        finish(&rules, &mut game);
        finish(&rules, &mut replay);
        assert_eq!(
            serde_json::to_string(&game).unwrap(),
            serde_json::to_string(&replay).unwrap()
        );
        assert_eq!(
            game.players.get(actor).unwrap().diplomatic_victory_points,
            2
        );
        assert_eq!(game.players.get(actor).unwrap().diplomatic_favor, 1100);
    }
}

#[test]
fn tied_climate_leaders_get_first_place_and_only_their_positional_prize() {
    let (rules, mut game) = fixture();
    start(&rules, &mut game, ScoredKind::ClimateAccords);
    let leaders = [PlayerId(0), PlayerId(1), PlayerId(2)];
    let rewards_before: Vec<_> = leaders
        .iter()
        .map(|&actor| {
            let player = game.players.get(actor).unwrap();
            (player.diplomatic_victory_points, player.diplomatic_favor)
        })
        .collect();
    for actor in leaders {
        game.systems.congress.scored[0].scores.insert(actor, 70_000);
    }
    let rng = game.rng.clone();
    finish(&rules, &mut game);
    for ((actor, (points, favor)), prize) in
        leaders.into_iter().zip(rewards_before).zip([100, 50, 0])
    {
        let player = game.players.get(actor).unwrap();
        assert_eq!(player.diplomatic_victory_points, points + 2);
        assert_eq!(player.diplomatic_favor, favor + prize);
    }
    assert_eq!(game.rng, rng);
}

#[test]
fn worlds_fair_grants_era_ordered_inspirations_without_replacement() {
    let (rules, mut game) = fixture();
    start(&rules, &mut game, ScoredKind::WorldsFair);
    let silver = PlayerId(0);
    let bronze = PlayerId(1);
    game.systems.congress.scored[0]
        .scores
        .insert(silver, 20_000);
    game.systems.congress.scored[0]
        .scores
        .insert(bronze, 10_000);
    let pools = [
        (
            silver,
            &["scorched_earth", "urbanization", "conservation"][..],
        ),
        (bronze, &["mass_media"][..]),
    ];
    for (actor, candidates) in pools {
        let player = game.players.get_mut(actor).unwrap();
        player.boosted_civics.extend(
            rules
                .civics
                .iter()
                .filter(|(key, def)| {
                    (Era::Industrial..=Era::Information).contains(&def.era)
                        && !candidates.contains(&key.as_str())
                })
                .map(|(key, _)| key.clone()),
        );
    }
    game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(1);
    let mut expected_rng = game.rng.clone();
    assert_eq!(expected_rng.gameplay.below(3), Some(0));
    assert_eq!(expected_rng.gameplay.below(2), Some(1));
    assert_eq!(expected_rng.gameplay.below(1), Some(0));
    let mut replay: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    for state in [&mut game, &mut replay] {
        finish(&rules, state);
        assert_eq!(state.rng, expected_rng);
        let player = state.players.get(silver).unwrap();
        assert!(player.boosted_civics.contains("scorched_earth"));
        assert!(player.boosted_civics.contains("conservation"));
        assert!(!player.boosted_civics.contains("urbanization"));
        assert!(
            state
                .players
                .get(bronze)
                .unwrap()
                .boosted_civics
                .contains("mass_media")
        );
        assert!(state.systems.congress.prize_credits.is_empty());
        c::on_round(&rules, state);
        assert_eq!(state.rng, expected_rng);
    }
    assert_eq!(
        serde_json::to_vec(&game).unwrap(),
        serde_json::to_vec(&replay).unwrap()
    );
}

#[test]
fn stock_worlds_fair_truncates_each_project_credit_after_the_balance_clamp() {
    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    let city = game.players.get(actor).unwrap().cities[0];
    district(&mut game, city, DistrictKind::Campus, &[]);
    let key = "campus_research_grants";
    let project = rules.projects.get_mut(key).unwrap();
    project.district_economy = None;
    project.great_person_class = Some("scientist".into());
    project.great_person_points = 75;
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("writing".into());
    start(&rules, &mut game, ScoredKind::WorldsFair);
    assert_eq!(game.systems.congress.scored[0].deadline, game.turn + 30);

    for balance in [75, 150] {
        complete_project(&rules, &mut game, city, key);
        assert_eq!(
            game.players.get(actor).unwrap().great_people_points["scientist"],
            balance
        );
        assert_eq!(game.systems.congress.scored[0].scores[&actor], 0);
    }

    let mut replay: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    rules.projects.get_mut(key).unwrap().great_person_points = 150;
    for state in [&mut game, &mut replay] {
        complete_project(&rules, state, city, key);
        assert_eq!(
            state.players.get(actor).unwrap().great_people_points["scientist"],
            300
        );
        assert_eq!(state.systems.congress.scored[0].scores[&actor], 1_000);

        // Displayed hundredths move by 100, but the precise bank gains less than a point.
        state.players.get_mut(actor).unwrap().great_people_points =
            serde_json::from_value(serde_json::json!({
                "scientist": {"hundredths": i32::MAX - 100, "remainder": 25},
            }))
            .unwrap();
        complete_project(&rules, state, city, key);
        assert_eq!(
            state.players.get(actor).unwrap().great_people_points["scientist"],
            i32::MAX
        );
        assert_eq!(state.systems.congress.scored[0].scores[&actor], 1_000);
    }
    assert_eq!(
        serde_json::to_vec(&game).unwrap(),
        serde_json::to_vec(&replay).unwrap()
    );
}

#[test]
fn stock_worlds_fair_counts_aggregated_recurring_income_until_completion() {
    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    let city = game.players.get(actor).unwrap().cities[0];
    district(&mut game, city, DistrictKind::Campus, &["library"]);
    district(&mut game, city, DistrictKind::HolySite, &[]);
    rules
        .districts
        .get_mut(DistrictKind::Campus)
        .unwrap()
        .great_people_points = vec![(Class::Scientist, 75)];
    rules
        .buildings
        .get_mut("library")
        .unwrap()
        .great_people_points = vec![(Class::Scientist, 75)];
    culture::on_player_turn(&rules, &mut game, actor);
    start(&rules, &mut game, ScoredKind::WorldsFair);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 0);

    let deadline = game.systems.congress.scored[0].deadline;
    game.turn = deadline - 1;
    culture::on_player_turn(&rules, &mut game, actor);
    let bank = &game.players.get(actor).unwrap().great_people_points;
    assert_eq!(bank["scientist"], 300);
    assert_eq!(bank["prophet"], 200);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 1_000);

    finish(&rules, &mut game);
    assert!(game.systems.congress.scored[0].resolved);
    assert_eq!(game.systems.congress.scored[0].deadline, deadline - 1);
    assert_eq!(
        game.systems.congress.bonuses[&actor].free_great_person_points,
        100
    );
    assert_eq!(
        game.players.get(actor).unwrap().great_people_points["scientist"],
        300
    );
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 1_000);
    culture::on_player_turn(&rules, &mut game, actor);
    assert_eq!(
        game.players.get(actor).unwrap().great_people_points["scientist"],
        450
    );
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 1_000);
}

#[test]
fn stock_worlds_fair_credits_only_eligible_classes_and_living_members() {
    let (rules, mut game) = fixture();
    start(&rules, &mut game, ScoredKind::WorldsFair);
    let actor = PlayerId(0);
    let eliminated = PlayerId(1);
    let nonmember = PlayerId(3);
    let mut score = 0;
    for class in Class::ALL {
        c::on_gp_points(&mut game, actor, class, 199);
        if class != Class::Prophet {
            score += 1_000;
        }
        assert_eq!(game.systems.congress.scored[0].scores[&actor], score);
    }
    c::on_gp_points(&mut game, actor, Class::General, -500);
    c::on_gp_points(&mut game, nonmember, Class::General, 500);
    game.players.get_mut(eliminated).unwrap().alive = false;
    c::on_gp_points(&mut game, eliminated, Class::General, 500);
    let scores = &game.systems.congress.scored[0].scores;
    assert_eq!(scores[&actor], 8_000);
    assert_eq!(scores[&eliminated], 0);
    assert!(!scores.contains_key(&nonmember));
}

#[test]
fn stock_worlds_fair_counts_wolin_combat_credits_immediately() {
    use c6_sim::diplomacy::{self, CityState, CityStateCategory, CityStateIdentity};
    use c6_sim::engine::{CombatKiller, GameEvent};

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    start(&rules, &mut game, ScoredKind::WorldsFair);
    let wolin = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    game.systems.diplomacy.city_states.insert(
        wolin,
        CityState {
            identity: CityStateIdentity::Other("wolin".into()),
            category: CityStateCategory::Militaristic,
            quests: BTreeMap::new(),
        },
    );
    let player = game.players.get_mut(actor).unwrap();
    player.envoys.insert(wolin, 3);
    let plot = game.cities.get(player.cities[0]).unwrap().plot;
    let kill = GameEvent::UnitKilled {
        actor,
        attacker: None,
        killer: Some(CombatKiller {
            kind: "warrior".into(),
            levied: false,
        }),
        victim_owner: PlayerId(1),
        participant_eras: None,
        victim_kind: "warrior".into(),
        victim_strength: 21,
        plot,
    };
    diplomacy::on_citystate_event(&rules, &mut game, &kill);
    assert_eq!(
        game.players.get(actor).unwrap().great_people_points["general"],
        525
    );
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 5_000);
}

#[test]
fn stock_worlds_fair_ignores_alfred_nobel_and_spent_points() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let city = game.players.get(actor).unwrap().cities[0];
    let campus = district(&mut game, city, DistrictKind::Campus, &["library"]);
    start(&rules, &mut game, ScoredKind::WorldsFair);
    culture::on_player_turn(&rules, &mut game, actor);
    let score = game.systems.congress.scored[0].scores[&actor];
    assert_eq!(score, 2_000);

    let before_nobel = game.clone();
    game.systems.culture.people.push(culture::Person {
        definition: "alfred_nobel".into(),
        owner: actor,
        charges: 1,
        location: culture::PersonLocation::OnMap {
            plot: game.districts.get(campus).unwrap().plot,
            movement: c6_sim::MovementPoints::from_whole(4),
            embarked: false,
        },
        activations: 0,
        charge_grants: BTreeMap::new(),
    });
    let bank_before = game.players.get(actor).unwrap().great_people_points.clone();
    let activate = culture::Command::Activate {
        person: 0,
        target: culture::Target::District(campus),
    };
    culture::validate(&rules, &game, actor, &activate).unwrap();
    culture::apply(&rules, &mut game, actor, activate);
    assert_eq!(
        culture::empire_bonus(&game, actor, culture::EmpireBonusKind::FreePeoplePoints),
        10_000
    );
    assert_eq!(
        game.players.get(actor).unwrap().great_people_points,
        bank_before
    );
    assert_eq!(game.systems.congress.scored[0].scores[&actor], score);

    let class = Class::Scientist;
    for command in [
        culture::Command::Pass { class },
        culture::Command::Recruit {
            class,
            payment: culture::Payment::Points,
        },
    ] {
        let mut spend = before_nobel.clone();
        let candidate = culture::candidate(&spend, class).unwrap();
        let cost = culture::recruitment_cost(&spend, actor, candidate);
        let income = culture::great_people_points_per_turn(&rules, &spend, actor)[&class];
        let bank = &mut spend.players.get_mut(actor).unwrap().great_people_points;
        bank.insert_class(class, cost - income);
        spend.turn += 1;
        culture::on_player_turn(&rules, &mut spend, actor);
        let score_before = spend.systems.congress.scored[0].scores[&actor];
        culture::validate(&rules, &spend, actor, &command)
            .unwrap_or_else(|error| panic!("{command:?}: {error}"));
        culture::apply(&rules, &mut spend, actor, command);
        assert!(spend.players.get(actor).unwrap().great_people_points["scientist"] < cost);
        assert_eq!(
            spend.systems.congress.scored[0].scores[&actor],
            score_before
        );
    }
}

#[test]
fn worlds_fair_adds_free_points_to_each_class() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let city = game.players.get(actor).unwrap().cities[0];
    district(&mut game, city, DistrictKind::Campus, &["library"]);
    start(&rules, &mut game, ScoredKind::WorldsFair);
    culture::on_player_turn(&rules, &mut game, actor);
    assert!(game.systems.congress.scored[0].scores[&actor] > 0);
    let definition = culture::candidate(&game, Class::Scientist).unwrap().clone();
    let before = culture::recruitment_cost(&game, actor, &definition);
    let gold_before = culture::patronage_cost(&game, actor, &definition);
    let faith_before = culture::faith_patronage_cost(&rules, &game, actor, &definition);
    finish(&rules, &mut game);
    assert_eq!(culture::recruitment_cost(&game, actor, &definition), before);
    assert!(culture::patronage_cost(&game, actor, &definition) < gold_before);
    assert!(culture::faith_patronage_cost(&rules, &game, actor, &definition) < faith_before);
    let recruit = culture::Command::Recruit {
        class: Class::Scientist,
        payment: culture::Payment::Points,
    };
    game.players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert("scientist".into(), before - 100);
    culture::validate(&rules, &game, actor, &recruit).unwrap();
    culture::apply(&rules, &mut game, actor, recruit);
    assert_eq!(
        game.players.get(actor).unwrap().great_people_points["scientist"],
        0
    );
    assert_eq!(
        game.systems.congress.bonuses[&actor].free_great_person_points,
        100
    );
    let next = culture::candidate(&game, Class::Scientist).unwrap();
    let mut baseline = game.clone();
    baseline.systems.congress.bonuses.clear();
    assert_eq!(
        culture::recruitment_cost(&game, actor, next),
        culture::recruitment_cost(&baseline, actor, next)
    );
    let engineer = culture::candidate(&game, Class::Engineer).unwrap();
    assert!(
        culture::patronage_cost(&game, actor, engineer)
            < culture::patronage_cost(&baseline, actor, engineer)
    );
}

#[test]
fn stock_nobel_physics_and_literature_score_whole_points_per_award() {
    let actor = PlayerId(0);
    let key = "campus_research_grants";
    for (kind, qualifying) in [
        (
            ScoredKind::NobelPhysics,
            [Class::Engineer, Class::Merchant, Class::Scientist],
        ),
        (
            ScoredKind::NobelLiterature,
            [Class::Writer, Class::Artist, Class::Musician],
        ),
    ] {
        let (mut rules, mut game) = fixture();
        let player = game.players.get_mut(actor).unwrap();
        let city = player.cities[0];
        player.technologies.insert("writing".into());
        district(&mut game, city, DistrictKind::Campus, &[]);
        let project = rules.projects.get_mut(key).unwrap();
        project.district_economy = None;
        project.great_person_class = Some(qualifying[0].key().into());
        project.great_person_points = 75;
        start(&rules, &mut game, kind);

        for balance in [75, 150] {
            complete_project(&rules, &mut game, city, key);
            assert_eq!(
                game.players.get(actor).unwrap().great_people_points[qualifying[0].key()],
                balance
            );
            assert_eq!(game.systems.congress.scored[0].scores[&actor], 0);
        }

        rules.projects.get_mut(key).unwrap().great_person_points = 275;
        let mut score = 0;
        for class in Class::ALL {
            let project = rules.projects.get_mut(key).unwrap();
            project.great_person_class = Some(class.key().into());
            let before = game
                .players
                .get(actor)
                .unwrap()
                .great_people_points
                .get_class(class)
                .copied()
                .unwrap_or_default();
            complete_project(&rules, &mut game, city, key);
            assert_eq!(
                game.players.get(actor).unwrap().great_people_points[class.key()],
                before + 275
            );
            if qualifying.contains(&class) {
                score += 2_000;
            }
            assert_eq!(game.systems.congress.scored[0].scores[&actor], score);
        }
        let nonmember = PlayerId(3);
        c::on_gp_points(&mut game, nonmember, qualifying[0], 275);
        assert!(
            !game.systems.congress.scored[0]
                .scores
                .contains_key(&nonmember)
        );

        game.turn += 1;
        c::on_round(&rules, &mut game);
        assert_eq!(game.systems.congress.scored[0].scores[&actor], 6_000);
        finish(&rules, &mut game);
        assert!(game.systems.congress.scored[0].resolved);
        c::on_gp_points(&mut game, actor, qualifying[0], 275);
        assert_eq!(game.systems.congress.scored[0].scores[&actor], 6_000);
    }
}

#[test]
fn authored_nobel_physics_and_literature_keep_fractional_scoring() {
    let actor = PlayerId(0);
    for (kind, included, excluded) in [
        (ScoredKind::NobelPhysics, Class::Scientist, Class::Writer),
        (ScoredKind::NobelLiterature, Class::Writer, Class::Engineer),
    ] {
        let (_, mut game) = fixture();
        game.systems.congress.scored.push(c::ScoredCompetition {
            kind,
            opened: game.turn,
            deadline: game.turn + 30,
            members: vec![actor],
            scores: BTreeMap::from([(actor, 0)]),
            last_scored_turn: game.turn,
            resolved: false,
        });
        c::on_gp_points(&mut game, actor, included, 123);
        c::on_gp_points(&mut game, actor, excluded, 456);
        c::on_gp_points(&mut game, PlayerId(3), included, 999);
        assert_eq!(game.systems.congress.scored[0].scores[&actor], 1230);
        assert!(
            !game.systems.congress.scored[0]
                .scores
                .contains_key(&PlayerId(3))
        );
    }
}

#[test]
fn nobel_peace_counts_income_and_awards_existing_class_people() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    start(&rules, &mut game, ScoredKind::NobelPeace);
    let city = game.players.get(actor).unwrap().cities[0];
    district(&mut game, city, DistrictKind::HolySite, &["pagoda"]);
    let partner = PlayerId(1);
    let alliance_key = Diplomacy::key(actor, partner);
    game.systems.diplomacy.alliances.insert(
        alliance_key,
        c6_sim::diplomacy::Alliance {
            a: actor,
            b: partner,
            kind: c6_sim::diplomacy::AllianceKind::Military,
            experience: 0,
            until: game.turn + 10,
            boost_elapsed: 0,
        },
    );
    // Four living majors, with 12 displayed pollution from the actor alone:
    // +1 Pagoda, +1 alliance, -3 pollution leaves no positive credit.
    game.systems.environment.emissions.insert(actor, 12_000);
    game.players.get_mut(actor).unwrap().diplomatic_favor = 0;
    c6_sim::systems::on_player_turn(&rules, &mut game, actor);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(game.players.get(actor).unwrap().diplomatic_favor, 0);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 0);

    // Without new emissions, the Pagoda and level-three Alliance give four Favor.
    game.systems
        .diplomacy
        .alliances
        .get_mut(&alliance_key)
        .unwrap()
        .experience = 24_000;
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(game.players.get(actor).unwrap().diplomatic_favor, 4);
    c6_sim::systems::on_player_turn(&rules, &mut game, actor);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 0);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 4_000);

    game.players.get_mut(actor).unwrap().diplomatic_favor = i32::MAX;
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(game.players.get(actor).unwrap().diplomatic_favor, i32::MAX);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 4_000);

    game.players.get_mut(actor).unwrap().diplomatic_favor = 1;
    c6_sim::environment::project_completed(&mut game, actor, city, "carbon_recapture");
    assert_eq!(game.players.get(actor).unwrap().diplomatic_favor, 31);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 4_000);
    let musician = culture::candidate(&game, Class::Musician)
        .unwrap()
        .id
        .clone();
    game.systems
        .culture
        .passed
        .entry(actor)
        .or_default()
        .insert(musician);
    let previous_people = game.systems.culture.people.len();
    finish(&rules, &mut game);
    let prizes: Vec<_> = game.systems.culture.people[previous_people..]
        .iter()
        .map(|person| {
            assert_eq!(person.owner, actor);
            culture::roster()
                .iter()
                .find(|d| d.id == person.definition)
                .unwrap()
                .class
        })
        .collect();
    assert_eq!(
        prizes,
        [
            Class::Musician,
            Class::Scientist,
            Class::Engineer,
            Class::Artist
        ]
    );
    assert_eq!(
        game.players.get(actor).unwrap().diplomatic_victory_points,
        1
    );
}

#[test]
fn nobel_peace_resolves_capital_subjects_by_owner_local_slot() {
    let (rules, mut game) = fixture();
    game.world.era = Era::Industrial;
    let replacement_capital = PlayerId(0);
    let original_capital = PlayerId(1);
    game.players
        .get_mut(replacement_capital)
        .unwrap()
        .free_city_slots
        .push(0);
    start(&rules, &mut game, ScoredKind::NobelPeace);
    for actor in [replacement_capital, original_capital] {
        game.systems.congress.scored[0].scores.insert(actor, 10_000);
    }
    game.systems
        .culture
        .people_effects
        .races
        .remove(&Class::Artist);
    game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(1);
    let mut expected_rng = game.rng.clone();
    for _ in 0..5 {
        expected_rng.gameplay.below(1);
    }
    let before = game.systems.culture.people.len();
    finish(&rules, &mut game);
    for class in [Class::Musician, Class::Scientist] {
        let recipients: Vec<_> = game.systems.culture.people[before..]
            .iter()
            .filter(|person| {
                culture::roster()
                    .iter()
                    .any(|def| def.id == person.definition && def.class == class)
            })
            .map(|person| person.owner)
            .collect();
        assert_eq!(recipients, [original_capital, replacement_capital]);
    }
    assert_eq!(game.systems.culture.people.len() - before, 5);
    assert_eq!(game.rng, expected_rng);
}

#[test]
fn nobel_physics_resources_and_literature_prices_apply_to_real_domains() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let city = game.players.get(actor).unwrap().cities[0];
    district(
        &mut game,
        city,
        DistrictKind::Campus,
        &["madrasa", "research_lab"],
    );
    let plot = game.cities.get(city).unwrap().plot;
    game.board.get_mut(plot).unwrap().resource = Some("iron".into());
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("bronze_working".into());
    let income = c6_sim::unit_economy::resource_income(&rules, &game, actor)["iron"];
    start(&rules, &mut game, ScoredKind::NobelPhysics);
    c::on_gp_points(&mut game, actor, Class::Scientist, 100);
    let boosts = game.players.get(actor).unwrap().boosted_techs.len();
    finish(&rules, &mut game);
    assert_eq!(
        game.players.get(actor).unwrap().boosted_techs.len(),
        boosts + 2
    );
    assert_eq!(
        c6_sim::unit_economy::resource_income(&rules, &game, actor)["iron"],
        income + 2
    );

    game.turn += 1;
    start(&rules, &mut game, ScoredKind::NobelLiterature);
    let price = c6_sim::rock_bands::purchase_cost(&rules, &game, actor);
    c::on_gp_points(&mut game, actor, Class::Writer, 100);
    finish(&rules, &mut game);
    assert_eq!(
        c6_sim::rock_bands::purchase_cost(&rules, &game, actor),
        price * 80 / 100
    );
    assert_eq!(c::rock_album_sales(&game, actor), 125);
}

#[test]
fn stock_iss_uses_exact_district_counts_before_falling_back_to_replacements() {
    let (rules, mut game) = fixture();
    let first = game.players.get(PlayerId(0)).unwrap().cities[0];
    let second = game.players.get(PlayerId(1)).unwrap().cities[0];
    let exact = district(&mut game, first, DistrictKind::Campus, &[]);
    game.districts.get_mut(exact).unwrap().pillaged = true;
    for city in [first, second] {
        district(&mut game, city, DistrictKind::Seowon, &[]);
        let pillaged = district(&mut game, city, DistrictKind::Seowon, &[]);
        game.districts.get_mut(pillaged).unwrap().pillaged = true;
    }
    district(&mut game, second, DistrictKind::Observatory, &[]);
    let incomplete = district(&mut game, second, DistrictKind::Campus, &[]);
    game.districts.get_mut(incomplete).unwrap().construction =
        production::ConstructionStatus::Placed;
    let incomplete = district(&mut game, second, DistrictKind::Spaceport, &[]);
    game.districts.get_mut(incomplete).unwrap().construction =
        production::ConstructionStatus::Placed;
    let spaceport = district(&mut game, first, DistrictKind::Spaceport, &[]);
    game.districts.get_mut(spaceport).unwrap().pillaged = true;
    start(&rules, &mut game, ScoredKind::InternationalSpaceStation);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(
        game.systems.congress.scored[0].scores,
        [(PlayerId(0), 6_000), (PlayerId(1), 3_000), (PlayerId(2), 0)].into()
    );
}

#[test]
fn iss_passive_and_project_scores_propagate_space_prizes() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let city = game.players.get(actor).unwrap().cities[0];
    district(&mut game, city, DistrictKind::Seowon, &[]);
    let spaceport = district(&mut game, city, DistrictKind::Spaceport, &[]);
    start(&rules, &mut game, ScoredKind::InternationalSpaceStation);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    complete(&rules, &mut game, city, "train_astronauts");
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 36_000);
    game.districts.get_mut(spaceport).unwrap().construction =
        production::ConstructionStatus::Placed;
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 37_000);
    finish(&rules, &mut game);
    assert_eq!(c::expedition_speed_bonus(&game, actor), 3);
    assert_eq!(c::space_production_bonus(&game, actor), 40);
}

#[test]
fn dead_members_receive_neither_event_scores_nor_prizes() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    start(&rules, &mut game, ScoredKind::NobelPeace);
    c::add_favor(&mut game, actor, 100);
    c6_sim::systems::on_player_turn(&rules, &mut game, actor);
    game.players.get_mut(actor).unwrap().alive = false;
    c::add_favor(&mut game, actor, 100);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 0);
    finish(&rules, &mut game);
    assert_eq!(
        game.players.get(actor).unwrap().diplomatic_victory_points,
        0
    );
    assert!(!game.systems.congress.bonuses.contains_key(&actor));
}

#[test]
fn stock_competition_ends_without_prizes_when_all_members_are_gone() {
    let (rules, mut game) = fixture();
    start(&rules, &mut game, ScoredKind::ClimateAccords);
    let deadline = game.systems.congress.scored[0].deadline;
    for actor in [PlayerId(0), PlayerId(1), PlayerId(2)] {
        game.systems.congress.scored[0].scores.insert(actor, 50_000);
        game.players.get_mut(actor).unwrap().alive = false;
    }
    let before: Vec<_> = game
        .players
        .iter()
        .map(|(_, p)| p.diplomatic_victory_points)
        .collect();
    game.turn += 1;
    assert!(game.turn < deadline);
    c::on_round(&rules, &mut game);
    assert!(game.systems.congress.scored[0].resolved);
    assert_eq!(game.systems.congress.scored[0].deadline, game.turn - 1);
    assert_eq!(
        game.players
            .iter()
            .map(|(_, p)| p.diplomatic_victory_points)
            .collect::<Vec<_>>(),
        before
    );
    c::validate_state(&rules, &game).unwrap();
    game.active_player = PlayerId(3);
    let sim = c6_sim::Simulator {
        rules: Arc::new(rules.clone()),
        game: game.clone(),
    };
    let view = sim.player_view().unwrap();
    let completed = view.congress_competitions().next().unwrap();
    assert!(completed.resolved);
    let end = completed.deadline;
    assert_eq!(end, game.turn - 1);

    for actor in [PlayerId(0), PlayerId(1), PlayerId(2)] {
        game.players.get_mut(actor).unwrap().alive = true;
    }
    let mut cooldown = game.clone();
    cooldown.turn = end + 59;
    assert!(!try_open_session_for(
        &rules,
        &mut cooldown,
        ScoredKind::ClimateAccords,
    ));
    game.turn = end + 60;
    open_session_for(&rules, &mut game, ScoredKind::ClimateAccords);
}

#[test]
fn only_explicit_liberation_grants_favor_for_city_states_and_major_cities() {
    use c6_sim::systems::{self, CaptureDisposition, PendingCapture, SystemCommand};
    for kind in [PlayerKind::Major, PlayerKind::CityState] {
        let (rules, mut game) = fixture();
        game.world.victory_conditions = VictoryConditions::from_enabled(
            VictoryKind::ALL
                .into_iter()
                .filter(|&kind| kind != VictoryKind::Domination),
        );
        let actor = PlayerId(0);
        let founder = PlayerId(3);
        game.players.get_mut(founder).unwrap().kind = kind;
        start(&rules, &mut game, ScoredKind::NobelPeace);
        let city = game.players.get(founder).unwrap().cities[0];
        engine::transfer_city(&rules, &mut game, city, actor).unwrap();
        let favor = game.players.get(actor).unwrap().diplomatic_favor;
        let mut sim = c6_sim::Simulator {
            rules: std::sync::Arc::new(rules),
            game,
        };
        for disposition in [CaptureDisposition::Keep, CaptureDisposition::Liberate] {
            sim.game.systems.pending_captures.insert(
                city,
                PendingCapture {
                    captor: actor,
                    previous_owner: founder,
                },
            );
            sim.execute(
                actor,
                engine::Command::System(SystemCommand::ResolveCapturedCity { city, disposition }),
            )
            .unwrap();
            let expected = if disposition == CaptureDisposition::Keep {
                0
            } else {
                100
            };
            assert_eq!(
                sim.game.players.get(actor).unwrap().diplomatic_favor,
                favor + expected
            );
            assert_eq!(sim.game.systems.congress.scored[0].scores[&actor], 0);
            assert!(
                systems::validate(
                    &sim.rules,
                    &sim.game,
                    actor,
                    &SystemCommand::ResolveCapturedCity { city, disposition }
                )
                .is_err()
            );
        }
        assert_eq!(sim.game.cities.get(city).unwrap().owner, founder);
    }
}

#[test]
fn literature_prize_changes_concert_tourism_for_an_already_purchased_band() {
    use c6_sim::rock_bands::{self, Command};
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let city = game.players.get(actor).unwrap().cities[0];
    let foreign = game.players.get(PlayerId(3)).unwrap().cities[0];
    let venue = district(
        &mut game,
        foreign,
        DistrictKind::TheaterSquare,
        &["amphitheater"],
    );
    let player = game.players.get_mut(actor).unwrap();
    player.faith = 500_000.into();
    player.civics.insert("cold_war".into());
    let purchase = Command::Purchase {
        city,
        name: "Public Competition".into(),
    };
    rock_bands::validate(&rules, &game, actor, &purchase).unwrap();
    rock_bands::apply(&rules, &mut game, actor, purchase);
    let unit = *game.systems.culture.rock_bands.bands.keys().next().unwrap();
    game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::from_whole(4);
    let promotion = game.systems.culture.rock_bands.bands[&unit].offered[0];
    let promote = Command::Promote { unit, promotion };
    rock_bands::validate(&rules, &game, actor, &promote).unwrap();
    rock_bands::apply(&rules, &mut game, actor, promote);
    start(&rules, &mut game, ScoredKind::NobelLiterature);
    c::on_gp_points(&mut game, actor, Class::Writer, 100);
    finish(&rules, &mut game);
    let plot = game.districts.get(venue).unwrap().plot;
    let band = game.units.get_mut(unit).unwrap();
    band.plot = plot;
    band.movement = c6_sim::MovementPoints::from_whole(4);
    let base = i64::from(rock_bands::venue(&rules, &game, unit).unwrap().base_tourism);
    let mut baseline = game.clone();
    baseline.systems.congress.bonuses.clear();
    for state in [&mut game, &mut baseline] {
        let concert = Command::Concert { unit };
        rock_bands::validate(&rules, state, actor, &concert).unwrap();
        rock_bands::apply(&rules, state, actor, concert);
    }
    let actual = game.systems.culture.rock_bands.concerts.last().unwrap();
    let original = baseline.systems.culture.rock_bands.concerts.last().unwrap();
    assert_eq!(actual.stars, original.stars);
    assert_eq!(actual.retired, original.retired);
    let result_percent = [75, 200, 75, 250, 100, 300][usize::from(actual.stars - 1)];
    assert_eq!(original.tourism, (base * result_percent / 100) * 100);
    assert_eq!(actual.tourism, (base * (result_percent + 125) / 100) * 100);
    assert_eq!(game.rng, baseline.rng);
}

#[test]
fn competition_clock_replays_and_prizes_do_not_score_the_closed_competition() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let city = game.players.get(actor).unwrap().cities[0];
    district(
        &mut game,
        city,
        DistrictKind::EntertainmentComplex,
        &["stadium"],
    );
    start(&rules, &mut game, ScoredKind::WorldGames);
    for _ in 0..15 {
        game.turn += 1;
        c::on_round(&rules, &mut game);
        c::on_round(&rules, &mut game);
    }
    let mut replay: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    for state in [&mut game, &mut replay] {
        for _ in 0..15 {
            state.turn += 1;
            c::on_round(&rules, state);
            c::on_round(&rules, state);
        }
        assert_eq!(state.systems.congress.scored[0].scores[&actor], 29_000);
        assert!(state.systems.congress.scored[0].resolved);
    }
    assert_eq!(
        serde_json::to_string(&game).unwrap(),
        serde_json::to_string(&replay).unwrap()
    );

    let (rules, mut game) = fixture();
    game.players.get_mut(actor).unwrap().diplomatic_favor = 0;
    start(&rules, &mut game, ScoredKind::NobelPeace);
    c::add_favor(&mut game, actor, 1);
    c6_sim::systems::on_player_turn(&rules, &mut game, actor);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    finish(&rules, &mut game);
    // Swedish favor from the four real prize recruitments cannot reenter this score.
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 1000);
}

#[test]
fn prepared_harvest_completes_only_an_active_competition_project() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let city = game.players.get(actor).unwrap().cities[0];
    start(&rules, &mut game, ScoredKind::WorldGames);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    production::select(
        &rules,
        &mut game,
        city,
        Production::Project("train_athletes".into()),
    )
    .unwrap();
    production::add(
        &rules,
        &mut game,
        city,
        rules.projects["train_athletes"].cost - 1000,
    )
    .unwrap();
    let center = game.cities.get(city).unwrap().plot;
    let plot = game
        .board
        .neighbors(center)
        .into_iter()
        .find(|plot| {
            let tile = game.board.get(*plot).unwrap();
            tile.city.is_none() && tile.district.is_none()
        })
        .unwrap();
    game.cities.get_mut(city).unwrap().territory.insert(plot);
    *game.board.get_mut(plot).unwrap() = Plot {
        owner: Some(actor),
        terrain: Terrain::Grassland,
        resource: Some("stone".into()),
        ..Default::default()
    };
    let builder = game.units.insert(Unit {
        owner: actor,
        kind: "builder".into(),
        plot,
        hp: 100,
        charges: 3,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    let player = game.players.get_mut(actor).unwrap();
    player.units.push(builder);
    player.technologies.insert("masonry".into());
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut expired = game.clone();
    finish(&rules, &mut expired);
    let mut active = c6_sim::Simulator {
        rules: std::sync::Arc::new(rules.clone()),
        game,
    };
    let mut expired = c6_sim::Simulator {
        rules: active.rules.clone(),
        game: expired,
    };
    for sim in [&mut active, &mut expired] {
        sim.execute(
            actor,
            engine::Command::HarvestResource {
                builder,
                city: Some(city),
            },
        )
        .unwrap();
        assert!(sim.game.board.get(plot).unwrap().resource.is_none());
        assert_eq!(sim.game.units.get(builder).unwrap().charges, 2);
    }
    assert_eq!(
        active.game.systems.congress.scored[0].scores[&actor],
        50_000
    );
    assert_eq!(
        active.game.cities.get(city).unwrap().completed_projects["train_athletes"],
        1
    );
    assert_eq!(expired.game.systems.congress.scored[0].scores[&actor], 0);
    assert!(
        !expired
            .game
            .cities
            .get(city)
            .unwrap()
            .completed_projects
            .contains_key("train_athletes")
    );
    assert!(!c::competition_project_allowed(
        &expired.game,
        actor,
        "train_athletes"
    ));
}

#[test]
fn stock_competition_enrollment_changes_on_conquest_and_stays_removed_after_liberation() {
    use c6_sim::{
        MovementPoints,
        congress::{CompetitionStanding, EmergencyCommand},
        engine::{AttackMode, AttackTarget, Command},
        systems::{CaptureDisposition, SystemCommand},
    };

    let (rules, mut game) = fixture();
    let [beneficiary, defeated, remaining, conqueror] =
        [PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3)];
    game.players.get_mut(beneficiary).unwrap().leader = "kristina".into();
    game.world.victory_conditions = VictoryConditions::from_enabled([VictoryKind::Diplomacy]);
    start(&rules, &mut game, ScoredKind::WorldGames);
    game.systems.congress.scored[0].scores.extend([
        (beneficiary, -1_000),
        (defeated, 300_000),
        (remaining, 200_000),
    ]);
    c::disaster(&mut game, beneficiary);
    super::congress_complete::command(
        &rules,
        &mut game,
        beneficiary.0,
        EmergencyCommand::Propose { opportunity: 0 },
    );
    for (actor, join) in [(defeated, true), (remaining, true), (conqueror, false)] {
        super::congress_complete::command(
            &rules,
            &mut game,
            actor.0,
            EmergencyCommand::Respond {
                competition: 0,
                join,
            },
        );
    }
    game.systems.congress.competitions[0]
        .scores
        .extend([(defeated, 300_000), (remaining, 200_000)]);

    let city = game.players.get(defeated).unwrap().capital.unwrap();
    let city_plot = game.cities.get(city).unwrap().plot;
    game.cities.get_mut(city).unwrap().hp = 1;
    let attack_plot = game
        .board
        .neighbors(city_plot)
        .into_iter()
        .find(|&plot| {
            game.board.get(plot).unwrap().owner.is_none()
                && !game.units.iter().any(|(_, unit)| unit.plot == plot)
        })
        .unwrap();
    let attack_tile = game.board.get_mut(attack_plot).unwrap();
    attack_tile.terrain = Terrain::Grassland;
    attack_tile.feature = None;
    let attacker = game.units.insert(Unit {
        owner: conqueror,
        kind: "tank".into(),
        plot: attack_plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players
        .get_mut(conqueror)
        .unwrap()
        .units
        .push(attacker);
    game.diplomacy.relation_mut(conqueror, defeated).at_war = true;
    game.active_player = conqueror;
    c6_sim::visibility::refresh_visibility(&rules, &mut game);

    for completed_turns in [None, Some(1), Some(29), Some(59)] {
        let mut game = game.clone();
        if let Some(age) = completed_turns {
            game.turn = game.systems.congress.competitions[0].deadline;
            c::on_round(&rules, &mut game);
            assert!(game.systems.congress.scored[0].resolved);
            assert!(game.systems.congress.competitions[0].resolved);
            game.turn += age;
            c::on_round(&rules, &mut game);
        }
        let points_before: BTreeMap<_, _> = game
            .players
            .iter()
            .map(|(id, player)| (id, player.diplomatic_victory_points))
            .collect();
        let mut sim = c6_sim::Simulator::new(Arc::new(rules.clone()), game).unwrap();
        sim.execute(
            conqueror,
            Command::Attack {
                mode: AttackMode::Melee,
                attacker,
                target: AttackTarget::City(city),
            },
        )
        .unwrap();
        assert!(!sim.game.players.get(defeated).unwrap().alive);
        let snapshot = sim.snapshot_json().unwrap();
        let mut sim =
            c6_sim::Simulator::from_snapshot_json(Arc::new(rules.clone()), &snapshot).unwrap();
        sim.execute(
            conqueror,
            Command::System(SystemCommand::ResolveCapturedCity {
                city,
                disposition: CaptureDisposition::Liberate,
            }),
        )
        .unwrap();
        assert!(sim.game.players.get(defeated).unwrap().alive);
        assert_eq!(
            sim.game
                .players
                .iter()
                .map(|(id, player)| (id, player.diplomatic_victory_points))
                .collect::<BTreeMap<_, _>>(),
            points_before
        );
        assert!(sim.game.systems.congress.competitions[0].responses[&defeated]);

        sim.game.active_player = defeated;
        let view = sim.player_view().unwrap();
        let scored = view.congress_competitions().next().unwrap();
        let aid = view.congress_emergencies().next().unwrap();
        assert_eq!(scored.scores[&defeated], 300_000);
        assert_eq!(aid.scores[&defeated], 300_000);
        assert!(!aid.scores.contains_key(&beneficiary));
        let scored_standings = scored.standings.unwrap();
        let aid_standings = aid.standings.unwrap();
        assert_eq!(scored_standings[&beneficiary], CompetitionStanding::NoPrize);
        if completed_turns == Some(59) {
            assert_eq!(scored.members, [beneficiary, defeated, remaining]);
            assert_eq!(scored_standings[&defeated], CompetitionStanding::Gold);
        } else {
            assert_eq!(scored.members, [beneficiary, remaining]);
            assert!(!scored_standings.contains_key(&defeated));
            assert_eq!(scored_standings[&remaining], CompetitionStanding::Gold);
        }
        if completed_turns.is_some_and(|age| age >= 29) {
            assert_eq!(aid.members, [defeated, remaining]);
            assert_eq!(aid_standings[&defeated], CompetitionStanding::Gold);
            assert_eq!(aid_standings[&remaining], CompetitionStanding::Bronze);
        } else {
            assert_eq!(aid.members, [remaining]);
            assert!(!aid_standings.contains_key(&defeated));
            assert_eq!(aid_standings[&remaining], CompetitionStanding::Gold);
        }

        if completed_turns.is_none() {
            for actor in [defeated, remaining] {
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .gold
                    .set_cents(5_000);
            }
            let donate = c::Command::Emergency(EmergencyCommand::SendAid {
                competition: 0,
                gold: 1_000,
            });
            assert!(c::validate(&rules, &sim.game, remaining, &donate).is_ok());
            assert!(c::validate(&rules, &sim.game, defeated, &donate).is_err());
            assert!(!c::send_aid_project_allowed(&sim.game, defeated));
            assert!(!c::competition_project_allowed(
                &sim.game,
                defeated,
                "train_athletes"
            ));
            c::send_aid_project_completed(&mut sim.game, defeated);
            c::on_competition_project(&mut sim.game, defeated, "train_athletes");
            assert_eq!(
                sim.game.systems.congress.competitions[0].scores[&defeated],
                300_000
            );
            assert_eq!(
                sim.game.systems.congress.scored[0].scores[&defeated],
                300_000
            );
            sim.game.turn = sim.game.systems.congress.competitions[0].deadline;
            c::on_round(&rules, &mut sim.game);
            assert_eq!(
                sim.game
                    .players
                    .get(defeated)
                    .unwrap()
                    .diplomatic_victory_points,
                points_before[&defeated]
            );
            assert!(
                sim.game
                    .players
                    .get(remaining)
                    .unwrap()
                    .diplomatic_victory_points
                    > points_before[&remaining]
            );
        }
    }
}
