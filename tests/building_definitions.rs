use c6_sim::{
    Simulator,
    civilization::{ContentKind, UniqueContent},
    diplomacy::{CityState, CityStateCategory, CityStateIdentity},
    hex::Board,
    ids::*,
    model::{City, District, Game, Player, PlayerKind, Plot, Terrain},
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

fn regional_rule(radius: u32, amount: i32) -> Rule {
    Rule {
        recipient: RecipientKind::City,
        conditions: vec![
            RecipientCondition::SameOwner,
            RecipientCondition::WithinRadius(radius),
        ],
        operations: vec![Operation::Add(Value::Amenities(amount))],
    }
}

#[test]
fn regional_building_modifiers_require_supported_city_amenity_operations() {
    let mut rules = Ruleset::stock();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let mut valid_rule = regional_rule(6, 1);
    valid_rule.conditions.reverse();
    rules.buildings.get_mut("zoo").unwrap().modifier_rules = vec![valid_rule.clone()];
    assert!(Simulator::new(Arc::new(rules.clone()), game.clone()).is_ok());
    for rule in [
        Rule {
            recipient: RecipientKind::Plot,
            ..valid_rule.clone()
        },
        Rule {
            conditions: vec![RecipientCondition::WithinRadius(6)],
            ..valid_rule.clone()
        },
        Rule {
            conditions: vec![RecipientCondition::SameOwner],
            ..valid_rule.clone()
        },
        Rule {
            conditions: [
                valid_rule.conditions.as_slice(),
                &[RecipientCondition::SameCity],
            ]
            .concat(),
            ..valid_rule.clone()
        },
        Rule {
            operations: vec![Operation::AddPercent(Value::Amenities(1))],
            ..valid_rule.clone()
        },
        Rule {
            operations: vec![
                Operation::Add(Value::Amenities(1)),
                Operation::Add(Value::Food(100)),
            ],
            ..valid_rule.clone()
        },
    ] {
        rules.buildings.get_mut("zoo").unwrap().modifier_rules = vec![rule];
        let error = Simulator::new(Arc::new(rules.clone()), game.clone())
            .err()
            .unwrap();
        assert!(error.to_string().contains("invalid building modifier: zoo"));
    }
}

#[test]
fn stock_regional_amenities_follow_district_range_base_and_current_ownership() {
    let (rules, mut game, source, source_center) = fixture();
    for (key, radius) in [
        ("zoo", 6),
        ("thermal_bath", 6),
        ("stadium", 6),
        ("aquarium", 9),
        ("aquatic_center", 9),
    ] {
        let definition = &rules.buildings[key];
        assert_eq!(definition.modifier_rules, [regional_rule(radius, 1)]);
        assert!(
            !definition
                .effects
                .iter()
                .any(|effect| matches!(effect, RegionalAmenities { .. }))
        );
    }

    game.board = Board::new(16, 8, false, Plot::default());
    let (old_owner, new_owner) = (PlayerId(0), PlayerId(1));
    for (owner, civilization, leader) in [
        (old_owner, "babylon", "hammurabi"),
        (new_owner, "rome", "trajan"),
    ] {
        let player = game.players.get_mut(owner).unwrap();
        player.civilization = civilization.into();
        player.leader = leader.into();
    }
    game.players.get_mut(old_owner).unwrap().cities.push(source);
    let center = game.board.get_mut(PlotId(0)).unwrap();
    center.city = Some(source);
    center.district = Some(source_center);
    center.owner = Some(old_owner);
    game.cities
        .get_mut(source)
        .unwrap()
        .territory
        .insert(PlotId(0));

    let target = game.cities.insert(City {
        owner: old_owner,
        plot: PlotId(10),
        ..Default::default()
    });
    let rival = game.cities.insert(City {
        owner: new_owner,
        plot: PlotId(11),
        ..Default::default()
    });
    let add_district = |game: &mut Game, city, owner, plot, kind: &str| {
        let id = game.districts.insert(District {
            city,
            kind: kind.into(),
            plot,
            ..Default::default()
        });
        let city = game.cities.get_mut(city).unwrap();
        city.districts.push(id);
        city.territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.district = Some(id);
        tile.owner = Some(owner);
        id
    };
    let entertainment = add_district(
        &mut game,
        source,
        old_owner,
        PlotId(4),
        "entertainment_complex",
    );
    let water_park = add_district(&mut game, source, old_owner, PlotId(1), "water_park");
    game.districts
        .get_mut(entertainment)
        .unwrap()
        .buildings
        .extend(["zoo", "stadium"].map(str::to_owned));
    game.districts
        .get_mut(water_park)
        .unwrap()
        .buildings
        .extend(["aquarium", "aquatic_center"].map(str::to_owned));

    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, source),
        0
    );
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, target),
        4
    );
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, rival),
        0
    );
    assert_eq!(city_building_modifiers(&rules, &game, source).count(), 0);

    let local = add_district(
        &mut game,
        target,
        old_owner,
        PlotId(9),
        "entertainment_complex",
    );
    let baseline = query::amenities(&rules, &game, target);
    game.districts
        .get_mut(local)
        .unwrap()
        .buildings
        .install("zoo".into());
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, target),
        3
    );
    assert_eq!(query::amenities(&rules, &game, target), baseline);
    game.districts
        .get_mut(local)
        .unwrap()
        .buildings
        .set_pillaged("zoo", true);
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, target),
        4
    );
    game.districts.get_mut(entertainment).unwrap().pillaged = true;
    game.districts.get_mut(water_park).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, target),
        0
    );
    game.districts.get_mut(entertainment).unwrap().pillaged = false;
    game.districts.get_mut(water_park).unwrap().construction = ConstructionStatus::Complete;

    c6_sim::engine::transfer_city(&rules, &mut game, source, new_owner).unwrap();
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, target),
        0
    );
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, rival),
        0
    );
    let mexico_city = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Player::default()
    });
    game.systems.diplomacy.city_states.insert(
        mexico_city,
        CityState {
            identity: CityStateIdentity::Other("mexico_city".into()),
            category: CityStateCategory::Industrial,
            quests: Default::default(),
        },
    );
    game.players
        .get_mut(new_owner)
        .unwrap()
        .envoys
        .insert(mexico_city, 3);
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, rival),
        4
    );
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
    custom.modifier_rules.clear();
    custom.effects = vec![RegionalAmenities {
        radius: 2,
        amount: 7,
    }];
    rules.buildings.insert("custom_exhibit".into(), custom);
    let admission_game = new_game(&rules, GameConfig::default()).unwrap();
    assert!(Simulator::new(Arc::new(rules.clone()), admission_game).is_ok());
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

#[test]
fn regional_replacement_ancestry_preserves_distinct_direct_parent_declarations() {
    let (mut rules, mut game, _, source_district) = fixture();
    let mut exhibit = rules.buildings["zoo"].clone();
    exhibit.modifier_rules = vec![regional_rule(2, 7)];
    rules
        .buildings
        .insert("custom_exhibit".into(), exhibit.clone());

    let mut annex = exhibit.clone();
    annex.modifier_rules.clear();
    annex.effects.push(RegionalAmenities {
        radius: 2,
        amount: 7,
    });
    rules.buildings.insert("custom_annex".into(), annex);

    exhibit.modifier_rules.push(regional_rule(3, 7));
    exhibit.effects.push(RegionalAmenities {
        radius: 2,
        amount: 11,
    });
    rules.buildings.insert("custom_museum".into(), exhibit);
    for (key, parent) in [
        ("custom_annex", "custom_exhibit"),
        ("custom_museum", "custom_annex"),
    ] {
        rules.unique_content.insert(
            key.into(),
            UniqueContent {
                constructible: true,
                kind: ContentKind::Building,
                civilization: Some("rome".into()),
                leader: None,
                replaces: Some(parent.into()),
            },
        );
    }
    game.districts
        .get_mut(source_district)
        .unwrap()
        .buildings
        .install("custom_museum".into());
    let city = game.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(2),
        ..Default::default()
    });
    let local_district = game.districts.insert(District {
        city,
        plot: PlotId(2),
        ..Default::default()
    });
    game.cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(local_district);

    // The installed museum has three distinct values. Its (2, 7) value also
    // covers the root bucket declared by the uninstalled exhibit and annex.
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, city),
        32
    );
    game.districts
        .get_mut(local_district)
        .unwrap()
        .buildings
        .install("custom_annex".into());
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, city),
        18
    );
    game.districts
        .get_mut(local_district)
        .unwrap()
        .buildings
        .remove("custom_annex");
    rules
        .buildings
        .get_mut("custom_exhibit")
        .unwrap()
        .modifier_rules
        .clear();
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, city),
        32
    );
    rules
        .buildings
        .get_mut("custom_annex")
        .unwrap()
        .effects
        .clear();
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, city),
        25
    );
}
