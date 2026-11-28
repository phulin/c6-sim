use c6_sim::research::membership::TechnologyId;
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, MovementPoints, Simulator,
    engine::complete_city_production,
    environment::{Event, HistoricMoment, historic_moment},
    hex::Board,
    ids::{PlayerId, PlotId, UnitId},
    model::DistrictKind,
    model::{Game, Plot, Production, Unit},
    production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    space_race::{SpaceProject, SpaceRacePhase},
    visibility::refresh_visibility,
};
use std::{collections::BTreeSet, sync::Arc};

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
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
        kind: UnitKind::Warrior,
        hp: 100,
        movement,
        movement_start: Some(movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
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
    crate::founding::found_first_city(&mut sim, actor);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert(TechnologyId::Rocketry);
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
        Production::Project(SpaceProject::EarthSatellite.kind()),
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

#[test]
fn space_launch_historic_moment_deduplicates_after_reload() {
    let (rules, game) = new_match(2, 0);
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    crate::founding::found_first_city(&mut sim, actor);
    let player = sim.game.players.get(actor).unwrap();
    let city = player.cities[0];
    let score = player.era_score;
    let project = SpaceProject::EarthSatellite.kind();
    let moment = HistoricMoment::Project { city, key: project };
    historic_moment(&mut sim.game, actor, moment.clone());
    assert_eq!(sim.game.players.get(actor).unwrap().era_score, score + 4);

    let snapshot = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
    let state = &resumed.game.systems.environment;
    assert!(state.world_firsts.contains_project(project));
    assert!(state.historic_moments[&actor].contains_project(project));
    historic_moment(&mut resumed.game, actor, moment);
    assert_eq!(
        resumed.game.players.get(actor).unwrap().era_score,
        score + 4
    );
}
