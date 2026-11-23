//! Public-documentation scenarios for the independent approximate simulator.
use crate::owner_activation::next_activation;
use c6_sim::{
    Command, Simulator,
    civilization::traits,
    culture, engine, geography,
    geography::NaturalWonder,
    hex::Board,
    ids::*,
    model::*,
    ordinary_content as ordinary,
    ordinary_content::BuildingEffect,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    yields::Yields,
};
use std::{collections::BTreeSet, sync::Arc};

fn fixture() -> (Ruleset, Game, CityId, DistrictId) {
    let rules = Ruleset::stock();
    let mut g = new_game(
        &rules,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in g.players.iter_mut() { player.known_cliff_edges.clear(); }
    g.board = Board::new(12, 12, false, Plot::default());
    for id in g.units.ids().collect::<Vec<_>>() {
        g.units.remove(id);
    }
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
    }
    g.systems.geography = Default::default();
    let city = g.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: PlotId(65),
        population: 1,
        hp: 200,
        loyalty: 100,
        amenities_bonus: 0,
        housing_bonus: 10,
        territory: BTreeSet::from([PlotId(65)]),
        ..Default::default()
    });
    let district = g.districts.insert(District {
        city,
        kind: "theater_square".into(),
        plot: PlotId(64),
        ..Default::default()
    });
    g.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("marae".into());
    g.cities.get_mut(city).unwrap().districts.push(district);
    let center = g.districts.insert(District {
        city,
        kind: "city_center".into(),
        plot: PlotId(65),
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(center);
    own(&mut g, city, &[PlotId(64)]);
    g.board.get_mut(PlotId(64)).unwrap().district = Some(district);
    g.board.get_mut(PlotId(65)).unwrap().district = Some(center);
    g.board.get_mut(PlotId(65)).unwrap().owner = Some(PlayerId(0));
    g.board.get_mut(PlotId(65)).unwrap().city = Some(city);
    g.players.get_mut(PlayerId(0)).unwrap().cities.push(city);
    (rules, g, city, district)
}
fn own(g: &mut Game, city: CityId, plots: &[PlotId]) {
    let owner = g.cities.get(city).unwrap().owner;
    for &id in plots {
        g.cities.get_mut(city).unwrap().territory.insert(id);
        g.board.get_mut(id).unwrap().owner = Some(owner);
    }
}
fn fly(g: &mut Game, actor: PlayerId) {
    g.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("flight".into());
}
fn delta(r: &Ruleset, g: &Game, city: CityId) -> Yields {
    let mut stripped = r.clone();
    stripped.buildings.get_mut("marae").unwrap().effects.clear();
    let y = query::city_yields(r, g, city);
    let b = query::city_yields(&stripped, g, city);
    Yields {
        culture: y.culture - b.culture,
        faith: y.faith - b.faith,
        ..Yields::ZERO
    }
}

#[test]
fn every_represented_feature_has_yields_and_unworked_flight_tourism() {
    let (rules, mut g, city, _) = fixture();
    g.cities.get_mut(city).unwrap().amenities_bonus = 1;
    for feature in [
        Feature::Woods,
        Feature::Rainforest,
        Feature::Marsh,
        Feature::Floodplains,
        Feature::Reef,
        Feature::Oasis,
        Feature::Geothermal,
    ] {
        let plot = PlotId(66);
        own(&mut g, city, &[plot]);
        g.board.get_mut(plot).unwrap().feature = Some(feature);
        let y = traits::contextual_plot_yields(&rules, &g, plot);
        assert_eq!((y.culture, y.faith), (100, 100), "{feature:?}");
    }
    own(&mut g, city, &[PlotId(67)]);
    g.board.get_mut(PlotId(67)).unwrap().feature = Some(Feature::Marsh);
    assert_eq!(ordinary::building_tourism(&rules, &g, city), 0);
    fly(&mut g, PlayerId(0));
    assert_eq!(ordinary::building_tourism(&rules, &g, city), 200);
    assert_eq!(
        culture::tourism_sources(&rules, &g, PlayerId(0)).secular,
        200
    );
    assert_eq!(
        c6_sim::city_economy::citizen_tiles(&rules, &g, city).len(),
        1
    );
    assert_eq!(delta(&rules, &g, city).culture, 100);
    // Ordinary features do not make an underlying impassable mountain yield.
    g.board.get_mut(PlotId(66)).unwrap().terrain = Terrain::Mountain;
    assert_eq!(
        traits::contextual_plot_yields(&rules, &g, PlotId(66)).faith,
        0
    );
    assert_eq!(ordinary::building_tourism(&rules, &g, city), 200);
}

#[test]
fn natural_wonders_count_each_tile_and_impassability_only_gates_yields() {
    let (rules, mut g, city, _) = fixture();
    let passable = [PlotId(66), PlotId(67), PlotId(79)];
    geography::place_wonder(&mut g, NaturalWonder::Gobustan, passable.into()).unwrap();
    let impassable = [PlotId(30), PlotId(31), PlotId(42), PlotId(43)];
    geography::place_wonder(&mut g, NaturalWonder::MountRoraima, impassable.into()).unwrap();
    own(&mut g, city, &passable);
    own(&mut g, city, &impassable);
    for plot in passable {
        assert_eq!(
            ordinary::building_feature_plot_yields(&rules, &g, city, plot).culture,
            100
        );
    }
    // The wonder's feature identity is authoritative even in a synthetic state
    // retaining a Mountain terrain value beneath a passable wonder.
    g.board.get_mut(passable[0]).unwrap().terrain = Terrain::Mountain;
    assert_eq!(
        ordinary::building_feature_plot_yields(&rules, &g, city, passable[0]).culture,
        100
    );
    for plot in impassable {
        // Even malformed imported ordinary-feature overlays cannot bypass wonder impassability.
        g.board.get_mut(plot).unwrap().feature = Some(Feature::Woods);
        assert_eq!(
            ordinary::building_feature_plot_yields(&rules, &g, city, plot),
            Yields::ZERO
        );
    }
    fly(&mut g, PlayerId(0));
    assert_eq!(ordinary::building_tourism(&rules, &g, city), 700);
    assert_eq!(
        culture::tourism_sources_in_city(&rules, &g, PlayerId(0), city).secular,
        700
    );
    g.board.get_mut(passable[0]).unwrap().owner = Some(PlayerId(1));
    assert_eq!(ordinary::building_tourism(&rules, &g, city), 600);
    assert_eq!(
        ordinary::building_feature_plot_yields(&rules, &g, city, passable[0]),
        Yields::ZERO
    );
}

#[test]
fn installed_definitions_and_damage_control_bonuses_without_rng() {
    let (mut r, mut g, city, district) = fixture();
    own(&mut g, city, &[PlotId(66)]);
    g.board.get_mut(PlotId(66)).unwrap().feature = Some(Feature::Marsh);
    fly(&mut g, PlayerId(0));
    let rng = serde_json::to_value(&g).unwrap()["rng"].clone();
    let mut custom = r.buildings["marae"].clone();
    custom.effects = vec![
        BuildingEffect::PassableFeatureYields(Yields {
            culture: 333,
            faith: 222,
            ..Yields::ZERO
        }),
        BuildingEffect::FeatureTourismAfterFlight(777),
    ];
    r.buildings.insert("custom_marae".into(), custom);
    r.buildings.get_mut("marae").unwrap().effects.clear();
    assert_eq!(
        traits::contextual_plot_yields(&r, &g, PlotId(66)).culture,
        0
    );
    assert_eq!(culture::tourism_sources(&r, &g, PlayerId(0)).secular, 0);
    g.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("custom_marae".into());
    assert_eq!(
        traits::contextual_plot_yields(&r, &g, PlotId(66)).culture,
        333
    );
    assert_eq!(culture::tourism_sources(&r, &g, PlayerId(0)).secular, 777);
    g.districts.get_mut(district).unwrap().construction =
        c6_sim::production::ConstructionStatus::Placed;
    assert_eq!(culture::tourism_sources(&r, &g, PlayerId(0)).secular, 0);
    assert_eq!(traits::contextual_plot_yields(&r, &g, PlotId(66)).faith, 0);
    g.districts.get_mut(district).unwrap().construction =
        c6_sim::production::ConstructionStatus::Complete;
    // Pillaging an improvement does not remove the feature or stop the Marae.
    g.board.get_mut(PlotId(66)).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: true,
    });
    assert_eq!(culture::tourism_sources(&r, &g, PlayerId(0)).secular, 777);
    g.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(culture::tourism_sources(&r, &g, PlayerId(0)).secular, 0);
    assert_eq!(traits::contextual_plot_yields(&r, &g, PlotId(66)).faith, 0);
    g.districts.get_mut(district).unwrap().pillaged = false;
    g.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .pillage_all();
    assert_eq!(culture::tourism_sources(&r, &g, PlayerId(0)).secular, 0);
    assert_eq!(serde_json::to_value(&g).unwrap()["rng"], rng);
    let restored: Ruleset = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
    assert_eq!(
        restored.buildings["custom_marae"].effects,
        r.buildings["custom_marae"].effects
    );
}

#[test]
fn captured_marae_normalizes_to_recipient_amphitheater() {
    let (r, mut g, city, _) = fixture();
    assert_eq!(r.buildings["marae"].maintenance, 0);
    assert_eq!(r.buildings["marae"].yields, Yields::ZERO);
    assert!(r.buildings["marae"].great_people_points.is_empty());
    assert!(
        !culture::slots(&g, city)
            .iter()
            .any(|s| s.building == "marae" || s.building == "amphitheater")
    );
    own(&mut g, city, &[PlotId(66)]);
    g.board.get_mut(PlotId(66)).unwrap().feature = Some(Feature::Marsh);
    fly(&mut g, PlayerId(0));
    engine::transfer_city(&r, &mut g, city, PlayerId(1)).unwrap();
    assert_eq!(culture::tourism_sources(&r, &g, PlayerId(0)).secular, 0);
    assert_eq!(culture::tourism_sources(&r, &g, PlayerId(1)).secular, 0);
    fly(&mut g, PlayerId(1));
    assert_eq!(culture::tourism_sources(&r, &g, PlayerId(1)).secular, 0);
    assert_eq!(traits::contextual_plot_yields(&r, &g, PlotId(66)).faith, 0);
}

#[test]
fn activation_cycle_settles_worked_culture_faith_and_all_feature_tourism_once() {
    let r = Ruleset::stock();
    let game = new_game(
        &r,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(r), game).unwrap();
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
    let candidates: Vec<_> = query::workable_plots_with_rules(&sim.rules, &sim.game, city)
        .into_iter()
        .filter(|&p| p != sim.game.cities.get(city).unwrap().plot)
        .collect();
    let district = sim.game.districts.insert(District {
        city,
        kind: "theater_square".into(),
        plot: candidates[2],
        ..Default::default()
    });
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("marae".into());
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(candidates[2]).unwrap().district = Some(district);
    for &plot in &candidates[..2] {
        sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Marsh);
    }
    fly(&mut sim.game, actor);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .met
        .insert(PlayerId(1));
    // The pre-existing specialty district has already earned this Inspiration.
    // Credit its actual effect before taking the settlement baseline.
    c6_sim::research::grant_boost(
        &sim.rules,
        &mut sim.game,
        actor,
        "state_workforce",
        c6_sim::research::ResearchKind::Civic,
    )
    .unwrap();
    sim.execute(
        actor,
        Command::System(c6_sim::systems::SystemCommand::CityEconomy(
            c6_sim::city_economy::Command::LockTile {
                city,
                plot: candidates[0],
                locked: true,
            },
        )),
    )
    .unwrap();
    for civic in [false, true] {
        let command = sim
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|c| {
                if civic {
                    matches!(c, Command::ChooseCivic { .. })
                } else {
                    matches!(c, Command::ChooseResearch { .. })
                }
            })
            .unwrap();
        sim.execute(actor, command).unwrap();
    }
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    let yields = query::city_yields(&sim.rules, &sim.game, city);
    let faith = sim.game.players.get(actor).unwrap().faith.hundredths();
    let gold = sim.game.players.get(actor).unwrap().gold.cents();
    let theater_square_upkeep = sim.rules.districts["theater_square"].maintenance;
    let lifetime_culture = sim
        .game
        .systems
        .culture
        .lifetime_culture
        .get(&actor)
        .copied()
        .unwrap_or_default()
        .hundredths();
    let pressure = culture::tourism_to_with_rules(&sim.rules, &sim.game, actor, PlayerId(1));
    assert!(pressure >= 200);
    assert!(delta(&sim.rules, &sim.game, city).culture >= 100);
    let old_pressure = sim
        .game
        .systems
        .culture
        .tourism_by_target
        .get(&actor)
        .and_then(|m| m.get(&PlayerId(1)))
        .copied()
        .unwrap_or(0);
    next_activation(&mut sim, actor);
    assert_eq!(
        sim.game.players.get(actor).unwrap().faith.hundredths() - faith,
        yields.faith
    );
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents() - gold,
        yields.gold - theater_square_upkeep
    );
    assert_eq!(
        sim.game.systems.culture.lifetime_culture[&actor].hundredths() - lifetime_culture,
        i64::from(yields.culture)
    );
    assert_eq!(
        sim.game.systems.culture.tourism_by_target[&actor][&PlayerId(1)] - old_pressure,
        pressure
    );
}

#[test]
fn building_tourism_consumer_applies_stadium_thresholds_once() {
    let (r, mut g, city, district) = fixture();
    g.districts.get_mut(district).unwrap().buildings = BuildingInventory::default();
    g.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("stadium".into());
    for (population, expected) in [(9, 0), (10, 200), (19, 200), (20, 500)] {
        g.cities.get_mut(city).unwrap().population = population;
        assert_eq!(
            culture::tourism_sources(&r, &g, PlayerId(0)).secular,
            expected
        );
    }
}

#[test]
fn volcanic_soil_is_passable_feature_and_volcano_only_generates_tourism() {
    let (r, mut g, city, _) = fixture();
    own(&mut g, city, &[PlotId(66), PlotId(67)]);
    g.systems
        .environment
        .hazards
        .entry(PlotId(66))
        .or_default()
        .volcanic_soil = true;
    g.systems
        .environment
        .hazards
        .entry(PlotId(67))
        .or_default()
        .volcano = true;
    g.board.get_mut(PlotId(67)).unwrap().terrain = Terrain::Mountain;
    assert_eq!(
        traits::contextual_plot_yields(&r, &g, PlotId(66)).culture,
        100
    );
    assert_eq!(
        traits::contextual_plot_yields(&r, &g, PlotId(67)).culture,
        0
    );
    fly(&mut g, PlayerId(0));
    assert_eq!(culture::tourism_sources(&r, &g, PlayerId(0)).secular, 200);
    g.board.get_mut(PlotId(66)).unwrap().feature = Some(Feature::Marsh);
    assert_eq!(
        traits::contextual_plot_yields(&r, &g, PlotId(66)).faith,
        100
    );
    assert_eq!(culture::tourism_sources(&r, &g, PlayerId(0)).secular, 200);
}
