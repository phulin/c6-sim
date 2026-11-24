#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::{
    Command, Simulator,
    civilization::traits,
    congress::{ArmedKind, ArmedResult},
    culture::{CityBonusKind, Slot, Work, WorkKind},
    diplomacy,
    environment::{Age, Dedication},
    geography::ContinentId,
    hex::Board,
    ids::{CityId, PlayerId, PlotId},
    model::{City, Era, Game, Governor, Player, PlayerKind, Plot, Production},
};

#[test]
fn fractional_loyalty_survives_until_exactly_zero() {
    let (mut sim, city, rival_city, _, _) = support::fixture();
    let rules = &sim.rules;
    let game = &mut sim.game;
    let owner = PlayerId(0);
    meet(game, owner, PlayerId(1));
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
    game.active_player = owner;
    let owner_view = sim.player_view().unwrap();
    assert_eq!(owner_view.city_loyalty(city).as_ref(), Some(&forecast));
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty_units(),
        50 * City::LOYALTY_SCALE + forecast.total_units()
    );
}

fn dracones_fixture(age: Age) -> (Simulator, CityId, CityId) {
    let (mut sim, rival_city, home, _, _) = support::fixture();
    let rival = PlayerId(0);
    let owner = PlayerId(1);
    let rival_state = sim.game.players.get_mut(rival).unwrap();
    rival_state.research.selected = Some("pottery".into());
    rival_state.civic_research.selected = Some("code_of_laws".into());
    sim.game.cities.get_mut(rival_city).unwrap().production =
        Some(Production::Building("monument".into()));
    let player = sim.game.players.get_mut(owner).unwrap();
    let overseas = player.cities[1];
    player.capital = Some(home);
    for city in [home, overseas] {
        let state = sim.game.cities.get_mut(city).unwrap();
        state.population = 1;
        state.set_loyalty(50);
    }
    let geography = &mut sim.game.systems.geography;
    for (city, continent) in [(home, ContinentId(0)), (overseas, ContinentId(1))] {
        geography
            .continents
            .insert(sim.game.cities.get(city).unwrap().plot, continent);
    }
    geography
        .continent_names
        .insert(ContinentId(0), "Home".into());
    geography
        .continent_names
        .insert(ContinentId(1), "Overseas".into());
    geography
        .city_home_continents
        .insert(owner, Some(ContinentId(0)));
    geography.knowledge.entry(owner).or_default().home_continent = Some(ContinentId(1));
    let era = sim.game.systems.environment.eras.entry(owner).or_default();
    era.age = age;
    era.dedications.insert(Dedication::HicSuntDracones);
    sim.game.active_player = owner;
    (sim, home, overseas)
}

fn assert_dracones_forecast_and_activation(sim: &Simulator, city: CityId, expected: i32) {
    let owner = PlayerId(1);
    let rival = PlayerId(0);
    let forecast = sim.player_view().unwrap().city_loyalty(city).unwrap();
    let mut control = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    control
        .game
        .systems
        .environment
        .eras
        .get_mut(&owner)
        .unwrap()
        .dedications
        .remove(&Dedication::HicSuntDracones);
    let baseline = control.player_view().unwrap().city_loyalty(city).unwrap();
    assert_eq!(forecast.policy - baseline.policy, expected);
    assert_eq!(
        forecast.total_units() - baseline.total_units(),
        expected * City::LOYALTY_SCALE
    );

    let mut with_dedication = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    for (instance, forecast) in [(&mut with_dedication, forecast), (&mut control, baseline)] {
        instance.game.active_player = rival;
        instance.execute(rival, Command::EndTurn).unwrap();
        assert_eq!(instance.game.active_player, owner);
        assert_eq!(
            instance.game.cities.get(city).unwrap().loyalty_units(),
            50 * City::LOYALTY_SCALE + forecast.total_units()
        );
    }
}

#[test]
fn dracones_loyalty_uses_city_home_continent_after_capital_relocation() {
    let (mut sim, home, overseas) = dracones_fixture(Age::Golden);
    assert_dracones_forecast_and_activation(&sim, home, 0);
    assert_dracones_forecast_and_activation(&sim, overseas, 2);

    sim.game.players.get_mut(PlayerId(1)).unwrap().capital = Some(overseas);
    assert_dracones_forecast_and_activation(&sim, home, 0);
    assert_dracones_forecast_and_activation(&sim, overseas, 2);
}

#[test]
fn dracones_loyalty_compares_missing_continents_and_requires_a_capital() {
    let (mut sim, _, overseas) = dracones_fixture(Age::Heroic);
    let owner = PlayerId(1);
    let plot = sim.game.cities.get(overseas).unwrap().plot;
    sim.game.systems.geography.continents.remove(&plot);
    assert_dracones_forecast_and_activation(&sim, overseas, 2);

    sim.game
        .systems
        .geography
        .city_home_continents
        .insert(owner, None);
    assert_dracones_forecast_and_activation(&sim, overseas, 0);
    sim.game
        .systems
        .geography
        .continents
        .insert(plot, ContinentId(1));
    assert_dracones_forecast_and_activation(&sim, overseas, 2);

    sim.game.players.get_mut(owner).unwrap().capital = None;
    assert_dracones_forecast_and_activation(&sim, overseas, 0);
}

#[test]
fn dracones_loyalty_in_authored_rules_uses_the_exploration_home_continent() {
    let (mut sim, home, overseas) = dracones_fixture(Age::Golden);
    let owner = PlayerId(1);
    sim.game.ruleset_id = "authored".into();
    std::sync::Arc::make_mut(&mut sim.rules).id = "authored".into();
    sim.game.players.get_mut(owner).unwrap().capital = None;

    let view = sim.player_view().unwrap();
    assert_eq!(view.city_loyalty(home).unwrap().policy, 2);
    assert_eq!(view.city_loyalty(overseas).unwrap().policy, 0);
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

fn meet(game: &mut Game, a: PlayerId, b: PlayerId) {
    game.players.get_mut(a).unwrap().met.insert(b);
    game.players.get_mut(b).unwrap().met.insert(a);
}

fn pressure_fixture(width: u32, wrap: bool) -> c6_sim::engine::Simulator {
    let (mut sim, ..) = support::fixture();
    sim.game.cities = Default::default();
    sim.game.districts = Default::default();
    for (_, player) in sim.game.players.iter_mut() {
        player.cities.clear();
        player.capital = None;
        player.met.clear();
    }
    sim.game.board = Board::new(width, 1, wrap, Plot::default());
    sim
}

fn pressure_city(game: &mut Game, owner: PlayerId, column: u32, population: u32) -> CityId {
    let id = support::city(game, owner.0, PlotId(column));
    game.cities.get_mut(id).unwrap().population = population;
    id
}

#[test]
fn citizen_pressure_uses_mutual_contact_teams_and_liberation() {
    let mut sim = pressure_fixture(24, false);
    let rules = &sim.rules;
    let game = &mut sim.game;
    let own = PlayerId(0);
    let rival = PlayerId(1);
    let target = pressure_city(game, own, 5, 1);
    pressure_city(game, rival, 9, 1);

    let pressure = |game: &Game| diplomacy::citizen_pressure(rules, game, target);
    assert_eq!(pressure(game), [(own, 256)].into());
    game.players.get_mut(own).unwrap().met.insert(rival);
    assert_eq!(pressure(game), [(own, 256)].into());
    meet(game, own, rival);
    assert_eq!(pressure(game), [(own, 256), (rival, 153)].into());
    assert_eq!(
        diplomacy::loyalty_breakdown(rules, game, target).population_units(),
        1720
    );
    game.players.get_mut(own).unwrap().team = Some(4);
    game.players.get_mut(rival).unwrap().team = Some(4);
    assert_eq!(pressure(game), [(own, 256)].into());
    game.players.get_mut(rival).unwrap().team = Some(5);
    game.cities.get_mut(target).unwrap().liberator = Some(rival);
    assert_eq!(pressure(game), [(own, 256)].into());

    game.cities.get_mut(target).unwrap().liberator = None;
    let owner = game.players.get_mut(own).unwrap();
    owner.kind = PlayerKind::CityState;
    owner.capital = Some(target);
    assert_eq!(pressure(game), [(own, 512), (rival, 153)].into());
    game.players.get_mut(rival).unwrap().kind = PlayerKind::CityState;
    assert_eq!(pressure(game), [(own, 512)].into());
}

#[test]
fn citizen_pressure_repeats_wrapped_rings_using_the_wrapped_distance() {
    let mut sim = pressure_fixture(4, true);
    let rules = &sim.rules;
    let game = &mut sim.game;
    let own = PlayerId(0);
    let rival = PlayerId(1);
    let target = pressure_city(game, own, 0, 1);
    pressure_city(game, rival, 1, 1);
    meet(game, own, rival);

    assert_eq!(
        diplomacy::citizen_pressure(rules, game, target),
        [(own, 3 * 256), (rival, 5 * 230)].into()
    );
}

#[test]
fn free_city_pressure_applies_signed_emergency_deltas_in_ring_order() {
    let mut sim = pressure_fixture(28, false);
    let rules = &sim.rules;
    let game = &mut sim.game;
    let rival = PlayerId(1);
    let free = game.players.insert(Player {
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Default::default()
    });
    let target = pressure_city(game, free, 12, 1);
    let near = pressure_city(game, rival, 11, 2);
    pressure_city(game, rival, 22, 1);
    pressure_city(game, rival, 23, 1);
    let emergency_target = pressure_city(game, PlayerId(0), 24, 1);
    game.systems.congress.emergency_results.push(ArmedResult {
        kind: ArmedKind::Nuclear,
        target: PlayerId(0),
        city: emergency_target,
        restored_owner: PlayerId(0),
        members: [rival].into(),
        contributors: [rival].into(),
        members_won: false,
    });

    let pressure = |game: &Game| diplomacy::citizen_pressure(rules, game, target);
    assert_eq!(pressure(game), [(free, 256), (rival, -52)].into());
    diplomacy::settle_city_loyalty(rules, game, target);
    assert_eq!(
        game.systems.diplomacy.free_city_pressure_units[&target],
        [(rival, 0)].into()
    );
    game.cities.get_mut(near).unwrap().population = 1;
    assert_eq!(pressure(game), [(free, 256), (rival, -282)].into());
    game.systems.diplomacy.free_city_pressure_units.clear();
    diplomacy::settle_city_loyalty(rules, game, target);
    assert!(game.systems.diplomacy.free_city_pressure_units.is_empty());

    // The western corner precedes the eastern corner within a ring.
    let other_member = game.players.insert(Player {
        alive: true,
        ..Default::default()
    });
    game.systems.congress.emergency_results[0]
        .members
        .insert(other_member);
    pressure_city(game, other_member, 3, 1);
    pressure_city(game, other_member, 21, 11);
    assert_eq!(
        pressure(game),
        [(free, 256), (rival, -282), (other_member, -212)].into()
    );
    diplomacy::settle_city_loyalty(rules, game, target);
    assert_eq!(
        game.systems.diplomacy.free_city_pressure_units[&target],
        [(other_member, 19)].into()
    );
    game.systems.diplomacy.free_city_pressure_units.clear();
    game.systems
        .diplomacy
        .defection_rejections
        .insert(target, [other_member].into());
    diplomacy::settle_city_loyalty(rules, game, target);
    assert!(game.systems.diplomacy.free_city_pressure_units.is_empty());
}

#[test]
fn stock_free_city_credits_emissary_and_great_works_at_ten_tiles() {
    let mut sim = pressure_fixture(28, false);
    let rules = &sim.rules;
    let game = &mut sim.game;
    let eleanor = PlayerId(0);
    let amani = PlayerId(1);
    let free = game.players.insert(Player {
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Default::default()
    });
    let target = pressure_city(game, free, 12, 1);
    let work_city = pressure_city(game, eleanor, 2, 1);
    let outside_range = pressure_city(game, eleanor, 23, 1);
    let governor_city = pressure_city(game, amani, 22, 1);
    let player = game.players.get_mut(eleanor).unwrap();
    player.civilization = "france".into();
    player.leader = "eleanor".into();
    game.players
        .get_mut(amani)
        .unwrap()
        .governors
        .push(Governor {
            kind: "amani".into(),
            city: Some(governor_city),
            promotions: ["emissary".into()].into(),
            ..Default::default()
        });
    for city in [work_city, outside_range] {
        game.systems.culture.works.push(Work {
            name: format!("Work {}", city.0),
            creator: "Writer".into(),
            kind: WorkKind::Writing,
            era: Era::Ancient,
            origin: eleanor,
            location: Slot {
                city,
                building: "amphitheater".into(),
                index: 0,
            }
            .into(),
        });
    }

    assert_eq!(
        diplomacy::citizen_pressure(rules, game, target),
        [(free, 256)].into()
    );
    let mut authored = rules.as_ref().clone();
    authored.id = "authored".into();
    let mut authored_game = game.clone();
    diplomacy::settle_city_loyalty(&authored, &mut authored_game, target);
    assert!(
        authored_game
            .systems
            .diplomacy
            .free_city_pressure_units
            .is_empty()
    );

    diplomacy::settle_city_loyalty(rules, game, target);
    game.systems
        .diplomacy
        .defection_rejections
        .insert(target, [eleanor].into());
    diplomacy::settle_city_loyalty(rules, game, target);

    assert_eq!(
        game.systems.diplomacy.free_city_pressure_units[&target],
        [(eleanor, 256), (amani, 1024)].into()
    );
    assert_eq!(game.cities.get(target).unwrap().owner, free);
}

#[test]
fn free_city_requires_a_unique_strongest_major() {
    let mut sim = pressure_fixture(28, false);
    let rules = &sim.rules;
    let game = &mut sim.game;
    let left = PlayerId(0);
    let right = PlayerId(1);
    let free = game.players.insert(Player {
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Default::default()
    });
    let target = pressure_city(game, free, 12, 1);
    pressure_city(game, left, 11, 20);
    let right_city = pressure_city(game, right, 13, 20);
    game.cities.get_mut(target).unwrap().set_loyalty(1);
    diplomacy::settle_city_loyalty(rules, game, target);
    assert_eq!(
        game.systems.diplomacy.free_city_pressure_units[&target],
        [(left, 4600), (right, 4600)].into()
    );
    assert_eq!(game.cities.get(target).unwrap().loyalty_units(), 0);
    assert!(!game.systems.diplomacy.defections.contains_key(&target));

    game.cities.get_mut(right_city).unwrap().population = 21;
    diplomacy::settle_city_loyalty(rules, game, target);
    assert_eq!(game.systems.diplomacy.defections[&target].recipient, right);
}
