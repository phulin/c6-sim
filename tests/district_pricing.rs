use c6_sim::model::DistrictKind;
use c6_sim::{
    civilization::CivilizationSelection,
    cliffs,
    district_pricing::{self as pricing, Discount, State},
    engine::{Command, Currency, Simulator, grant_research},
    ids::*,
    model::*,
    player_view::ConstructionMethod,
    production::{self, ConstructionStatus, QueueEdit},
    query,
    rules::Ruleset,
    setup::{GameConfig, StartEra, new_game_with_roster},
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game, PlayerId, [CityId; 2]) {
    pricing_fixture_for(authored_rules())
}

fn authored_rules() -> Ruleset {
    let mut rules = Ruleset::stock();
    rules.id = "authored-district-pricing".into();
    rules
}

fn pricing_fixture_for(mut rules: Ruleset) -> (Ruleset, Game, PlayerId, [CityId; 2]) {
    // Three explicit installed families with stable prices isolate count arithmetic.
    for (key, def) in rules.districts.iter_mut() {
        def.discount_count = matches!(
            key,
            DistrictKind::Campus | DistrictKind::HolySite | DistrictKind::TheaterSquare
        );
        if def.discount_count {
            def.requirements = Default::default();
            def.research_scaling = false;
            def.cost = 10_000;
            def.discount = Discount::Ordinary;
        }
    }
    let identity = CivilizationSelection {
        civilization: "rome".into(),
        leader: "trajan".into(),
    };
    fixture_for(rules, identity)
}

fn fixture_for(
    rules: Ruleset,
    identity: CivilizationSelection,
) -> (Ruleset, Game, PlayerId, [CityId; 2]) {
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            seed: 37,
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
        &[identity.clone(), identity],
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let actor = sim.game.active_player;
    let settlers: Vec<_> = sim
        .game
        .units
        .iter()
        .filter(|(_, u)| u.kind == "settler")
        .map(|(id, u)| (id, u.plot))
        .collect();
    for (id, plot) in settlers {
        // Found both starting sites for the same external actor, exercising real founding.
        let previous = sim.game.units.get(id).unwrap().owner;
        let id = if previous == actor {
            id
        } else {
            let mut settler = sim.game.units.remove(id).unwrap();
            sim.game
                .players
                .get_mut(previous)
                .unwrap()
                .units
                .retain(|unit| *unit != id);
            settler.owner = actor;
            let id = sim.game.units.insert(settler);
            sim.game.players.get_mut(actor).unwrap().units.push(id);
            id
        };
        sim.execute(
            actor,
            Command::FoundCity {
                settler: id,
                name: "Pricing".into(),
            },
        )
        .unwrap();
        assert!(sim.game.board.get(plot).unwrap().city.is_some());
    }
    let cities: Vec<_> = sim.game.players.get(actor).unwrap().cities.clone();
    assert_eq!(cities.len(), 2);
    for city in &cities {
        let old = sim.game.cities.get(*city).unwrap().population;
        sim.game.cities.get_mut(*city).unwrap().population = 30;
        c6_sim::religion::on_population_changed(&mut sim.game, *city, old);
        c6_sim::city_economy::assign_citizens(&sim.rules, &mut sim.game, *city);
        let plots = sim.game.cities.get(*city).unwrap().territory.clone();
        for plot in plots {
            let tile = sim.game.board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Grassland;
            tile.feature = None;
            tile.original_vegetation = OriginalVegetation::Absent;
            tile.resource = None;
        }
    }
    cliffs::reconcile(&mut sim.game.board);
    c6_sim::visibility::refresh_visibility(&rules, &mut sim.game);
    (rules, sim.game, actor, [cities[0], cities[1]])
}
fn item(rules: &Ruleset, game: &Game, city: CityId, kind: DistrictKind) -> Production {
    let plot = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| query::can_place_district(rules, game, city, *p, kind).is_ok())
        .unwrap();
    Production::District {
        kind,
        plot,
        layout: Default::default(),
    }
}
fn complete(rules: &Ruleset, game: &mut Game, city: CityId, kind: DistrictKind) -> DistrictId {
    let target = item(rules, game, city, kind);
    production::select(rules, game, city, target.clone()).unwrap();
    let Production::District { plot, .. } = target else {
        unreachable!()
    };
    let id = game.board.get(plot).unwrap().district.unwrap();
    let cost = game.districts.get(id).unwrap().construction_cost;
    production::add(rules, game, city, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        rules,
        game,
        city,
        &mut vec![]
    ));
    id
}
fn seed(rules: &Ruleset, game: &mut Game, actor: PlayerId, cities: [CityId; 2], fourth: bool) {
    complete(rules, game, cities[0], DistrictKind::Campus);
    complete(rules, game, cities[0], DistrictKind::HolySite);
    complete(rules, game, cities[1], DistrictKind::Campus);
    if fourth {
        complete(rules, game, cities[1], DistrictKind::HolySite);
    }
    pricing::refresh(rules, game, actor);
}
fn quote(rules: &Ruleset, game: &Game, city: CityId, kind: DistrictKind) -> i32 {
    pricing::cost(rules, game, city, kind, false).unwrap()
}

fn stock_cost_fixture() -> (Ruleset, Game, PlayerId, [CityId; 2]) {
    let mut rules = Ruleset::stock();
    for (key, def) in rules.districts.iter_mut() {
        def.discount_count = matches!(key, DistrictKind::Campus | DistrictKind::HolySite);
        if def.discount_count {
            def.requirements = Default::default();
        }
    }
    let (rules, mut game, actor, cities) = fixture_for(
        rules,
        CivilizationSelection {
            civilization: "rome".into(),
            leader: "trajan".into(),
        },
    );
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.extend(
        rules
            .technologies
            .keys()
            .take(rules.technologies.len().div_ceil(10))
            .cloned(),
    );
    assert_eq!(
        c6_sim::city_economy::research_progress_percent(&rules, player),
        10
    );
    pricing::refresh(&rules, &mut game, actor);
    complete(&rules, &mut game, cities[0], DistrictKind::HolySite);
    let pillaged = complete(&rules, &mut game, cities[1], DistrictKind::HolySite);
    game.districts.get_mut(pillaged).unwrap().pillaged = true;
    (rules, game, actor, cities)
}

#[test]
fn stock_owner_cache_is_per_type_and_placement_locks_the_discounted_quote() {
    let (rules, mut game, actor, [host, other]) = stock_cost_fixture();
    let rules = Arc::new(rules);
    let campus = item(&rules, &game, host, DistrictKind::Campus);
    let other_campus = item(&rules, &game, other, DistrictKind::Campus);
    let price = |game: &Game, city, item: &Production| {
        query::production_cost_in_city(&rules, game, city, item)
    };
    // Reaching the average by completing Holy Sites has not repriced the Campus.
    assert_eq!(price(&game, host, &campus), Some(10_200));
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    game = Simulator::from_snapshot_json(rules.clone(), &snapshot)
        .unwrap()
        .game;
    assert_eq!(price(&game, host, &campus), Some(10_200));

    let research = rules
        .technologies
        .keys()
        .find(|key| {
            !game
                .players
                .get(actor)
                .unwrap()
                .technologies
                .contains(key.as_str())
        })
        .unwrap();
    grant_research(&rules, &mut game, actor, research, false).unwrap();
    let progress =
        c6_sim::city_economy::research_progress_percent(&rules, game.players.get(actor).unwrap());
    let discounted = 32 * (100 + 9 * progress) / 100 * 100;
    let undiscounted = 54 * (100 + 9 * progress) / 100 * 100;
    assert_eq!(price(&game, host, &campus), Some(discounted));
    production::select(&rules, &mut game, host, campus.clone()).unwrap();
    assert_eq!(price(&game, other, &other_campus), Some(undiscounted));
    assert_eq!(price(&game, host, &campus), Some(discounted));
    production::add(&rules, &mut game, host, discounted - 100).unwrap();
    assert!(!c6_sim::engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut vec![]
    ));
    production::add(&rules, &mut game, host, 100).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &rules,
        &mut game,
        host,
        &mut vec![]
    ));
    assert_eq!(price(&game, other, &other_campus), Some(discounted));
}

#[test]
fn stock_cost_applies_speed_before_q8_start_era_and_migrates_owner_history() {
    let (rules, mut game, actor, [city, _]) = stock_cost_fixture();
    for (era, speed, expected) in [
        (StartEra::Ancient, 100, 6_000),
        (StartEra::Classical, 100, 4_700),
        (StartEra::Classical, 67, 3_100),
        (StartEra::Medieval, 100, 3_500),
        (StartEra::Renaissance, 100, 2_300),
        (StartEra::Industrial, 100, 1_100),
        (StartEra::Modern, 300, 100),
        (StartEra::Atomic, 300, 100),
        (StartEra::Information, 300, 100),
    ] {
        game.world.start_era = era;
        game.systems.environment.speed_percent = speed;
        pricing::refresh(&rules, &mut game, actor);
        assert_eq!(quote(&rules, &game, city, DistrictKind::Campus), expected);
    }

    game.world.start_era = StartEra::Ancient;
    game.systems.environment.speed_percent = 100;
    let rules = Arc::new(rules);
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let mut old: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let owners: std::collections::BTreeMap<_, _> =
        sim.game.players.ids().map(|owner| (owner, 0)).collect();
    old["game"]["systems"]["district_pricing"] =
        serde_json::json!({ "Ready": { "completed": owners } });
    let migrated = Simulator::from_snapshot_json(rules.clone(), &old.to_string()).unwrap();
    assert_eq!(
        quote(&rules, &migrated.game, city, DistrictKind::Campus),
        6_000
    );

    let mut sim = migrated;
    sim.game.systems.environment.speed_percent = 150;
    pricing::refresh(&rules, &mut sim.game, actor);
    let target = item(&rules, &sim.game, city, DistrictKind::Campus);
    let Production::District { plot, .. } = target else {
        unreachable!()
    };
    production::select(&rules, &mut sim.game, city, target.clone()).unwrap();
    let site = sim.game.board.get(plot).unwrap().district.unwrap();
    let legacy = sim.game.districts.get_mut(site).unwrap();
    legacy.construction_cost = 6_000;
    legacy.construction_cost_is_fixed = false;
    let mut old: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    old["game"]["systems"]["district_pricing"] =
        serde_json::json!({ "Ready": { "completed": owners } });
    let mut migrated = Simulator::from_snapshot_json(rules.clone(), &old.to_string()).unwrap();
    assert_eq!(
        migrated.game.districts.get(site).unwrap().construction_cost,
        6_000
    );
    assert_eq!(
        query::production_cost_in_city(&rules, &migrated.game, city, &target),
        Some(9_000)
    );
    assert_eq!(
        quote(&rules, &migrated.game, city, DistrictKind::Campus),
        15_300
    );
    migrated
        .game
        .districts
        .get_mut(site)
        .unwrap()
        .construction_cost = 0;
    assert_eq!(
        query::production_cost_in_city(&rules, &migrated.game, city, &target),
        Some(15_300),
    );
}

#[test]
fn stock_district_purchase_reads_the_current_owner_quote_for_either_currency() {
    for (era, faith, placed, charge) in [
        (StartEra::Ancient, true, false, 120),
        (StartEra::Ancient, false, false, 240),
        (StartEra::Ancient, true, true, 200),
        (StartEra::Ancient, false, true, 405),
        (StartEra::Classical, true, false, 90),
        (StartEra::Classical, false, false, 185),
        (StartEra::Modern, true, true, 0),
        (StartEra::Information, false, false, 0),
    ] {
        let (rules, mut game, actor, [city, _]) = stock_cost_fixture();
        game.world.start_era = era;
        game.world.era = era.era();
        if matches!(era, StartEra::Modern | StartEra::Information) {
            for (_, district) in game.districts.iter_mut() {
                if district.construction_cost_is_fixed {
                    district.construction_cost = 100;
                }
            }
        }
        pricing::refresh(&rules, &mut game, actor);
        let target = item(&rules, &game, city, DistrictKind::Campus);
        let Production::District { plot, .. } = target else {
            unreachable!()
        };
        let locked = quote(&rules, &game, city, DistrictKind::Campus);
        if placed {
            production::select(&rules, &mut game, city, target.clone()).unwrap();
            production::add(&rules, &mut game, city, 10).unwrap();
        }
        governor(&mut game, actor, city, faith);
        let charge = charge * 100;
        let player = game.players.get_mut(actor).unwrap();
        player.gold.set_cents(charge);
        player.faith = charge.into();
        let currency = if faith {
            Currency::Faith
        } else {
            Currency::Gold
        };
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        assert_eq!(
            query::purchase_cost(&sim.rules, &sim.game, actor, city, &target, faith),
            Some(charge),
        );
        let command = Command::Purchase {
            city,
            item: target.clone(),
            currency,
        };
        let view = sim.player_view().unwrap();
        assert_eq!(
            view.assess_construction(city, &target, ConstructionMethod::Purchase(currency))
                .unwrap()
                .purchase_cost,
            Some(charge)
        );
        assert!(view.allows(&command).unwrap());
        sim.execute(actor, command).unwrap();
        let district = sim.game.board.get(plot).unwrap().district.unwrap();
        let district = sim.game.districts.get(district).unwrap();
        assert_eq!(district.construction_cost, locked);
        assert_eq!(district.construction, ConstructionStatus::Complete);
        let player = sim.game.players.get(actor).unwrap();
        assert_eq!(
            if faith {
                player.faith.hundredths()
            } else {
                player.gold.cents()
            },
            0
        );
    }
}

#[test]
fn stock_discount_counts_available_exact_types_and_handles_thanh_separately() {
    let (mut rules, mut game, actor, [host, other]) = stock_cost_fixture();
    let seowon = rules.districts.get_mut(DistrictKind::Seowon).unwrap();
    seowon.discount_count = true;
    seowon.requirements = Default::default();
    let player = game.players.get_mut(actor).unwrap();
    player.civilization = "korea".into();
    player.leader = "seondeok".into();
    let plot = game
        .cities
        .get(host)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&plot| game.board.get(plot).unwrap().district.is_none())
        .unwrap();
    let captured = game.districts.insert(District {
        city: host,
        kind: DistrictKind::Campus,
        plot,
        ..Default::default()
    });
    game.board.get_mut(plot).unwrap().district = Some(captured);
    game.cities.get_mut(host).unwrap().districts.push(captured);
    let holy = game
        .cities
        .get(other)
        .unwrap()
        .districts
        .iter()
        .copied()
        .find(|&id| game.districts.get(id).unwrap().kind == DistrictKind::HolySite)
        .unwrap();
    game.districts.get_mut(holy).unwrap().construction = ConstructionStatus::Placed;
    pricing::refresh(&rules, &mut game, actor);
    assert_eq!(quote(&rules, &game, host, DistrictKind::Seowon), 5_100);

    game.districts.get_mut(holy).unwrap().construction = ConstructionStatus::Complete;
    pricing::refresh(&rules, &mut game, actor);
    assert_eq!(quote(&rules, &game, host, DistrictKind::Seowon), 3_000);
    assert_eq!(quote(&rules, &game, host, DistrictKind::Campus), 10_200);

    let player = game.players.get_mut(actor).unwrap();
    player.civilization = "vietnam".into();
    player.leader = "ba_trieu".into();
    rules
        .districts
        .get_mut(DistrictKind::Thanh)
        .unwrap()
        .requirements = Default::default();
    game.districts.get_mut(holy).unwrap().construction = ConstructionStatus::Placed;
    pricing::refresh(&rules, &mut game, actor);
    assert_eq!(quote(&rules, &game, host, DistrictKind::Thanh), 3_000);
}

#[test]
fn stock_city_transfer_keeps_previous_quotes_until_their_next_refresh() {
    let (rules, mut game, actor, [retained, transferred]) = stock_cost_fixture();
    let recipient = game.players.ids().find(|&id| id != actor).unwrap();
    let campus = complete(&rules, &mut game, transferred, DistrictKind::Campus);
    let reservation = game.districts.get(campus).unwrap().construction_cost;
    assert_eq!(quote(&rules, &game, retained, DistrictKind::Campus), 6_000);

    c6_sim::engine::transfer_city(&rules, &mut game, transferred, recipient).unwrap();
    assert_eq!(
        game.districts.get(campus).unwrap().construction_cost,
        reservation
    );
    assert_eq!(quote(&rules, &game, retained, DistrictKind::Campus), 6_000);
    assert_eq!(
        quote(&rules, &game, transferred, DistrictKind::Thanh),
        2_700
    );

    pricing::refresh(&rules, &mut game, actor);
    pricing::refresh(&rules, &mut game, recipient);
    assert_eq!(quote(&rules, &game, retained, DistrictKind::Campus), 10_200);
    assert_eq!(
        quote(&rules, &game, transferred, DistrictKind::Thanh),
        1_600
    );
}

#[test]
fn district_research_scaling_and_discount_truncate_before_game_speed() {
    let (mut rules, mut game, actor, cities) = fixture_for(
        authored_rules(),
        CivilizationSelection {
            civilization: "mali".into(),
            leader: "mansa_musa".into(),
        },
    );
    game.players.get_mut(actor).unwrap().technologies.extend(
        [
            "astrology",
            "pottery",
            "writing",
            "currency",
            "mining",
            "masonry",
            "animal_husbandry",
        ]
        .map(String::from),
    );
    let city = cities[0];
    let holy_site = item(&rules, &game, city, DistrictKind::HolySite);
    let suguba = item(&rules, &game, city, DistrictKind::Suguba);
    let cases = [(100, 9_700, 4_800, 2_800), (300, 29_100, 14_400, 8_400)];
    for (speed, holy_price, full_price, _) in cases {
        game.systems.environment.speed_percent = speed;
        assert_eq!(
            query::production_cost_in_city(&rules, &game, city, &holy_site),
            Some(holy_price)
        );
        assert_eq!(
            query::production_cost_in_city(&rules, &game, city, &suguba),
            Some(full_price)
        );
    }
    game.systems.environment.speed_percent = 100;
    complete(&rules, &mut game, cities[0], DistrictKind::HolySite);
    complete(&rules, &mut game, cities[1], DistrictKind::HolySite);
    complete(&rules, &mut game, cities[1], DistrictKind::Campus);
    pricing::refresh(&rules, &mut game, actor);
    let context = pricing::context(&rules, &game, actor).unwrap();
    let suguba = item(&rules, &game, city, DistrictKind::Suguba);
    let other_suguba = item(&rules, &game, cities[1], DistrictKind::Suguba);
    for (speed, _, _, discounted_price) in cases {
        game.systems.environment.speed_percent = speed;
        assert_eq!(
            query::production_cost_in_city(&rules, &game, city, &suguba),
            Some(discounted_price)
        );
    }
    production::select(&rules, &mut game, city, suguba.clone()).unwrap();
    let Production::District { plot, .. } = suguba else {
        unreachable!();
    };
    let district = game.board.get(plot).unwrap().district.unwrap();
    assert_eq!(
        game.districts.get(district).unwrap().construction_cost,
        2_800
    );
    assert_eq!(
        query::production_cost_in_city(&rules, &game, city, &suguba),
        Some(8_400)
    );
    assert_eq!(
        query::production_cost_in_city(&rules, &game, cities[1], &other_suguba),
        Some(14_400)
    );

    rules.districts.get_mut(DistrictKind::Suguba).unwrap().cost = 2_701;
    assert_eq!(
        pricing::quote(
            &rules,
            &context,
            StartEra::Ancient,
            DistrictKind::Suguba,
            false
        ),
        Some(2_932)
    );
}

#[test]
fn reservations_consume_integer_and_fractional_average_eligibility_and_keep_locks() {
    for fourth in [false, true] {
        let (rules, mut game, actor, cities) = fixture();
        assert_eq!(
            quote(&rules, &game, cities[0], DistrictKind::TheaterSquare),
            10_000
        );
        seed(&rules, &mut game, actor, cities, fourth);
        assert_eq!(
            quote(&rules, &game, cities[0], DistrictKind::TheaterSquare),
            6_000
        );
        let first = item(&rules, &game, cities[0], DistrictKind::TheaterSquare);
        production::select(&rules, &mut game, cities[0], first.clone()).unwrap();
        production::add(&rules, &mut game, cities[0], 123).unwrap();
        production::select(
            &rules,
            &mut game,
            cities[0],
            Production::Unit("scout".into()),
        )
        .unwrap();
        assert_eq!(
            quote(&rules, &game, cities[1], DistrictKind::TheaterSquare),
            if fourth { 6_000 } else { 10_000 }
        );
        let second = item(&rules, &game, cities[1], DistrictKind::TheaterSquare);
        production::select(&rules, &mut game, cities[1], second.clone()).unwrap();
        production::select(
            &rules,
            &mut game,
            cities[1],
            Production::Unit("scout".into()),
        )
        .unwrap();
        assert_eq!(
            quote(&rules, &game, cities[0], DistrictKind::TheaterSquare),
            10_000
        );
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .extend(rules.technologies.keys().cloned());
        pricing::refresh(&rules, &mut game, actor);
        production::select(&rules, &mut game, cities[0], first.clone()).unwrap();
        assert_eq!(production::progress(&game, cities[0]), 123);
        assert_eq!(
            query::production_cost_in_city(&rules, &game, cities[0], &first),
            Some(6_000)
        );
        production::add(&rules, &mut game, cities[0], 5_877).unwrap();
        assert!(c6_sim::engine::complete_city_production(
            &rules,
            &mut game,
            cities[0],
            &mut vec![]
        ));
        assert!(
            game.cities
                .get(cities[1])
                .unwrap()
                .production_bank
                .investment(&second)
                .is_some()
        );
    }
}

#[test]
fn deferred_zero_history_survives_snapshot_then_free_research_refreshes_it() {
    let (rules, mut game, actor, cities) = fixture();
    complete(&rules, &mut game, cities[0], DistrictKind::Campus);
    complete(&rules, &mut game, cities[0], DistrictKind::HolySite);
    complete(&rules, &mut game, cities[1], DistrictKind::Campus);
    assert_eq!(
        quote(&rules, &game, cities[0], DistrictKind::TheaterSquare),
        10_000
    );
    let sim = Simulator::new(Arc::new(rules), game).unwrap();
    let json = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    assert_eq!(
        pricing::context(&restored.rules, &restored.game, actor)
            .unwrap()
            .completed,
        0
    );
    assert!(grant_research(&restored.rules, &mut restored.game, actor, "mining", false).unwrap());
    // The semantic completion is pending: even a save here retains the old history.
    let json = restored.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(restored.rules.clone(), &json).unwrap();
    assert_eq!(
        pricing::context(&restored.rules, &restored.game, actor)
            .unwrap()
            .completed,
        0
    );
    restored
        .execute(
            actor,
            Command::SetProduction {
                city: cities[0],
                production: Production::Unit("scout".into()),
            },
        )
        .unwrap();
    assert_eq!(
        quote(
            &restored.rules,
            &restored.game,
            cities[0],
            DistrictKind::TheaterSquare
        ),
        6_000
    );
    let mut invalid: serde_json::Value =
        serde_json::from_str(&restored.snapshot_json().unwrap()).unwrap();
    invalid["game"]["systems"]
        .as_object_mut()
        .unwrap()
        .remove("district_pricing");
    assert!(Simulator::from_snapshot_json(restored.rules.clone(), &invalid.to_string()).is_err());
    invalid["game"]["systems"]["district_pricing"] = serde_json::json!("Uninitialized");
    assert!(Simulator::from_snapshot_json(restored.rules.clone(), &invalid.to_string()).is_err());
    invalid["game"]["systems"]["district_pricing"] = serde_json::json!({"Ready":{"completed":{}}});
    assert!(Simulator::from_snapshot_json(restored.rules.clone(), &invalid.to_string()).is_err());
}

#[test]
fn installed_scaling_and_population_capacity_are_independent_and_custom_data_owns_rules() {
    let (mut rules, mut game, actor, cities) = fixture();
    let stock = Ruleset::stock();
    for key in [
        DistrictKind::Aqueduct,
        DistrictKind::Bath,
        DistrictKind::Canal,
        DistrictKind::Neighborhood,
        DistrictKind::Thanh,
        DistrictKind::Spaceport,
    ] {
        let def = stock.districts[key].clone();
        rules.districts.insert(key.into(), def.clone());
        let before = quote(&rules, &game, cities[0], key);
        game.players
            .get_mut(actor)
            .unwrap()
            .technologies
            .extend(rules.technologies.keys().cloned());
        let after = quote(&rules, &game, cities[0], key);
        assert_eq!(
            after,
            if key == DistrictKind::Spaceport {
                before
            } else {
                def.cost * 10
            }
        );
        assert!(!def.specialty);
        game.players.get_mut(actor).unwrap().technologies.clear();
    }
    let mut custom = stock.districts[DistrictKind::Campus].clone();
    custom.cost = 333;
    custom.research_scaling = false;
    custom.discount_count = false;
    custom.discount = Discount::None;
    rules.districts.insert(DistrictKind::Campus, custom);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(rules.technologies.keys().cloned());
    assert_eq!(quote(&rules, &game, cities[0], DistrictKind::Campus), 333);
    assert_eq!(
        stock.districts[DistrictKind::Bath].cost * 2,
        stock.districts[DistrictKind::Aqueduct].cost
    );
    assert_eq!(
        stock.districts[DistrictKind::Cothon].cost * 2,
        stock.districts[DistrictKind::Harbor].cost
    );
    assert_eq!(c6_sim::city_economy::specialty_district_cap(4), 2);
}

fn governor(game: &mut Game, actor: PlayerId, city: CityId, faith: bool) {
    let kind = if faith { "moksha" } else { "reyna" };
    let promotions: Vec<String> = if faith {
        ["laying_on_of_hands", "citadel_of_god", "divine_architect"]
    } else {
        ["harbormaster", "tax_collector", "contractor"]
    }
    .map(String::from)
    .into();
    game.players
        .get_mut(actor)
        .unwrap()
        .governors
        .push(Governor {
            kind: kind.into(),
            city: Some(city),
            promotions: promotions.into_iter().collect(),
            established_turn: game.turn,
            ..Governor::default()
        });
    game.cities.get_mut(city).unwrap().governor = Some(kind.into());
}

#[test]
fn start_era_sets_the_district_price_and_queued_sites_lock_the_fixed_basis() {
    let (mut rules, mut game, actor, cities) = fixture();
    rules
        .districts
        .get_mut(DistrictKind::HolySite)
        .unwrap()
        .cost = 100;
    let city = cities[0];
    let legacy = item(&rules, &game, cities[1], DistrictKind::HolySite);
    let item = item(&rules, &game, city, DistrictKind::Campus);
    let Production::District { plot, .. } = item else {
        unreachable!()
    };
    game.world.era = Era::Future;
    game.systems.environment.speed_percent = 300;
    for start in [StartEra::Ancient, StartEra::Industrial] {
        game.world.start_era = start;
        assert_eq!(quote(&rules, &game, city, DistrictKind::Campus), 10_000);
        assert_eq!(
            query::production_cost_in_city(&rules, &game, city, &item),
            Some(30_000)
        );
    }
    // The same stored basis can also come from an ordinary pre-existing reservation.
    production::select(&rules, &mut game, cities[1], legacy.clone()).unwrap();
    for start in [StartEra::Modern, StartEra::Atomic, StartEra::Information] {
        game.world.start_era = start;
        assert_eq!(quote(&rules, &game, city, DistrictKind::Campus), 100);
        assert_eq!(
            query::production_cost_in_city(&rules, &game, city, &item),
            Some(100)
        );
    }
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let scout = Production::Unit("scout".into());
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: scout.clone(),
        },
    )
    .unwrap();
    let append = Command::EditProductionQueue {
        city,
        edit: QueueEdit::Append { item: item.clone() },
    };
    assert!(sim.player_view().unwrap().allows(&append).unwrap());
    sim.execute(actor, append).unwrap();
    let site = sim.game.board.get(plot).unwrap().district.unwrap();
    let district = sim.game.districts.get(site).unwrap();
    assert_eq!(
        (district.construction, district.construction_cost),
        (ConstructionStatus::Placed, 100)
    );
    assert!(district.construction_cost_is_fixed);
    assert_eq!(
        sim.game.cities.get(city).unwrap().production.as_ref(),
        Some(&scout)
    );

    let snapshot = sim.snapshot_json().unwrap();
    assert_eq!(
        snapshot.matches("\"construction_cost_is_fixed\"").count(),
        1
    );
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(sim.game.world.start_era, StartEra::Information);
    assert_eq!(
        query::production_cost_in_city(&sim.rules, &sim.game, cities[1], &legacy),
        Some(300)
    );
    let mut invalid = sim.game.clone();
    invalid.districts.get_mut(site).unwrap().construction_cost = 99;
    let error = Simulator::new(sim.rules.clone(), invalid).err().unwrap();
    assert!(
        error
            .to_string()
            .contains("invalid fixed district construction cost")
    );
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::SwapActive { index: 0 },
        },
    )
    .unwrap();
    assert_eq!(
        query::production_cost_in_city(&sim.rules, &sim.game, city, &item),
        Some(100)
    );
    production::add(&sim.rules, &mut sim.game, city, 99).unwrap();
    assert!(!c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    production::add(&sim.rules, &mut sim.game, city, 1).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    let district = sim.game.districts.get(site).unwrap();
    assert_eq!(
        (district.construction, district.construction_cost),
        (ConstructionStatus::Complete, 100)
    );
}

#[test]
fn late_start_purchases_are_free_for_the_established_governors_currency() {
    for faith in [false, true] {
        for placed in [false, true] {
            let (rules, mut game, actor, cities) = fixture();
            let city = cities[0];
            game.world.era = Era::Atomic;
            game.world.start_era = StartEra::Modern;
            game.systems.environment.speed_percent = 300;
            let p = game.players.get_mut(actor).unwrap();
            p.gold.set_cents(0);
            p.faith = 0.into();
            let item = item(&rules, &game, city, DistrictKind::Campus);
            let Production::District { plot, .. } = item else {
                unreachable!()
            };
            let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
            if placed {
                sim.execute(
                    actor,
                    Command::SetProduction {
                        city,
                        production: item.clone(),
                    },
                )
                .unwrap();
            }
            let previous = sim.game.board.get(plot).unwrap().district;
            let purchase = |currency| Command::Purchase {
                city,
                item: item.clone(),
                currency,
            };
            let currency = if faith {
                Currency::Faith
            } else {
                Currency::Gold
            };
            let command = purchase(currency);
            let wrong = purchase(if faith {
                Currency::Gold
            } else {
                Currency::Faith
            });
            assert!(sim.execute(actor, command.clone()).is_err());
            governor(&mut sim.game, actor, city, faith);
            let turn = sim.game.turn;
            sim.game.players.get_mut(actor).unwrap().governors[0].established_turn = turn + 1;
            assert!(sim.execute(actor, command.clone()).is_err());
            sim.game.players.get_mut(actor).unwrap().governors[0].established_turn = turn;
            assert_eq!(
                query::purchase_cost(&sim.rules, &sim.game, actor, city, &item, faith),
                Some(0)
            );
            assert_eq!(
                query::purchase_cost(&sim.rules, &sim.game, actor, city, &item, !faith),
                None
            );
            let view = sim.player_view().unwrap();
            assert!(view.allows(&command).unwrap());
            assert!(!view.allows(&wrong).unwrap());
            assert!(sim.execute(actor, wrong).is_err());
            let occupied = Command::Purchase {
                city,
                item: Production::District {
                    kind: DistrictKind::Campus,
                    plot: sim.game.cities.get(city).unwrap().plot,
                    layout: Default::default(),
                },
                currency,
            };
            assert!(!sim.player_view().unwrap().allows(&occupied).unwrap());
            assert!(sim.execute(actor, occupied).is_err());
            sim.execute(actor, command).unwrap();
            let id = sim.game.board.get(plot).unwrap().district.unwrap();
            if let Some(previous) = previous {
                assert_eq!(id, previous);
            }
            let district = sim.game.districts.get(id).unwrap();
            assert_eq!(
                (district.construction, district.construction_cost),
                (ConstructionStatus::Complete, 100)
            );
            assert!(district.construction_cost_is_fixed);
            let p = sim.game.players.get(actor).unwrap();
            assert_eq!((p.gold.cents(), p.faith.hundredths()), (0, 0));
        }
    }
}

#[test]
fn authored_district_purchases_keep_the_placed_basis_in_both_currencies() {
    for speed in [0, 50, 67, 100, 150, 300] {
        for faith in [false, true] {
            for placed in [false, true] {
                let (mut rules, mut game, actor, cities) = fixture();
                seed(&rules, &mut game, actor, cities, false);
                let target = item(&rules, &game, cities[0], DistrictKind::TheaterSquare);
                if placed {
                    production::select(&rules, &mut game, cities[0], target.clone()).unwrap();
                    rules
                        .districts
                        .get_mut(DistrictKind::TheaterSquare)
                        .unwrap()
                        .cost = 11_000;
                }
                let other = Production::Unit("scout".into());
                production::select(&rules, &mut game, cities[0], other.clone()).unwrap();
                production::add(&rules, &mut game, cities[0], 123).unwrap();
                governor(&mut game, actor, cities[0], faith);
                let construction = if placed { 6_000 } else { 10_000 };
                game.systems.environment.speed_percent = speed;
                let percent = if speed == 0 { 100 } else { speed as i32 };
                let charge = construction * if faith { 2 } else { 4 } * percent / 100;
                let p = game.players.get_mut(actor).unwrap();
                p.gold.set_cents(charge);
                p.faith = charge.into();
                let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
                let currency = if faith {
                    Currency::Faith
                } else {
                    Currency::Gold
                };
                let command = Command::Purchase {
                    city: cities[0],
                    item: target.clone(),
                    currency,
                };
                assert_eq!(
                    query::purchase_cost(&sim.rules, &sim.game, actor, cities[0], &target, faith),
                    Some(charge)
                );
                assert_eq!(
                    query::purchase_cost(&sim.rules, &sim.game, actor, cities[0], &target, !faith),
                    None,
                    "governor purchase must retain its explicit currency"
                );
                let view = sim.player_view().unwrap();
                assert!(view.allows(&command).unwrap());
                assert_eq!(
                    view.assess_construction(
                        cities[0],
                        &target,
                        ConstructionMethod::Purchase(currency)
                    )
                    .unwrap()
                    .purchase_cost,
                    Some(charge),
                );
                let before = serde_json::to_string(&sim.game).unwrap();
                let poor = sim.game.players.get_mut(actor).unwrap();
                if faith {
                    poor.faith = (poor.faith.hundredths() - 1).into();
                } else {
                    poor.gold.add_cents(-i64::from(1));
                }
                let rejected = serde_json::to_string(&sim.game).unwrap();
                assert!(!sim.player_view().unwrap().allows(&command).unwrap());
                assert!(sim.execute(actor, command.clone()).is_err());
                assert_eq!(serde_json::to_string(&sim.game).unwrap(), rejected);
                sim.game = serde_json::from_str(&before).unwrap();
                sim.execute(actor, command).unwrap();
                let Production::District { plot, .. } = target else {
                    unreachable!()
                };
                let d = sim
                    .game
                    .districts
                    .get(sim.game.board.get(plot).unwrap().district.unwrap())
                    .unwrap();
                assert_eq!(d.construction_cost, construction);
                assert_eq!(d.construction, ConstructionStatus::Complete);
                assert_eq!(
                    if faith {
                        sim.game.players.get(actor).unwrap().faith.hundredths()
                    } else {
                        sim.game.players.get(actor).unwrap().gold.cents()
                    },
                    0
                );
                assert_eq!(
                    sim.game.cities.get(cities[0]).unwrap().production.as_ref(),
                    Some(&other)
                );
                assert_eq!(production::progress(&sim.game, cities[0]), 123);
            }
        }
    }
}

#[test]
fn preserve_thanh_government_receipts_and_captured_unique_families_use_installed_metadata() {
    let (mut rules, mut game, actor, cities) = fixture();
    let stock = Ruleset::stock();
    for key in [
        DistrictKind::Preserve,
        DistrictKind::Thanh,
        DistrictKind::GovernmentPlaza,
        DistrictKind::DiplomaticQuarter,
    ] {
        rules
            .districts
            .insert(key.into(), stock.districts[key].clone());
    }
    // Actual stock receipt capabilities exercised through the same quote function.
    let mut context = pricing::context(&rules, &game, actor).unwrap();
    context.progress_percent = 0;
    context.unlocked = [
        DistrictKind::Preserve,
        DistrictKind::GovernmentPlaza,
        DistrictKind::DiplomaticQuarter,
    ]
    .map(|kind| kind.as_str().to_owned())
    .into();
    context.completed = 3;
    assert_eq!(
        pricing::quote(
            &rules,
            &context,
            StartEra::Ancient,
            DistrictKind::Preserve,
            false
        ),
        Some(stock.districts[DistrictKind::Preserve].cost)
    );
    for key in [
        DistrictKind::GovernmentPlaza,
        DistrictKind::DiplomaticQuarter,
    ] {
        assert_eq!(
            pricing::quote(&rules, &context, StartEra::Ancient, key, false),
            Some(2_200)
        );
    }
    assert!(!stock.districts[DistrictKind::Thanh].discount_count);
    // Completion is physical, then a common transfer refresh canonicalizes a foreign Seowon.
    let site = complete(&rules, &mut game, cities[0], DistrictKind::Campus);
    let mut seowon = rules.districts[DistrictKind::Campus].clone();
    seowon.discount_count = true;
    rules.districts.insert(DistrictKind::Seowon, seowon);
    game.districts.get_mut(site).unwrap().kind = DistrictKind::Seowon;
    game.districts.get_mut(site).unwrap().pillaged = true;
    let physical = game.districts.get(site).unwrap().clone();
    let other = game.players.ids().find(|id| *id != actor).unwrap();
    c6_sim::engine::transfer_city(&rules, &mut game, cities[0], other).unwrap();
    assert_eq!(
        pricing::context(&rules, &game, other)
            .unwrap()
            .copies
            .get(DistrictKind::Campus.as_str()),
        Some(&1)
    );
    assert_eq!(pricing::context(&rules, &game, other).unwrap().completed, 1);
    assert_eq!(pricing::context(&rules, &game, actor).unwrap().completed, 0);
    let captured = game.districts.get(site).unwrap();
    assert_eq!(captured.kind, DistrictKind::Campus);
    assert_eq!(captured.city, cities[0]);
    assert_eq!(captured.plot, physical.plot);
    assert_eq!(captured.construction, ConstructionStatus::Complete);
    assert_eq!(captured.construction_cost, physical.construction_cost);
    assert!(captured.pillaged);
    assert_eq!(game.board.get(physical.plot).unwrap().district, Some(site));
    c6_sim::engine::transfer_city(&rules, &mut game, cities[0], actor).unwrap();
    assert_eq!(pricing::context(&rules, &game, actor).unwrap().completed, 1);
    // Remove the recipient's unlock: retained physical district no longer contributes.
    rules
        .districts
        .get_mut(DistrictKind::Campus)
        .unwrap()
        .requirements
        .technology = Some("writing".into());
    game.players
        .get_mut(other)
        .unwrap()
        .technologies
        .remove("writing");
    c6_sim::engine::transfer_city(&rules, &mut game, cities[0], other).unwrap();
    let context = pricing::context(&rules, &game, other).unwrap();
    assert!(!context.unlocked.contains(DistrictKind::Campus.as_str()));
    assert_eq!(context.completed, 0);
    assert!(context.copies.is_empty());
    // Losing count eligibility never removes/heals/reprices the inherited site.
    let retained = game.districts.get(site).unwrap();
    assert_eq!(retained.kind, DistrictKind::Campus);
    assert_eq!(retained.construction_cost, physical.construction_cost);
    assert!(retained.pillaged);
    assert_eq!(game.board.get(physical.plot).unwrap().district, Some(site));
}

#[test]
fn hidden_opponent_districts_do_not_change_owner_context_or_rng() {
    let (rules, mut game, actor, cities) = fixture();
    seed(&rules, &mut game, actor, cities, true);
    let before = serde_json::to_string(&pricing::context(&rules, &game, actor)).unwrap();
    let rng = game.rng.clone();
    let other = game.players.ids().find(|id| *id != actor).unwrap();
    let city = game.cities.insert(City {
        owner: other,
        founder: other,
        ..Default::default()
    });
    game.players.get_mut(other).unwrap().cities.push(city);
    let d = game.districts.insert(District {
        city,
        kind: DistrictKind::TheaterSquare,
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(d);
    assert_eq!(
        serde_json::to_string(&pricing::context(&rules, &game, actor)).unwrap(),
        before
    );
    assert_eq!(game.rng, rng);
}

#[test]
fn one_family_threshold_and_first_copy_exception_are_separate() {
    let (mut rules, mut game, actor, cities) = fixture();
    for (key, def) in rules.districts.iter_mut() {
        def.discount_count = key == DistrictKind::Campus;
    }
    complete(&rules, &mut game, cities[0], DistrictKind::Campus);
    pricing::refresh(&rules, &mut game, actor);
    // One family can never be underrepresented relative to its own complete copies.
    assert_eq!(
        quote(&rules, &game, cities[1], DistrictKind::Campus),
        10_000
    );
    rules
        .districts
        .get_mut(DistrictKind::HolySite)
        .unwrap()
        .discount_count = true;
    pricing::refresh(&rules, &mut game, actor);
    assert_eq!(
        quote(&rules, &game, cities[1], DistrictKind::HolySite),
        10_000
    ); // B < A
    complete(&rules, &mut game, cities[1], DistrictKind::Campus);
    pricing::refresh(&rules, &mut game, actor);
    assert_eq!(
        quote(&rules, &game, cities[0], DistrictKind::HolySite),
        6_000
    );
    assert_eq!(
        pricing::cost(&rules, &game, cities[0], DistrictKind::HolySite, true),
        Some(10_000)
    );
    let target = item(&rules, &game, cities[0], DistrictKind::HolySite);
    production::select(&rules, &mut game, cities[0], target.clone()).unwrap();
    assert_eq!(
        query::production_cost_in_city(&rules, &game, cities[0], &target),
        Some(6_000)
    );
}

#[test]
fn unlocking_and_repeatable_research_both_refresh_delayed_completion_history() {
    let (mut rules, mut game, actor, cities) = fixture();
    rules
        .districts
        .get_mut(DistrictKind::TheaterSquare)
        .unwrap()
        .requirements
        .technology = Some("writing".into());
    seed(&rules, &mut game, actor, cities, false);
    let before = pricing::context(&rules, &game, actor).unwrap();
    assert_eq!(before.unlocked.len(), 2);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    assert!(grant_research(&sim.rules, &mut sim.game, actor, "writing", false).unwrap());
    sim.execute(
        actor,
        Command::SetProduction {
            city: cities[0],
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    assert_eq!(
        pricing::context(&sim.rules, &sim.game, actor)
            .unwrap()
            .unlocked
            .len(),
        3
    );
    complete(&sim.rules, &mut sim.game, cities[1], DistrictKind::HolySite);
    assert_eq!(
        pricing::context(&sim.rules, &sim.game, actor)
            .unwrap()
            .completed,
        3
    );
    assert!(grant_research(&sim.rules, &mut sim.game, actor, "future_tech", false).unwrap());
    sim.execute(
        actor,
        Command::SetProduction {
            city: cities[0],
            production: Production::Unit("builder".into()),
        },
    )
    .unwrap();
    assert_eq!(
        pricing::context(&sim.rules, &sim.game, actor)
            .unwrap()
            .completed,
        4
    );
    complete(
        &sim.rules,
        &mut sim.game,
        cities[0],
        DistrictKind::TheaterSquare,
    );
    assert_eq!(
        pricing::context(&sim.rules, &sim.game, actor)
            .unwrap()
            .completed,
        4
    );
    assert!(grant_research(&sim.rules, &mut sim.game, actor, "future_tech", false).unwrap());
    sim.execute(
        actor,
        Command::SetProduction {
            city: cities[0],
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    assert_eq!(
        pricing::context(&sim.rules, &sim.game, actor)
            .unwrap()
            .completed,
        5
    );
}

#[test]
fn a_fresh_nonfirst_purchase_receives_discount_and_completion_remains_deferred() {
    for faith in [false, true] {
        let (rules, mut game, actor, cities) = fixture();
        seed(&rules, &mut game, actor, cities, true);
        complete(&rules, &mut game, cities[0], DistrictKind::TheaterSquare);
        assert_eq!(pricing::context(&rules, &game, actor).unwrap().completed, 4);
        assert_eq!(
            quote(&rules, &game, cities[1], DistrictKind::TheaterSquare),
            6_000
        );
        let target = item(&rules, &game, cities[1], DistrictKind::TheaterSquare);
        governor(&mut game, actor, cities[1], faith);
        let charge = 6_000 * if faith { 2 } else { 4 };
        game.players.get_mut(actor).unwrap().gold.set_cents(charge);
        game.players.get_mut(actor).unwrap().faith = charge.into();
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        let cmd = Command::Purchase {
            city: cities[1],
            item: target.clone(),
            currency: if faith {
                Currency::Faith
            } else {
                Currency::Gold
            },
        };
        assert!(sim.player_view().unwrap().allows(&cmd).unwrap());
        assert_eq!(
            query::purchase_cost(&sim.rules, &sim.game, actor, cities[1], &target, faith),
            Some(charge)
        );
        sim.execute(actor, cmd).unwrap();
        let Production::District { plot, .. } = target else {
            unreachable!()
        };
        let d = sim
            .game
            .districts
            .get(sim.game.board.get(plot).unwrap().district.unwrap())
            .unwrap();
        assert_eq!(d.construction_cost, 6_000);
        assert_eq!(
            pricing::context(&sim.rules, &sim.game, actor)
                .unwrap()
                .completed,
            4
        );
        assert_eq!(
            quote(
                &sim.rules,
                &sim.game,
                cities[1],
                DistrictKind::TheaterSquare
            ),
            10_000
        );
    }
}

#[test]
fn preserve_contributes_and_thanh_does_not_during_executed_completion() {
    let (mut rules, mut game, actor, cities) = fixture();
    let stock = Ruleset::stock();
    let mut preserve = stock.districts[DistrictKind::Preserve].clone();
    preserve.requirements = Default::default();
    preserve.research_scaling = false;
    rules.districts.insert(DistrictKind::Preserve, preserve);
    let mut thanh = stock.districts[DistrictKind::Thanh].clone();
    thanh.requirements = Default::default();
    rules.districts.insert(DistrictKind::Thanh, thanh);
    // Retain the completed foreign kind through a physical capture-style fixture.
    let id = complete(&rules, &mut game, cities[0], DistrictKind::Campus);
    game.districts.get_mut(id).unwrap().kind = DistrictKind::Thanh;
    complete(&rules, &mut game, cities[0], DistrictKind::HolySite);
    complete(&rules, &mut game, cities[1], DistrictKind::Campus);
    let center = game.cities.get(cities[1]).unwrap().plot;
    let outer = game
        .board
        .ids()
        .find(|&plot| {
            game.board.distance(center, plot) == Some(2)
                && game.board.get(plot).unwrap().owner.is_none()
                && query::is_passable_land(game.board.get(plot).unwrap())
                && game
                    .board
                    .neighbors(plot)
                    .into_iter()
                    .all(|neighbor| game.board.get(neighbor).unwrap().city.is_none())
        })
        .unwrap();
    let tile = game.board.get_mut(outer).unwrap();
    tile.owner = Some(actor);
    tile.feature = None;
    tile.original_vegetation = OriginalVegetation::Absent;
    tile.resource = None;
    game.cities
        .get_mut(cities[1])
        .unwrap()
        .territory
        .insert(outer);
    complete(&rules, &mut game, cities[1], DistrictKind::Preserve);
    pricing::refresh(&rules, &mut game, actor);
    let context = pricing::context(&rules, &game, actor).unwrap();
    assert_eq!(context.unlocked.len(), 4);
    assert_eq!(context.completed, 3);
    assert_eq!(
        context.copies.get(DistrictKind::Preserve.as_str()),
        Some(&1)
    );
    assert!(
        !context
            .copies
            .contains_key(DistrictKind::Encampment.as_str())
    );
    assert_eq!(
        quote(&rules, &game, cities[0], DistrictKind::TheaterSquare),
        10_000
    );
}

#[test]
fn authored_city_transfer_preserves_the_lock_and_raze_refreshes_district_history() {
    let mut rules = Ruleset::stock();
    rules.id = "authored-district-transfer".into();
    let (rules, mut game, actor, cities) = pricing_fixture_for(rules);
    // This secondary city was founded by a rival before its latest ownership changes.
    game.cities.get_mut(cities[1]).unwrap().founder = PlayerId(1);
    seed(&rules, &mut game, actor, cities, false);
    let target = item(&rules, &game, cities[1], DistrictKind::TheaterSquare);
    production::select(&rules, &mut game, cities[1], target.clone()).unwrap();
    let Production::District { plot, .. } = target else {
        unreachable!()
    };
    let site = game.board.get(plot).unwrap().district.unwrap();
    let free = game.players.insert(Player {
        name: "Free Cities".into(),
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Default::default()
    });
    c6_sim::engine::transfer_city(&rules, &mut game, cities[1], free).unwrap();
    pricing::validate(&game).unwrap();
    assert_eq!(pricing::context(&rules, &game, actor).unwrap().completed, 2);
    assert_eq!(pricing::context(&rules, &game, free).unwrap().completed, 1);
    assert_eq!(game.districts.get(site).unwrap().construction_cost, 6_000);
    c6_sim::engine::transfer_city(&rules, &mut game, cities[1], actor).unwrap();
    assert_eq!(game.districts.get(site).unwrap().construction_cost, 6_000);
    game.cities
        .get_mut(cities[1])
        .unwrap()
        .owner_before_occupation = Some(free);
    game.systems.pending_captures.insert(
        cities[1],
        c6_sim::systems::PendingCapture {
            captor: actor,
            previous_owner: free,
        },
    );
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    sim.execute(
        actor,
        Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
            city: cities[1],
            disposition: c6_sim::systems::CaptureDisposition::Raze,
        }),
    )
    .unwrap();
    assert!(!sim.game.cities.contains(cities[1]));
    assert!(!sim.game.districts.contains(site));
    assert_eq!(
        pricing::context(&sim.rules, &sim.game, actor)
            .unwrap()
            .completed,
        2
    );
    assert_eq!(
        pricing::context(&sim.rules, &sim.game, free)
            .unwrap()
            .completed,
        0
    );
}

#[test]
fn fresh_typed_initialization_is_explicit_and_ready_history_is_never_reconstructed() {
    let (rules, mut game, actor, cities) = fixture();
    complete(&rules, &mut game, cities[0], DistrictKind::Campus);
    pricing::initialize(&rules, &mut game);
    assert_eq!(pricing::context(&rules, &game, actor).unwrap().completed, 0);
    let mut delayed = game.clone();
    pricing::refresh(&rules, &mut delayed, actor);
    complete(&rules, &mut delayed, cities[1], DistrictKind::Campus);
    pricing::initialize(&rules, &mut delayed);
    assert_eq!(
        pricing::context(&rules, &delayed, actor).unwrap().completed,
        1
    );
    assert_eq!(
        pricing::context(&rules, &delayed, actor)
            .unwrap()
            .copies
            .get(DistrictKind::Campus.as_str()),
        Some(&2)
    );
    let rules = Arc::new(rules);
    let sim = Simulator::new(rules.clone(), game.clone()).unwrap();
    assert_eq!(
        pricing::context(&rules, &sim.game, actor)
            .unwrap()
            .completed,
        0
    );
    game.systems.district_pricing = State::Ready {
        completed: Default::default(),
    };
    assert!(Simulator::new(rules.clone(), game.clone()).is_err());
    game.systems.district_pricing = State::Uninitialized;
    let sim = Simulator::new(rules.clone(), game).unwrap();
    assert_eq!(
        pricing::context(&rules, &sim.game, actor)
            .unwrap()
            .completed,
        1
    );
    let mut old: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    old["version"] = serde_json::json!(c6_sim::engine::SNAPSHOT_VERSION - 1);
    assert!(Simulator::from_snapshot_json(rules, &old.to_string()).is_err());
}

#[test]
fn cyclic_replacement_rules_and_direct_quotes_reject_instead_of_selecting_a_family() {
    let (mut rules, game, actor, _) = fixture();
    let context = pricing::context(&rules, &game, actor).unwrap();
    let mut replacement = rules.unique_content[DistrictKind::Seowon.as_str()].clone();
    replacement.replaces = Some(DistrictKind::Seowon.as_str().into());
    rules
        .unique_content
        .insert(DistrictKind::Campus.as_str().into(), replacement);
    assert!(pricing::family(&rules, DistrictKind::Campus.as_str()).is_none());
    assert!(pricing::family(&rules, DistrictKind::Seowon.as_str()).is_none());
    assert!(
        pricing::quote(
            &rules,
            &context,
            StartEra::Ancient,
            DistrictKind::Campus,
            false
        )
        .is_none()
    );
    let error = Simulator::new(Arc::new(rules), game)
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("cyclic district replacement"), "{error}");
}

#[test]
fn diplomatic_quarter_reservation_blocks_other_cities_and_production_awards_one_envoy() {
    let (rules, mut game, actor, [host, other]) = fixture();
    let kind = DistrictKind::DiplomaticQuarter;
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("mathematics".into());
    governor(&mut game, actor, other, false);
    game.players.get_mut(actor).unwrap().gold.set_cents(100_000);
    let quarter = item(&rules, &game, host, kind);
    let other_quarter = item(&rules, &game, other, kind);
    let select_quarter = Command::SetProduction {
        city: host,
        production: quarter.clone(),
    };
    let select_scout = |city| Command::SetProduction {
        city,
        production: Production::Unit("scout".into()),
    };
    let alternatives = [
        Command::SetProduction {
            city: other,
            production: other_quarter.clone(),
        },
        Command::EditProductionQueue {
            city: other,
            edit: QueueEdit::Append {
                item: other_quarter.clone(),
            },
        },
        Command::Purchase {
            city: other,
            item: other_quarter,
            currency: Currency::Gold,
        },
    ];
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let envoys = |sim: &Simulator| sim.game.players.get(actor).unwrap().unassigned_envoys;
    let before = envoys(&sim);
    sim.execute(actor, select_scout(other)).unwrap();
    for command in &alternatives {
        assert!(sim.player_view().unwrap().allows(command).unwrap());
    }
    sim.execute(actor, select_quarter.clone()).unwrap();
    sim.execute(actor, select_scout(host)).unwrap();
    assert_eq!(envoys(&sim), before);
    for command in alternatives {
        assert!(!sim.player_view().unwrap().allows(&command).unwrap());
        assert_eq!(
            sim.execute(actor, command).unwrap_err(),
            c6_sim::engine::Error::Invalid("Diplomatic Quarter already present in empire".into())
        );
    }
    assert!(sim.player_view().unwrap().allows(&select_quarter).unwrap());
    sim.execute(actor, select_quarter).unwrap();
    let Production::District { plot, .. } = &quarter else {
        unreachable!()
    };
    assert_eq!(
        sim.game
            .board
            .geometry()
            .distance(sim.game.cities.get(host).unwrap().plot, *plot),
        Some(1)
    );
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, host, &quarter).unwrap();
    production::add(&sim.rules, &mut sim.game, host, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        host,
        &mut vec![]
    ));
    sim.execute(actor, select_scout(host)).unwrap();
    assert_eq!(envoys(&sim), before + 1);

    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    c6_sim::ordinary_content::on_event(
        &restored.rules,
        &mut restored.game,
        &c6_sim::engine::GameEvent::ProductionCompleted {
            actor,
            city: host,
            item: quarter,
            source: c6_sim::engine::ProductionSource::Production,
            plaza_legacy_resolved: false,
        },
    );
    assert_eq!(envoys(&restored), before + 1);
}

#[test]
fn purchased_diplomatic_quarter_awards_envoy_only_beside_its_city_center() {
    for adjacent in [true, false] {
        let (rules, mut game, actor, [host, _]) = fixture();
        let kind = DistrictKind::DiplomaticQuarter;
        let player = game.players.get_mut(actor).unwrap();
        player.technologies.insert("mathematics".into());
        player.gold.set_cents(100_000);
        let before = player.unassigned_envoys;
        governor(&mut game, actor, host, false);

        let quarter = if adjacent {
            item(&rules, &game, host, kind)
        } else {
            let center = game.cities.get(host).unwrap().plot;
            let geometry = game.board.geometry();
            let plot = geometry
                .neighbors(center)
                .into_iter()
                .flat_map(|near| geometry.neighbors(near))
                .find(|&plot| {
                    geometry.distance(center, plot) == Some(2)
                        && game.board.get(plot).unwrap().owner.is_none()
                        && !game
                            .systems
                            .geography
                            .wonders
                            .values()
                            .any(|w| w.tiles.contains(&plot))
                })
                .unwrap();
            let tile = game.board.get_mut(plot).unwrap();
            tile.owner = Some(actor);
            tile.terrain = Terrain::Grassland;
            tile.feature = None;
            tile.original_vegetation = OriginalVegetation::Absent;
            tile.resource = None;
            game.cities.get_mut(host).unwrap().territory.insert(plot);
            cliffs::reconcile(&mut game.board);
            c6_sim::visibility::refresh_visibility(&rules, &mut game);
            Production::District {
                kind: kind.into(),
                plot,
                layout: Default::default(),
            }
        };

        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        let purchase = Command::Purchase {
            city: host,
            item: quarter,
            currency: Currency::Gold,
        };
        assert!(sim.player_view().unwrap().allows(&purchase).unwrap());
        sim.execute(actor, purchase).unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().unassigned_envoys,
            before + u32::from(adjacent)
        );
    }
}
