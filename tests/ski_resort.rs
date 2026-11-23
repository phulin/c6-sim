#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    Command, MovementPoints, Simulator, city_economy, culture,
    ids::*,
    model::*,
    query,
    rules::{Ruleset, WorkTarget},
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture() -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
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
    let target = sim.game.board.neighbors(center)[0];
    let tile = sim.game.board.get_mut(target).unwrap();
    tile.terrain = Terrain::Mountain;
    tile.owner = Some(actor);
    vegetation_fixture::clear_feature(tile);
    tile.resource = None;
    tile.hills = false;
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(target);
    let builder = sim.game.units.insert(Unit {
        kind: "builder".into(),
        owner: actor,
        plot: center,
        hp: 100,
        charges: 3,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(builder);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("professional_sports".into());
    configuration_fixture::repair(&mut sim, actor);
    reveal(&mut sim);
    (sim, actor, city, builder, target)
}
fn reveal(sim: &mut Simulator) {
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let plots: Vec<_> = sim
        .game
        .board
        .ids()
        .map(|p| (p, sim.game.board.get(p).unwrap().clone()))
        .collect();
    let player = sim.game.players.get_mut(sim.game.active_player).unwrap();
    player.visible.extend(plots.iter().map(|(p, _)| *p));
    player.known_plots.extend(plots);
}
fn command(builder: UnitId, plot: PlotId) -> Command {
    Command::ImproveTile {
        builder,
        plot,
        improvement: "ski_resort".into(),
    }
}
fn reject_unchanged(sim: &mut Simulator, actor: PlayerId, builder: UnitId, target: PlotId) {
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, command(builder, target)).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}
#[test]
fn city_adjacent_builder_constructs_effects_and_snapshot_without_rng() {
    let (mut sim, actor, city, builder, target) = fixture();
    let rng = serde_json::to_string(&sim.game.rng).unwrap();
    let tourism = culture::tourism(&sim.rules, &sim.game, actor);
    let amenities = query::amenities(&sim.rules, &sim.game, city);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command(builder, target))
    );
    sim.execute(actor, command(builder, target)).unwrap();
    assert_eq!(sim.game.units.get(builder).unwrap().charges, 2);
    assert!(sim.game.units.get(builder).unwrap().movement.is_empty());
    assert_eq!(
        sim.game
            .board
            .get(target)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .kind,
        "ski_resort"
    );
    assert_eq!(query::amenities(&sim.rules, &sim.game, city), amenities + 1);
    assert_eq!(
        culture::tourism(&sim.rules, &sim.game, actor),
        tourism + 400
    );
    assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
    let snapshot = sim.snapshot_json().unwrap();
    assert_eq!(
        Simulator::from_snapshot_json(sim.rules.clone(), &snapshot)
            .unwrap()
            .snapshot_json()
            .unwrap(),
        snapshot
    );
}

#[test]
fn third_ring_ski_resort_generates_tourism_and_fourth_ring_still_provides_amenity() {
    let (mut sim, actor, city, builder, _) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let hex = sim.game.board.hex(center).unwrap();
    let amenities = query::amenities(&sim.rules, &sim.game, city);
    let tourism = culture::tourism_sources(&sim.rules, &sim.game, actor).secular;
    let city_tourism = culture::tourism_sources_in_city(&sim.rules, &sim.game, actor, city).secular;
    for (offset, built) in [(3, 1), (-4, 2)] {
        let plot = sim
            .game
            .board
            .id_at(c6_sim::hex::Hex {
                q: hex.q + offset,
                r: hex.r,
            })
            .unwrap();
        assert_eq!(
            sim.game.board.distance(center, plot),
            Some(offset.unsigned_abs())
        );
        *sim.game.board.get_mut(plot).unwrap() = Plot {
            terrain: Terrain::Mountain,
            owner: Some(actor),
            ..Plot::default()
        };
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(plot);
        let unit = sim.game.units.get_mut(builder).unwrap();
        unit.plot = sim.game.board.neighbors(plot)[0];
        unit.movement = MovementPoints::from_whole(2);
        reveal(&mut sim);
        sim.execute(actor, command(builder, plot)).unwrap();

        assert_eq!(
            query::amenities(&sim.rules, &sim.game, city),
            amenities + built
        );
        assert_eq!(
            culture::tourism_sources(&sim.rules, &sim.game, actor).secular,
            tourism + 400
        );
        assert_eq!(
            culture::tourism_sources_in_city(&sim.rules, &sim.game, actor, city).secular,
            city_tourism + 400
        );
        assert!(!query::workable_plots_with_rules(&sim.rules, &sim.game, city).contains(&plot));
    }
}

#[test]
fn one_remaining_charge_and_fractional_movement_are_enough() {
    let (mut sim, actor, _, builder, target) = fixture();
    let unit = sim.game.units.get_mut(builder).unwrap();
    unit.charges = 1;
    unit.movement = MovementPoints::from_quarters(1);
    sim.execute(actor, command(builder, target)).unwrap();
    assert!(!sim.game.units.contains(builder));
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .units
            .contains(&builder)
    );
}
#[test]
fn prerequisites_and_terrain_reject_atomically() {
    let (mut sim, actor, _, builder, target) = fixture();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .remove("professional_sports");
    reject_unchanged(&mut sim, actor, builder, target);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("professional_sports".into());
    sim.game.units.get_mut(builder).unwrap().charges = 0;
    reject_unchanged(&mut sim, actor, builder, target);
    sim.game.units.get_mut(builder).unwrap().charges = 3;
    sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::ZERO;
    reject_unchanged(&mut sim, actor, builder, target);
    sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::from_whole(2);
    sim.game.board.get_mut(target).unwrap().terrain = Terrain::Grassland;
    reveal(&mut sim);
    reject_unchanged(&mut sim, actor, builder, target);
}
#[test]
fn current_site_permission_checks_hidden_spacing_without_refreshing_map_memory() {
    let (mut sim, actor, _, builder, target) = fixture();
    let neighbor = sim
        .game
        .board
        .neighbors(target)
        .into_iter()
        .find(|p| *p != sim.game.units.get(builder).unwrap().plot)
        .unwrap();
    sim.game.board.get_mut(neighbor).unwrap().improvement = Some(Improvement {
        kind: "ski_resort".into(),
        pillaged: true,
    });
    reveal(&mut sim);
    reject_unchanged(&mut sim, actor, builder, target);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&neighbor);
    reject_unchanged(&mut sim, actor, builder, target);
    let remembered = sim.game.players.get(actor).unwrap().known_plots[&neighbor].clone();
    sim.game.board.get_mut(neighbor).unwrap().improvement = None;
    // The reachable site's constructibility permission is current, while map memory stays stale.
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command(builder, target))
    );
    assert_eq!(
        serde_json::to_string(&sim.game.players.get(actor).unwrap().known_plots[&neighbor])
            .unwrap(),
        serde_json::to_string(&remembered).unwrap()
    );
    sim.execute(actor, command(builder, target)).unwrap();
}
#[test]
fn inca_cannot_work_resort_but_modified_definition_is_authoritative() {
    let (mut sim, actor, city, builder, target) = fixture();
    sim.game.players.get_mut(actor).unwrap().civilization = "inca".into();
    assert!(query::workable_plots_with_rules(&sim.rules, &sim.game, city).contains(&target));
    city_economy::apply(
        &sim.rules,
        &mut sim.game,
        actor,
        city_economy::Command::LockTile {
            city,
            plot: target,
            locked: true,
        },
    );
    // Inca can also construct directly while standing on a mountain.
    sim.game.units.get_mut(builder).unwrap().plot = target;
    sim.execute(actor, command(builder, target)).unwrap();
    assert!(!query::workable_plots_with_rules(&sim.rules, &sim.game, city).contains(&target));
    assert!(!query::workable_plots(&sim.game, city).contains(&target));
    city_economy::validate_state(&sim.rules, &sim.game).unwrap();
    assert!(
        city_economy::validate(
            &sim.rules,
            &sim.game,
            actor,
            &city_economy::Command::LockTile {
                city,
                plot: target,
                locked: true
            }
        )
        .is_err()
    );
    Arc::make_mut(&mut sim.rules)
        .improvements
        .get_mut("ski_resort")
        .unwrap()
        .workable = true;
    assert!(query::workable_plots_with_rules(&sim.rules, &sim.game, city).contains(&target));
    assert!(
        city_economy::validate(
            &sim.rules,
            &sim.game,
            actor,
            &city_economy::Command::LockTile {
                city,
                plot: target,
                locked: true
            }
        )
        .is_ok()
    );
}
#[test]
fn custom_target_and_spacing_permissions_and_queries_are_pure() {
    let (mut sim, actor, _, builder, target) = fixture();
    let before = sim.snapshot_json().unwrap();
    let _ = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    let _ = query::workable_plots_with_rules(
        &sim.rules,
        &sim.game,
        sim.game.players.get(actor).unwrap().cities[0],
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);
    Arc::make_mut(&mut sim.rules)
        .improvements
        .get_mut("ski_resort")
        .unwrap()
        .work_target = WorkTarget::UnderUnit;
    reject_unchanged(&mut sim, actor, builder, target);
    let def = Arc::make_mut(&mut sim.rules)
        .improvements
        .get_mut("ski_resort")
        .unwrap();
    def.work_target = WorkTarget::AdjacentOrUnderUnit;
    def.disallow_adjacent_same_kind = false;
    let neighbor = sim.game.board.neighbors(target)[0];
    sim.game.board.get_mut(neighbor).unwrap().improvement = Some(Improvement {
        kind: "ski_resort".into(),
        pillaged: false,
    });
    reveal(&mut sim);
    sim.execute(actor, command(builder, target)).unwrap();
}

#[test]
fn natural_wonder_mountain_and_foreign_tile_are_rejected() {
    let (mut sim, actor, _, builder, target) = fixture();
    sim.game.systems.geography.wonders.insert(
        c6_sim::geography::WonderId(999),
        c6_sim::geography::WonderInstance {
            kind: c6_sim::geography::NaturalWonder::Matterhorn,
            tiles: [target].into(),
        },
    );
    reveal(&mut sim);
    reject_unchanged(&mut sim, actor, builder, target);
    sim.game
        .systems
        .geography
        .wonders
        .remove(&c6_sim::geography::WonderId(999));
    sim.game.board.get_mut(target).unwrap().owner = Some(PlayerId(1));
    reveal(&mut sim);
    reject_unchanged(&mut sim, actor, builder, target);
}

#[test]
fn permanence_uses_definition_and_mountains_prevent_pillage() {
    let (mut sim, actor, _, builder, target) = fixture();
    sim.execute(actor, command(builder, target)).unwrap();
    sim.game.units.get_mut(builder).unwrap().plot = target;
    sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::from_whole(2);
    reveal(&mut sim);
    let remove = Command::RemoveImprovement { builder };
    let before = sim.snapshot_json().unwrap();
    assert!(sim.validate(actor, &remove).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    Arc::make_mut(&mut sim.rules)
        .improvements
        .get_mut("ski_resort")
        .unwrap()
        .can_remove = true;
    assert!(sim.validate(actor, &remove).is_ok());
    Arc::make_mut(&mut sim.rules)
        .improvements
        .get_mut("ski_resort")
        .unwrap()
        .can_remove = false;
    let enemy = PlayerId(if actor.0 == 0 { 1 } else { 0 });
    sim.game.board.get_mut(target).unwrap().owner = Some(enemy);
    sim.game.diplomacy.relation_mut(actor, enemy).at_war = true;
    let warrior = sim.game.units.insert(Unit {
        owner: actor,
        kind: "warrior".into(),
        plot: target,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(warrior);
    reveal(&mut sim);
    let pillage = c6_sim::tactics::Command::Pillage {
        unit: warrior,
        target: c6_sim::tactics::PillageTarget::Improvement,
    };
    assert!(c6_sim::tactics::validate(&sim.rules, &sim.game, actor, &pillage).is_err());
    Arc::make_mut(&mut sim.rules)
        .improvements
        .get_mut("ski_resort")
        .unwrap()
        .can_pillage = true;
    assert!(c6_sim::tactics::validate(&sim.rules, &sim.game, actor, &pillage).is_err());
}

#[test]
fn ordinary_land_origin_can_construct_without_entering_mountain() {
    let (mut sim, actor, city, builder, target) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let origin = sim
        .game
        .board
        .neighbors(target)
        .into_iter()
        .find(|p| *p != center)
        .unwrap();
    *sim.game.board.get_mut(origin).unwrap() = Plot {
        terrain: Terrain::Grassland,
        owner: Some(actor),
        ..Default::default()
    };
    sim.game.units.get_mut(builder).unwrap().plot = origin;
    reveal(&mut sim);
    sim.execute(actor, command(builder, target)).unwrap();
    assert_eq!(sim.game.units.get(builder).unwrap().plot, origin);
}
