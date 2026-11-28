#![allow(dead_code)]
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::{
    engine::Simulator,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::{collections::BTreeSet, sync::Arc};
pub fn fixture() -> (Simulator, CityId, CityId, DistrictId, DistrictId) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 16,
            height: 12,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.geography.unit_gifts.clear();
    game.systems.geography.fjord_visits.clear();
    game.board.cliff_edges.clear();
    game.board.clear_rivers();
    for t in &mut game.board.plots {
        *t = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    let all: BTreeSet<_> = (0..game.board.plots.len())
        .map(|n| PlotId(n as u32))
        .collect();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.visible = all.clone().into();
        p.discovered = all.clone();
        p.known_cliff_edges.clear();
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
        p.leader = Some(LeaderKind::Trajan);
    }
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    let own = city(&mut game, 0, PlotId(0));
    let enemy = city(&mut game, 1, PlotId(39));
    let spare = city(&mut game, 1, PlotId(150));
    for id in [own, enemy, spare] {
        game.cities.get_mut(id).unwrap().naval_access = Some(false);
    }
    let d1 = district(
        &rules,
        &mut game,
        enemy,
        DistrictKind::Encampment,
        PlotId(38),
        true,
    );
    let d2 = district(
        &rules,
        &mut game,
        enemy,
        DistrictKind::Encampment,
        PlotId(55),
        true,
    );
    for (_, p) in game.players.iter_mut() {
        p.known_plots = game
            .board
            .plots
            .iter()
            .enumerate()
            .map(|(n, t)| (PlotId(n as u32), t.clone()))
            .collect();
    }
    (
        Simulator {
            rules: Arc::new(rules),
            game,
        },
        own,
        enemy,
        d1,
        d2,
    )
}
pub fn city(game: &mut Game, owner: u32, plot: PlotId) -> CityId {
    let id = game.cities.insert(City {
        owner: PlayerId(owner),
        founder: PlayerId(owner),
        plot,
        hp: 200,
        population: 4,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    let center = game.districts.insert(District {
        city: id,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    game.cities.get_mut(id).unwrap().districts.push(center);
    game.players
        .get_mut(PlayerId(owner))
        .unwrap()
        .cities
        .push(id);
    let t = game.board.get_mut(plot).unwrap();
    t.city = Some(id);
    t.district = Some(center);
    t.owner = Some(PlayerId(owner));
    id
}
pub fn center(game: &Game, city: CityId) -> DistrictId {
    game.cities
        .get(city)
        .unwrap()
        .districts
        .iter()
        .copied()
        .find(|id| game.districts.get(*id).unwrap().kind == DistrictKind::CityCenter)
        .unwrap()
}
pub fn walls(game: &mut Game, city: CityId, tier: usize) {
    let d = game.districts.get_mut(center(game, city)).unwrap();
    for k in [
        BuildingKind::AncientWalls,
        BuildingKind::MedievalWalls,
        BuildingKind::RenaissanceWalls,
        BuildingKind::Tsikhe,
    ] {
        d.buildings.remove(k);
    }
    for k in [
        BuildingKind::AncientWalls,
        BuildingKind::MedievalWalls,
        BuildingKind::RenaissanceWalls,
    ]
    .into_iter()
    .take(tier.min(3))
    {
        d.buildings.install(k.into());
    }
    if tier == 4 {
        d.buildings.remove(BuildingKind::RenaissanceWalls);
        d.buildings.install(BuildingKind::Tsikhe);
    }
}
pub fn district(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
    complete: bool,
) -> DistrictId {
    let id = game.districts.insert(District {
        city,
        kind,
        plot,
        construction: if complete {
            c6_sim::production::ConstructionStatus::Complete
        } else {
            c6_sim::production::ConstructionStatus::Placed
        },
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    game.cities.get_mut(city).unwrap().territory.insert(plot);
    let owner = game.cities.get(city).unwrap().owner;
    let t = game.board.get_mut(plot).unwrap();
    t.district = Some(id);
    t.owner = Some(owner);
    c6_sim::fortifications::initialize_district(rules, game, id);
    id
}
pub fn unit(sim: &mut Simulator, owner: u32, kind: &str, plot: PlotId) -> UnitId {
    let d = &sim.rules.units[kind];
    let id = sim.game.units.insert(Unit {
        owner: PlayerId(owner),
        kind: kind.into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(d.movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(PlayerId(owner))
        .unwrap()
        .units
        .push(id);
    id
}
pub fn attack(
    attacker: UnitId,
    target: c6_sim::engine::AttackTarget,
    mode: c6_sim::engine::AttackMode,
) -> c6_sim::engine::Command {
    c6_sim::engine::Command::Attack {
        attacker,
        target,
        mode,
    }
}
pub fn repair(city: CityId) -> c6_sim::engine::Command {
    c6_sim::engine::Command::SetProduction {
        city,
        production: Production::Project(ProjectKind::RepairOuterDefenses),
    }
}
pub fn activate(sim: &mut Simulator, actor: PlayerId) {
    sim.game.active_player = actor;
    sim.game.phase = Phase::Decisions;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
}
