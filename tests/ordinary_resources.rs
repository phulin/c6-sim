//! Public-description catalog checks through ordinary simulator entry points.
use c6_sim::model::UnitKind;
use c6_sim::model::ResourceKind;
use crate::adjacent_worker::adjacent_worker;
use c6_sim::model::ImprovementKind;
use c6_sim::{
    MovementPoints, Simulator, city_economy,
    engine::Command,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Plot, Terrain},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::{collections::BTreeSet, sync::Arc};
fn fixture(resource: ResourceKind) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    let (mut sim, actor, city, builder, plot) = adjacent_worker(
        UnitKind::Builder,
        3,
        Plot {
            terrain: Terrain::Grassland,
            resource: Some(resource),
            ..Default::default()
        },
    );
    if let Some(harvest) = sim.rules.resources[resource].harvest.as_ref() {
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert(harvest.technology.clone());
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, city, builder, plot)
}

#[test]
fn maize_improvement_water_mill_and_explicit_gold_harvest_use_installed_rules() {
    let (mut sim, actor, city, builder, plot) = fixture(ResourceKind::Maize);
    let base = query::worked_plot_yields(&sim.rules, &sim.game, city, plot);
    assert_eq!(base.gold, 200);
    sim.execute(
        actor,
        Command::ImproveTile {
            builder,
            plot,
            improvement: ImprovementKind::Farm,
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
        .install(c6_sim::model::BuildingKind::WaterMill);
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
            if let Some(key) = tile.resource {
                assert!(
                    rules.resources[key].can_generate_on(tile),
                    "{key} on {tile:?}"
                );
                observed.insert(key.to_owned());
            }
        }
    }
    for key in [
        ResourceKind::Maize,
        ResourceKind::Honey,
        ResourceKind::Amber,
        ResourceKind::Citrus,
        ResourceKind::Cocoa,
        ResourceKind::Dyes,
        ResourceKind::Jade,
        ResourceKind::Mercury,
        ResourceKind::Olives,
        ResourceKind::Salt,
        ResourceKind::Tobacco,
        ResourceKind::Truffles,
        ResourceKind::Turtles,
        ResourceKind::Wine,
    ] {
        assert!(observed.contains(&key), "never generated {key}");
    }
}

#[test]
fn malformed_placement_metadata_rejects_at_the_rules_boundary() {
    let (sim, _, _, _, _) = fixture(ResourceKind::Maize);
    for invalid in [vec![], vec![Terrain::Ocean]] {
        let mut rules = (*sim.rules).clone();
        rules
            .resources
            .get_mut(ResourceKind::Maize)
            .unwrap()
            .placement[0]
            .terrains = invalid;
        assert!(Simulator::new(Arc::new(rules), sim.game.clone()).is_err());
    }
}
