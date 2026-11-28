use c6_sim::city_economy::FoodBank;
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::research::membership::CivicId;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    city_economy as economy,
    hex::Board,
    ids::*,
    model::{City, District, Game, Improvement, Plot, Terrain},
    query::{
        self,
        housing::{HousingContribution, HousingSource, breakdown},
    },
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::collections::BTreeSet;

fn fixture() -> (Ruleset, Game, PlayerId, CityId, [PlotId; 3]) {
    fixture_at(PlotId(65), false)
}

fn fixture_at(center: PlotId, wrap_x: bool) -> (Ruleset, Game, PlayerId, CityId, [PlotId; 3]) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    game.board = Board::new(12, 12, wrap_x, Plot::default());
    game.systems.geography.wonders.clear();
    let player = game.active_player;
    let plots = game.board.neighbors(center);
    let [intact, pillaged, foreign] = [plots[0], plots[1], plots[2]];
    for (id, is_pillaged, owner) in [
        (intact, false, Some(player)),
        (pillaged, true, Some(player)),
        (foreign, false, None),
    ] {
        let plot = game.board.get_mut(id).unwrap();
        plot.owner = owner;
        plot.improvement = Some(Improvement {
            kind: ImprovementKind::Farm,
            pillaged: is_pillaged,
        });
    }
    let city = game.cities.insert(City {
        owner: player,
        founder: player,
        plot: center,
        population: 1,
        loyalty: 100,
        territory: BTreeSet::from([center, intact, pillaged]),
        ..Default::default()
    });
    game.players.get_mut(player).unwrap().cities.push(city);
    game.board.get_mut(center).unwrap().city = Some(city);
    (rules, game, player, city, [intact, pillaged, foreign])
}

#[test]
fn unworked_third_ring_housing_drives_growth_across_the_map_seam() {
    let center = PlotId(60);
    let third_ring = PlotId(69);
    let fourth_ring = PlotId(68);
    let (rules, mut game, player, city, [near_farm, _, _]) = fixture_at(center, true);
    assert_eq!(game.board.distance(center, third_ring), Some(3));
    assert_eq!(game.board.distance(center, fourth_ring), Some(4));
    game.board.get_mut(near_farm).unwrap().improvement = None;
    let c = game.cities.get_mut(city).unwrap();
    c.population = 7;
    c.amenities_bonus = 4;
    for (id, improved) in [
        (PlotId(71), false),
        (PlotId(70), false),
        (third_ring, true),
        (fourth_ring, true),
    ] {
        c.territory.insert(id);
        let plot = game.board.get_mut(id).unwrap();
        plot.owner = Some(player);
        plot.improvement = improved.then(|| Improvement {
            kind: ImprovementKind::Farm,
            pillaged: false,
        });
    }
    assert!(!c.worked_plots.contains(&third_ring));
    assert_eq!(query::housing(&rules, &game, city), 2);
    let evaluation = breakdown(&rules, &game, city);
    assert_eq!(evaluation.hundredths, 250);
    assert!(evaluation.contributions.contains(&HousingContribution {
        source: HousingSource::Improvement(third_ring, ImprovementKind::Farm),
        hundredths: 50,
    }));
    assert_eq!(
        economy::improvement_housing_hundredths(&rules, &game, city),
        50
    );
    assert_eq!(economy::growth_percent(&rules, &game, city), 0);
    economy::advance_growth(&rules, &mut game, city, 1800);
    assert_eq!(game.cities.get(city).unwrap().food, FoodBank::default());

    game.board.get_mut(near_farm).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
        pillaged: false,
    });
    assert_eq!(query::housing(&rules, &game, city), 3);
    assert_eq!(breakdown(&rules, &game, city).hundredths, 300);
    assert_eq!(economy::growth_percent(&rules, &game, city), 25);
    economy::advance_growth(&rules, &mut game, city, 1800);
    assert_eq!(
        game.cities.get(city).unwrap().food,
        FoodBank::from_hundredths(100)
    );

    game.board
        .get_mut(third_ring)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(query::housing(&rules, &game, city), 2);
    assert_eq!(breakdown(&rules, &game, city).hundredths, 250);
    assert_eq!(economy::growth_percent(&rules, &game, city), 0);
    economy::advance_growth(&rules, &mut game, city, 1800);
    assert_eq!(
        game.cities.get(city).unwrap().food,
        FoodBank::from_hundredths(100)
    );
}

#[test]
fn fourth_ring_monastery_provides_colonialism_housing() {
    let (rules, mut game, player, city, _) = fixture();
    let fourth_ring = PlotId(69);
    let c = game.cities.get_mut(city).unwrap();
    assert_eq!(game.board.distance(c.plot, fourth_ring), Some(4));
    c.territory.insert(fourth_ring);
    let plot = game.board.get_mut(fourth_ring).unwrap();
    plot.owner = Some(player);
    plot.improvement = Some(Improvement {
        kind: ImprovementKind::Monastery,
        pillaged: false,
    });

    assert_eq!(breakdown(&rules, &game, city).hundredths, 250);
    game.players
        .get_mut(player)
        .unwrap()
        .civics
        .insert(CivicId::Colonialism);
    let evaluation = breakdown(&rules, &game, city);
    assert_eq!(evaluation.hundredths, 350);
    assert!(evaluation.contributions.contains(&HousingContribution {
        source: HousingSource::CityStateImprovement(fourth_ring, ImprovementKind::Monastery),
        hundredths: 100,
    }));
}

#[test]
fn building_housing_uses_current_district_inventory_and_coast() {
    let (rules, mut game, _, city, [harbor_plot, _, _]) = fixture();
    let mut harbor = District {
        city,
        plot: harbor_plot,
        kind: DistrictKind::Harbor,
        ..Default::default()
    };
    harbor.buildings.install(BuildingKind::Lighthouse);
    let harbor = game.districts.insert(harbor);
    game.cities.get_mut(city).unwrap().districts.push(harbor);
    let plot = game.board.get_mut(harbor_plot).unwrap();
    plot.district = Some(harbor);
    plot.terrain = Terrain::Coast;
    // This fixture tests seawater Coast, rather than an isolated freshwater lake.
    let ocean_edge = game
        .board
        .neighbors(harbor_plot)
        .into_iter()
        .find(|&id| id != game.cities.get(city).unwrap().plot)
        .unwrap();
    game.board.get_mut(ocean_edge).unwrap().terrain = Terrain::Ocean;

    let building = HousingSource::Building(harbor, BuildingKind::Lighthouse);
    let ability = HousingSource::BuildingAbility(BuildingKind::Lighthouse);
    let coastal = breakdown(&rules, &game, city);
    assert!(coastal.contributions.contains(&HousingContribution {
        source: building,
        hundredths: 100
    }));
    assert!(coastal.contributions.contains(&HousingContribution {
        source: ability,
        hundredths: 200
    }));

    let coastal_total = coastal.hundredths;
    game.board.get_mut(harbor_plot).unwrap().terrain = Terrain::Ocean;
    let ocean = breakdown(&rules, &game, city);
    assert_eq!(ocean.hundredths, coastal_total - 200);
    assert!(!ocean.contributions.iter().any(|c| c.source == ability));

    let ocean_total = ocean.hundredths;
    game.board.get_mut(harbor_plot).unwrap().terrain = Terrain::Coast;
    game.districts
        .get_mut(harbor)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Lighthouse, true);
    let pillaged = breakdown(&rules, &game, city);
    assert_eq!(pillaged.hundredths, ocean_total - 100);
    assert!(
        !pillaged
            .contributions
            .iter()
            .any(|c| c.source == building || c.source == ability)
    );
}
