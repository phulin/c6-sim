use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, MovementPoints, Simulator,
    content::stock_ruleset,
    culture, diplomacy,
    engine::MovementResult,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Plot, Terrain, Unit},
    query::{self},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
};

#[path = "support/policy_configuration.rs"]
mod configuration_fixture;

const ACTOR: PlayerId = PlayerId(0);
const OWNER: PlayerId = PlayerId(1);
const FROM: PlotId = PlotId(0);
const TO: PlotId = PlotId(1);

fn fixture() -> (Simulator, UnitId) {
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
    game.units = Default::default();
    game.cities = Default::default();
    game.systems.geography = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.met.clear();
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for tile in &mut game.board.plots {
        *tile = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    game.board.get_mut(TO).unwrap().owner = Some(OWNER);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .civics
        .insert(CivicId::EarlyEmpire);
    let unit = game.units.insert(Unit {
        owner: ACTOR,
        kind: UnitKind::Warrior,
        plot: FROM,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        movement_start: Some(MovementPoints::from_whole(2)),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(ACTOR).unwrap().units.push(unit);
    visibility::refresh_visibility(&rules, &mut game);
    (
        Simulator {
            rules: rules.into(),
            game,
        },
        unit,
    )
}

fn command(unit: UnitId) -> Command {
    Command::MoveUnit { unit, to: TO }
}

fn add_friendly_unit(sim: &mut Simulator, kind: UnitKind, plot: PlotId) -> UnitId {
    let unit = sim.game.units.insert(Unit {
        owner: ACTOR,
        kind,
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        movement_start: Some(MovementPoints::from_whole(2)),
        ..Default::default()
    });
    sim.game.players.get_mut(ACTOR).unwrap().units.push(unit);
    unit
}

fn city_with_only_center_deployment() -> (Simulator, CityId) {
    let (mut sim, settler) = fixture();
    sim.game.units.get_mut(settler).unwrap().kind = UnitKind::Settler;
    sim.execute(
        ACTOR,
        Command::FoundCity {
            settler,
            name: "Stacking".into(),
        },
    )
    .unwrap();
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    let city = player.cities[0];
    player.technologies.insert(TechnologyId::Masonry);
    player.gold.set_cents(100_000);
    for neighbor in sim.game.board.neighbors(FROM) {
        sim.game.board.get_mut(neighbor).unwrap().terrain = Terrain::Mountain;
    }
    add_friendly_unit(&mut sim, UnitKind::Warrior, FROM);
    (sim, city)
}

#[test]
fn friendly_combat_support_and_civilian_share_a_tile() {
    for (moving_kind, resident_kind) in [
        (UnitKind::BatteringRam, UnitKind::Builder),
        (UnitKind::Builder, UnitKind::BatteringRam),
    ] {
        let (mut sim, moving) = fixture();
        sim.game.board.get_mut(TO).unwrap().owner = Some(ACTOR);
        sim.game.units.get_mut(moving).unwrap().kind = moving_kind.into();
        let resident = add_friendly_unit(&mut sim, resident_kind, TO);
        let military = add_friendly_unit(&mut sim, UnitKind::Warrior, TO);
        visibility::refresh_visibility(&sim.rules, &mut sim.game);

        let step = command(moving);
        assert!(sim.player_view().unwrap().allows(&step).unwrap());
        assert_eq!(
            sim.execute(ACTOR, step).unwrap().movement.unwrap().result,
            MovementResult::Moved { to: TO }
        );
        for member in [moving, resident, military] {
            assert_eq!(sim.game.units.get(member).unwrap().plot, TO);
        }

        let duplicate = add_friendly_unit(&mut sim, UnitKind::SiegeTower, FROM);
        let blocked = command(duplicate);
        assert!(!sim.player_view().unwrap().allows(&blocked).unwrap());
        let before = sim.snapshot_json().unwrap();
        assert!(sim.execute(ACTOR, blocked).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }
}

#[test]
fn naturalist_purchase_choices_use_the_city_center_beside_support() {
    let (mut sim, city) = city_with_only_center_deployment();
    add_friendly_unit(&mut sim, UnitKind::BatteringRam, FROM);
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.civics.insert(CivicId::Conservation);
    player.faith = 100_000.into();
    configuration_fixture::repair(&mut sim, ACTOR);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let buy = Command::System(SystemCommand::Culture(
        culture::Command::PurchaseNaturalist { city },
    ));
    assert!(sim.player_view().unwrap().allows(&buy).unwrap());
    sim.execute(ACTOR, buy).unwrap();
    assert!(sim.game.units.iter().any(|(_, unit)| {
        unit.owner == ACTOR && unit.kind == UnitKind::Naturalist && unit.plot == FROM
    }));
}

#[test]
fn visible_unmet_owner_grants_and_war_match_step_execution() {
    for war in [false, true] {
        let (mut sim, unit) = fixture();
        if war {
            sim.game.diplomacy.relation_mut(ACTOR, OWNER).at_war = true;
        } else {
            sim.game
                .players
                .get_mut(OWNER)
                .unwrap()
                .civics
                .remove(&CivicId::EarlyEmpire);
        }
        let view = sim.player_view().unwrap();
        assert!(view.is_visible(TO));
        assert!(view.known_player(OWNER).is_none());
        assert_eq!(query::at_war(&sim.game, ACTOR, OWNER), war);
        assert_eq!(
            diplomacy::has_open_borders(&sim.rules, &sim.game, OWNER, ACTOR),
            !war
        );
        assert!(view.allows(&command(unit)).unwrap());
        assert_eq!(
            sim.execute(ACTOR, command(unit))
                .unwrap()
                .movement
                .unwrap()
                .result,
            MovementResult::Moved { to: TO }
        );
    }
}
