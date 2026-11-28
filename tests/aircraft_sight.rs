use c6_sim::{
    Command, MovementPoints, Simulator,
    air::{self, Base, Target},
    content::stock_ruleset,
    hex::Board,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, Improvement, Plot, Terrain, Unit},
    query,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
};

const PLAYER: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const WIDTH: u32 = 32;

fn plot(column: u32, row: u32) -> PlotId {
    PlotId(row * WIDTH + column)
}

fn fixture() -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.board = Board::new(WIDTH, 10, false, Plot::default());
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.diplomacy.relation_mut(PLAYER, RIVAL).at_war = true;
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
    }
    Simulator {
        rules: rules.into(),
        game,
    }
}

fn unit(sim: &mut Simulator, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Unit::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn city(sim: &mut Simulator, plot: PlotId) -> CityId {
    let id = sim.game.cities.insert(City {
        owner: PLAYER,
        founder: PLAYER,
        plot,
        population: 1,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..City::default()
    });
    let player = sim.game.players.get_mut(PLAYER).unwrap();
    player.cities.push(id);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.city = Some(id);
    tile.owner = Some(PLAYER);
    id
}

fn airstrip(sim: &mut Simulator, plot: PlotId) {
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    sim.game.systems.air.airstrip_owners.insert(plot, PLAYER);
}

fn init_visibility(sim: &mut Simulator) {
    air::reconcile(&sim.rules, &mut sim.game);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
}

fn sees(sim: &Simulator, plot: PlotId) -> bool {
    sim.game
        .players
        .get(PLAYER)
        .unwrap()
        .visible
        .contains(&plot)
}

fn sight(sim: &Simulator, unit: UnitId) -> u32 {
    query::unit_stats(&sim.rules, &sim.game, unit)
        .unwrap()
        .sight
}

fn air_order(order: air::Command) -> Command {
    Command::System(SystemCommand::Air(order))
}

#[test]
fn patrol_sight_reveals_strike_targets_beyond_terrain_and_drops_on_recall() {
    let mut sim = fixture();
    let home = city(&mut sim, plot(3, 5));
    airstrip(&mut sim, plot(2, 5));
    let fighter = unit(&mut sim, PLAYER, "biplane", plot(3, 5));
    let bomber = unit(&mut sim, PLAYER, "bomber", plot(2, 5));
    let patrol = plot(6, 5);
    sim.game.board.get_mut(plot(7, 5)).unwrap().terrain = Terrain::Mountain;
    let target_plot = plot(10, 5);
    let target = unit(&mut sim, RIVAL, "warrior", target_plot);
    let concealed_plot = plot(9, 5);
    let concealed = unit(&mut sim, RIVAL, "ranger", concealed_plot);
    let adjacent = unit(&mut sim, RIVAL, "ranger", plot(6, 4));
    let adjacent_to_grounded = unit(&mut sim, RIVAL, "ranger", plot(1, 5));
    for id in [concealed, adjacent, adjacent_to_grounded] {
        sim.game
            .units
            .get_mut(id)
            .unwrap()
            .promotions
            .insert("camouflage".into());
    }
    init_visibility(&mut sim);

    let strike = air_order(air::Command::Strike {
        unit: bomber,
        target: Target::Plot(target_plot),
    });
    let deploy = |plot| {
        air_order(air::Command::Patrol {
            unit: fighter,
            plot,
        })
    };
    assert_eq!(sight(&sim, fighter), 4);
    assert!(
        !sees(&sim, plot(1, 1)),
        "grounded bombers grant no local sight"
    );
    assert!(sees(&sim, plot(1, 5)));
    assert!(!visibility::unit_visible(
        &sim.rules,
        &sim.game,
        PLAYER,
        adjacent_to_grounded
    ));
    assert!(sim.validate(PLAYER, &strike).is_err());
    assert!(sim.validate(PLAYER, &deploy(target_plot)).is_err());
    let rng = sim.game.rng.clone();

    sim.execute(PLAYER, deploy(patrol)).unwrap();
    assert!(sees(&sim, target_plot));
    assert!(!sees(&sim, plot(11, 5)));
    assert!(sees(&sim, concealed_plot));
    assert!(!visibility::unit_visible(
        &sim.rules, &sim.game, PLAYER, concealed
    ));
    assert!(visibility::unit_visible(
        &sim.rules, &sim.game, PLAYER, adjacent
    ));
    assert!(visibility::unit_spots(
        &sim.rules, &sim.game, fighter, target
    ));
    assert!(sim.validate(PLAYER, &strike).is_ok());
    let view = sim.player_view().unwrap();
    assert!(
        view.air_options(bomber)
            .iter()
            .any(|family| family.choices.contains(&strike))
    );

    sim.game.units.get_mut(fighter).unwrap().movement = MovementPoints::ONE;
    sim.execute(
        PLAYER,
        air_order(air::Command::Rebase {
            unit: fighter,
            base: Base::City(home),
        }),
    )
    .unwrap();
    assert!(!sees(&sim, target_plot));
    assert!(
        sim.game
            .players
            .get(PLAYER)
            .unwrap()
            .discovered
            .contains(&target_plot)
    );
    assert!(!visibility::unit_spots(
        &sim.rules, &sim.game, fighter, target
    ));
    assert!(sim.validate(PLAYER, &strike).is_err());
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn carrier_sight_tracks_its_highest_boarded_plane_and_current_position() {
    let mut sim = fixture();
    let fighter_home = city(&mut sim, plot(2, 5));
    city(&mut sim, plot(28, 5));
    let fighter = unit(&mut sim, PLAYER, "jet_fighter", plot(2, 5));
    let bomber = unit(&mut sim, PLAYER, "bomber", plot(28, 5));
    for position in [plot(15, 5), plot(16, 5)] {
        sim.game.board.get_mut(position).unwrap().terrain = Terrain::Coast;
    }
    let carrier = unit(&mut sim, PLAYER, "aircraft_carrier", plot(15, 5));
    sim.game
        .units
        .get_mut(carrier)
        .unwrap()
        .promotions
        .insert("scout_planes".into());
    let outer_target = unit(&mut sim, RIVAL, "warrior", plot(10, 5));
    sim.game.board.get_mut(plot(16, 6)).unwrap().terrain = Terrain::Mountain;
    init_visibility(&mut sim);

    let board = |unit| {
        air_order(air::Command::Rebase {
            unit,
            base: Base::Carrier(carrier),
        })
    };
    assert_eq!(sight(&sim, carrier), 3);
    assert!(!sees(&sim, plot(11, 5)));
    sim.execute(PLAYER, board(bomber)).unwrap();
    assert_eq!(sight(&sim, carrier), 4);
    assert!(sees(&sim, plot(11, 5)));
    assert!(!sees(&sim, plot(10, 5)));

    sim.execute(PLAYER, board(fighter)).unwrap();
    assert_eq!(sight(&sim, carrier), 5);
    assert!(sees(&sim, plot(10, 5)));
    assert!(!sees(&sim, plot(16, 7)));
    assert!(visibility::unit_spots(
        &sim.rules,
        &sim.game,
        carrier,
        outer_target
    ));

    sim.game.units.get_mut(fighter).unwrap().movement = MovementPoints::from_whole(2);
    sim.execute(
        PLAYER,
        air_order(air::Command::Patrol {
            unit: fighter,
            plot: plot(19, 5),
        }),
    )
    .unwrap();
    assert_eq!(sight(&sim, carrier), 4);
    assert!(!sees(&sim, plot(10, 5)));
    assert!(sees(&sim, plot(24, 5)));

    sim.game.units.get_mut(fighter).unwrap().movement = MovementPoints::ONE;
    sim.execute(PLAYER, board(fighter)).unwrap();
    assert_eq!(sight(&sim, carrier), 5);
    assert!(sees(&sim, plot(10, 5)));
    assert!(!sees(&sim, plot(24, 5)));

    sim.game.units.get_mut(fighter).unwrap().movement = MovementPoints::from_whole(2);
    sim.execute(
        PLAYER,
        air_order(air::Command::Rebase {
            unit: fighter,
            base: Base::City(fighter_home),
        }),
    )
    .unwrap();
    assert_eq!(sight(&sim, carrier), 4);
    assert!(!sees(&sim, plot(10, 5)));
    assert!(sees(&sim, plot(11, 5)));
    assert!(!sees(&sim, plot(20, 5)));

    sim.execute(
        PLAYER,
        Command::MoveUnit {
            unit: carrier,
            to: plot(16, 5),
        },
    )
    .unwrap();
    assert!(!sees(&sim, plot(11, 5)));
    assert!(sees(&sim, plot(20, 5)));
}

#[test]
fn airfield_evacuation_ends_patrol_sight() {
    let mut sim = fixture();
    let alternate = city(&mut sim, plot(2, 5));
    let home = plot(5, 5);
    airstrip(&mut sim, home);
    let fighter = unit(&mut sim, PLAYER, "fighter", home);
    unit(&mut sim, PLAYER, "warrior", plot(6, 5));
    init_visibility(&mut sim);

    let patrol = plot(7, 5);
    let distant = plot(11, 5);
    assert!(!sees(&sim, distant));
    sim.execute(
        PLAYER,
        air_order(air::Command::Patrol {
            unit: fighter,
            plot: patrol,
        }),
    )
    .unwrap();
    assert!(sees(&sim, distant));

    sim.game
        .board
        .get_mut(home)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert!(sees(&sim, distant));
    air::on_player_turn(&sim.rules, &mut sim.game, PLAYER);
    init_visibility(&mut sim);
    let aircraft = &sim.game.systems.air.aircraft[&fighter];
    assert_eq!(aircraft.base, Base::City(alternate));
    assert!(aircraft.patrol.is_none());
    assert!(!sees(&sim, distant));
}
