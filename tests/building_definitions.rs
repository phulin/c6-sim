use c6_sim::{
    Simulator,
    hex::Board,
    ids::*,
    model::{City, District, Game, Plot, Terrain},
    ordinary_content::{self as ordinary, BuildingEffect::*},
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game, CityId, DistrictId) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
    game.board = Board::new(8, 8, false, Plot::default());
    game.board.get_mut(PlotId(1)).unwrap().terrain = Terrain::Coast;
    let city = game.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: PlotId(0),
        loyalty: 100,
        ..Default::default()
    });
    let district = game.districts.insert(District {
        city,
        kind: "city_center".into(),
        plot: PlotId(0),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    (rules, game, city, district)
}

#[test]
fn stock_replacements_inherit_except_explicit_palgum_override_and_serialize_all_effects() {
    let rules = Ruleset::stock();
    assert_eq!(
        rules.buildings["monument"].effects,
        vec![MaximumLoyaltyCulture(100), Loyalty(1)]
    );
    for (key, unique) in &rules.unique_content {
        if unique.kind != c6_sim::civilization::ContentKind::Building {
            continue;
        }
        let Some(base) = unique.replaces.as_ref() else {
            continue;
        };
        for effect in &rules.buildings[base].effects {
            // Palgum substitutes freshwater Food for the Water Mill's farm bonus.
            let expected =
                usize::from(!(key == "palgum" && matches!(effect, FarmBonusResourceFood(_))));
            assert_eq!(
                rules.buildings[key]
                    .effects
                    .iter()
                    .filter(|e| *e == effect)
                    .count(),
                expected,
                "{key}: {effect:?}"
            );
        }
    }
    assert_eq!(
        rules.buildings["palgum"]
            .effects
            .iter()
            .filter(|e| matches!(e, FreshwaterPlotFood(100)))
            .count(),
        1
    );
    let json = serde_json::to_string(&rules).unwrap();
    let restored: Ruleset = serde_json::from_str(&json).unwrap();
    for (key, def) in &rules.buildings {
        assert_eq!(def.effects, restored.buildings[key].effects);
    }
}

#[test]
fn installed_definitions_control_custom_replacements_and_operation_without_rng() {
    let (mut rules, mut game, city, district) = fixture();
    let before_rng = serde_json::to_value(&game).unwrap()["rng"].clone();
    let mut custom = rules.buildings["monument"].clone();
    custom.effects = vec![Loyalty(-3), CoastFood(777), CoastalCityHousing(5)];
    rules.buildings.insert("custom_memorial".into(), custom);
    let mut replacement = rules.unique_content["palgum"].clone();
    replacement.replaces = Some("monument".into());
    rules
        .unique_content
        .insert("custom_memorial".into(), replacement);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("custom_memorial".into());
    assert_eq!(ordinary::ordinary_building_loyalty(&rules, &game, city), -3);
    assert_eq!(
        ordinary::ordinary_building_yields(&rules, &game, city).culture,
        0
    );
    assert_eq!(
        ordinary::ordinary_building_plot_yields(&rules, &game, city, PlotId(1)).food,
        777
    );
    assert_eq!(ordinary::ordinary_building_housing(&rules, &game, city), 5);
    game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(ordinary::building_effects(&rules, &game, city).count(), 0);
    assert_eq!(ordinary::ordinary_building_housing(&rules, &game, city), 0);
    game.districts.get_mut(district).unwrap().pillaged = false;
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .pillage_all();
    assert_eq!(ordinary::building_effects(&rules, &game, city).count(), 0);
    assert_eq!(serde_json::to_value(&game).unwrap()["rng"], before_rng);
}

#[test]
fn stripped_stock_effects_stay_stripped_and_custom_requirements_validate() {
    let (mut rules, mut game, city, district) = fixture();
    rules.buildings.get_mut("monument").unwrap().effects.clear();
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("monument".into());
    assert_eq!(ordinary::building_effects(&rules, &game, city).count(), 0);
    let mut custom = rules.buildings["monument"].clone();
    custom.effects = vec![RiverRequired, OnePerCity];
    rules.buildings.insert("custom_waterworks".into(), custom);
    assert!(ordinary::ordinary_building_allowed(&rules, &game, city, "custom_waterworks").is_err());
    game.board.get_mut(PlotId(0)).unwrap().river = true;
    assert!(ordinary::ordinary_building_allowed(&rules, &game, city, "custom_waterworks").is_ok());
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("custom_waterworks".into());
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .pillage_all();
    assert!(ordinary::ordinary_building_allowed(&rules, &game, city, "custom_waterworks").is_err());
    assert!(ordinary::ordinary_building_allowed(&rules, &game, city, "unknown").is_err());
}

#[test]
fn snapshots_bind_effect_values_and_reject_unknown_or_malformed_effects() {
    let rules = Ruleset::stock();
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).is_ok());
    let mut altered = rules.clone();
    altered.buildings.get_mut("monument").unwrap().effects = vec![Loyalty(9)];
    assert!(Simulator::from_snapshot_json(Arc::new(altered), &snapshot).is_err());
    for invalid in [
        serde_json::json!([{"UnknownEffect": 1}]),
        serde_json::json!([{"RegionalAmenities": {"radius": -1, "amount": 1}}]),
        serde_json::json!([{"RegionalAmenities": {"radius": 6, "amount": 1, "ignored": true}}]),
        serde_json::json!([{"CoastFood": "lots"}]),
    ] {
        let mut value = serde_json::to_value(&rules).unwrap();
        value["buildings"]["monument"]["effects"] = invalid;
        assert!(serde_json::from_value::<Ruleset>(value).is_err());
    }
}

#[test]
fn custom_regional_amenities_use_installed_values_and_damage() {
    let (mut rules, mut game, source, district) = fixture();
    let mut custom = rules.buildings["zoo"].clone();
    custom.effects = vec![RegionalAmenities {
        radius: 2,
        amount: 7,
    }];
    rules.buildings.insert("custom_exhibit".into(), custom);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("custom_exhibit".into());
    let target = game.cities.insert(City {
        owner: game.cities.get(source).unwrap().owner,
        plot: PlotId(2),
        ..Default::default()
    });
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, target),
        7
    );
    rules
        .buildings
        .get_mut("custom_exhibit")
        .unwrap()
        .effects
        .clear();
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, target),
        0
    );
    rules
        .buildings
        .get_mut("custom_exhibit")
        .unwrap()
        .effects
        .push(RegionalAmenities {
            radius: 2,
            amount: 11,
        });
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, target),
        11
    );
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .pillage_all();
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, target),
        0
    );
}
