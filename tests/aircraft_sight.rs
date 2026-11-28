use c6_sim::model::ImprovementKind;
use c6_sim::tactics::PromotionId;
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, MovementPoints, Simulator,
    air::{self, Base},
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

fn unit(sim: &mut Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind,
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
        kind: ImprovementKind::Airstrip,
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
fn carrier_sight_tracks_its_highest_boarded_plane_and_current_position() {
    let mut sim = fixture();
    let fighter_home = city(&mut sim, plot(2, 5));
    city(&mut sim, plot(28, 5));
    let fighter = unit(&mut sim, PLAYER, UnitKind::JetFighter, plot(2, 5));
    let bomber = unit(&mut sim, PLAYER, UnitKind::Bomber, plot(28, 5));
    for position in [plot(15, 5), plot(16, 5)] {
        sim.game.board.get_mut(position).unwrap().terrain = Terrain::Coast;
    }
    let carrier = unit(&mut sim, PLAYER, UnitKind::AircraftCarrier, plot(15, 5));
    sim.game
        .units
        .get_mut(carrier)
        .unwrap()
        .promotions
        .insert_id(PromotionId::ScoutPlanes);
    let outer_target = unit(&mut sim, RIVAL, UnitKind::Warrior, plot(10, 5));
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
    let fighter = unit(&mut sim, PLAYER, UnitKind::Fighter, home);
    unit(&mut sim, PLAYER, UnitKind::Warrior, plot(6, 5));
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
