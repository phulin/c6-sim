//! Scored competition scheduling, ballots, scoring, and prize integration.
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use c6_sim::{
    congress::{self as c, Resolution, ScoredKind, Side},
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
    game.players.get_mut(PlayerId(0)).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Sweden));
    (rules, game)
}

fn district(
    game: &mut Game,
    city: CityId,
    kind: DistrictKind,
    buildings: &[BuildingKind],
) -> DistrictId {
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
        buildings: buildings.iter().copied().collect(),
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

fn complete_project(rules: &Ruleset, game: &mut Game, city: CityId, project: ProjectKind) {
    production::select(rules, game, city, Production::Project(project)).unwrap();
    let cost = rules.projects[project].cost;
    production::add(rules, game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        rules,
        game,
        city,
        &mut vec![]
    ));
}

fn complete(rules: &Ruleset, game: &mut Game, city: CityId, project: ProjectKind) {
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
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
    *game = sim.game;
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
        &[BuildingKind::Stadium],
    );
    assert!(!c::competition_project_allowed(
        &game,
        actor,
        ProjectKind::TrainAthletes
    ));
    assert!(
        query::can_produce(
            &rules,
            &game,
            city,
            &Production::Project(ProjectKind::TrainAthletes)
        )
        .is_err()
    );
    start(&rules, &mut game, ScoredKind::WorldGames);
    assert!(
        query::can_produce(
            &rules,
            &game,
            city,
            &Production::Project(ProjectKind::TrainAthletes)
        )
        .is_err()
    );
    game.districts
        .get_mut(stadium)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Stadium, true);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 1_000);
    assert!(
        query::can_produce(
            &rules,
            &game,
            city,
            &Production::Project(ProjectKind::TrainAthletes)
        )
        .is_ok()
    );
    assert!(
        query::can_produce(
            &rules,
            &game,
            game.players.get(PlayerId(3)).unwrap().cities[0],
            &Production::Project(ProjectKind::TrainAthletes)
        )
        .is_err()
    );
    complete(&rules, &mut game, city, ProjectKind::TrainAthletes);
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
        .set_pillaged(BuildingKind::Stadium, false);
    assert_eq!(c::competition_tourism(&rules, &game, city), 400);
    let aquatic_center = district(
        &mut game,
        city,
        DistrictKind::WaterPark,
        &[BuildingKind::AquaticCenter],
    );
    assert_eq!(c::competition_tourism(&rules, &game, city), 600);
    game.districts
        .get_mut(aquatic_center)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::AquaticCenter, true);
    assert_eq!(c::competition_tourism(&rules, &game, city), 400);
    game.districts.get_mut(campus).unwrap().pillaged = true;
    assert_eq!(c::competition_tourism(&rules, &game, city), 200);
    assert!(!c::competition_project_allowed(
        &game,
        actor,
        ProjectKind::TrainAthletes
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
        &[BuildingKind::Madrasa, BuildingKind::ResearchLab],
    );
    let plot = game.cities.get(city).unwrap().plot;
    game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Iron);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::BronzeWorking);
    let income = c6_sim::unit_economy::resource_income(&rules, &game, actor)[&ResourceKind::Iron];
    start(&rules, &mut game, ScoredKind::NobelPhysics);
    c::on_gp_points(&mut game, actor, Class::Scientist, 100);
    let boosts = game.players.get(actor).unwrap().boosted_techs.len();
    finish(&rules, &mut game);
    assert_eq!(
        game.players.get(actor).unwrap().boosted_techs.len(),
        boosts + 2
    );
    assert_eq!(
        c6_sim::unit_economy::resource_income(&rules, &game, actor)[&ResourceKind::Iron],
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
fn iss_passive_and_project_scores_propagate_space_prizes() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let city = game.players.get(actor).unwrap().cities[0];
    district(&mut game, city, DistrictKind::Seowon, &[]);
    let spaceport = district(&mut game, city, DistrictKind::Spaceport, &[]);
    start(&rules, &mut game, ScoredKind::InternationalSpaceStation);
    game.turn += 1;
    c::on_round(&rules, &mut game);
    complete(&rules, &mut game, city, ProjectKind::TrainAstronauts);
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
        &[BuildingKind::Amphitheater],
    );
    let player = game.players.get_mut(actor).unwrap();
    player.faith = 500_000.into();
    player.civics.insert(CivicId::ColdWar);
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
        &[BuildingKind::Stadium],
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
        Production::Project(ProjectKind::TrainAthletes),
    )
    .unwrap();
    production::add(
        &rules,
        &mut game,
        city,
        rules.projects[ProjectKind::TrainAthletes].cost - 1000,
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
        resource: Some(ResourceKind::Stone),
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
    player.technologies.insert(TechnologyId::Masonry);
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
        active.game.cities.get(city).unwrap().completed_projects[&ProjectKind::TrainAthletes],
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
            .contains_key(&ProjectKind::TrainAthletes)
    );
    assert!(!c::competition_project_allowed(
        &expired.game,
        actor,
        ProjectKind::TrainAthletes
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
    game.players.get_mut(beneficiary).unwrap().leader = Some(LeaderKind::Kristina);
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
                ProjectKind::TrainAthletes
            ));
            c::send_aid_project_completed(&mut sim.game, defeated);
            c::on_competition_project(&mut sim.game, defeated, ProjectKind::TrainAthletes);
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
