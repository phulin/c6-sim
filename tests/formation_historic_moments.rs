use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;

use std::sync::Arc;

use c6_sim::{
    MovementPoints,
    engine::{self, Command, Currency, Simulator},
    environment::{self, Event, FormationKind, HistoricMoment},
    hex::{Board, Hex},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{
        City, District, Era, Game, PlayerKind, Plot, Production, Terrain, Unit, UnitFormation,
        UnitOrder,
    },
    production, query,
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
        player.civilization = "rome".into();
        player.leader = "trajan".into();
        player
            .civics
            .extend(["nationalism".into(), "mobilization".into()]);
        player.technologies.insert("sailing".into());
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

fn unit(game: &mut Game, owner: PlayerId, kind: &str, q: i32, r: i32) -> UnitId {
    let plot = plot(game, q, r);
    if kind == "galley" {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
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

fn merge_both_ranks(sim: &mut Simulator, actor: PlayerId, kind: &str, row: i32) {
    let first = unit(&mut sim.game, actor, kind, 1, row);
    let second = unit(&mut sim.game, actor, kind, 2, row);
    sim.game.active_player = actor;
    sim.execute(actor, merge_command(first, second)).unwrap();
    assert_eq!(tactics::formation(&sim.game, first), 2);
    let third = unit(&mut sim.game, actor, kind, 2, row);
    sim.game.units.get_mut(first).unwrap().movement = MovementPoints::from_whole(2);
    let (selected, consumed) = if kind == "galley" {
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

fn expected(points: i32) -> [(FormationKind, i32); 4] {
    [
        FormationKind::Corps,
        FormationKind::Army,
        FormationKind::Fleet,
        FormationKind::Armada,
    ]
    .map(|formation| (formation, points))
}

#[test]
fn legal_field_merges_track_each_rank_and_domain_across_a_round_trip() {
    let mut sim = fixture();
    let initial_score = sim.game.players.get(A).unwrap().era_score;
    let first = unit(&mut sim.game, A, "warrior", 1, 1);
    let second = unit(&mut sim.game, A, "warrior", 2, 1);
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .civics
        .remove("nationalism");
    assert!(sim.execute(A, merge_command(first, second)).is_err());
    assert!(formation_moments(&sim.game, A).is_empty());
    assert!(sim.game.systems.environment.world_firsts.is_empty());
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .civics
        .insert("nationalism".into());

    merge_both_ranks(&mut sim, A, "warrior", 2);
    merge_both_ranks(&mut sim, A, "galley", 3);
    assert_eq!(formation_moments(&sim.game, A), expected(2));

    let json = serde_json::to_string(&sim.game).unwrap();
    sim.game = serde_json::from_str(&json).unwrap();
    merge_both_ranks(&mut sim, A, "warrior", 4);
    merge_both_ranks(&mut sim, A, "galley", 5);
    assert_eq!(formation_moments(&sim.game, A), expected(2));
    assert_eq!(
        sim.game.players.get(A).unwrap().era_score,
        initial_score + 8
    );

    merge_both_ranks(&mut sim, B, "warrior", 6);
    merge_both_ranks(&mut sim, B, "galley", 7);
    assert_eq!(formation_moments(&sim.game, B), expected(1));
}

fn training_city(game: &mut Game) -> CityId {
    let center = plot(game, 8, 4);
    let city = game.cities.insert(City {
        owner: A,
        founder: A,
        plot: center,
        population: 6,
        hp: 200,
        loyalty: 100,
        ..Default::default()
    });
    let p = game.players.get_mut(A).unwrap();
    p.cities.push(city);
    p.capital = Some(city);
    game.board.get_mut(center).unwrap().city = Some(city);
    for (q, kind, buildings) in [
        (8, DistrictKind::CityCenter, &[][..]),
        (
            9,
            DistrictKind::Encampment,
            &["barracks", "armory", "military_academy"][..],
        ),
        (
            7,
            DistrictKind::Harbor,
            &["lighthouse", "shipyard", "seaport"][..],
        ),
    ] {
        let plot = plot(game, q, 4);
        let district = game.districts.insert(District {
            city,
            kind: kind.into(),
            plot,
            buildings: buildings.iter().map(|key| (*key).into()).collect(),
            ..Default::default()
        });
        let c = game.cities.get_mut(city).unwrap();
        c.districts.push(district);
        c.territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(A);
        tile.district = Some(district);
        if kind == DistrictKind::Harbor {
            tile.terrain = Terrain::Coast;
        }
    }
    city
}

#[test]
fn formation_purchase_and_training_share_firsts_with_field_merges() {
    use FormationKind::*;

    let mut sim = fixture();
    let city = training_city(&mut sim.game);
    let army = Production::Unit(UnitOrder::new("warrior", UnitFormation::ArmyOrArmada));
    sim.execute(
        A,
        Command::Purchase {
            city,
            item: army,
            currency: Currency::Gold,
        },
    )
    .unwrap();
    assert_eq!(formation_moments(&sim.game, A), [(Army, 2)]);

    let fleet = Production::Unit(UnitOrder::new("galley", UnitFormation::CorpsOrFleet));
    sim.execute(
        A,
        Command::SetProduction {
            city,
            production: fleet.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &fleet).unwrap();
    assert_eq!(formation_moments(&sim.game, A), [(Army, 2)]);
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
    while let Some(event) = sim.game.flow.pending_events.pop_front() {
        environment::on_event(&sim.rules, &mut sim.game, &event);
    }
    assert_eq!(
        moments(&sim.game, A),
        [
            (HistoricMoment::FirstFormation { formation: Army }, 2),
            (
                HistoricMoment::FirstUnit {
                    class: "sea".into()
                },
                3
            ),
            (HistoricMoment::FirstFormation { formation: Fleet }, 2),
        ]
    );

    merge_both_ranks(&mut sim, A, "warrior", 2);
    merge_both_ranks(&mut sim, A, "galley", 3);
    assert_eq!(
        formation_moments(&sim.game, A),
        [(Army, 2), (Fleet, 2), (Corps, 2), (Armada, 2)]
    );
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
        merge_both_ranks(&mut sim, A, "warrior", 2);
        merge_both_ranks(&mut sim, A, "galley", 3);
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
    let id = unit(&mut sim.game, A, "warrior", 1, 1);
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

    merge_both_ranks(&mut sim, A, "warrior", 2);
    assert_eq!(
        formation_moments(&sim.game, A),
        [(FormationKind::Corps, 2), (FormationKind::Army, 2)]
    );
}
