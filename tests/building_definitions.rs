use c6_sim::{
    Simulator,
    hex::Board,
    ids::*,
    model::{City, District, Game, Plot, Terrain},
    modifier::{
        Condition, Operation, RecipientCondition, RecipientKind, Rule, Value,
        city_building_modifiers,
    },
    ordinary_content::{self as ordinary, BuildingEffect::*},
    production::ConstructionStatus,
    query,
    rules::{BuildingDef, Ruleset},
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game, CityId, DistrictId) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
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
    assert_eq!(rules.buildings["monument"].effects, vec![Loyalty(1)]);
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
        assert_eq!(def.modifier_rules, restored.buildings[key].modifier_rules);
    }
    let mut old = serde_json::to_value(&rules.buildings["monument"]).unwrap();
    old.as_object_mut().unwrap().remove("modifier_rules");
    let old: BuildingDef = serde_json::from_value(old).unwrap();
    assert!(old.modifier_rules.is_empty());
}

#[test]
fn installed_definitions_control_custom_replacements_and_operation_without_rng() {
    let (mut rules, mut game, city, district) = fixture();
    let before_rng = serde_json::to_value(&game).unwrap()["rng"].clone();
    let mut custom = rules.buildings["monument"].clone();
    custom.modifier_rules.clear();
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
    let custom = rules.buildings.get_mut("custom_memorial").unwrap();
    custom.effects.push(MaximumLoyaltyCulture(125));
    assert_eq!(
        ordinary::ordinary_building_yields(&rules, &game, city).culture,
        125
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
    let monument = rules.buildings.get_mut("monument").unwrap();
    monument.effects.clear();
    monument.modifier_rules.clear();
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("monument".into());
    assert_eq!(ordinary::building_effects(&rules, &game, city).count(), 0);
    assert_eq!(
        ordinary::ordinary_building_yields(&rules, &game, city).culture,
        0
    );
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
fn monument_base_and_conditional_culture_follow_loyalty_and_operation() {
    let (rules, mut game, city, district) = fixture();
    let old_rng = game.rng.clone();
    let baseline = query::city_yields(&rules, &game, city).culture;
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("monument".into());

    game.cities.get_mut(city).unwrap().loyalty = 99;
    assert_eq!(
        query::city_yields(&rules, &game, city).culture - baseline,
        100
    );
    assert_eq!(ordinary::ordinary_building_loyalty(&rules, &game, city), 1);
    assert_eq!(city_building_modifiers(&rules, &game, city).count(), 0);
    game.cities.get_mut(city).unwrap().loyalty = 100;
    assert_eq!(
        query::city_yields(&rules, &game, city).culture - baseline,
        200
    );

    let source = city_building_modifiers(&rules, &game, city).next().unwrap();
    assert_eq!(source.building, "monument");
    assert_eq!(source.district, district);
    assert_eq!(source.city, city);
    assert_eq!(source.owner, PlayerId(0));
    assert_eq!(source.rule_index, 0);
    assert_eq!(source.adjustments.add.yields.culture, 100);
    assert_eq!(city_building_modifiers(&rules, &game, city).count(), 1);
    let other_city = game.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(2),
        loyalty: 100,
        ..Default::default()
    });
    assert_eq!(
        city_building_modifiers(&rules, &game, other_city).count(),
        0
    );

    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("monument", true);
    assert_eq!(query::city_yields(&rules, &game, city).culture, baseline);
    assert_eq!(ordinary::ordinary_building_loyalty(&rules, &game, city), 0);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("monument", false);
    assert_eq!(
        query::city_yields(&rules, &game, city).culture - baseline,
        200
    );

    game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(city_building_modifiers(&rules, &game, city).count(), 0);
    game.districts.get_mut(district).unwrap().pillaged = false;
    game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(city_building_modifiers(&rules, &game, city).count(), 0);
    game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Complete;
    assert_eq!(city_building_modifiers(&rules, &game, city).count(), 1);
    assert_eq!(game.rng, old_rng);
}

#[test]
fn capture_uses_the_final_building_definition_and_current_owner_facts() {
    use c6_sim::civilization::{ContentKind, UniqueContent};

    let (mut rules, mut game, city, district) = fixture();
    let previous_owner = game.players.get_mut(PlayerId(0)).unwrap();
    previous_owner.civilization = "babylon".into();
    previous_owner.leader = "hammurabi".into();
    previous_owner.cities.push(city);
    previous_owner.technologies.insert("mining".into());
    let recipient = PlayerId(1);
    let player = game.players.get_mut(recipient).unwrap();
    player.civilization = "rome".into();
    player.leader = "trajan".into();
    player.technologies.remove("mining");
    game.cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(PlotId(0));
    let center = game.board.get_mut(PlotId(0)).unwrap();
    center.city = Some(city);
    center.district = Some(district);
    center.owner = Some(PlayerId(0));

    let mut replacement = rules.buildings["monument"].clone();
    let rule = &mut replacement.modifier_rules[0];
    rule.conditions = vec![
        RecipientCondition::LoyaltyAtLeast(75),
        RecipientCondition::Fact(Condition::HasTechnology("mining".into())),
    ];
    rule.operations = vec![Operation::Add(Value::Culture(275))];
    rules
        .buildings
        .insert("custom_memorial".into(), replacement);
    rules.unique_content.insert(
        "custom_memorial".into(),
        UniqueContent {
            constructible: true,
            kind: ContentKind::Building,
            civilization: Some("rome".into()),
            leader: None,
            replaces: Some("monument".into()),
        },
    );
    let inventory = &mut game.districts.get_mut(district).unwrap().buildings;
    inventory.install("monument".into());
    inventory.set_pillaged("monument", true);

    c6_sim::engine::transfer_city(&rules, &mut game, city, recipient).unwrap();
    let inventory = &mut game.districts.get_mut(district).unwrap().buildings;
    assert!(inventory.is_pillaged("custom_memorial"));
    inventory.set_pillaged("custom_memorial", false);
    assert_eq!(city_building_modifiers(&rules, &game, city).count(), 0);
    game.players
        .get_mut(recipient)
        .unwrap()
        .technologies
        .insert("mining".into());
    let source = city_building_modifiers(&rules, &game, city).next().unwrap();
    assert_eq!(source.building, "custom_memorial");
    assert_eq!(source.owner, recipient);
    assert_eq!(source.adjustments.add.yields.culture, 275);
    game.cities.get_mut(city).unwrap().loyalty = 74;
    assert_eq!(
        ordinary::ordinary_building_yields(&rules, &game, city).culture,
        0
    );
    game.cities.get_mut(city).unwrap().loyalty = 75;
    assert_eq!(
        ordinary::ordinary_building_yields(&rules, &game, city).culture,
        275
    );
}

#[test]
fn invalid_building_modifier_rules_are_rejected_at_admission() {
    let rules = Ruleset::stock();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let base_rule = &rules.buildings["monument"].modifier_rules[0];
    for rule in [
        Rule {
            recipient: RecipientKind::Plot,
            ..base_rule.clone()
        },
        Rule {
            operations: vec![],
            ..base_rule.clone()
        },
        Rule {
            operations: vec![Operation::AddPercent(Value::Culture(10))],
            ..base_rule.clone()
        },
        Rule {
            operations: vec![Operation::Add(Value::Loyalty(3))],
            ..base_rule.clone()
        },
        Rule {
            conditions: vec![RecipientCondition::LoyaltyAtLeast(-1)],
            ..base_rule.clone()
        },
        Rule {
            conditions: vec![RecipientCondition::LoyaltyAtLeast(101)],
            ..base_rule.clone()
        },
        Rule {
            conditions: vec![RecipientCondition::Fact(Condition::HasTechnology(
                "unknown".into(),
            ))],
            ..base_rule.clone()
        },
    ] {
        let mut invalid = rules.clone();
        invalid
            .buildings
            .get_mut("monument")
            .unwrap()
            .modifier_rules = vec![rule];
        let error = Simulator::new(Arc::new(invalid), game.clone())
            .err()
            .unwrap();
        assert!(
            error
                .to_string()
                .contains("invalid building modifier: monument")
        );
    }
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
    let mut altered = rules.clone();
    altered
        .buildings
        .get_mut("monument")
        .unwrap()
        .modifier_rules[0]
        .operations = vec![Operation::Add(Value::Culture(101))];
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
