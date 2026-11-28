use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use c6_sim::model::UnitKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;

use std::sync::Arc;

use c6_sim::{
    MovementPoints,
    engine::{Command, Simulator},
    environment::{self, Event, FormationKind, HistoricMoment},
    hex::{Board, Hex},
    ids::{PlayerId, PlotId, UnitId},
    model::{Era, Game, PlayerKind, Plot, Terrain, Unit},
    rules::Ruleset,
    setup::{GameConfig, StartEra, new_game},
    systems::SystemCommand,
    tactics,
};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);

fn fixture() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 18,
            height: 12,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.board = Board::new(
        18,
        12,
        false,
        Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        },
    );
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment.events.clear();
    game.systems.environment.historic_moments.clear();
    game.systems.environment.world_firsts.clear();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.known_cliff_edges.clear();
        player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        player.leader = Some(LeaderKind::Trajan);
        player
            .civics
            .extend([CivicId::Nationalism, CivicId::Mobilization]);
        player.technologies.insert(TechnologyId::Sailing);
        player.gold.set_cents(1_000_000);
    }
    let mut sim = Simulator { rules, game };
    for actor in [B, A] {
        sim.game.active_player = actor;
        configuration_fixture::repair(&mut sim, actor);
    }
    sim
}

fn plot(game: &Game, q: i32, r: i32) -> PlotId {
    game.board.id_at(Hex { q, r }).unwrap()
}

fn unit(game: &mut Game, owner: PlayerId, kind: UnitKind, q: i32, r: i32) -> UnitId {
    let plot = plot(game, q, r);
    if kind == UnitKind::Galley {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    let id = game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn merge_command(unit: UnitId, other: UnitId) -> Command {
    Command::System(SystemCommand::Tactics(tactics::Command::FormFormation {
        unit,
        other,
    }))
}

fn merge_both_ranks(sim: &mut Simulator, actor: PlayerId, kind: UnitKind, row: i32) {
    let first = unit(&mut sim.game, actor, kind, 1, row);
    let second = unit(&mut sim.game, actor, kind, 2, row);
    sim.game.active_player = actor;
    sim.execute(actor, merge_command(first, second)).unwrap();
    assert_eq!(tactics::formation(&sim.game, first), 2);
    let third = unit(&mut sim.game, actor, kind, 2, row);
    sim.game.units.get_mut(first).unwrap().movement = MovementPoints::from_whole(2);
    let (selected, consumed) = if kind == UnitKind::Galley {
        (third, first)
    } else {
        (first, third)
    };
    sim.execute(actor, merge_command(selected, consumed))
        .unwrap();
    assert!(sim.game.units.get(consumed).is_none());
    assert_eq!(tactics::formation(&sim.game, selected), 3);
}

fn moments(game: &Game, actor: PlayerId) -> Vec<(HistoricMoment, i32)> {
    game.systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            Event::HistoricMoment {
                player,
                moment,
                points,
            } if *player == actor => Some((moment.clone(), *points)),
            _ => None,
        })
        .collect()
}

fn formation_moments(game: &Game, actor: PlayerId) -> Vec<(FormationKind, i32)> {
    moments(game, actor)
        .into_iter()
        .filter_map(|(moment, points)| match moment {
            HistoricMoment::FirstFormation { formation } => Some((formation, points)),
            _ => None,
        })
        .collect()
}

#[test]
fn formation_windows_use_the_start_era_and_leave_ineligible_keys_unclaimed() {
    use FormationKind::*;

    for (start, wanted) in [
        (StartEra::Modern, &[Corps, Army, Fleet, Armada][..]),
        (StartEra::Atomic, &[Army, Fleet, Armada][..]),
        (StartEra::Information, &[Fleet, Armada][..]),
    ] {
        let mut sim = fixture();
        sim.game.world.start_era = start;
        sim.game.world.era = Era::Future;
        merge_both_ranks(&mut sim, A, UnitKind::Warrior, 2);
        merge_both_ranks(&mut sim, A, UnitKind::Galley, 3);
        assert_eq!(
            formation_moments(&sim.game, A),
            wanted.iter().map(|&kind| (kind, 2)).collect::<Vec<_>>()
        );
        assert_eq!(
            sim.game.systems.environment.world_firsts.len(),
            wanted.len()
        );
        assert_eq!(
            sim.game.systems.environment.historic_moments[&A].len(),
            wanted.len()
        );
    }
}

#[test]
fn raw_rank_grants_and_ineligible_players_leave_firsts_available() {
    let mut sim = fixture();
    let id = unit(&mut sim.game, A, UnitKind::Warrior, 1, 1);
    tactics::grant_formation(
        &sim.rules,
        &mut sim.game,
        id,
        tactics::Formation::CorpsOrFleet,
    )
    .unwrap();
    let corps = HistoricMoment::FirstFormation {
        formation: FormationKind::Corps,
    };
    sim.game.players.get_mut(B).unwrap().kind = PlayerKind::CityState;
    environment::historic_moment(&mut sim.game, B, corps.clone());
    let player = sim.game.players.get_mut(B).unwrap();
    player.kind = PlayerKind::Major;
    player.alive = false;
    environment::historic_moment(&mut sim.game, B, corps);
    assert!(sim.game.systems.environment.world_firsts.is_empty());
    assert!(formation_moments(&sim.game, A).is_empty());
    assert!(formation_moments(&sim.game, B).is_empty());

    merge_both_ranks(&mut sim, A, UnitKind::Warrior, 2);
    assert_eq!(
        formation_moments(&sim.game, A),
        [(FormationKind::Corps, 2), (FormationKind::Army, 2)]
    );
}
