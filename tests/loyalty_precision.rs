#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::{
    civilization::traits,
    culture::CityBonusKind,
    diplomacy,
    ids::PlayerId,
    model::{City, PlayerKind},
};

#[test]
fn fractional_loyalty_survives_until_exactly_zero() {
    let (mut sim, city, rival_city, _, _) = support::fixture();
    let rules = &sim.rules;
    let game = &mut sim.game;
    let owner = PlayerId(0);
    let distance = game
        .board
        .distance(
            game.cities.get(city).unwrap().plot,
            game.cities.get(rival_city).unwrap().plot,
        )
        .unwrap();
    assert!(distance < 10);
    // At least 5.5 foreign citizen pressure against the city's four.
    game.cities.get_mut(rival_city).unwrap().population = 55 / (10 - distance);
    let forecast = diplomacy::loyalty_breakdown(rules, game, city);
    let delta = forecast.total_units();
    assert!(delta < 0);
    assert_ne!(forecast.population_fraction, 0);
    game.cities
        .get_mut(city)
        .unwrap()
        .set_loyalty_units(-delta + 1);

    let forecast = diplomacy::loyalty_breakdown(rules, game, city);
    assert_eq!(forecast.total_units(), delta);
    assert!(diplomacy::settle_city_loyalty(rules, game, city).is_empty());
    let surviving = game.cities.get(city).unwrap();
    assert_eq!(surviving.loyalty, 0);
    assert_eq!(surviving.loyalty_units(), 1);
    assert_eq!(surviving.owner, owner);
    let json = serde_json::to_string(surviving).unwrap();
    let restored: City = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.loyalty_units(), 1);

    assert!(!diplomacy::settle_city_loyalty(rules, game, city).is_empty());
    let free_city = game.cities.get(city).unwrap();
    assert_eq!(
        game.players.get(free_city.owner).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert_eq!(free_city.loyalty_units(), City::MAX_LOYALTY_UNITS);
}

#[test]
fn forecast_and_settlement_share_great_people_and_civilization_loyalty() {
    let (mut sim, _, city, _, _) = support::fixture();
    let rules = &sim.rules;
    let game = &mut sim.game;
    let owner = game.cities.get(city).unwrap().owner;
    game.cities.get_mut(city).unwrap().set_loyalty(50);
    let baseline = diplomacy::loyalty_breakdown(rules, game, city);
    let p = game.players.get_mut(owner).unwrap();
    p.civilization = "ottoman".into();
    p.leader = "suleiman".into();
    game.cities.get_mut(city).unwrap().founder = PlayerId(0);
    game.systems
        .culture
        .people_effects
        .cities
        .insert(city, [(CityBonusKind::Loyalty, 4)].into());

    let forecast = diplomacy::loyalty_breakdown(rules, game, city);
    assert_eq!(forecast.great_people, 4);
    assert_eq!(forecast.civilization, 4);
    assert_eq!(
        forecast.civilization,
        traits::city_loyalty(rules, game, city)
    );
    assert_eq!(
        forecast.total_units() - baseline.total_units(),
        8 * City::LOYALTY_SCALE
    );
    let owner_view = diplomacy::observe_governors_citystates(rules, game, owner);
    assert_eq!(owner_view.loyalty[&city], forecast);
    diplomacy::settle_city_loyalty(rules, game, city);
    assert_eq!(
        game.cities.get(city).unwrap().loyalty_units(),
        50 * City::LOYALTY_SCALE + forecast.total_units()
    );
}

#[test]
fn loyalty_thresholds_use_the_fraction_and_legacy_integer_json_defaults_it() {
    let (mut sim, city, _, _, _) = support::fixture();
    let game = &mut sim.game;
    game.cities.get_mut(city).unwrap().set_loyalty(25);
    let json = serde_json::to_string(game.cities.get(city).unwrap()).unwrap();
    assert!(!json.contains("loyalty_fraction"));
    let restored: City = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.loyalty_units(), 25 * City::LOYALTY_SCALE);

    assert_eq!(diplomacy::loyalty_yield_percent(game, city), -100);
    assert_eq!(diplomacy::loyalty_growth_percent(game, city), -100);
    game.cities
        .get_mut(city)
        .unwrap()
        .set_loyalty_units(25 * City::LOYALTY_SCALE + 1);
    assert_eq!(diplomacy::loyalty_yield_percent(game, city), -50);
    assert_eq!(diplomacy::loyalty_growth_percent(game, city), -75);
}
