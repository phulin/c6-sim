//! Public-description coverage for the approximate simulator, not native parity.
#[path = "support/owner_activation.rs"]
mod owner_activation;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    culture::Class,
    engine::{Command, Currency, Simulator},
    ids::{CityId, DistrictId, PlotId},
    model::{District, Production, Terrain},
    ordinary_content::{self, PolicyEffect, ProductionSelector},
    production::{self, ConstructionStatus},
    production_rules::{ProductionRuleSource, adapter::unit_production_breakdown},
    query,
    rules::{PolicyDef, Ruleset},
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

fn fixture() -> (Simulator, CityId, DistrictId, Vec<PlotId>) {
    let rules = Ruleset::stock();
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
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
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
    let neighbors = sim.game.board.neighbors(center);
    let plot = neighbors[0];
    let campus = sim.game.districts.insert(District {
        city,
        kind: "campus".into(),
        plot,
        buildings: ["library".into(), "navigation_school".into()].into(),
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(campus);
    for p in &neighbors {
        sim.game.cities.get_mut(city).unwrap().territory.insert(*p);
        let tile = sim.game.board.get_mut(*p).unwrap();
        tile.owner = Some(actor);
        tile.terrain = Terrain::Grassland;
        vegetation_fixture::clear_feature(tile);
        tile.resource = None;
        tile.hills = false;
    }
    sim.game.board.get_mut(plot).unwrap().district = Some(campus);
    let water = neighbors[1..].to_vec();
    (sim, city, campus, water)
}

fn terrain_science(sim: &Simulator, city: CityId) -> i32 {
    ordinary_content::ordinary_building_yields(&sim.rules, &sim.game, city).science
}

#[test]
fn inherited_university_metadata_and_extra_admiral_are_operational() {
    let (mut sim, city, campus, _) = fixture();
    let def = &sim.rules.buildings["navigation_school"];
    assert_eq!(
        (def.cost, def.gold_cost, def.maintenance),
        (25000, 100000, 200)
    );
    assert_eq!((def.yields.science, def.housing), (400, 1));
    assert_eq!(def.prerequisite_building.as_deref(), Some("library"));
    assert_eq!(
        def.great_people_points,
        vec![(Class::Scientist, 100), (Class::Admiral, 100)]
    );
    assert!(ordinary_content::has_building(
        &sim.rules,
        &sim.game,
        city,
        "university"
    ));
    assert_eq!(
        c6_sim::city_economy::specialist_slots(&sim.rules, &sim.game, campus),
        2
    );
    let points = c6_sim::culture::city_great_people_points(&sim.rules, &sim.game, city);
    assert_eq!(points[&Class::Scientist], 300);
    assert_eq!(points[&Class::Admiral], 100);
    let housing = query::housing(&sim.rules, &sim.game, city);
    let science = query::city_yields(&sim.rules, &sim.game, city).science;
    sim.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .set_pillaged("navigation_school", true);
    assert_eq!(query::housing(&sim.rules, &sim.game, city), housing - 1);
    assert_eq!(
        query::city_yields(&sim.rules, &sim.game, city).science,
        science - 400
    );
    assert_eq!(
        c6_sim::city_economy::specialist_slots(&sim.rules, &sim.game, campus),
        1
    );
    let points = c6_sim::culture::city_great_people_points(&sim.rules, &sim.game, city);
    assert_eq!(points[&Class::Scientist], 200);
    assert_eq!(points[&Class::Admiral], 0);
}

#[test]
fn city_owned_unworked_coast_and_inland_lake_count_in_complete_pairs() {
    let (mut sim, city, _, water) = fixture();
    for (index, plot) in water.iter().enumerate() {
        sim.game.board.get_mut(*plot).unwrap().terrain = Terrain::Coast;
        assert_eq!(terrain_science(&sim, city), index.div_ceil(2) as i32 * 100);
    }
    // Coast covers inland lake water too; Ocean never contributes.
    sim.game.board.get_mut(water[0]).unwrap().terrain = Terrain::Ocean;
    assert_eq!(terrain_science(&sim, city), 200);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .remove(&water[1]);
    assert_eq!(terrain_science(&sim, city), 100);
    sim.game.board.get_mut(water[2]).unwrap().owner = None;
    assert_eq!(terrain_science(&sim, city), 100);
    sim.game.board.get_mut(water[3]).unwrap().owner = None;
    assert_eq!(terrain_science(&sim, city), 0);
}

#[test]
fn terrain_science_is_city_income_independent_of_building_multiplier_and_power() {
    let (mut sim, city, campus, water) = fixture();
    let actor = sim.game.active_player;
    for p in &water {
        sim.game.board.get_mut(*p).unwrap().terrain = Terrain::Coast;
    }
    Arc::make_mut(&mut sim.rules)
        .districts
        .get_mut("city_center")
        .unwrap()
        .adjacency_contribution_percent = 400;
    let campus_plot = sim.game.districts.get(campus).unwrap().plot;
    assert_eq!(
        query::district_adjacency(&sim.rules, &sim.game, campus_plot, "campus").science,
        400
    );
    let before = query::city_yields(&sim.rules, &sim.game, city).science;
    Arc::make_mut(&mut sim.rules).policies.insert(
        "test_building".into(),
        PolicyDef {
            effects: vec![PolicyEffect::BuildingYieldPercent(
                "campus".into(),
                c6_sim::yields::Yields {
                    science: 200,
                    ..Default::default()
                },
            )],
            ..Default::default()
        },
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert("test_building".into());
    // +100% on Library+University building base science, no terrain multiplication.
    assert_eq!(
        query::city_yields(&sim.rules, &sim.game, city).science,
        before + 600
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .modifiers
        .push(c6_sim::modifier::Modifier {
            target: c6_sim::modifier::Target::City,
            condition: c6_sim::modifier::Condition::Always,
            effect: c6_sim::modifier::Effect::YieldPercent(c6_sim::yields::Yields {
                science: 50,
                ..Default::default()
            }),
        });
    assert_eq!(
        query::city_yields(&sim.rules, &sim.game, city).science,
        (before + 600) * 150 / 100
    );
    assert_eq!(
        c6_sim::environment::power_building("navigation_school"),
        (0, c6_sim::yields::Yields::ZERO)
    );
}

#[test]
fn naval_declaration_stacks_once_and_does_not_discount_purchase() {
    let (mut sim, city, campus, _) = fixture();
    let actor = sim.game.active_player;
    Arc::make_mut(&mut sim.rules).policies.insert(
        "test_naval".into(),
        PolicyDef {
            effects: vec![PolicyEffect::Production(
                ProductionSelector::Naval(c6_sim::model::Era::Future),
                100,
            )],
            ..Default::default()
        },
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert("test_naval".into());
    let rate = unit_production_breakdown(&sim.rules, &sim.game, city, "galley", 103).unwrap();
    // The stock quote rounds 1.03 Production to 264 Q8 units and applies
    // the +100% policy and +25% Navigation School modifiers together.
    assert_eq!(rate.percent, 125);
    let modified_q8 = 264 * (256 + 256 + 64) / 256;
    assert_eq!(rate.amount, modified_q8 * 100 / 256);
    assert_eq!(
        rate.contributions
            .iter()
            .filter(|c| c.source == ProductionRuleSource::Building("navigation_school".into()))
            .count(),
        1
    );
    assert_eq!(
        unit_production_breakdown(&sim.rules, &sim.game, city, "aircraft_carrier", 103)
            .unwrap()
            .percent,
        25
    );
    assert_eq!(
        unit_production_breakdown(&sim.rules, &sim.game, city, "warrior", 103)
            .unwrap()
            .percent,
        0
    );
    let item = Production::Unit("galley".into());
    let price = query::purchase_cost(&sim.rules, &sim.game, actor, city, &item, false).unwrap();
    sim.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .remove("navigation_school");
    assert_eq!(
        query::purchase_cost(&sim.rules, &sim.game, actor, city, &item, false),
        Some(price)
    );
    assert_eq!(
        unit_production_breakdown(&sim.rules, &sim.game, city, "galley", 103)
            .unwrap()
            .amount,
        206
    );
}

#[test]
fn pillage_placed_district_and_capture_use_current_physical_source() {
    let (mut sim, city, campus, water) = fixture();
    for p in &water {
        sim.game.board.get_mut(*p).unwrap().terrain = Terrain::Coast;
    }
    for state in 0..3 {
        let d = sim.game.districts.get_mut(campus).unwrap();
        d.pillaged = state == 0;
        d.buildings.set_pillaged("navigation_school", state == 1);
        d.construction = if state == 2 {
            ConstructionStatus::Placed
        } else {
            ConstructionStatus::Complete
        };
        assert_eq!(terrain_science(&sim, city), 0);
        assert_eq!(
            unit_production_breakdown(&sim.rules, &sim.game, city, "galley", 100)
                .unwrap()
                .percent,
            0
        );
    }
    let d = sim.game.districts.get_mut(campus).unwrap();
    d.construction = ConstructionStatus::Complete;
    d.buildings.set_pillaged("navigation_school", false);
    // Foreign replacement becomes the recipient base; custom definitions remain authoritative.
    let new_owner = sim
        .game
        .players
        .ids()
        .find(|p| *p != sim.game.active_player)
        .unwrap();
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, new_owner).unwrap();
    assert_eq!(terrain_science(&sim, city), 0);
    assert_eq!(
        unit_production_breakdown(&sim.rules, &sim.game, city, "galley", 100)
            .unwrap()
            .percent,
        0
    );
    sim.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .remove("navigation_school");
    sim.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .install("university".into());
    assert_eq!(terrain_science(&sim, city), 0);
    assert_eq!(
        unit_production_breakdown(&sim.rules, &sim.game, city, "galley", 100)
            .unwrap()
            .percent,
        0
    );
}

#[test]
fn live_science_and_naval_completion_roundtrip_without_query_rng() {
    let (mut sim, city, campus, water) = fixture();
    let actor = sim.game.active_player;
    for p in &water {
        sim.game.board.get_mut(*p).unwrap().terrain = Terrain::Coast;
    }
    // Preserve a valid on-land starting army when adjusting the harbor water.
    let center = sim.game.cities.get(city).unwrap().plot;
    for (_, unit) in sim.game.units.iter_mut() {
        if unit.owner == actor {
            unit.plot = center;
        }
    }
    {
        let rules = Arc::make_mut(&mut sim.rules);
        rules.units.get_mut("galley").unwrap().requirements = Default::default();

        rules.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    }
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
    let base_production = query::city_yields(&sim.rules, &sim.game, city).production;
    // One turn of ordinary production misses this cost; the School bonus completes it.
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("galley")
        .unwrap()
        .cost = base_production + 1;
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit("galley".into()),
        },
    )
    .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(1_000_000);
    let purchase = Production::Unit("galley".into());
    let price = query::purchase_cost(&sim.rules, &sim.game, actor, city, &purchase, false).unwrap();
    sim.execute(
        actor,
        Command::Purchase {
            city,
            item: purchase,
            currency: Currency::Gold,
        },
    )
    .unwrap();
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents(),
        1_000_000 - price
    );
    assert_eq!(production::progress(&sim.game, city), 0);
    assert_eq!(
        sim.game
            .units
            .iter()
            .filter(|(_, u)| u.owner == actor && u.kind == "galley")
            .count(),
        1
    );
    let before = sim.snapshot_json().unwrap();
    let expected_science = query::city_yields(&sim.rules, &sim.game, city).science;
    let expected_production = query::production_yield(
        &sim.rules,
        &sim.game,
        city,
        query::city_yields(&sim.rules, &sim.game, city).production,
    );
    assert!(expected_science >= 800);
    assert!(expected_production > 0);
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let restored_rules: Ruleset =
        serde_json::from_str(&serde_json::to_string(&*sim.rules).unwrap()).unwrap();
    let mut replay = Simulator::from_snapshot_json(Arc::new(restored_rules), &before).unwrap();
    let mut without_school = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    without_school
        .game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .remove("navigation_school");
    owner_activation::next_activation(&mut without_school, actor);
    assert_eq!(
        production::progress(&without_school.game, city),
        base_production
    );
    assert!(
        without_school
            .game
            .cities
            .get(city)
            .unwrap()
            .production
            .is_some()
    );
    owner_activation::next_activation(&mut sim, actor);
    owner_activation::next_activation(&mut replay, actor);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    assert_eq!(
        sim.game
            .units
            .iter()
            .filter(|(_, u)| u.owner == actor && u.kind == "galley")
            .count(),
        2
    );
    assert_eq!(
        sim.game
            .players
            .get(actor)
            .unwrap()
            .research
            .invested("pottery"),
        expected_science
    );
    assert!(sim.game.cities.get(city).unwrap().production.is_none());
    assert_eq!(production::progress(&sim.game, city), 0);
}

#[test]
fn installed_terrain_effect_can_be_removed_changed_or_authored_under_another_key() {
    let (mut sim, city, campus, water) = fixture();
    for plot in &water {
        sim.game.board.get_mut(*plot).unwrap().terrain = Terrain::Coast;
    }
    assert_eq!(terrain_science(&sim, city), 200);
    Arc::make_mut(&mut sim.rules)
        .buildings
        .get_mut("navigation_school")
        .unwrap()
        .effects
        .clear();
    assert_eq!(terrain_science(&sim, city), 0);
    let mut definition = sim.rules.buildings["navigation_school"].clone();
    definition
        .effects
        .push(ordinary_content::BuildingEffect::SciencePerCoastLakePair(
            200,
        ));
    Arc::make_mut(&mut sim.rules)
        .buildings
        .insert("custom_school".into(), definition);
    let d = sim.game.districts.get_mut(campus).unwrap();
    d.buildings.remove("navigation_school");
    d.buildings.install("custom_school".into());
    assert_eq!(terrain_science(&sim, city), 400);
    let rules: Ruleset =
        serde_json::from_str(&serde_json::to_string(&*sim.rules).unwrap()).unwrap();
    assert_eq!(
        ordinary_content::ordinary_building_yields(&rules, &sim.game, city).science,
        400
    );
}
