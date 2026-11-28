//! Public-reference, approximate Seastead behavior; no original-engine comparison.
use c6_sim::{
    MovementPoints, Simulator, canals, city_economy, culture,
    engine::Command,
    ids::*,
    model::*,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
    yields::Yields,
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
    *sim.game.board.get_mut(plot).unwrap() = Plot {
        river,
        owner: Some(actor),
        terrain: Terrain::Coast,
        ..Default::default()
    };
    for neighbor in sim.game.board.neighbors(plot) {
        let tile = sim.game.board.get_mut(neighbor).unwrap();
        tile.improvement = None;
        tile.feature = None;
        tile.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
    }
    // Rebuild the founding value for the coastline added by this fixture.
    sim.game.cities.get_mut(city).unwrap().naval_access = None;
    let access = canals::naval_access(&sim.rules, &sim.game, center);
    sim.game.cities.get_mut(city).unwrap().naval_access = Some(access);
    let builder = sim.game.units.insert(Unit {
        owner: actor,
        kind: "builder".into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 3,
        ..Default::default()
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.units.push(builder);
    player.technologies.insert("seasteads".into());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, city, builder, plot)
}
fn command(builder: UnitId, plot: PlotId) -> Command {
    Command::ImproveTile {
        builder,
        plot,
        improvement: "seastead".into(),
    }
}
fn install(game: &mut Game, plot: PlotId, kind: &str) {
    game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: kind.into(),
        pillaged: false,
    });
}
fn reject(sim: &mut Simulator, actor: PlayerId, c: Command) {
    let before = serde_json::to_string(&sim.game).unwrap();
    assert!(sim.validate(actor, &c).is_err());
    assert!(sim.execute(actor, c).is_err());
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);
}
#[test]
fn last_charge_removes_builder_and_ocean_is_supported() {
    let (mut sim, actor, _, builder, plot) = fixture();
    sim.game.units.get_mut(builder).unwrap().charges = 1;
    sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Ocean;
    sim.execute(actor, command(builder, plot)).unwrap();
    assert!(sim.game.units.get(builder).is_none());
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
fn spacing_includes_foreign_pillaged_improvements_without_exposing_their_records() {
    let (mut sim, actor, _, builder, plot) = fixture();
    let neighbor = sim.game.board.neighbors(plot)[0];
    install(&mut sim.game, neighbor, "seastead");
    let t = sim.game.board.get_mut(neighbor).unwrap();
    t.owner = Some(PlayerId(1));
    t.improvement.as_mut().unwrap().pillaged = true;
    reject(&mut sim, actor, command(builder, plot));
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&neighbor);
    let view = sim.player_view().unwrap();
    let build = command(builder, plot);
    assert!(!view.is_visible(neighbor));
    assert!(
        view.known_plot(neighbor)
            .is_none_or(|remembered| remembered.improvement.is_none())
    );
    assert!(!view.allows(&build).unwrap());
    assert!(!view.action_space().unwrap().contains(&build));
}
#[test]
fn live_effects_count_multiple_foreign_boats_and_reefs_without_flight_or_working() {
    let (mut sim, actor, city, _, plot) = fixture();
    install(&mut sim.game, plot, "seastead");
    let neighbors = sim.game.board.neighbors(plot);
    for &n in &neighbors[0..2] {
        install(&mut sim.game, n, "fishing_boats");
        sim.game.board.get_mut(n).unwrap().owner = Some(PlayerId(1));
    }
    for &n in &neighbors[1..3] {
        sim.game.board.get_mut(n).unwrap().feature = Some(Feature::Reef);
    }
    let (y, t) = query::improvement_adjacency::effects(&sim.rules, &sim.game, plot);
    assert_eq!(y.production, 200);
    assert_eq!(y.culture, 200);
    assert_eq!(t, 200);
    assert_eq!(
        query::tile_yields(&sim.rules, &sim.game, plot).production,
        200
    );
    assert_eq!(query::tile_yields(&sim.rules, &sim.game, plot).culture, 200);
    assert_eq!(
        culture::tourism_sources_in_city(&sim.rules, &sim.game, actor, city).secular,
        200
    );
    assert_eq!(
        culture::tourism_sources(&sim.rules, &sim.game, actor).secular,
        200
    );
    assert_eq!(
        query::improvement_adjacency::effects(&sim.rules, &sim.game, neighbors[0])
            .0
            .production,
        100
    );
    let recipient = PlayerId(1);
    sim.game.board.get_mut(plot).unwrap().owner = Some(recipient);
    assert_eq!(
        culture::tourism_sources(&sim.rules, &sim.game, actor).secular,
        0
    );
    assert_eq!(
        culture::tourism_sources(&sim.rules, &sim.game, recipient).secular,
        0
    );
    sim.game.board.get_mut(plot).unwrap().owner = Some(actor);
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, recipient).unwrap();
    assert_eq!(
        culture::tourism_sources(&sim.rules, &sim.game, recipient).secular,
        200
    );
}
#[test]
fn pillage_removal_and_feature_changes_update_both_endpoints() {
    let (mut sim, actor, city, builder, plot) = fixture();
    install(&mut sim.game, plot, "seastead");
    let boat = sim.game.board.neighbors(plot)[0];
    install(&mut sim.game, boat, "fishing_boats");
    sim.game.board.get_mut(boat).unwrap().feature = Some(Feature::Reef);
    sim.game
        .board
        .get_mut(boat)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(
        query::improvement_adjacency::effects(&sim.rules, &sim.game, plot)
            .0
            .production,
        0
    );
    assert_eq!(
        culture::tourism_sources(&sim.rules, &sim.game, actor).secular,
        100
    );
    sim.game.board.get_mut(boat).unwrap().feature = None;
    assert_eq!(
        culture::tourism_sources(&sim.rules, &sim.game, actor).secular,
        0
    );
    sim.game
        .board
        .get_mut(boat)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = false;
    let before = city_economy::housing_hundredths(&sim.rules, &sim.game, city);
    sim.game
        .board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(
        query::improvement_adjacency::effects(&sim.rules, &sim.game, plot),
        (Yields::ZERO, 0)
    );
    assert_eq!(
        query::improvement_adjacency::effects(&sim.rules, &sim.game, boat)
            .0
            .production,
        0
    );
    assert_eq!(
        city_economy::housing_hundredths(&sim.rules, &sim.game, city),
        before - 200
    );
    sim.execute(actor, Command::RepairTile { builder }).unwrap();
    assert_eq!(
        query::improvement_adjacency::effects(&sim.rules, &sim.game, boat)
            .0
            .production,
        100
    );
    sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::from_whole(2);
    sim.execute(actor, Command::RemoveImprovement { builder })
        .unwrap();
    assert_eq!(
        query::improvement_adjacency::effects(&sim.rules, &sim.game, boat)
            .0
            .production,
        0
    );
}

#[test]
fn hidden_spacing_reports_only_bounded_constructibility_permission() {
    let (mut sim, actor, _, builder, plot) = fixture();
    let neighbor = sim.game.board.neighbors(plot)[0];
    let mut hidden = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
    install(&mut hidden.game, neighbor, "seastead");
    for world in [&mut sim.game, &mut hidden.game] {
        let player = world.players.get_mut(actor).unwrap();
        player.visible.remove(&neighbor);
        player.discovered.remove(&neighbor);
        player.known_plots.remove(&neighbor);
    }
    let a = sim.player_view().unwrap();
    let b = hidden.player_view().unwrap();
    let build = command(builder, plot);
    assert!(a.allows(&build).unwrap());
    assert!(!b.allows(&build).unwrap());
    assert!(a.action_space().unwrap().contains(&build));
    assert!(!b.action_space().unwrap().contains(&build));
    assert!(a.known_plot(neighbor).is_none());
    assert!(b.known_plot(neighbor).is_none());
}
