use c6_sim::model::DistrictKind;
use c6_sim::{
    Command, MovementPoints, Simulator, environment,
    geography::{NaturalWonder, place_wonder},
    hex::Board,
    ids::{PlayerId, PlotId, UnitId},
    model::{
        City, District, Feature, Plot, Production, Terrain, Unit, VictoryConditions, VictoryKind,
    },
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    trade, visibility,
    yields::Yields,
};

const ACTOR: PlayerId = PlayerId(0);

fn fixture() -> Simulator {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 8,
            height: 8,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            natural_wonder_pool: Some(vec![]),
            victory_conditions: VictoryConditions::from_enabled([VictoryKind::Science]),
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.board = Board::new(8, 8, false, Plot::default());
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment.hazards.clear();
    let player = game.players.get_mut(ACTOR).unwrap();
    player.units.clear();
    player.known_cliff_edges.clear();
    player.known_plots.clear();
    player.visible.clear();
    player.discovered.clear();
    player
        .technologies
        .extend(["shipbuilding", "cartography", "celestial_navigation"].map(str::to_owned));
    Simulator::new(rules.into(), game).unwrap()
}

fn put_unit(sim: &mut Simulator, kind: &str, plot: PlotId, embarked: bool) -> UnitId {
    let movement = MovementPoints::from_whole(3);
    let id = sim.game.units.insert(Unit {
        owner: ACTOR,
        kind: kind.into(),
        plot,
        hp: 100,
        movement,
        movement_start: Some(movement),
        attacks_remaining: 1,
        embarked,
        ..Unit::default()
    });
    sim.game.players.get_mut(ACTOR).unwrap().units.push(id);
    id
}

#[test]
fn ice_blocks_checked_and_observed_naval_and_embarked_movement() {
    for terrain in [Terrain::Coast, Terrain::Ocean] {
        for (kind, origin_water, embarked) in [
            ("galley", true, false),
            ("submarine", true, false),
            ("warrior", true, true),
            ("warrior", false, false),
        ] {
            let mut sim = fixture();
            let (from, to) = (PlotId(9), PlotId(10));
            if origin_water {
                sim.game.board.get_mut(from).unwrap().terrain = Terrain::Coast;
            }
            let tile = sim.game.board.get_mut(to).unwrap();
            tile.terrain = terrain;
            tile.feature = Some(Feature::Ice);
            let unit = put_unit(&mut sim, kind, from, embarked);
            visibility::refresh_visibility(&sim.rules, &mut sim.game);
            let command = Command::MoveUnit { unit, to };
            let view = sim.player_view().unwrap();
            assert_eq!(view.known_plot(to).unwrap().feature, Some(Feature::Ice));
            assert!(!view.allows(&command).unwrap());
            assert!(!query::can_enter(&sim.rules, &sim.game, unit, to));
            assert!(sim.execute(ACTOR, command.clone()).is_err());
            assert_eq!(sim.game.units.get(unit).unwrap().plot, from);
            sim.game.board.get_mut(to).unwrap().feature = None;
            visibility::refresh_visibility(&sim.rules, &mut sim.game);
            let admitted = sim.player_view().unwrap().allows(&command).unwrap();
            assert!(
                admitted,
                "{kind} from {from:?} to thawed {terrain:?}: {:?}",
                sim.validate(ACTOR, &command)
            );
            sim.execute(ACTOR, command).unwrap();
            assert_eq!(sim.game.units.get(unit).unwrap().plot, to);
        }
    }
}

#[test]
fn sea_trade_can_use_a_channel_after_it_thaws() {
    let mut sim = fixture();
    let game = &mut sim.game;
    game.board = Board::new(
        6,
        1,
        false,
        Plot {
            terrain: Terrain::Coast,
            ..Plot::default()
        },
    );
    let a = game.cities.insert(City {
        owner: ACTOR,
        plot: PlotId(0),
        ..City::default()
    });
    let b = game.cities.insert(City {
        owner: ACTOR,
        plot: PlotId(5),
        ..City::default()
    });
    for (plot, city) in [(PlotId(0), a), (PlotId(5), b)] {
        let district = game.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..District::default()
        });
        let city_state = game.cities.get_mut(city).unwrap();
        city_state.territory.insert(plot);
        city_state.districts.push(district);
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.owner = Some(ACTOR);
        tile.city = Some(city);
        tile.district = Some(district);
    }
    game.players.get_mut(ACTOR).unwrap().cities.extend([a, b]);
    visibility::refresh_visibility(&sim.rules, game);
    let path = |game: &_| trade::find_itinerary(&sim.rules, game, ACTOR, a, b).map(|i| i.path);
    assert_eq!(path(game).unwrap(), (0..6).map(PlotId).collect::<Vec<_>>());
    let ice = PlotId(3);
    game.board.get_mut(ice).unwrap().feature = Some(Feature::Ice);
    assert!(path(game).is_none());
    game.board.get_mut(ice).unwrap().feature = None;
    assert_eq!(path(game).unwrap()[3], ice);
}

#[test]
fn iced_coast_is_unworkable_and_rejects_harbor_placement() {
    let mut sim = fixture();
    let (center, coast) = (PlotId(9), PlotId(10));
    let settler = put_unit(&mut sim, "settler", center, false);
    sim.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        ACTOR,
        Command::FoundCity {
            settler,
            name: "Ice Coast".into(),
        },
    )
    .unwrap();
    let city = sim.game.players.get(ACTOR).unwrap().cities[0];
    assert!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .territory
            .contains(&coast)
    );
    let harbor = Command::SetProduction {
        city,
        production: Production::District {
            kind: DistrictKind::Harbor,
            plot: coast,
            layout: Default::default(),
        },
    };
    assert!(sim.player_view().unwrap().allows(&harbor).unwrap());
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .worked_plots
        .remove(&coast);
    sim.game.board.get_mut(coast).unwrap().feature = Some(Feature::Ice);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(query::is_water(sim.game.board.get(coast).unwrap()));
    assert!(!query::workable_plots_with_rules(&sim.rules, &sim.game, city).contains(&coast));
    assert_eq!(
        query::tile_yields(&sim.rules, &sim.game, coast),
        Yields::ZERO
    );
    assert!(!sim.player_view().unwrap().allows(&harbor).unwrap());
    assert!(sim.execute(ACTOR, harbor).is_err());
}

fn set_phase(sim: &mut Simulator, phase: u8) {
    sim.game.systems.environment.co2_per_point = 1000;
    sim.game.world.co2 = 1250 * (i32::from(phase) + 1);
    environment::on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.systems.environment.climate_phase, phase);
}

#[test]
fn thaw_uses_cumulative_phase_quotas_and_survives_save_load() {
    let mut sim = fixture();
    for i in 0..20 {
        let tile = sim.game.board.get_mut(PlotId(i)).unwrap();
        tile.terrain = if i % 2 == 0 {
            Terrain::Coast
        } else {
            Terrain::Ocean
        };
        tile.feature = Some(Feature::Ice);
    }
    let initial_rng = sim.game.rng.map.clone();
    let count = |sim: &Simulator| {
        sim.game
            .board
            .plots
            .iter()
            .filter(|p| p.feature == Some(Feature::Ice))
            .count()
    };
    let initial = sim.snapshot_json().unwrap();
    let mut late = Simulator::from_snapshot_json(sim.rules.clone(), &initial).unwrap();
    set_phase(&mut sim, 1);
    assert_eq!(count(&sim), 18);
    let first = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(sim.rules.clone(), &first).unwrap();
    for (phase, remaining) in [(2, 16), (3, 14), (4, 12), (5, 9), (6, 6), (7, 3)] {
        set_phase(&mut resumed, phase);
        assert_eq!(count(&resumed), remaining);
    }
    set_phase(&mut late, 7);
    assert_eq!(count(&late), 3);
    for (a, b) in resumed
        .game
        .board
        .plots
        .iter()
        .zip(&late.game.board.plots)
        .take(20)
    {
        assert_eq!(a.feature, b.feature);
        assert_eq!(a.terrain, b.terrain);
        assert!(query::is_water(a));
    }
    assert_eq!(resumed.game.rng.map, initial_rng);
    assert!(resumed.game.systems.environment.ice_melt_phases.is_empty());
}

#[test]
fn imported_ice_requires_empty_water_and_cannot_host_wonders() {
    let mut sim = fixture();
    let ice = PlotId(3);
    sim.game.board.get_mut(ice).unwrap().feature = Some(Feature::Ice);
    let snapshot = sim.snapshot_json().unwrap();
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).is_err());
    let footprint = [PlotId(2), ice, PlotId(10)];
    for plot in footprint {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Ocean;
    }
    assert!(
        place_wonder(
            &mut sim.game,
            NaturalWonder::BermudaTriangle,
            footprint.into()
        )
        .is_err()
    );
    let snapshot = sim.snapshot_json().unwrap();
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).is_ok());
}
