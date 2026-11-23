//! Public-description catalog checks through ordinary simulator entry points.
use c6_sim::{
    MovementPoints, Simulator, city_economy,
    engine::Command,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Feature, Plot, Terrain, Unit},
    query,
    rules::{ResourceAcquisition, ResourceClass, ResourceDef, Ruleset},
    setup::{GameConfig, new_game},
    visibility,
};
use std::{collections::BTreeSet, sync::Arc};
fn fixture(resource: &str) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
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
        resource: Some(resource.into()),
        ..Default::default()
    };
    let builder = sim.game.units.insert(Unit {
        owner: actor,
        kind: "builder".into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 3,
        ..Default::default()
    });
    let p = sim.game.players.get_mut(actor).unwrap();
    p.units.push(builder);
    if let Some(harvest) = sim.rules.resources[resource].harvest.as_ref() {
        p.technologies.insert(harvest.technology.clone());
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, city, builder, plot)
}

#[test]
fn maize_improvement_water_mill_and_explicit_gold_harvest_use_installed_rules() {
    let (mut sim, actor, city, builder, plot) = fixture("maize");
    let base = query::worked_plot_yields(&sim.rules, &sim.game, city, plot);
    assert_eq!(base.gold, 200);
    sim.execute(
        actor,
        Command::ImproveTile {
            builder,
            plot,
            improvement: "farm".into(),
        },
    )
    .unwrap();
    let improved = query::worked_plot_yields(&sim.rules, &sim.game, city, plot);
    assert_eq!(improved.food, base.food + 100);
    let center = sim.game.cities.get(city).unwrap().districts[0];
    sim.game
        .districts
        .get_mut(center)
        .unwrap()
        .buildings
        .install("water_mill".into());
    assert_eq!(
        query::worked_plot_yields(&sim.rules, &sim.game, city, plot).food,
        improved.food + 100
    );
    let harvest = Command::HarvestResource {
        builder,
        city: Some(city),
    };
    assert!(sim.validate(actor, &harvest).is_err());
    sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::from_whole(2);
    sim.execute(actor, Command::RemoveImprovement { builder })
        .unwrap();
    sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::from_whole(2);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&harvest)
    );
    let progress =
        city_economy::research_progress_percent(&sim.rules, sim.game.players.get(actor).unwrap());
    let expected = (40 * (100 + 9 * progress) / 100) * 100;
    let before = sim.game.players.get(actor).unwrap().gold.cents();
    sim.execute(actor, harvest).unwrap();
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents(),
        before + expected
    );
    assert!(sim.game.board.get(plot).unwrap().resource.is_none());
    assert_eq!(sim.game.units.get(builder).unwrap().charges, 1);
}

#[test]
fn stock_roster_has_ordinary_resources_without_scenario_gold_or_mode_resources() {
    let rules = Ruleset::stock();
    let maps: Vec<_> = rules
        .resources
        .values()
        .filter(|r| r.acquisition == ResourceAcquisition::Map)
        .collect();
    assert_eq!(
        maps.iter()
            .filter(|r| r.class == ResourceClass::Bonus)
            .count(),
        11
    );
    assert_eq!(
        maps.iter()
            .filter(|r| r.class == ResourceClass::Strategic)
            .count(),
        7
    );
    assert_eq!(
        maps.iter()
            .filter(|r| r.class == ResourceClass::Luxury)
            .count(),
        28
    );
    assert!(!rules.resources.contains_key("gold"));
    for definition in maps {
        assert!(rules.improvements.contains_key(&definition.improvement));
        assert_eq!(
            definition.harvest.is_some(),
            definition.class == ResourceClass::Bonus
        );
    }
}

#[test]
fn placement_alternatives_and_legacy_custom_definitions_are_declarative() {
    let rules = Ruleset::stock();
    let mut tile = Plot {
        terrain: Terrain::Coast,
        ..Default::default()
    };
    assert!(rules.resources["amber"].can_generate_on(&tile));
    assert!(!rules.resources["turtles"].can_generate_on(&tile));
    tile.feature = Some(Feature::Reef);
    assert!(rules.resources["turtles"].can_generate_on(&tile));
    assert!(!rules.resources["amber"].can_generate_on(&tile));
    tile.terrain = Terrain::Grassland;
    tile.feature = Some(Feature::Woods);
    assert!(rules.resources["amber"].can_generate_on(&tile));
    assert!(!rules.resources["maize"].can_generate_on(&tile));
    tile.feature = None;
    tile.hills = true;
    assert!(!rules.resources["maize"].can_generate_on(&tile));
    let custom = ResourceDef {
        valid_terrains: vec![Terrain::Grassland],
        ..Default::default()
    };
    assert!(custom.can_generate_on(&tile));
    let mut json = serde_json::to_value(custom).unwrap();
    json.as_object_mut().unwrap().remove("placement");
    assert!(
        serde_json::from_value::<ResourceDef>(json)
            .unwrap()
            .can_generate_on(&tile)
    );
}

#[test]
fn generated_resources_obey_definitions_after_start_balancing_and_include_additions() {
    let rules = Ruleset::stock();
    let mut observed = BTreeSet::new();
    for seed in 0..16 {
        let game = new_game(
            &rules,
            GameConfig {
                seed,
                width: 64,
                height: 40,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        for id in game.board.ids() {
            let tile = game.board.get(id).unwrap();
            if let Some(key) = tile.resource.as_deref() {
                assert!(
                    rules.resources[key].can_generate_on(tile),
                    "{key} on {tile:?}"
                );
                observed.insert(key.to_owned());
            }
        }
    }
    for key in [
        "maize", "honey", "amber", "citrus", "cocoa", "dyes", "jade", "mercury", "olives", "salt",
        "tobacco", "truffles", "turtles", "wine",
    ] {
        assert!(observed.contains(key), "never generated {key}");
    }
}

#[test]
fn honey_camp_is_advertised_and_builds_without_harvest_support() {
    let (mut sim, actor, city, builder, plot) = fixture("honey");
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("animal_husbandry".into());
    let improve = Command::ImproveTile {
        builder,
        plot,
        improvement: "camp".into(),
    };
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&improve)
    );
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&Command::HarvestResource {
                builder,
                city: Some(city),
            })
    );
    sim.execute(actor, improve).unwrap();
    let tile = sim.game.board.get(plot).unwrap();
    assert_eq!(tile.improvement.as_ref().unwrap().kind, "camp");
    let yields = query::tile_yields(&sim.rules, &sim.game, plot);
    assert_eq!(yields.food, 400);
    assert_eq!(yields.gold, 200);
    assert_eq!(sim.rules.resources["honey"].class, ResourceClass::Luxury);
}

#[test]
fn malformed_placement_metadata_rejects_at_the_rules_boundary() {
    let (sim, _, _, _, _) = fixture("maize");
    for invalid in [vec![], vec![Terrain::Ocean]] {
        let mut rules = (*sim.rules).clone();
        rules.resources.get_mut("maize").unwrap().placement[0].terrains = invalid;
        assert!(Simulator::new(Arc::new(rules), sim.game.clone()).is_err());
    }
}

#[test]
fn placement_metadata_changes_rules_fingerprint_without_game_schema_change() {
    let (sim, _, _, _, _) = fixture("maize");
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.game.schema_version, sim.game.schema_version);
    let mut changed = (*sim.rules).clone();
    changed.resources.get_mut("maize").unwrap().placement[0].hills = None;
    assert!(Simulator::from_snapshot_json(Arc::new(changed), &snapshot).is_err());
}
