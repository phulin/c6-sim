//! Public-documentation-based approximate charged worker operations.
use c6_sim::model::UnitKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    MovementPoints, Simulator,
    engine::Command,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Feature, Terrain, Unit},
    rules::Ruleset,
    setup::{GameConfig, new_game},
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

fn command(unit: UnitId, plot: PlotId) -> Command {
    Command::ImproveTile {
        builder: unit,
        plot,
        improvement: ImprovementKind::LumberMill,
    }
}

fn prerequisites(sim: &mut Simulator, actor: PlayerId, construction: bool, mercantilism: bool) {
    let player = sim.game.players.get_mut(actor).unwrap();
    if construction {
        player.technologies.insert(TechnologyId::Construction);
    }
    if mercantilism {
        player.civics.insert(CivicId::Mercantilism);
    }
    configuration_fixture::repair(sim, actor);
}

fn choice(sim: &mut Simulator, actor: PlayerId, cmd: Command, allowed: bool) {
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&cmd),
        allowed
    );
    assert_eq!(sim.validate(actor, &cmd).is_ok(), allowed);
    let before = sim.snapshot_json().unwrap();
    assert_eq!(sim.execute(actor, cmd).is_ok(), allowed);
    if !allowed {
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }
}

#[test]
fn final_charge_removes_builder_but_keeps_rainforest_and_mill() {
    let (mut sim, actor, _, unit, plot) = fixture(UnitKind::Builder);
    prerequisites(&mut sim, actor, true, true);
    sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Rainforest);
    sim.game.units.get_mut(unit).unwrap().charges = 1;
    choice(&mut sim, actor, command(unit, plot), true);
    assert!(!sim.game.units.contains(unit));
    assert!(!sim.game.players.get(actor).unwrap().units.contains(&unit));
    let tile = sim.game.board.get(plot).unwrap();
    assert_eq!(tile.feature, Some(Feature::Rainforest));
    assert_eq!(
        tile.improvement.as_ref().unwrap().kind,
        ImprovementKind::LumberMill
    );
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn rainforest_permission_does_not_override_ruleset_resource_or_feature_restrictions() {
    for forbid_feature in [false, true] {
        let (mut sim, actor, _, unit, plot) = fixture(UnitKind::Builder);
        prerequisites(&mut sim, actor, true, true);
        sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Rainforest);
        let def = Arc::make_mut(&mut sim.rules)
            .improvements
            .get_mut(ImprovementKind::LumberMill)
            .unwrap();
        if forbid_feature {
            def.forbidden_features.push(Feature::Rainforest);
        } else {
            def.valid_resources = vec![ResourceKind::Deer];
            sim.game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Bananas);
        }
        choice(&mut sim, actor, command(unit, plot), false);
    }
}
