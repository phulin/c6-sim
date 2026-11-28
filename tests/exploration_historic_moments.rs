use c6_sim::model::WonderKind;
use c6_sim::{
    Command, MovementPoints, Simulator,
    engine::complete_city_production,
    environment::{Event, HistoricMoment},
    hex::Board,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::DistrictKind,
    model::{City, Era, Game, Plot, Production, Terrain, Unit},
    production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    space_race::{SpaceProject, SpaceRacePhase},
    visibility::refresh_visibility,
};
use std::{collections::BTreeSet, sync::Arc};

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const THIRD: PlayerId = PlayerId(2);
const CITY_STATE: PlayerId = PlayerId(3);
const WIDTH: u32 = 14;

fn plot(x: u32, y: u32) -> PlotId {
    PlotId(y * WIDTH + x)
}

fn new_match(majors: u32, city_states: u32) -> (Arc<Ruleset>, Game) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: majors,
            city_states,
            natural_wonder_pool: Some(Vec::new()),
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    (rules, game)
}

fn fixture(majors: u32, city_states: u32, wrap_x: bool) -> Simulator {
    let (rules, mut game) = new_match(majors, city_states);
    game.board = Board::new(WIDTH, 12, wrap_x, Plot::default());
    game.cities = Default::default();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.diplomacy.first_meet_envoys.clear();
    for (_, player) in game.players.iter_mut() {
        player.cities.clear();
        player.capital = None;
        player.capital_identity = None;
        player.units.clear();
        player.met.clear();
        player.envoys.clear();
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
    }
    Simulator { rules, game }
}

fn unit(game: &mut Game, owner: PlayerId, x: u32, y: u32) -> UnitId {
    let movement = MovementPoints::from_whole(2);
    let id = game.units.insert(Unit {
        owner,
        plot: plot(x, y),
        kind: "warrior".into(),
        hp: 100,
        movement,
        movement_start: Some(movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn city(game: &mut Game, owner: PlayerId, x: u32, y: u32) -> CityId {
    let plot = plot(x, y);
    let id = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 1,
        hp: 100,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(id);
    player.capital.get_or_insert(id);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.city = Some(id);
    id
}

fn moments(game: &Game, actor: PlayerId) -> Vec<(HistoricMoment, i32)> {
    game.systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            Event::HistoricMoment {
                player,
                moment:
                    moment @ (HistoricMoment::MetCivilization { .. }
                    | HistoricMoment::MetAllCivilizations
                    | HistoricMoment::Circumnavigated),
                points,
            } if *player == actor => Some((moment.clone(), *points)),
            _ => None,
        })
        .collect()
}

#[test]
fn movement_scores_each_major_distinctly_and_awards_one_world_first() {
    let mut sim = fixture(3, 1, false);
    sim.game.world.era = Era::Renaissance;
    let mover = unit(&mut sim.game, ACTOR, 2, 4);
    unit(&mut sim.game, RIVAL, 5, 4);
    city(&mut sim.game, RIVAL, 5, 4);
    let third = unit(&mut sim.game, THIRD, 11, 4);
    city(&mut sim.game, CITY_STATE, 3, 5);
    let taj = city(&mut sim.game, ACTOR, 0, 10);
    sim.game.world.wonders.insert(WonderKind::TajMahal, taj);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert!(
        sim.game
            .players
            .get(ACTOR)
            .unwrap()
            .met
            .contains(&CITY_STATE)
    );
    assert!(moments(&sim.game, ACTOR).is_empty());

    sim.execute(
        ACTOR,
        Command::MoveUnit {
            unit: mover,
            to: plot(3, 4),
        },
    )
    .unwrap();
    let first = (HistoricMoment::MetCivilization { player: RIVAL }, 1);
    assert_eq!(moments(&sim.game, ACTOR), std::slice::from_ref(&first));

    sim.game.units.get_mut(third).unwrap().plot = plot(4, 4);
    let score = sim.game.players.get(ACTOR).unwrap().era_score;
    refresh_visibility(&sim.rules, &mut sim.game);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        moments(&sim.game, ACTOR),
        [
            first,
            (HistoricMoment::MetCivilization { player: THIRD }, 1),
            (HistoricMoment::MetAllCivilizations, 5),
        ]
    );
    assert_eq!(sim.game.players.get(ACTOR).unwrap().era_score, score + 7);
    assert_eq!(
        moments(&sim.game, RIVAL),
        [
            (HistoricMoment::MetCivilization { player: ACTOR }, 1),
            (HistoricMoment::MetCivilization { player: THIRD }, 1),
            (HistoricMoment::MetAllCivilizations, 3),
        ]
    );
    assert_eq!(
        sim.game.systems.diplomacy.first_meet_envoys[&CITY_STATE],
        ACTOR
    );
}

#[test]
fn suzerain_sight_scores_directional_contact_with_living_majors() {
    let mut sim = fixture(3, 1, false);
    unit(&mut sim.game, ACTOR, 0, 1);
    unit(&mut sim.game, RIVAL, 11, 8);
    city(&mut sim.game, CITY_STATE, 8, 8);
    sim.game.players.get_mut(THIRD).unwrap().alive = false;
    let actor = sim.game.players.get_mut(ACTOR).unwrap();
    actor.met.insert(CITY_STATE);
    actor.envoys.insert(CITY_STATE, 3);

    refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        moments(&sim.game, ACTOR),
        [
            (HistoricMoment::MetCivilization { player: RIVAL }, 1),
            (HistoricMoment::MetAllCivilizations, 5)
        ]
    );
    assert!(!sim.game.players.get(RIVAL).unwrap().met.contains(&ACTOR));
    assert!(moments(&sim.game, RIVAL).is_empty());
    assert!(moments(&sim.game, CITY_STATE).is_empty());
}

#[test]
fn meeting_city_states_in_a_solo_match_never_scores_meeting_all() {
    let mut sim = fixture(1, 1, false);
    unit(&mut sim.game, ACTOR, 5, 5);
    city(&mut sim.game, RIVAL, 6, 5);
    refresh_visibility(&sim.rules, &mut sim.game);
    assert!(sim.game.players.get(ACTOR).unwrap().met.contains(&RIVAL));
    assert!(moments(&sim.game, ACTOR).is_empty());
}

#[test]
fn passage_sight_can_make_contact_and_reveal_the_last_column() {
    let mut sim = fixture(3, 0, false);
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("warrior")
        .unwrap()
        .sight = 1;
    let waypoint = plot(6, 4);
    let exit = plot(5, 5);
    let encounter = plot(7, 4);
    // Block the other two-step route so the unit passes through the occupied waypoint.
    sim.game.board.get_mut(plot(5, 4)).unwrap().terrain = Terrain::Mountain;

    let mover = unit(&mut sim.game, ACTOR, 5, 3);
    unit(&mut sim.game, RIVAL, 6, 4);
    unit(&mut sim.game, THIRD, 7, 4);
    let surveyors = [(1, 10), (4, 10), (5, 10), (9, 10), (12, 10), (5, 5)]
        .map(|(x, y)| unit(&mut sim.game, ACTOR, x, y));
    refresh_visibility(&sim.rules, &mut sim.game);
    for surveyor in surveyors {
        sim.game.units.remove(surveyor).unwrap();
    }
    let actor = sim.game.players.get_mut(ACTOR).unwrap();
    actor.units.retain(|id| !surveyors.contains(id));
    assert!(!actor.discovered.contains(&encounter));
    assert_eq!(
        moments(&sim.game, ACTOR),
        [(HistoricMoment::MetCivilization { player: RIVAL }, 1)]
    );
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(mover, exit),
        Some(vec![waypoint, exit])
    );
    sim.execute(
        ACTOR,
        Command::MoveTo {
            unit: mover,
            destination: exit,
        },
    )
    .unwrap();
    let actor = sim.game.players.get(ACTOR).unwrap();
    assert!(actor.discovered.contains(&encounter));
    assert!(!actor.visible.contains(&encounter));
    assert_eq!(
        moments(&sim.game, ACTOR),
        [
            (HistoricMoment::MetCivilization { player: RIVAL }, 1),
            (HistoricMoment::MetCivilization { player: THIRD }, 1),
            (HistoricMoment::MetAllCivilizations, 3),
            (HistoricMoment::Circumnavigated, 5),
        ]
    );
}

#[test]
fn a_stopped_move_can_reveal_the_last_column() {
    let mut sim = fixture(1, 0, false);
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("warrior")
        .unwrap()
        .sight = 0;
    let mover = unit(&mut sim.game, ACTOR, 12, 4);
    let target = plot(13, 4);
    sim.game.board.get_mut(target).unwrap().terrain = Terrain::Mountain;
    let actor = sim.game.players.get_mut(ACTOR).unwrap();
    for x in 0..13 {
        actor.discovered.insert(plot(x, 10));
        actor.known_plots.insert(plot(x, 10), Plot::default());
    }
    refresh_visibility(&sim.rules, &mut sim.game);
    assert!(moments(&sim.game, ACTOR).is_empty());

    sim.execute(
        ACTOR,
        Command::MoveUnit {
            unit: mover,
            to: target,
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(mover).unwrap().plot, plot(12, 4));
    assert!(
        sim.game
            .players
            .get(ACTOR)
            .unwrap()
            .discovered
            .contains(&target)
    );
    assert_eq!(
        moments(&sim.game, ACTOR),
        [(HistoricMoment::Circumnavigated, 5)]
    );
}

#[test]
fn circumnavigation_uses_remembered_offset_columns_on_either_topology() {
    for wrap_x in [false, true] {
        let mut sim = fixture(2, 0, wrap_x);
        let (west, middle, east) = if wrap_x { (0, 5, 9) } else { (2, 7, 11) };
        let west_unit = unit(&mut sim.game, ACTOR, west, 4);
        unit(&mut sim.game, ACTOR, middle, 4);
        refresh_visibility(&sim.rules, &mut sim.game);
        let player = sim.game.players.get(ACTOR).unwrap();
        assert!(player.discovered.len() > WIDTH as usize);
        assert!(moments(&sim.game, ACTOR).is_empty());

        sim.game.units.get_mut(west_unit).unwrap().plot = plot(east, 4);
        refresh_visibility(&sim.rules, &mut sim.game);
        assert_eq!(
            moments(&sim.game, ACTOR),
            [(HistoricMoment::Circumnavigated, 5)]
        );
        let player = sim.game.players.get(ACTOR).unwrap();
        assert!(!player.visible.contains(&plot(west, 4)));
        assert_eq!(
            player
                .discovered
                .iter()
                .map(|plot| plot.0 % WIDTH)
                .collect::<BTreeSet<_>>()
                .len(),
            WIDTH as usize
        );

        // Continue from saved map knowledge and the world-first record.
        sim.game = serde_json::from_str(&serde_json::to_string(&sim.game).unwrap()).unwrap();
        for x in [west, middle, east] {
            unit(&mut sim.game, RIVAL, x, 10);
        }
        refresh_visibility(&sim.rules, &mut sim.game);
        refresh_visibility(&sim.rules, &mut sim.game);
        assert_eq!(
            moments(&sim.game, ACTOR),
            [(HistoricMoment::Circumnavigated, 5)]
        );
        assert_eq!(
            moments(&sim.game, RIVAL),
            [(HistoricMoment::Circumnavigated, 3)]
        );
    }
}

#[test]
fn satellite_charting_does_not_award_circumnavigation_or_contact() {
    let (rules, game) = new_match(2, 0);
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, found).unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert("rocketry".into());
    let city = player.cities[0];
    let spaceport = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .map(|&plot| Production::District {
            kind: DistrictKind::Spaceport,
            plot,
            layout: Default::default(),
        })
        .find(|item| query::can_produce(&sim.rules, &sim.game, city, item).is_ok())
        .unwrap();

    let before = moments(&sim.game, actor);
    let contacts = sim.game.players.get(actor).unwrap().met.clone();
    assert!(
        !before
            .iter()
            .any(|(moment, _)| *moment == HistoricMoment::Circumnavigated)
    );
    for item in [
        spaceport,
        Production::Project(SpaceProject::EarthSatellite.key().into()),
    ] {
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: item.clone(),
            },
        )
        .unwrap();
        let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
        production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
        assert!(complete_city_production(
            &sim.rules,
            &mut sim.game,
            city,
            &mut Vec::new()
        ));
    }
    let snapshot = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
    refresh_visibility(&resumed.rules, &mut resumed.game);
    let player = resumed.game.players.get(actor).unwrap();
    assert_eq!(player.space_race, SpaceRacePhase::EarthSatellite);
    assert_eq!(player.discovered.len(), resumed.game.board.plots.len());
    assert_eq!(player.met, contacts);
    assert_eq!(moments(&resumed.game, actor), before);
}
