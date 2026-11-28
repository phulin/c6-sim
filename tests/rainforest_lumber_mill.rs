//! Public-documentation-based approximate charged worker operations.
use c6_sim::model::DistrictKind;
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
fn fixture(kind: &str) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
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
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, found).unwrap();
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
        kind: kind.into(),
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
        improvement: "lumber_mill".into(),
    }
}

fn prerequisites(sim: &mut Simulator, actor: PlayerId, construction: bool, mercantilism: bool) {
    let player = sim.game.players.get_mut(actor).unwrap();
    if construction {
        player.technologies.insert("construction".into());
    }
    if mercantilism {
        player.civics.insert("mercantilism".into());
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
fn prerequisites_and_feature_are_independent_and_shared_with_menu() {
    for feature in [
        None,
        Some(Feature::Woods),
        Some(Feature::Rainforest),
        Some(Feature::Marsh),
    ] {
        for construction in [false, true] {
            for mercantilism in [false, true] {
                let (mut sim, actor, _, unit, plot) = fixture("builder");
                sim.game.board.get_mut(plot).unwrap().feature = feature;
                prerequisites(&mut sim, actor, construction, mercantilism);
                let allowed = construction
                    && (feature == Some(Feature::Woods)
                        || (feature == Some(Feature::Rainforest) && mercantilism));
                choice(&mut sim, actor, command(unit, plot), allowed);
                if allowed {
                    assert_eq!(sim.game.board.get(plot).unwrap().feature, feature);
                }
            }
        }
    }
}

#[test]
fn placement_keeps_stock_resource_profile_and_rejects_other_conflicts() {
    // Stock lumber mills do not impose a resource whitelist. Preserve this
    // approximate profile rather than inventing resource-specific exclusions.
    for resource in [None, Some("bananas")] {
        let (mut sim, actor, _, unit, plot) = fixture("builder");
        prerequisites(&mut sim, actor, true, true);
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.feature = Some(Feature::Rainforest);
        tile.resource = resource.map(Into::into);
        choice(&mut sim, actor, command(unit, plot), true);
        assert_eq!(
            sim.game.board.get(plot).unwrap().resource.as_deref(),
            resource
        );
        sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(2);
        choice(&mut sim, actor, command(unit, plot), false);
    }
    for terrain in [Terrain::Coast, Terrain::Mountain] {
        let (mut sim, actor, _, unit, plot) = fixture("builder");
        prerequisites(&mut sim, actor, true, true);
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.feature = Some(Feature::Rainforest);
        tile.terrain = terrain;
        choice(&mut sim, actor, command(unit, plot), false);
    }
    let (mut sim, actor, _, unit, plot) = fixture("military_engineer");
    prerequisites(&mut sim, actor, true, true);
    sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Rainforest);
    choice(&mut sim, actor, command(unit, plot), false);
}

#[test]
fn retained_feature_yields_adjacency_appeal_charges_repair_and_snapshot() {
    let (mut sim, actor, city, unit, plot) = fixture("builder");
    prerequisites(&mut sim, actor, true, true);
    sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Rainforest);
    let before = c6_sim::query::tile_yields(&sim.rules, &sim.game, plot);
    let center = sim.game.cities.get(city).unwrap().plot;
    let adjacency =
        c6_sim::query::district_adjacency(&sim.rules, &sim.game, center, DistrictKind::Campus);
    let appeal = c6_sim::geography::appeal(&sim.rules, &sim.game, center);
    let charges = sim.game.units.get(unit).unwrap().charges;
    choice(&mut sim, actor, command(unit, plot), true);
    assert_eq!(sim.game.units.get(unit).unwrap().charges, charges - 1);
    assert!(sim.game.units.get(unit).unwrap().movement.is_empty());
    assert_eq!(
        sim.game.units.get(unit).unwrap().activity,
        c6_sim::model::UnitActivity::Active
    );
    let after = c6_sim::query::tile_yields(&sim.rules, &sim.game, plot);
    assert_eq!(after.food, before.food);
    assert_eq!(after.production, before.production + 200);
    assert_eq!(
        c6_sim::query::district_adjacency(&sim.rules, &sim.game, center, DistrictKind::Campus),
        adjacency
    );
    assert_eq!(
        c6_sim::geography::appeal(&sim.rules, &sim.game, center),
        appeal
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("steel".into());
    assert_eq!(
        c6_sim::query::tile_yields(&sim.rules, &sim.game, plot).production,
        before.production + 300
    );
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.improvement.as_mut().unwrap().pillaged = true;
    assert_eq!(
        c6_sim::query::tile_yields(&sim.rules, &sim.game, plot).production,
        before.production
    );
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(2);
    let mut restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    for instance in [&mut sim, &mut restored] {
        choice(instance, actor, Command::RepairTile { builder: unit }, true);
        assert_eq!(instance.game.units.get(unit).unwrap().charges, charges - 1);
        assert_eq!(
            instance.game.board.get(plot).unwrap().feature,
            Some(Feature::Rainforest)
        );
        assert_eq!(
            c6_sim::query::tile_yields(&instance.rules, &instance.game, plot).production,
            before.production + 300
        );
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
}

#[test]
fn final_charge_removes_builder_but_keeps_rainforest_and_mill() {
    let (mut sim, actor, _, unit, plot) = fixture("builder");
    prerequisites(&mut sim, actor, true, true);
    sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Rainforest);
    sim.game.units.get_mut(unit).unwrap().charges = 1;
    choice(&mut sim, actor, command(unit, plot), true);
    assert!(!sim.game.units.contains(unit));
    assert!(!sim.game.players.get(actor).unwrap().units.contains(&unit));
    let tile = sim.game.board.get(plot).unwrap();
    assert_eq!(tile.feature, Some(Feature::Rainforest));
    assert_eq!(tile.improvement.as_ref().unwrap().kind, "lumber_mill");
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn rainforest_permission_does_not_override_ruleset_resource_or_feature_restrictions() {
    for forbid_feature in [false, true] {
        let (mut sim, actor, _, unit, plot) = fixture("builder");
        prerequisites(&mut sim, actor, true, true);
        sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Rainforest);
        let def = Arc::make_mut(&mut sim.rules)
            .improvements
            .get_mut("lumber_mill")
            .unwrap();
        if forbid_feature {
            def.forbidden_features.push(Feature::Rainforest);
        } else {
            def.valid_resources = vec!["deer".into()];
            sim.game.board.get_mut(plot).unwrap().resource = Some("bananas".into());
        }
        choice(&mut sim, actor, command(unit, plot), false);
    }
}
