//! Public-description coverage for the approximate simulator, not native parity.
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::UnitKind;
use c6_sim::modifier::recipient::{
    CityModifier::ProductionOrderPercent, Modifier as RecipientModifier, OrderProductionRate,
    ProductionOrderModifier, ProductionOrderSelector,
};
use c6_sim::production_rules::UnitSelector;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    engine::Simulator,
    ids::{CityId, DistrictId, PlotId},
    model::{District, Production, Terrain},
    modifier::{
        BuildingYieldCondition, YieldChannel,
        recipient::{BuildingModifier, Modifier},
    },
    ordinary_content::{self, PolicyEffect},
    production::ConstructionStatus,
    production_rules::{ProductionRuleSource, adapter::unit_production_breakdown},
    query,
    rules::{DistrictFamily, PolicyDef, Ruleset},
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
    crate::founding::found_first_city(&mut sim, actor);
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let neighbors = sim.game.board.neighbors(center);
    let plot = neighbors[0];
    let campus = sim.game.districts.insert(District {
        city,
        kind: DistrictKind::Campus,
        plot,
        buildings: [BuildingKind::Library, BuildingKind::NavigationSchool].into(),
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
fn terrain_science_is_city_income_independent_of_building_multiplier_and_power() {
    let (mut sim, city, campus, water) = fixture();
    let actor = sim.game.active_player;
    for p in &water {
        sim.game.board.get_mut(*p).unwrap().terrain = Terrain::Coast;
    }
    Arc::make_mut(&mut sim.rules)
        .districts
        .get_mut(DistrictKind::CityCenter)
        .unwrap()
        .adjacency_contribution_percent = 400;
    let campus_plot = sim.game.districts.get(campus).unwrap().plot;
    assert_eq!(
        query::district_adjacency(&sim.rules, &sim.game, campus_plot, DistrictKind::Campus).science,
        400
    );
    let before = query::city_yields(&sim.rules, &sim.game, city).science;
    Arc::make_mut(&mut sim.rules).policies.insert(
        PolicyKind::PublicWorks,
        PolicyDef {
            modifiers: vec![Modifier::Building(BuildingModifier::YieldPercent {
                district: DistrictFamily::Campus,
                condition: BuildingYieldCondition::DistrictAdjacencyAtLeast(400),
                channel: YieldChannel::Science,
                percent: 100,
            })],
            ..Default::default()
        },
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert(PolicyKind::PublicWorks);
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
        c6_sim::environment::power_building(BuildingKind::NavigationSchool),
        (0, c6_sim::yields::Yields::ZERO)
    );
}

#[test]
fn naval_declaration_stacks_once_and_does_not_discount_purchase() {
    let (mut sim, city, campus, _) = fixture();
    let actor = sim.game.active_player;
    Arc::make_mut(&mut sim.rules).policies.insert(
        PolicyKind::PressGangs,
        PolicyDef {
            modifiers: vec![RecipientModifier::City(ProductionOrderPercent(
                ProductionOrderModifier {
                    conditions: Vec::new(),
                    selector: ProductionOrderSelector::Units(UnitSelector::Naval {
                        through: c6_sim::model::Era::Future,
                    }),
                    rate: OrderProductionRate(100),
                },
            ))],
            ..Default::default()
        },
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert(PolicyKind::PressGangs);
    let rate =
        unit_production_breakdown(&sim.rules, &sim.game, city, UnitKind::Galley, 103).unwrap();
    // The stock quote rounds 1.03 Production to 264 Q8 units and applies
    // the +100% policy and +25% Navigation School modifiers together.
    assert_eq!(rate.percent, 125);
    let modified_q8 = 264 * (256 + 256 + 64) / 256;
    assert_eq!(rate.amount, modified_q8 * 100 / 256);
    assert_eq!(
        rate.contributions
            .iter()
            .filter(|c| c.source == ProductionRuleSource::Building(BuildingKind::NavigationSchool))
            .count(),
        1
    );
    assert_eq!(
        unit_production_breakdown(&sim.rules, &sim.game, city, UnitKind::AircraftCarrier, 103)
            .unwrap()
            .percent,
        25
    );
    assert_eq!(
        unit_production_breakdown(&sim.rules, &sim.game, city, UnitKind::Warrior, 103)
            .unwrap()
            .percent,
        0
    );
    let item = Production::Unit(UnitKind::Galley.into());
    let price = query::purchase_cost(&sim.rules, &sim.game, actor, city, &item, false).unwrap();
    sim.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .remove(BuildingKind::NavigationSchool);
    assert_eq!(
        query::purchase_cost(&sim.rules, &sim.game, actor, city, &item, false),
        Some(price)
    );
    assert_eq!(
        unit_production_breakdown(&sim.rules, &sim.game, city, UnitKind::Galley, 103)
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
        d.buildings
            .set_pillaged(BuildingKind::NavigationSchool, state == 1);
        d.construction = if state == 2 {
            ConstructionStatus::Placed
        } else {
            ConstructionStatus::Complete
        };
        assert_eq!(terrain_science(&sim, city), 0);
        assert_eq!(
            unit_production_breakdown(&sim.rules, &sim.game, city, UnitKind::Galley, 100)
                .unwrap()
                .percent,
            0
        );
    }
    let d = sim.game.districts.get_mut(campus).unwrap();
    d.construction = ConstructionStatus::Complete;
    d.buildings
        .set_pillaged(BuildingKind::NavigationSchool, false);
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
        unit_production_breakdown(&sim.rules, &sim.game, city, UnitKind::Galley, 100)
            .unwrap()
            .percent,
        0
    );
    sim.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .remove(BuildingKind::NavigationSchool);
    sim.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .install(BuildingKind::University);
    assert_eq!(terrain_science(&sim, city), 0);
    assert_eq!(
        unit_production_breakdown(&sim.rules, &sim.game, city, UnitKind::Galley, 100)
            .unwrap()
            .percent,
        0
    );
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
        .get_mut(BuildingKind::NavigationSchool)
        .unwrap()
        .effects
        .clear();
    assert_eq!(terrain_science(&sim, city), 0);
    let mut definition = sim.rules.buildings[BuildingKind::NavigationSchool].clone();
    definition
        .effects
        .push(ordinary_content::BuildingEffect::SciencePerCoastLakePair(
            200,
        ));
    Arc::make_mut(&mut sim.rules)
        .buildings
        .insert(BuildingKind::Granary, definition);
    let d = sim.game.districts.get_mut(campus).unwrap();
    d.buildings.remove(BuildingKind::NavigationSchool);
    d.buildings.install(BuildingKind::Granary);
    assert_eq!(terrain_science(&sim, city), 400);
    let rules: Ruleset =
        serde_json::from_str(&serde_json::to_string(&*sim.rules).unwrap()).unwrap();
    assert_eq!(
        ordinary_content::ordinary_building_yields(&rules, &sim.game, city).science,
        400
    );
}
