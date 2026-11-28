//! Public-documentation scenarios for the independent approximate simulator.
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::research::membership::TechnologyId;
use c6_sim::{
    civilization::traits,
    culture, engine,
    hex::Board,
    ids::*,
    model::*,
    ordinary_content::BuildingEffect,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    yields::Yields,
};
use std::collections::BTreeSet;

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
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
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
        kind: DistrictKind::TheaterSquare,
        plot: PlotId(64),
        ..Default::default()
    });
    g.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install(BuildingKind::Marae);
    g.cities.get_mut(city).unwrap().districts.push(district);
    let center = g.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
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
        .insert(TechnologyId::Flight);
}

#[test]
fn installed_definitions_and_damage_control_bonuses_without_rng() {
    let (mut r, mut g, city, district) = fixture();
    own(&mut g, city, &[PlotId(66)]);
    g.board.get_mut(PlotId(66)).unwrap().feature = Some(Feature::Marsh);
    fly(&mut g, PlayerId(0));
    let rng = serde_json::to_value(&g).unwrap()["rng"].clone();
    let mut custom = r.buildings[BuildingKind::Marae].clone();
    custom.effects = vec![
        BuildingEffect::PassableFeatureYields(Yields {
            culture: 333,
            faith: 222,
            ..Yields::ZERO
        }),
        BuildingEffect::FeatureTourismAfterFlight(777),
    ];
    r.buildings.insert(BuildingKind::Granary, custom);
    r.buildings
        .get_mut(BuildingKind::Marae)
        .unwrap()
        .effects
        .clear();
    assert_eq!(
        traits::contextual_plot_yields(&r, &g, PlotId(66)).culture,
        0
    );
    assert_eq!(culture::tourism_sources(&r, &g, PlayerId(0)).secular, 0);
    g.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install(BuildingKind::Granary);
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
        kind: ImprovementKind::Farm,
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
        restored.buildings[BuildingKind::Granary].effects,
        r.buildings[BuildingKind::Granary].effects
    );
}

#[test]
fn captured_marae_normalizes_to_recipient_amphitheater() {
    let (r, mut g, city, _) = fixture();
    assert_eq!(r.buildings[BuildingKind::Marae].maintenance, 0);
    assert_eq!(r.buildings[BuildingKind::Marae].yields, Yields::ZERO);
    assert!(
        r.buildings[BuildingKind::Marae]
            .great_people_points
            .is_empty()
    );
    assert!(!culture::slots(&g, city).iter().any(|s| s.owner
        == c6_sim::culture::SlotOwner::Building(BuildingKind::Marae)
        || s.owner == c6_sim::culture::SlotOwner::Building(BuildingKind::Amphitheater)));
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
