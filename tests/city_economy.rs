use c6_sim::{
    city_economy::{self as economy, Command, HappinessLevel},
    diplomacy::loyalty_breakdown,
    engine::{Command as EngineCommand, Simulator},
    ids::*,
    model::*,
    modifier::{Condition, Effect, Modifier, Target},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    yields::Yields,
};
use std::{collections::BTreeSet, sync::Arc};
fn fixture() -> (Ruleset, Game, PlayerId, CityId) {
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
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, EngineCommand::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, found).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    (rules, sim.game, actor, city)
}
#[test]
fn cultural_expansion_escalates_and_serializes_without_changing_civic_progress() {
    let (rules, mut game, actor, city) = fixture();
    let before = game.cities.get(city).unwrap().territory.clone();
    let civic = game.players.get(actor).unwrap().civic_research.clone();
    let rng = serde_json::to_string(&game.rng).unwrap();
    economy::advance_borders(&rules, &mut game, city, 1000);
    let c = game.cities.get(city).unwrap();
    assert_eq!(c.territory.len(), before.len() + 1);
    for p in c.territory.difference(&before) {
        assert_eq!(game.board.get(*p).unwrap().owner, Some(actor));
    }
    let s = &game.systems.city_economy.cities[&city];
    assert_eq!(s.culture_tiles, 1);
    assert_eq!(s.border_culture, 0);
    assert!(economy::border_culture_threshold(1) > economy::border_culture_threshold(0));
    assert_eq!(game.players.get(actor).unwrap().civic_research, civic);
    assert_eq!(serde_json::to_string(&game.rng).unwrap(), rng);
    let restored: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    assert_eq!(restored.systems.city_economy.cities[&city].culture_tiles, 1);
    economy::validate_state(&rules, &restored).unwrap();
}
#[test]
fn purchase_is_explicit_connected_and_insufficient_gold_does_not_mutate() {
    let (rules, mut game, actor, city) = fixture();
    let plot = game
        .board
        .ids()
        .find(|p| economy::eligible_border_tile(&game, city, *p, 3))
        .unwrap();
    let command = Command::BuyTile { city, plot };
    game.players.get_mut(actor).unwrap().gold = 0;
    let before = serde_json::to_string(&game).unwrap();
    assert!(economy::validate(&rules, &game, actor, &command).is_err());
    assert_eq!(serde_json::to_string(&game).unwrap(), before);
    let cost = economy::tile_purchase_cost(&rules, &game, city, plot).unwrap();
    assert!(cost >= 5000);
    game.players.get_mut(actor).unwrap().gold = cost;
    economy::validate(&rules, &game, actor, &command).unwrap();
    economy::apply(&rules, &mut game, actor, command);
    assert_eq!(game.players.get(actor).unwrap().gold, 0);
    assert!(game.cities.get(city).unwrap().territory.contains(&plot));
    assert_eq!(game.board.get(plot).unwrap().owner, Some(actor));
    assert!(economy::validate(&rules, &game, actor, &Command::BuyTile { city, plot }).is_err());
    let far = game
        .board
        .ids()
        .find(|p| {
            game.board
                .distance(game.cities.get(city).unwrap().plot, *p)
                .unwrap()
                > 3
        })
        .unwrap();
    assert!(economy::tile_purchase_cost(&rules, &game, city, far).is_none());
}
#[test]
fn amenity_demand_counts_the_first_two_citizens_and_the_palace_supplies_two() {
    let (rules, mut game, actor, city) = fixture();
    assert_eq!(game.cities.get(city).unwrap().population, 1);
    assert_eq!(query::amenities(&rules, &game, city), 1);
    assert_eq!(
        query::happiness(&rules, &game, city),
        HappinessLevel::Content
    );

    for (population, demand) in [(1, 1), (2, 1), (3, 2), (4, 2), (5, 3), (6, 3)] {
        game.cities.get_mut(city).unwrap().population = population;
        game.players.get_mut(actor).unwrap().capital = Some(city);
        assert_eq!(query::amenities(&rules, &game, city), 2 - demand);
        game.players.get_mut(actor).unwrap().capital = None;
        assert_eq!(query::amenities(&rules, &game, city), -demand);
    }
}

#[test]
fn happiness_bands_adjust_non_food_yields_and_positive_surplus_once() {
    use HappinessLevel::*;

    let (rules, mut game, _, city) = fixture();
    let c = game.cities.get_mut(city).unwrap();
    c.housing_bonus = 20;
    c.modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::FlatYields(Yields {
            food: 500,
            faith: 137,
            ..Yields::ZERO
        }),
    });
    let initial_balance = query::amenities(&rules, &game, city);
    assert_eq!(query::happiness(&rules, &game, city), Content);
    let content_yields = query::city_yields(&rules, &game, city);
    let surplus = content_yields.food - 200;
    assert!(surplus > 0);
    for (balance, level, yields_percent, growth_percent) in [
        (-8, Revolt, 60, 0),
        (-7, Revolt, 60, 0),
        (-6, Unrest, 70, 0),
        (-5, Unrest, 70, 0),
        (-4, Unhappy, 80, 70),
        (-3, Unhappy, 80, 70),
        (-2, Displeased, 90, 85),
        (-1, Displeased, 90, 85),
        (0, Content, 100, 100),
        (2, Content, 100, 100),
        (3, Happy, 110, 110),
        (4, Happy, 110, 110),
        (5, Ecstatic, 120, 120),
        (6, Ecstatic, 120, 120),
    ] {
        let c = game.cities.get_mut(city).unwrap();
        c.amenities_bonus = balance - initial_balance;
        c.food = 0;
        assert_eq!(query::happiness(&rules, &game, city), level);
        let yields = query::city_yields(&rules, &game, city);
        assert_eq!(
            yields,
            Yields {
                food: content_yields.food,
                ..content_yields.scale_percent(yields_percent)
            },
            "{level:?}"
        );
        assert_eq!(economy::growth_percent(&rules, &game, city), growth_percent);
        assert!(economy::advance_growth(&rules, &mut game, city, yields.food).is_empty());
        assert_eq!(
            game.cities.get(city).unwrap().food,
            surplus * growth_percent / 100
        );
    }
}

#[test]
fn arena_amenities_raise_the_happiness_contribution_to_loyalty() {
    let (rules, mut game, _, city) = fixture();
    let plot = query::workable_plots_with_rules(&rules, &game, city)
        .into_iter()
        .find(|plot| *plot != game.cities.get(city).unwrap().plot)
        .unwrap();
    let entertainment = game.districts.insert(District {
        city,
        plot,
        kind: "entertainment_complex".into(),
        ..District::default()
    });
    game.board.get_mut(plot).unwrap().district = Some(entertainment);
    game.cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(entertainment);

    assert_eq!(
        query::happiness(&rules, &game, city),
        HappinessLevel::Content
    );
    let before = loyalty_breakdown(&rules, &game, city);
    assert_eq!(before.happiness, 0);

    game.districts
        .get_mut(entertainment)
        .unwrap()
        .buildings
        .install("arena".into());
    assert_eq!(query::happiness(&rules, &game, city), HappinessLevel::Happy);
    let after = loyalty_breakdown(&rules, &game, city);
    assert_eq!(after.happiness, 3);
    assert_eq!(after.total(), before.total() + 3);
}

#[test]
fn food_threshold_and_half_housing_growth_boundaries() {
    assert_eq!(economy::growth_threshold(1), 1500);
    assert_eq!(economy::growth_threshold(2), 2400);
    assert_eq!(economy::growth_threshold(3), 3382);
    let (rules, mut game, actor, city) = fixture();
    game.players.get_mut(actor).unwrap().capital = None;
    let center = game.cities.get(city).unwrap().plot;
    game.board.get_mut(center).unwrap().river = false;
    for plot in game.board.neighbors(center) {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    }
    // Strip inherited housing and amenity sources, keep center only.
    let c = game.cities.get_mut(city).unwrap();
    c.districts.clear();
    c.territory = BTreeSet::from([center]);
    c.modifiers.clear();
    c.housing_bonus = 0;
    c.population = 1;
    c.food = 1499;
    c.amenities_bonus = 1;
    assert_eq!(economy::growth_percent(&rules, &game, city), 50);
    economy::advance_growth(&rules, &mut game, city, 202);
    assert_eq!(game.cities.get(city).unwrap().population, 2);
    assert_eq!(game.cities.get(city).unwrap().food, 0);
    assert_eq!(economy::growth_percent(&rules, &game, city), 25);
    game.cities.get_mut(city).unwrap().population = 7;
    assert_eq!(economy::growth_percent(&rules, &game, city), 0);
    economy::advance_growth(&rules, &mut game, city, 2000);
    assert_eq!(game.cities.get(city).unwrap().population, 7);
}
#[test]
fn tile_locks_survive_focus_change_and_specialists_consume_citizens() {
    let (rules, mut game, actor, city) = fixture();
    game.cities.get_mut(city).unwrap().population = 2;
    let center = game.cities.get(city).unwrap().plot;
    let tile = c6_sim::query::workable_plots(&game, city)
        .into_iter()
        .find(|p| *p != center)
        .unwrap();
    let command = Command::LockTile {
        city,
        plot: tile,
        locked: true,
    };
    economy::validate(&rules, &game, actor, &command).unwrap();
    economy::apply(&rules, &mut game, actor, command);
    game.cities.get_mut(city).unwrap().focus = CitizenFocus::Science;
    economy::assign_citizens(&rules, &mut game, city);
    assert!(game.cities.get(city).unwrap().worked_plots.contains(&tile));
    let district = game.districts.insert(District {
        fortification: None,
        layout: Default::default(),
        city,
        kind: "campus".into(),
        plot: center,
        buildings: ["library".into()].into(),
        pillaged: false,
        construction: Default::default(),
        construction_cost: 0,
        construction_cost_is_fixed: false,
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    let command = Command::AssignSpecialists {
        city,
        district,
        count: 1,
    };
    economy::validate(&rules, &game, actor, &command).unwrap();
    economy::apply(&rules, &mut game, actor, command);
    assert_eq!(economy::citizen_tiles(&rules, &game, city), vec![tile]);
    assert_eq!(economy::specialist_yields(&rules, &game, city).science, 200);
    assert!(
        economy::validate(
            &rules,
            &game,
            actor,
            &Command::AssignSpecialists {
                city,
                district,
                count: 2
            }
        )
        .is_err()
    );
    let command = Command::AssignSpecialists {
        city,
        district,
        count: 0,
    };
    economy::apply(&rules, &mut game, actor, command);
    assert_eq!(economy::citizen_tiles(&rules, &game, city).len(), 2);
    assert_eq!(economy::specialist_yields(&rules, &game, city).science, 0);
}
#[test]
fn improvement_housing_counts_halves_and_ignores_pillage() {
    let (rules, mut game, _, city) = fixture();
    let tiles: Vec<_> = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .take(2)
        .collect();
    for p in &tiles {
        game.board.get_mut(*p).unwrap().improvement = Some(Improvement {
            kind: "farm".into(),
            pillaged: false,
        });
    }
    assert_eq!(
        economy::improvement_housing_hundredths(&rules, &game, city),
        100
    );
    game.board
        .get_mut(tiles[0])
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(
        economy::improvement_housing_hundredths(&rules, &game, city),
        50
    );
    assert_eq!(economy::housing_hundredths(&rules, &game, city) % 100, 50);
}

#[test]
fn center_is_automatic_once_and_population_yields_use_fractional_rates() {
    let (rules, mut game, actor, city) = fixture();
    let territory: Vec<_> = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .collect();
    for id in territory {
        let p = game.board.get_mut(id).unwrap();
        p.terrain = Terrain::Desert;
        p.hills = false;
        p.feature = None;
        p.resource = None;
        p.improvement = None;
    }
    let p = game.players.get_mut(actor).unwrap();
    p.civilization.clear();
    p.leader.clear();
    p.policies.clear();
    p.government.clear();
    p.modifiers.clear();
    p.capital = None;
    let c = game.cities.get_mut(city).unwrap();
    c.districts.clear();
    c.modifiers.clear();
    c.worked_plots.insert(c.plot);

    for (population, culture) in [(1, 20), (4, 110), (5, 150), (6, 170), (10, 300), (11, 320)] {
        let c = game.cities.get_mut(city).unwrap();
        c.population = population;
        c.amenities_bonus = population.div_ceil(2) as i32;
        let yields = query::city_yields(&rules, &game, city);
        assert_eq!(yields.food, 200);
        assert_eq!(yields.production, 100);
        assert_eq!(yields.science, population as i32 * 50);
        assert_eq!(yields.culture, culture, "population {population}");
    }

    game.players.get_mut(actor).unwrap().capital = Some(city);
    let capital_yields = query::city_yields(&rules, &game, city);
    assert_eq!(capital_yields.science, 750);
    assert_eq!(capital_yields.culture, 420);
    assert!(
        !economy::citizen_tiles(&rules, &game, city).contains(&game.cities.get(city).unwrap().plot)
    );
}

#[test]
fn specialty_capacity_and_cost_follow_population_and_research() {
    let (rules, mut game, actor, city) = fixture();
    assert_eq!(economy::specialty_district_cap(1), 1);
    assert_eq!(economy::specialty_district_cap(3), 1);
    assert_eq!(economy::specialty_district_cap(4), 2);
    assert_eq!(economy::specialty_district_cap(7), 3);
    game.players.get_mut(actor).unwrap().technologies.clear();
    game.players.get_mut(actor).unwrap().civics.clear();
    let base = economy::district_cost(&rules, &game, city, "campus").unwrap();
    assert_eq!(base, rules.districts["campus"].cost);
    game.players.get_mut(actor).unwrap().technologies =
        rules.technologies.keys().cloned().collect();
    assert_eq!(
        economy::district_cost(&rules, &game, city, "campus"),
        Some(base * 10)
    );
    assert_eq!(
        economy::district_cost(&rules, &game, city, "city_center"),
        Some(rules.districts["city_center"].cost)
    );
}

#[test]
fn semantic_pantheon_and_wonder_bonuses_change_their_actual_growth_counters() {
    let (rules, mut game, actor, city) = fixture();
    game.players.get_mut(actor).unwrap().pantheon = Some("religious_settlements".into());
    economy::advance_borders(&rules, &mut game, city, 100);
    assert_eq!(game.systems.city_economy.cities[&city].border_culture, 115);
    game.players.get_mut(actor).unwrap().pantheon = None;
    game.cities.get_mut(city).unwrap().housing_bonus = 20;
    let base = economy::growth_percent(&rules, &game, city);
    game.players.get_mut(actor).unwrap().pantheon = Some("fertility_rites".into());
    assert_eq!(
        economy::growth_percent(&rules, &game, city),
        base * 110 / 100
    );
    game.world.wonders.insert("hanging_gardens".into(), city);
    assert_eq!(
        economy::growth_percent(&rules, &game, city),
        base * 125 / 100
    );
}

#[test]
fn population_food_threshold_scales_saved_speed_and_preserves_standard() {
    let (_, mut game, _, _) = fixture();
    for (speed, first, third) in [
        (0, 1500, 3382),
        (50, 750, 1691),
        (67, 1005, 2265),
        (100, 1500, 3382),
        (150, 2250, 5073),
        (300, 4500, 10146),
        (1, 15, 33),
        (1000, 15000, 33820),
    ] {
        game.systems.environment.speed_percent = speed;
        assert_eq!(economy::growth_threshold_for_game(&game, 1), first);
        assert_eq!(economy::growth_threshold_for_game(&game, 3), third);
        assert_eq!(
            economy::growth_threshold_for_game(&game, u32::MAX),
            i32::MAX
        );
        if speed == 0 || speed == 100 {
            for population in 0..100 {
                assert_eq!(
                    economy::growth_threshold_for_game(&game, population),
                    economy::growth_threshold(population)
                );
            }
        }
    }
}

#[test]
fn population_growth_clears_speed_threshold_and_retains_overflow() {
    let (rules, original, _, city) = fixture();
    for (speed, threshold) in [
        (0, 1500),
        (50, 750),
        (67, 1005),
        (100, 1500),
        (150, 2250),
        (300, 4500),
    ] {
        let mut game = original.clone();
        game.systems.environment.speed_percent = speed;
        let c = game.cities.get_mut(city).unwrap();
        c.population = 1;
        c.housing_bonus = 100;
        c.food = threshold - 2;
        assert_eq!(economy::growth_percent(&rules, &game, city), 100);
        // Citizen consumption stays 200: one surplus hundredth stops below threshold.
        assert!(economy::advance_growth(&rules, &mut game, city, 201).is_empty());
        assert_eq!(game.cities.get(city).unwrap().population, 1);
        assert_eq!(game.cities.get(city).unwrap().food, threshold - 1);
        economy::advance_growth(&rules, &mut game, city, 208);
        assert_eq!(game.cities.get(city).unwrap().population, 2);
        assert_eq!(game.cities.get(city).unwrap().food, 7);

        // A very large credit still adds only one citizen and banks the remainder.
        let next_threshold = economy::growth_threshold_for_game(&game, 2);
        let surplus = next_threshold * 3;
        economy::advance_growth(&rules, &mut game, city, 400 + surplus);
        assert_eq!(game.cities.get(city).unwrap().population, 3);
        assert_eq!(
            game.cities.get(city).unwrap().food,
            7 + surplus - next_threshold
        );
    }
}

#[test]
fn starvation_and_growth_modifiers_do_not_scale_with_speed() {
    let (rules, mut original, _, city) = fixture();
    let c = original.cities.get_mut(city).unwrap();
    c.population = 3;
    c.food = 1;
    let expected_percent = economy::growth_percent(&rules, &original, city);
    for speed in [0, 50, 67, 100, 150, 300] {
        let mut game = original.clone();
        game.systems.environment.speed_percent = speed;
        assert_eq!(
            economy::growth_percent(&rules, &game, city),
            expected_percent
        );
        economy::advance_growth(&rules, &mut game, city, 598);
        assert_eq!(game.cities.get(city).unwrap().population, 2);
        assert_eq!(game.cities.get(city).unwrap().food, 0);
    }
}
