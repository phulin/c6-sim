use c6_sim::city_economy::FoodBank;
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    city_economy as economy,
    civilization::traits::Trait,
    diplomacy::{CityState, CityStateCategory, CityStateIdentity, SuzerainAbility},
    hex::Board,
    ids::*,
    model::{City, District, Game, Improvement, Player, PlayerKind, Plot, Terrain},
    modifier::{Condition, Effect, Modifier, Target},
    ordinary_content::{CityCondition, PolicyEffect},
    query::{
        self,
        housing::{HousingContribution, HousingSource, WaterHousing, breakdown},
    },
    rules::{PolicyDef, Ruleset},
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
            kind: "farm".into(),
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
fn explains_stacked_housing_and_recomputes_when_water_and_ownership_change() {
    let (mut rules, mut game, player, city, [farm, pillaged, foreign]) = fixture();
    rules.policies.insert(
        "local_zoning".into(),
        PolicyDef {
            effects: vec![PolicyEffect::Housing(CityCondition::All, 2)],
            ..Default::default()
        },
    );
    let city_state = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    game.systems.diplomacy.city_states.insert(
        city_state,
        CityState {
            identity: CityStateIdentity::Other("mohenjo_daro".into()),
            category: CityStateCategory::Cultural,
            quests: Default::default(),
        },
    );
    let owner = game.players.get_mut(player).unwrap();
    owner.civilization = "maya".into();
    owner.leader = "lady_six_sky".into();
    owner.envoys.insert(city_state, 3);
    owner
        .policies
        .extend(["local_zoning".into(), "insulae".into()]);
    owner.civics.insert("games_and_recreation".into());
    configuration_fixture::neutral_government(&mut rules, &mut game, player, [0, 2, 0, 0]);
    let c = game.cities.get_mut(city).unwrap();
    c.housing_bonus = 1;
    c.modifiers.extend([
        Modifier {
            target: Target::City,
            condition: Condition::PopulationAtLeast(1),
            effect: Effect::Housing(1),
        },
        Modifier {
            target: Target::City,
            condition: Condition::PopulationAtLeast(10),
            effect: Effect::Housing(20),
        },
        Modifier {
            target: Target::Player,
            condition: Condition::Always,
            effect: Effect::Housing(30),
        },
    ]);
    // A territory entry alone does not authorize the catalog improvement housing.
    c.territory.insert(foreign);
    // The Mayab terrain-ownership approximation applies to every intact farm in
    // territory. Use a foreign pasture to isolate the ordinary ownership check.
    game.board
        .get_mut(foreign)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .kind = "pasture".into();

    let rng = serde_json::to_vec(&game.rng).unwrap();
    let dry = breakdown(&rules, &game, city);
    let has = |source, hundredths| {
        dry.contributions
            .contains(&HousingContribution { source, hundredths })
    };
    assert!(has(HousingSource::Water(WaterHousing::Dry), 200));
    assert!(has(
        HousingSource::CityState(SuzerainAbility::MohenjoDaro),
        300
    ));
    assert!(has(HousingSource::Improvement(farm, "farm"), 50));
    assert!(has(HousingSource::Policy("local_zoning"), 200));
    assert!(!dry.contributions.iter().any(|c| match c.source {
        HousingSource::Policy("insulae") => true,
        HousingSource::Improvement(id, _) => id == pillaged || id == foreign,
        _ => false,
    }));
    assert_eq!(dry.whole, 10);
    assert_eq!(dry.hundredths, 1050);
    assert_eq!(
        dry.contributions.iter().map(|c| c.hundredths).sum::<i64>(),
        1050
    );
    assert_eq!(query::housing(&rules, &game, city), dry.whole);
    assert_eq!(
        economy::housing_hundredths(&rules, &game, city),
        dry.hundredths
    );

    let center = game.cities.get(city).unwrap().plot;
    game.board.get_mut(center).unwrap().river = true;
    game.board.get_mut(foreign).unwrap().owner = Some(player);
    let river = breakdown(&rules, &game, city);
    assert_eq!(river.hundredths, 800);
    assert!(river.contributions.contains(&HousingContribution {
        source: HousingSource::CivilizationTrait(Trait::Mayab),
        hundredths: -300,
    }));
    assert!(river.contributions.contains(&HousingContribution {
        source: HousingSource::Improvement(foreign, "pasture"),
        hundredths: 50,
    }));
    assert!(river.contributions.contains(&HousingContribution {
        source: HousingSource::Water(WaterHousing::River),
        hundredths: 500,
    }));
    assert!(
        !river
            .contributions
            .iter()
            .any(|c| c.source == HousingSource::CityState(SuzerainAbility::MohenjoDaro))
    );
    assert_eq!(serde_json::to_vec(&game.rng).unwrap(), rng);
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
            kind: "farm".into(),
            pillaged: false,
        });
    }
    assert!(!c.worked_plots.contains(&third_ring));
    assert_eq!(query::housing(&rules, &game, city), 2);
    let evaluation = breakdown(&rules, &game, city);
    assert_eq!(evaluation.hundredths, 250);
    assert!(evaluation.contributions.contains(&HousingContribution {
        source: HousingSource::Improvement(third_ring, "farm"),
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
        kind: "farm".into(),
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
        kind: "monastery".into(),
        pillaged: false,
    });

    assert_eq!(breakdown(&rules, &game, city).hundredths, 250);
    game.players
        .get_mut(player)
        .unwrap()
        .civics
        .insert("colonialism".into());
    let evaluation = breakdown(&rules, &game, city);
    assert_eq!(evaluation.hundredths, 350);
    assert!(evaluation.contributions.contains(&HousingContribution {
        source: HousingSource::CityStateImprovement(fourth_ring, "monastery"),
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
    harbor.buildings.install("lighthouse".into());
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

    let building = HousingSource::Building(harbor, "lighthouse");
    let ability = HousingSource::BuildingAbility("lighthouse");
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
        .set_pillaged("lighthouse", true);
    let pillaged = breakdown(&rules, &game, city);
    assert_eq!(pillaged.hundredths, ocean_total - 100);
    assert!(
        !pillaged
            .contributions
            .iter()
            .any(|c| c.source == building || c.source == ability)
    );
}

#[test]
fn signed_custom_improvement_housing_preserves_legacy_remainder() {
    let (mut rules, game, _, city, [farm, _, _]) = fixture();
    rules
        .improvements
        .get_mut("farm")
        .unwrap()
        .housing_hundredths = -50;
    let evaluation = breakdown(&rules, &game, city);
    assert_eq!((evaluation.whole, evaluation.hundredths), (2, 250));
    assert_eq!(
        economy::improvement_housing_hundredths(&rules, &game, city),
        -50
    );
    assert!(evaluation.contributions.contains(&HousingContribution {
        source: HousingSource::Improvement(farm, "farm"),
        hundredths: -50,
    }));
    assert!(evaluation.contributions.contains(&HousingContribution {
        source: HousingSource::ImprovementRounding,
        hundredths: 100,
    }));
}

#[test]
fn missing_city_center_preserves_legacy_fractional_housing() {
    let (rules, mut game, _, city, _) = fixture();
    game.cities.get_mut(city).unwrap().plot = PlotId(u32::MAX);
    assert_eq!(query::housing(&rules, &game, city), 0);
    assert_eq!(economy::housing_hundredths(&rules, &game, city), 50);
    assert_eq!(
        economy::improvement_housing_hundredths(&rules, &game, city),
        50
    );
}
