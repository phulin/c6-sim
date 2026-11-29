use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::membership::TechnologyId;
use c6_sim::{
    Simulator, culture,
    hex::Board,
    ids::*,
    model::{City, District, Feature, Game, Improvement, Plot, Terrain},
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value},
    ordinary_content::{self as ordinary, BuildingEffect::*, PolicyEffect},
    query,
    rules::{FlightTourismSource, Ruleset},
    setup::{GameConfig, new_game},
    yields::Yields,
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
        kind: DistrictKind::CityCenter,
        plot: PlotId(0),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    (rules, game, city, district)
}

#[test]
fn custom_building_plot_rules_follow_assignment_when_composing_worked_yields_and_flight() {
    let (mut rules, mut game, city, district) = fixture();
    let actor = PlayerId(0);
    let player = game.players.get_mut(actor).unwrap();
    player.cities.push(city);
    player.technologies.insert(TechnologyId::Flight);
    rules
        .improvements
        .get_mut(ImprovementKind::Farm)
        .unwrap()
        .flight_tourism_source = Some(FlightTourismSource::Culture);
    let mut custom = rules.buildings[BuildingKind::Monument].clone();
    custom.modifier_rules = [
        (RecipientKind::PlotInCityContext, 137),
        (RecipientKind::Plot, 200),
    ]
    .map(|(recipient, culture)| Rule {
        recipient,
        conditions: vec![RecipientCondition::OperatingImprovement(
            ImprovementKind::Farm,
        )],
        operations: vec![Operation::Add(Value::Culture(culture))],
    })
    .into();
    rules.buildings.insert(BuildingKind::Granary, custom);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install(BuildingKind::Granary);
    let plot = PlotId(9);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(actor);
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    assert_eq!(
        ordinary::ordinary_building_plot_yields(&rules, &game, city, plot).culture,
        137
    );
    assert_eq!(
        query::worked_plot_yields(&rules, &game, city, plot),
        Yields::ZERO
    );
    let baseline = culture::tourism_sources_in_city(&rules, &game, actor, city).secular;
    game.cities.get_mut(city).unwrap().territory.insert(plot);
    assert_eq!(
        query::worked_plot_yields(&rules, &game, city, plot).culture,
        337
    );
    assert_eq!(
        culture::tourism_sources_in_city(&rules, &game, actor, city).secular - baseline,
        337
    );

    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Granary, true);
    assert_eq!(
        culture::tourism_sources_in_city(&rules, &game, actor, city).secular,
        baseline
    );

    // Stock plot bonuses share the worked-plot rules used by the custom definitions above.
    game.districts.get_mut(district).unwrap().buildings.extend([
        BuildingKind::Lighthouse,
        BuildingKind::Shipyard,
        BuildingKind::Seaport,
        BuildingKind::Zoo,
        BuildingKind::WaterMill,
    ]);
    let coast = PlotId(1);
    let coast_bonus = Yields {
        food: 100,
        production: 100,
        gold: 200,
        ..Yields::ZERO
    };
    assert_eq!(
        ordinary::ordinary_building_plot_yields(&rules, &game, city, coast),
        coast_bonus
    );
    assert_eq!(
        query::worked_plot_yields(&rules, &game, city, coast),
        Yields::ZERO
    );
    game.board.get_mut(coast).unwrap().owner = Some(actor);
    game.cities.get_mut(city).unwrap().territory.insert(coast);
    assert_eq!(
        query::worked_plot_yields(&rules, &game, city, coast),
        query::tile_yields(&rules, &game, coast) + coast_bonus
    );
    game.board.get_mut(coast).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::FishingBoats,
        pillaged: true,
    });
    let coast_bonus = Yields {
        production: 0,
        ..coast_bonus
    };
    assert_eq!(
        ordinary::ordinary_building_plot_yields(&rules, &game, city, coast),
        coast_bonus
    );
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Lighthouse, true);
    assert_eq!(
        ordinary::ordinary_building_plot_yields(&rules, &game, city, coast),
        Yields {
            food: 0,
            ..coast_bonus
        }
    );

    let farm = PlotId(20);
    let tile = game.board.get_mut(farm).unwrap();
    tile.resource = Some(ResourceKind::Wheat);
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    assert_eq!(
        ordinary::ordinary_building_plot_yields(&rules, &game, city, farm).food,
        100
    );
    game.board
        .get_mut(farm)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(
        ordinary::ordinary_building_plot_yields(&rules, &game, city, farm).food,
        0
    );
    game.board
        .get_mut(farm)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = false;
    game.board.get_mut(farm).unwrap().resource = Some(ResourceKind::Iron);
    assert_eq!(
        ordinary::ordinary_building_plot_yields(&rules, &game, city, farm).food,
        0
    );
    for (feature, science) in [
        (Feature::Rainforest, 100),
        (Feature::Marsh, 100),
        (Feature::Woods, 0),
    ] {
        game.board.get_mut(farm).unwrap().feature = Some(feature);
        assert_eq!(
            ordinary::ordinary_building_plot_yields(&rules, &game, city, farm).science,
            science
        );
    }
    game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(
        ordinary::ordinary_building_plot_yields(&rules, &game, city, coast),
        Yields {
            food: 0,
            ..coast_bonus
        }
    );
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .pillage_all();
    assert_eq!(
        ordinary::ordinary_building_plot_yields(&rules, &game, city, coast),
        Yields::ZERO
    );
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
fn powered_building_yield_modifiers_require_local_additive_yields() {
    use RecipientCondition::{SameCity, SameOwner, SourceCityPowered, WithinRadius};

    let mut rules = Ruleset::stock();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let local = Rule {
        recipient: RecipientKind::City,
        conditions: vec![SourceCityPowered, SameCity, SameOwner],
        operations: vec![
            Operation::Add(Value::Food(100)),
            Operation::Add(Value::Faith(200)),
        ],
    };
    let valid = |rules: &mut Ruleset, rule| {
        rules
            .buildings
            .get_mut(BuildingKind::ResearchLab)
            .unwrap()
            .modifier_rules = vec![rule];
        Simulator::new(Arc::new(rules.clone()), game.clone()).is_ok()
    };
    assert!(valid(&mut rules, local.clone()));
    for rule in [
        Rule {
            conditions: vec![SameOwner, WithinRadius(6), SourceCityPowered],
            ..local.clone()
        },
        Rule {
            conditions: vec![SameCity, SameOwner, SourceCityPowered, SourceCityPowered],
            ..local.clone()
        },
        Rule {
            operations: vec![Operation::AddPercent(Value::Food(100))],
            ..local.clone()
        },
        Rule {
            recipient: RecipientKind::Plot,
            ..local
        },
    ] {
        assert!(!valid(&mut rules, rule));
    }
}

#[test]
fn regional_building_policy_requires_a_known_building_and_a_regional_amenity_rule() {
    let mut rules = Ruleset::stock();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    for (building, rule) in [
        (BuildingKind::Palace, regional_rule(6, 1)),
        (
            BuildingKind::Stadium,
            Rule {
                conditions: vec![RecipientCondition::SameCity],
                ..regional_rule(6, 1)
            },
        ),
    ] {
        let effect = rules
            .policies
            .get_mut(PolicyKind::SportsMedia)
            .unwrap()
            .effects
            .iter_mut()
            .find(|effect| matches!(effect, PolicyEffect::RegionalBuildingModifier { .. }))
            .unwrap();
        *effect = PolicyEffect::RegionalBuildingModifier {
            building: building.into(),
            rule,
        };
        let error = Simulator::new(Arc::new(rules.clone()), game.clone())
            .err()
            .unwrap();
        assert!(
            error
                .to_string()
                .contains("invalid policy effect: sports_media")
        );
    }
}

#[test]
fn custom_regional_amenities_use_installed_values_and_damage() {
    let (mut rules, mut game, source, district) = fixture();
    let mut custom = rules.buildings[BuildingKind::Zoo].clone();
    custom.modifier_rules.clear();
    custom.effects = vec![RegionalAmenities {
        radius: 2,
        amount: 7,
    }];
    rules.buildings.insert(BuildingKind::Granary, custom);
    let admission_game = new_game(&rules, GameConfig::default()).unwrap();
    assert!(Simulator::new(Arc::new(rules.clone()), admission_game).is_ok());
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install(BuildingKind::Granary);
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
        .get_mut(BuildingKind::Granary)
        .unwrap()
        .effects
        .clear();
    assert_eq!(
        ordinary::ordinary_building_amenities(&rules, &game, target),
        0
    );
    rules
        .buildings
        .get_mut(BuildingKind::Granary)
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
