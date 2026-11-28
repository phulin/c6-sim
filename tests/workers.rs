//! Public-documentation-based approximate charged worker operations.
use c6_sim::model::UnitKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::membership::TechnologyId;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use c6_sim::{
    MovementPoints, Simulator,
    engine::Command,
    environment::{DisasterKind, resolve_disaster},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Feature, Improvement, Terrain, Unit},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::{Command as Tactical, PillageTarget},
    visibility,
};
use std::sync::Arc;
fn fixture(kind: UnitKind) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    crate::founding::found_first_city(&mut sim, actor);
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .board
        .neighbors(center)
        .into_iter()
        .find(|p| {
            sim.game
                .board
                .get(*p)
                .is_some_and(|t| t.city.is_none() && t.district.is_none())
        })
        .unwrap();
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(plot);
    let river = sim.game.board.get(plot).unwrap().river;
    *sim.game.board.get_mut(plot).unwrap() = c6_sim::model::Plot {
        owner: Some(actor),
        terrain: Terrain::Grassland,
        river,
        resource: None,
        ..Default::default()
    };
    let builder = sim.game.units.insert(Unit {
        owner: actor,
        kind,
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: sim.rules.units[kind].charges,
        ..Default::default()
    });
    let p = sim.game.players.get_mut(actor).unwrap();
    p.units.push(builder);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, city, builder, plot)
}

fn reset(sim: &mut Simulator, unit: UnitId) {
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(2);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
}
fn reject(sim: &mut Simulator, actor: PlayerId, command: Command) {
    let before = serde_json::to_string(&sim.game).unwrap();
    assert!(sim.validate(actor, &command).is_err());
    assert!(sim.execute(actor, command).is_err());
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);
}
#[test]
fn builder_disappears_after_final_clearing_charge() {
    let (mut sim, actor, _, unit, plot) = fixture(UnitKind::Builder);
    sim.game.units.get_mut(unit).unwrap().charges = 1;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Mining);
    sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Woods);
    sim.execute(actor, Command::RemoveFeature { builder: unit })
        .unwrap();
    assert!(!sim.game.units.contains(unit));
    assert!(!sim.game.players.get(actor).unwrap().units.contains(&unit));
}
#[test]
fn field_upgrade_initializes_the_replacement_worker_charges() {
    let (mut sim, actor, _, unit, plot) = fixture(UnitKind::Legion);
    let p = sim.game.players.get_mut(actor).unwrap();
    p.gold.set_cents(1000000);
    p.resources.insert(ResourceKind::Iron, 1000);
    p.technologies.insert(TechnologyId::Apprenticeship);
    assert_eq!(sim.game.units.get(unit).unwrap().charges, 1);

    let unit = upgrade_replacement::upgrade(&mut sim, actor, unit);
    assert_eq!(sim.game.units.get(unit).unwrap().kind, UnitKind::ManAtArms);
    assert_eq!(sim.game.units.get(unit).unwrap().charges, 0);
    reset(&mut sim, unit);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.road = c6_sim::RouteTier::Ancient;
    tile.route_pillaged = true;
    reject(&mut sim, actor, Command::RepairTile { builder: unit });
}

#[test]
fn charged_military_removal_is_free_and_zero_charge_rejects_without_rng() {
    let (mut sim, actor, _, unit, plot) = fixture(UnitKind::Legion);
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    sim.execute(actor, Command::RemoveImprovement { builder: unit })
        .unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().charges, 1);
    sim.game.units.get_mut(unit).unwrap().charges = 0;
    reset(&mut sim, unit);
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    reject(
        &mut sim,
        actor,
        Command::RemoveImprovement { builder: unit },
    );
    sim.game
        .systems
        .air
        .fallout
        .insert(plot, sim.game.turn + 10);
    reject(
        &mut sim,
        actor,
        Command::System(c6_sim::systems::SystemCommand::Air(
            c6_sim::air::Command::CleanFallout { unit },
        )),
    );
}

#[test]
fn drought_construction_reopens_at_expiry_and_allows_mines() {
    let (mut sim, actor, _, unit, plot) = fixture(UnitKind::Builder);
    let farm = Command::ImproveTile {
        builder: unit,
        plot,
        improvement: ImprovementKind::Farm,
    };
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&farm)
    );
    resolve_disaster(&sim.rules, &mut sim.game, DisasterKind::Drought, plot, 1);
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&farm)
    );
    reject(&mut sim, actor, farm.clone());

    sim.game.board.get_mut(plot).unwrap().hills = true;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Mining);
    reset(&mut sim, unit);
    let mine = Command::ImproveTile {
        builder: unit,
        plot,
        improvement: ImprovementKind::Mine,
    };
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&mine)
    );
    assert!(sim.validate(actor, &mine).is_ok());
    sim.game.board.get_mut(plot).unwrap().hills = false;
    sim.game.turn = sim.game.systems.environment.hazards[&plot].drought_until;
    reset(&mut sim, unit);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&farm)
    );
    sim.execute(actor, farm).unwrap();
}

#[test]
fn drought_repair_keeps_routes_and_nonfood_improvements_available() {
    let (mut sim, actor, _, unit, plot) = fixture(UnitKind::Builder);
    let farm = Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    };
    sim.game.board.get_mut(plot).unwrap().improvement = Some(farm);
    resolve_disaster(&sim.rules, &mut sim.game, DisasterKind::Drought, plot, 2);
    let initial = sim.game.units.get(unit).unwrap().charges;
    let repair_tile = Command::RepairTile { builder: unit };
    let targeted =
        |target| Command::System(SystemCommand::Tactics(Tactical::Repair { unit, target }));
    let improvement = targeted(PillageTarget::Improvement);
    let route = targeted(PillageTarget::Route);
    let commands = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    for command in [&repair_tile, &improvement] {
        assert!(!commands.contains(command));
        reject(&mut sim, actor, command.clone());
    }

    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.road = c6_sim::RouteTier::Ancient;
    tile.route_pillaged = true;
    reset(&mut sim, unit);
    let actions = sim.player_view().unwrap().action_space().unwrap();
    assert!(actions.contains(&route));
    assert!(!actions.contains(&repair_tile));
    reject(&mut sim, actor, repair_tile.clone());
    sim.execute(actor, route).unwrap();
    let tile = sim.game.board.get(plot).unwrap();
    assert!(!tile.route_is_pillaged());
    assert!(tile.improvement.as_ref().unwrap().pillaged);
    assert_eq!(sim.game.units.get(unit).unwrap().charges, initial);

    sim.game
        .board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .kind = ImprovementKind::Mine;
    reset(&mut sim, unit);
    let commands = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    assert!(commands.contains(&repair_tile));
    assert!(commands.contains(&improvement));
    sim.execute(actor, improvement.clone()).unwrap();
    let repaired = sim
        .game
        .board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap();
    assert!(!repaired.pillaged);
    repaired.kind = ImprovementKind::Farm;
    repaired.pillaged = true;

    sim.game.turn = sim.game.systems.environment.hazards[&plot].drought_until;
    reset(&mut sim, unit);
    let commands = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    assert!(commands.contains(&repair_tile));
    assert!(commands.contains(&improvement));
    sim.execute(actor, repair_tile).unwrap();
    assert!(
        !sim.game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
}
