#[path = "support/vegetation.rs"]
mod vegetation_fixture;

use c6_sim::model::DistrictKind;
use c6_sim::{
    Command, MovementPoints, Simulator,
    city_economy::FoodBank,
    environment::{self, DisasterKind, Event},
    hex::Board,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{
        City, District, Feature, Game, Governor, Improvement, OriginalVegetation, Player,
        PlayerKind, Plot, Production, Terrain, Unit, VegetationKind,
    },
    rng::Rng,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
    yields::Yields,
};
use std::sync::Arc;

fn fresh_game(rules: &Ruleset) -> Game {
    let mut game = new_game(
        rules,
        GameConfig {
            width: 16,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    // Leave ordinary volcanoes dormant throughout the authored fire fixtures.
    for site in game.systems.environment.volcano_sites.iter_mut().flatten() {
        site.name_ordinal = None;
    }
    game
}

fn scenario(rules: &Ruleset, seed: u64) -> Game {
    let mut game = fresh_game(rules);
    game.board = Board::new(16, 16, false, Plot::default());
    game.systems.environment.hazards.clear();
    game.seed = seed;
    game.turn = 10;
    game
}

fn woods(game: &mut Game, plot: PlotId) {
    let tile = game.board.get_mut(plot).unwrap();
    tile.feature = Some(Feature::Woods);
    tile.original_vegetation = OriginalVegetation::Intact(VegetationKind::Woods);
}

fn feature(game: &Game, plot: PlotId) -> Option<Feature> {
    game.board.get(plot).unwrap().feature
}

fn ignite(rules: &Ruleset, game: &mut Game, plot: PlotId) {
    environment::resolve_disaster(rules, game, DisasterKind::ForestFire, plot, 3);
}

fn round(rules: &Ruleset, game: &mut Game) {
    game.turn += 1;
    // Keep the normal round hook and suppress unrelated random new disasters.
    game.world.turn_limit = 6_001;
    game.rng.gameplay = Rng::new(0);
    let mut expected = game.rng.clone();
    let before = expected.gameplay.below(60_000);
    assert!(before.is_some_and(|ticket| ticket > 1000));
    environment::on_round(rules, game);
    assert_eq!(game.rng, expected);
}

fn improvement(kind: &str) -> Improvement {
    Improvement {
        kind: kind.into(),
        pillaged: false,
    }
}

#[test]
fn a_fire_starts_locally_and_spreads_one_ring_per_round() {
    let rules = Ruleset::stock();
    let mut game = scenario(&rules, 0);
    let [origin, first, second, different, farm] = [85, 86, 87, 101, 84].map(PlotId);
    for plot in [origin, first, second] {
        woods(&mut game, plot);
    }
    assert!(game.board.set_river(origin, first, true));
    game.board.get_mut(origin).unwrap().improvement = Some(improvement("lumber_mill"));
    game.board.get_mut(different).unwrap().feature = Some(Feature::Rainforest);
    game.board.get_mut(farm).unwrap().improvement = Some(improvement("farm"));
    assert_eq!(
        environment::disaster_footprint(&game, DisasterKind::ForestFire, origin),
        [origin]
    );
    let rng = game.rng.clone();
    ignite(&rules, &mut game, origin);
    assert_eq!(game.rng, rng);
    assert!(
        matches!(game.systems.environment.events.last(), Some(Event::Disaster {
        kind: DisasterKind::ForestFire, epicenter, severity: 3, affected, ..
    }) if *epicenter == origin && affected == &[origin])
    );
    assert!(game.board.get(origin).unwrap().improvement.is_none());
    assert_eq!(feature(&game, origin), Some(Feature::BurningWoods));
    assert_eq!(feature(&game, first), Some(Feature::Woods));
    round(&rules, &mut game);
    assert_eq!(feature(&game, first), Some(Feature::BurningWoods));
    assert_eq!(feature(&game, second), Some(Feature::Woods));
    round(&rules, &mut game);
    assert_eq!(feature(&game, second), Some(Feature::BurningWoods));
    assert_eq!(game.systems.environment.hazards[&first].fire_until, 14);
    assert_eq!(game.systems.environment.hazards[&second].fire_until, 15);
    assert_eq!(feature(&game, different), Some(Feature::Rainforest));
    assert!(
        !game
            .board
            .get(farm)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .pillaged
    );
}

#[test]
fn owned_woods_fire_and_regrowth_report_each_actual_feature_transition() {
    let rules = Ruleset::stock();
    let mut game = scenario(&rules, 0);
    let origin = PlotId(85);
    let owner = game.active_player;
    let observer = game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        met: [owner].into(),
        ..Player::default()
    });
    woods(&mut game, origin);
    game.board.get_mut(origin).unwrap().owner = Some(owner);
    ignite(&rules, &mut game, origin);
    for _ in 0..6 {
        round(&rules, &mut game);
    }
    assert_eq!(feature(&game, origin), Some(Feature::Woods));
    let state = serde_json::to_value(&game.systems.environment).unwrap();
    assert_eq!(
        state["deforestation"]["observed"][observer.0.to_string()][owner.0.to_string()],
        serde_json::json!({"removals":3,"woods_placements":0})
    );
}

#[test]
fn fire_can_spread_on_its_third_turn() {
    let rules = Ruleset::stock();
    let mut game = scenario(&rules, 15);
    let [origin, neighbor] = [85, 86].map(PlotId);
    for plot in [origin, neighbor] {
        woods(&mut game, plot);
    }
    ignite(&rules, &mut game, origin);
    round(&rules, &mut game);
    assert_eq!(feature(&game, neighbor), Some(Feature::Woods));
    round(&rules, &mut game);
    assert_eq!(feature(&game, neighbor), Some(Feature::BurningWoods));
}

#[test]
fn liang_prevents_ignition_and_spread_in_her_citys_territory() {
    let rules = Ruleset::stock();
    let mut game = scenario(&rules, 0);
    let [origin, protected, center] = [85, 86, 87].map(PlotId);
    let owner = game.active_player;
    for plot in [origin, protected] {
        woods(&mut game, plot);
    }
    let city = game.cities.insert(City {
        owner,
        plot: center,
        territory: [center, protected].into(),
        population: 3,
        ..City::default()
    });
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(city);
    player.governors.push(Governor {
        kind: "liang".into(),
        city: Some(city),
        promotions: ["reinforced_materials".into()].into(),
        ..Governor::default()
    });
    game.board.get_mut(protected).unwrap().owner = Some(owner);
    ignite(&rules, &mut game, protected);
    assert!(game.systems.environment.events.is_empty());
    ignite(&rules, &mut game, origin);
    round(&rules, &mut game);
    assert_eq!(feature(&game, protected), Some(Feature::Woods));
    assert_eq!(game.cities.get(city).unwrap().population, 3);
}

#[test]
fn overlapping_spread_hits_an_unworked_plot_and_district_once() {
    let rules = Ruleset::stock();
    let mut game = scenario(&rules, 0);
    let [left, hit, right, center] = [85, 86, 87, 70].map(PlotId);
    let owner = game.active_player;
    let city = game.cities.insert(City {
        owner,
        plot: center,
        territory: [center, hit].into(),
        population: 3,
        hp: 200,
        food: FoodBank::from_hundredths(150),
        ..City::default()
    });
    let district = game.districts.insert(District {
        city,
        kind: DistrictKind::Campus,
        plot: hit,
        ..District::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(city);
    game.cities.get_mut(city).unwrap().districts.push(district);
    game.board.get_mut(center).unwrap().city = Some(city);
    for plot in [left, hit, right] {
        woods(&mut game, plot);
    }
    let tile = game.board.get_mut(hit).unwrap();
    tile.owner = Some(owner);
    tile.district = Some(district);
    assert!(game.cities.get(city).unwrap().worked_plots.is_empty());
    ignite(&rules, &mut game, left);
    ignite(&rules, &mut game, right);
    round(&rules, &mut game);
    let city_state = game.cities.get(city).unwrap();
    assert_eq!(
        (city_state.population, city_state.hp, city_state.food),
        (2, 200, FoodBank::from_hundredths(150))
    );
    assert!(game.districts.get(district).unwrap().pillaged);
    let spread = game
        .systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Disaster {
                kind: DisasterKind::ForestFire,
                epicenter,
                affected,
                ..
            } if affected.contains(&hit) => Some(*epicenter),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(spread, [left]);
    ignite(&rules, &mut game, hit);
    round(&rules, &mut game);
    assert_eq!(game.cities.get(city).unwrap().population, 2);
    assert_eq!(game.systems.environment.hazards[&hit].fire_until, 14);
}

fn unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: &str) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        plot,
        kind: kind.into(),
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 3,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

#[test]
fn unit_harm_waits_for_its_own_settlement() {
    let rules = Ruleset::stock();
    let mut game = scenario(&rules, 0);
    let origin = PlotId(85);
    let owner = game.active_player;
    let other = game.players.ids().find(|id| *id != owner).unwrap();
    woods(&mut game, origin);
    let soldier = unit(&mut game, owner, origin, "warrior");
    let fleeing = unit(&mut game, owner, origin, "scout");
    let civilian = unit(&mut game, other, origin, "builder");
    let hostile = unit(&mut game, other, origin, "warrior");
    ignite(&rules, &mut game, origin);
    assert_eq!(game.units.get(soldier).unwrap().hp, 100);
    game.units.get_mut(fleeing).unwrap().plot = PlotId(84);
    environment::on_player_turn(&rules, &mut game, owner);
    environment::on_player_turn(&rules, &mut game, owner);
    assert_eq!(game.units.get(soldier).unwrap().hp, 80);
    assert_eq!(game.units.get(fleeing).unwrap().hp, 100);
    assert_eq!(game.units.get(hostile).unwrap().hp, 100);
    assert!(game.units.contains(civilian));
    environment::on_player_turn(&rules, &mut game, other);
    assert_eq!(game.units.get(hostile).unwrap().hp, 80);
    assert!(!game.units.contains(civilian));
    assert!(!game.players.get(other).unwrap().units.contains(&civilian));
}

fn fresh_sim() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let game = fresh_game(&rules);
    Simulator::new(rules, game).unwrap()
}

fn founding(sim: &Simulator) -> (Command, PlotId) {
    let command = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    let Command::FoundCity { settler, .. } = command else {
        unreachable!()
    };
    let plot = sim.game.units.get(settler).unwrap().plot;
    (command, plot)
}

fn reload(sim: &Simulator) -> Simulator {
    let json = sim.snapshot_json().unwrap();
    let copy = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    assert_eq!(copy.snapshot_json().unwrap(), json);
    copy
}

fn assert_blocked(sim: &mut Simulator, actor: PlayerId, command: &Command) {
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(command)
    );
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, command.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn founding_resumes_after_regrowth_and_reload_preserves_both_transitions() {
    let mut sim = fresh_sim();
    let actor = sim.game.active_player;
    let (command, plot) = founding(&sim);
    woods(&mut sim.game, plot);
    let original = sim.game.board.get(plot).unwrap().original_vegetation;
    let seeded = Yields {
        food: 450,
        production: 480,
        ..Yields::ZERO
    };
    let hazard = sim
        .game
        .systems
        .environment
        .hazards
        .entry(plot)
        .or_default();
    hazard.fertility = seeded;
    hazard.desertifiable_fertility = Yields {
        food: 35,
        ..Yields::ZERO
    };
    ignite(&sim.rules, &mut sim.game, plot);
    assert_blocked(&mut sim, actor, &command);
    let mut copy = reload(&sim);
    for age in 1..=6 {
        round(&sim.rules, &mut sim.game);
        round(&copy.rules, &mut copy.game);
        assert_eq!(sim.snapshot_json().unwrap(), copy.snapshot_json().unwrap());
        let (expected_feature, expected_food, expected_production) = match age {
            1..=2 => (Feature::BurningWoods, 450, 480),
            3..=5 => (Feature::BurntWoods, 500, 480),
            _ => (Feature::Woods, 500, 500),
        };
        assert_eq!(feature(&sim.game, plot), Some(expected_feature));
        let hazard = &sim.game.systems.environment.hazards[&plot];
        assert_eq!(
            (hazard.fertility.food, hazard.fertility.production),
            (expected_food, expected_production)
        );
        assert_eq!(hazard.desertifiable_fertility.food, 35);
        assert_eq!(hazard.desertifiable_fertility.production, 0);
        assert_eq!(
            sim.game.board.get(plot).unwrap().original_vegetation,
            original
        );
        if age == 3 {
            assert_blocked(&mut sim, actor, &command);
            copy = reload(&sim);
        }
    }
    sim.execute(actor, command).unwrap();
    assert_eq!(
        sim.game.systems.environment.hazards[&plot]
            .fertility
            .production,
        500
    );
}

#[test]
fn reload_rejects_forest_fire_tiles_and_deadlines_that_disagree() {
    let mut sim = fresh_sim();
    let (_, plot) = founding(&sim);
    woods(&mut sim.game, plot);
    sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::BurningWoods);
    sim.game.systems.environment.hazards.remove(&plot);
    let orphan = sim.snapshot_json().unwrap();
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &orphan).is_err());

    let hazard = sim
        .game
        .systems
        .environment
        .hazards
        .entry(plot)
        .or_default();
    hazard.fire_until = sim.game.turn + 2;
    hazard.fire_regrowth_until = sim.game.turn + 3;
    let conflicting = sim.snapshot_json().unwrap();
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &conflicting).is_err());

    sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Woods);
    sim.game
        .systems
        .environment
        .hazards
        .get_mut(&plot)
        .unwrap()
        .fire_until = 0;
    let wrong_phase = sim.snapshot_json().unwrap();
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &wrong_phase).is_err());
}

fn worker_site(sim: &mut Simulator) -> (PlayerId, CityId, UnitId, PlotId) {
    let actor = sim.game.active_player;
    let (construct_city, center) = founding(sim);
    sim.execute(actor, construct_city).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let plot = sim
        .game
        .board
        .neighbors(center)
        .into_iter()
        .find(|&id| {
            let p = sim.game.board.get(id).unwrap();
            p.owner == Some(actor) && p.terrain == Terrain::Grassland && p.resource.is_none()
        })
        .unwrap();
    woods(&mut sim.game, plot);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(["mining", "writing", "construction"].map(str::to_owned));
    let builder = unit(&mut sim.game, actor, plot, "builder");
    (actor, city, builder, plot)
}

#[test]
fn worker_and_district_checks_agree_with_action_discovery() {
    let mut sim = fresh_sim();
    let (actor, city, builder, plot) = worker_site(&mut sim);
    let clear = Command::RemoveFeature { builder };
    let build = Command::ImproveTile {
        builder,
        plot,
        improvement: "lumber_mill".into(),
    };
    let district = Command::SetProduction {
        city,
        production: Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: Default::default(),
        },
    };
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    for command in [&clear, &build, &district] {
        assert!(sim.validate(actor, command).is_ok(), "{command:?}");
    }
    ignite(&sim.rules, &mut sim.game, plot);
    for age in 0..=6 {
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        for command in [&clear, &build, &district] {
            if age == 6 {
                assert!(sim.validate(actor, command).is_ok(), "{command:?}");
            } else {
                assert_blocked(&mut sim, actor, command);
            }
        }
        if age < 6 {
            round(&sim.rules, &mut sim.game);
        }
    }
}

#[test]
fn a_builder_can_leave_the_fire_before_end_turn() {
    let mut sim = fresh_sim();
    let (actor, city, builder, plot) = worker_site(&mut sim);
    let center = sim.game.cities.get(city).unwrap().plot;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    c6_sim::production::select(
        &sim.rules,
        &mut sim.game,
        city,
        Production::Unit("scout".into()),
    )
    .unwrap();
    ignite(&sim.rules, &mut sim.game, plot);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: builder,
            to: center,
        },
    )
    .unwrap();
    sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(sim.game.units.get(builder).unwrap().hp, 100);
}

#[test]
fn destructive_disasters_cancel_pending_regrowth_in_snapshots() {
    for submerged in [false, true] {
        let mut sim = fresh_sim();
        let (found, center) = founding(&sim);
        sim.execute(sim.game.active_player, found).unwrap();
        // A coast created beyond the first ring leaves City Center naval access unchanged.
        let plot = sim
            .game
            .board
            .ids()
            .find(|&plot| {
                sim.game.board.distance(center, plot) == Some(2)
                    && sim.game.board.get(plot).unwrap().terrain == Terrain::Grassland
            })
            .unwrap();
        woods(&mut sim.game, plot);
        let mut vegetation = VegetationKind::Woods;
        let mut burnt = Feature::BurntWoods;
        if submerged {
            vegetation = VegetationKind::Rainforest;
            burnt = Feature::BurntRainforest;
            let tile = sim.game.board.get_mut(plot).unwrap();
            tile.feature = Some(Feature::Rainforest);
            tile.original_vegetation = OriginalVegetation::Intact(vegetation);
        }
        ignite(&sim.rules, &mut sim.game, plot);
        for _ in 0..3 {
            round(&sim.rules, &mut sim.game);
        }
        assert_eq!(feature(&sim.game, plot), Some(burnt));
        assert!(sim.game.systems.environment.hazards[&plot].fire_regrowth_until > sim.game.turn);
        if submerged {
            for hazard in sim.game.systems.environment.hazards.values_mut() {
                hazard.lowland = None;
            }
            sim.game
                .systems
                .environment
                .hazards
                .get_mut(&plot)
                .unwrap()
                .lowland = Some(1);

            vegetation_fixture::advance_climate_to(&sim.rules, &mut sim.game, 7);
        } else {
            environment::resolve_disaster(
                &sim.rules,
                &mut sim.game,
                DisasterKind::Volcano,
                plot,
                3,
            );
        }
        let hazard = &sim.game.systems.environment.hazards[&plot];
        assert_eq!((hazard.fire_until, hazard.fire_regrowth_until), (0, 0));
        assert_eq!(hazard.submerged, submerged);
        assert_eq!(feature(&sim.game, plot), None);
        assert_eq!(
            sim.game.board.get(plot).unwrap().original_vegetation,
            OriginalVegetation::Removed(vegetation)
        );
        // Submersion also invalidates terrain-dependent caches.
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let mut copy = reload(&sim);
        for _ in 0..4 {
            round(&copy.rules, &mut copy.game);
        }
        assert_eq!(feature(&copy.game, plot), None);
    }
}
