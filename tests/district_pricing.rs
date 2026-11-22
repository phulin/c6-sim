use c6_sim::{
    civilization::CivilizationSelection,
    district_pricing::{self as pricing, Discount, State},
    engine::{Command, Currency, Simulator, grant_research},
    ids::*,
    model::*,
    production::{self, ConstructionStatus, QueueEdit},
    query,
    rules::Ruleset,
    setup::{GameConfig, StartEra, new_game_with_roster},
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game, PlayerId, [CityId; 2]) {
    let mut rules = Ruleset::stock();
    // Three explicit installed families with stable prices isolate count arithmetic.
    for (key, def) in &mut rules.districts {
        def.discount_count = matches!(key.as_str(), "campus" | "holy_site" | "theater_square");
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
        if previous != actor {
            sim.game
                .players
                .get_mut(previous)
                .unwrap()
                .units
                .retain(|unit| *unit != id);
            sim.game.players.get_mut(actor).unwrap().units.push(id);
            sim.game.units.get_mut(id).unwrap().owner = actor;
        }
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
        let plots = sim.game.cities.get(*city).unwrap().territory.clone();
        for plot in plots {
            let tile = sim.game.board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Grassland;
            tile.feature = None;
            tile.original_vegetation = OriginalVegetation::Absent;
            tile.resource = None;
        }
    }
    c6_sim::visibility::refresh_visibility(&rules, &mut sim.game);
    (rules, sim.game, actor, [cities[0], cities[1]])
}
fn item(rules: &Ruleset, game: &Game, city: CityId, kind: &str) -> Production {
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
        kind: kind.into(),
        plot,
        layout: Default::default(),
    }
}
fn complete(rules: &Ruleset, game: &mut Game, city: CityId, kind: &str) -> DistrictId {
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
    complete(rules, game, cities[0], "campus");
    complete(rules, game, cities[0], "holy_site");
    complete(rules, game, cities[1], "campus");
    if fourth {
        complete(rules, game, cities[1], "holy_site");
    }
    pricing::refresh(rules, game, actor);
}
fn quote(rules: &Ruleset, game: &Game, city: CityId, kind: &str) -> i32 {
    pricing::cost(rules, game, city, kind, false).unwrap()
}

#[test]
fn district_research_scaling_and_discount_truncate_before_game_speed() {
    let (mut rules, mut game, actor, cities) = fixture_for(
        Ruleset::stock(),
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
    let holy_site = item(&rules, &game, city, "holy_site");
    let suguba = item(&rules, &game, city, "suguba");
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
    complete(&rules, &mut game, cities[0], "holy_site");
    complete(&rules, &mut game, cities[1], "holy_site");
    complete(&rules, &mut game, cities[1], "campus");
    pricing::refresh(&rules, &mut game, actor);
    let context = pricing::context(&rules, &game, actor).unwrap();
    let suguba = item(&rules, &game, city, "suguba");
    let other_suguba = item(&rules, &game, cities[1], "suguba");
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

    rules.districts.get_mut("suguba").unwrap().cost = 2_701;
    assert_eq!(
        pricing::quote(&rules, &context, StartEra::Ancient, "suguba", false),
        Some(2_932)
    );
}

#[test]
fn reservations_consume_integer_and_fractional_average_eligibility_and_keep_locks() {
    for fourth in [false, true] {
        let (rules, mut game, actor, cities) = fixture();
        assert_eq!(quote(&rules, &game, cities[0], "theater_square"), 10_000);
        seed(&rules, &mut game, actor, cities, fourth);
        assert_eq!(quote(&rules, &game, cities[0], "theater_square"), 6_000);
        let first = item(&rules, &game, cities[0], "theater_square");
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
            quote(&rules, &game, cities[1], "theater_square"),
            if fourth { 6_000 } else { 10_000 }
        );
        let second = item(&rules, &game, cities[1], "theater_square");
        production::select(&rules, &mut game, cities[1], second.clone()).unwrap();
        production::select(
            &rules,
            &mut game,
            cities[1],
            Production::Unit("scout".into()),
        )
        .unwrap();
        assert_eq!(quote(&rules, &game, cities[0], "theater_square"), 10_000);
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
    complete(&rules, &mut game, cities[0], "campus");
    complete(&rules, &mut game, cities[0], "holy_site");
    complete(&rules, &mut game, cities[1], "campus");
    assert_eq!(quote(&rules, &game, cities[0], "theater_square"), 10_000);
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
        quote(&restored.rules, &restored.game, cities[0], "theater_square"),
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
        "aqueduct",
        "bath",
        "canal",
        "neighborhood",
        "thanh",
        "spaceport",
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
            if key == "spaceport" {
                before
            } else {
                def.cost * 10
            }
        );
        assert!(!def.specialty);
        game.players.get_mut(actor).unwrap().technologies.clear();
    }
    let mut custom = stock.districts["campus"].clone();
    custom.cost = 333;
    custom.research_scaling = false;
    custom.discount_count = false;
    custom.discount = Discount::None;
    rules.districts.insert("campus".into(), custom);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(rules.technologies.keys().cloned());
    assert_eq!(quote(&rules, &game, cities[0], "campus"), 333);
    assert_eq!(
        stock.districts["bath"].cost * 2,
        stock.districts["aqueduct"].cost
    );
    assert_eq!(
        stock.districts["cothon"].cost * 2,
        stock.districts["harbor"].cost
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
            established_departures: Default::default(),
        });
    game.cities.get_mut(city).unwrap().governor = Some(kind.into());
}

#[test]
fn start_era_sets_the_district_price_and_queued_sites_lock_the_fixed_basis() {
    let (mut rules, mut game, actor, cities) = fixture();
    rules.districts.get_mut("holy_site").unwrap().cost = 100;
    let city = cities[0];
    let legacy = item(&rules, &game, cities[1], "holy_site");
    let item = item(&rules, &game, city, "campus");
    let Production::District { plot, .. } = item else {
        unreachable!()
    };
    game.world.era = Era::Future;
    game.systems.environment.speed_percent = 300;
    for start in [StartEra::Ancient, StartEra::Industrial] {
        game.world.start_era = start;
        assert_eq!(quote(&rules, &game, city, "campus"), 10_000);
        assert_eq!(
            query::production_cost_in_city(&rules, &game, city, &item),
            Some(30_000)
        );
    }
    // The same stored basis can also come from an ordinary pre-existing reservation.
    production::select(&rules, &mut game, cities[1], legacy.clone()).unwrap();
    for start in [StartEra::Modern, StartEra::Atomic, StartEra::Information] {
        game.world.start_era = start;
        assert_eq!(quote(&rules, &game, city, "campus"), 100);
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
    assert!(
        sim.decision_frame()
            .unwrap()
            .action_space()
            .contains(&append)
    );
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
            p.gold = 0;
            p.faith = 0;
            let item = item(&rules, &game, city, "campus");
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
            let frame = sim.decision_frame().unwrap();
            let space = frame.action_space();
            assert!(space.contains(&command));
            assert!(!space.contains(&wrong));
            assert!(sim.execute(actor, wrong).is_err());
            let occupied = Command::Purchase {
                city,
                item: Production::District {
                    kind: "campus".into(),
                    plot: sim.game.cities.get(city).unwrap().plot,
                    layout: Default::default(),
                },
                currency,
            };
            assert!(!space.contains(&occupied));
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
            assert_eq!((p.gold, p.faith), (0, 0));
        }
    }
}

#[test]
fn both_currencies_new_first_copy_and_placed_discounted_purchase_agree_with_observation() {
    for speed in [0, 50, 67, 100, 150, 300] {
        for faith in [false, true] {
            for placed in [false, true] {
                let (rules, mut game, actor, cities) = fixture();
                seed(&rules, &mut game, actor, cities, false);
                let target = item(&rules, &game, cities[0], "theater_square");
                if placed {
                    production::select(&rules, &mut game, cities[0], target.clone()).unwrap();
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
                p.gold = charge;
                p.faith = charge;
                let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
                let command = Command::Purchase {
                    city: cities[0],
                    item: target.clone(),
                    currency: if faith {
                        Currency::Faith
                    } else {
                        Currency::Gold
                    },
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
                let frame = sim.decision_frame().unwrap();
                assert!(frame.action_space().contains(&command));
                // Legacy imported observation terms omit speed and resolve to
                // Standard even when the live game uses another preset.
                fn omit_term_speed(value: &mut serde_json::Value) {
                    match value {
                        serde_json::Value::Object(fields) => {
                            if fields.contains_key("governor_percent") {
                                fields.remove("speed_percent");
                            }
                            for child in fields.values_mut() {
                                omit_term_speed(child);
                            }
                        }
                        serde_json::Value::Array(items) => {
                            for child in items {
                                omit_term_speed(child);
                            }
                        }
                        _ => {}
                    }
                }
                let mut legacy = serde_json::to_value(frame.observation()).unwrap();
                omit_term_speed(&mut legacy);
                let legacy = serde_json::from_value(legacy).unwrap();
                assert_eq!(
                    c6_sim::action_space::from_observation(&sim.rules, &legacy).contains(&command),
                    percent >= 100,
                );
                let mut observed = frame.observation().clone();
                let valid_space = c6_sim::action_space::from_observation(&sim.rules, &observed);
                assert!(
                    !valid_space
                        .unavailable_domains
                        .iter()
                        .any(|entry| entry.reason.contains("district pricing"))
                );
                observed
                    .construction
                    .as_mut()
                    .unwrap()
                    .district_pricing
                    .as_mut()
                    .unwrap()
                    .actor = PlayerId(u32::MAX);
                let invalid_space = c6_sim::action_space::from_observation(&sim.rules, &observed);
                assert!(
                    invalid_space
                        .unavailable_domains
                        .iter()
                        .any(
                            |entry| entry.domain == c6_sim::action_space::ActionDomain::Primitive
                                && entry.reason.contains("district pricing")
                        )
                );
                if !placed {
                    assert!(!invalid_space.contains(&command));
                }
                observed.construction.as_mut().unwrap().district_pricing = None;
                let missing_space = c6_sim::action_space::from_observation(&sim.rules, &observed);
                assert!(
                    missing_space
                        .unavailable_domains
                        .iter()
                        .any(
                            |entry| entry.domain == c6_sim::action_space::ActionDomain::Primitive
                                && entry.reason.contains("district pricing")
                        )
                );
                // Missing fresh context cannot produce an affirmative spatial purchase choice.
                if !placed {
                    assert!(
                        !c6_sim::action_space::from_observation(&sim.rules, &observed)
                            .contains(&command)
                    );
                }
                let before = serde_json::to_string(&sim.game).unwrap();
                let poor = sim.game.players.get_mut(actor).unwrap();
                if faith {
                    poor.faith -= 1;
                } else {
                    poor.gold -= 1;
                }
                let rejected = serde_json::to_string(&sim.game).unwrap();
                let poor_observation =
                    c6_sim::visibility::observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
                assert!(
                    !c6_sim::action_space::from_observation(&sim.rules, &poor_observation)
                        .contains(&command)
                );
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
                        sim.game.players.get(actor).unwrap().faith
                    } else {
                        sim.game.players.get(actor).unwrap().gold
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
        "preserve",
        "thanh",
        "government_plaza",
        "diplomatic_quarter",
    ] {
        rules
            .districts
            .insert(key.into(), stock.districts[key].clone());
    }
    // Actual stock receipt capabilities exercised through the same quote function.
    let mut context = pricing::context(&rules, &game, actor).unwrap();
    context.progress_percent = 0;
    context.unlocked = ["preserve", "government_plaza", "diplomatic_quarter"]
        .map(String::from)
        .into();
    context.completed = 3;
    assert_eq!(
        pricing::quote(&rules, &context, StartEra::Ancient, "preserve", false),
        Some(stock.districts["preserve"].cost)
    );
    for key in ["government_plaza", "diplomatic_quarter"] {
        assert_eq!(
            pricing::quote(&rules, &context, StartEra::Ancient, key, false),
            Some(2_200)
        );
    }
    assert!(!stock.districts["thanh"].discount_count);
    // Completion is physical, then a common transfer refresh canonicalizes a foreign Seowon.
    let site = complete(&rules, &mut game, cities[0], "campus");
    let mut seowon = rules.districts["campus"].clone();
    seowon.discount_count = true;
    rules.districts.insert("seowon".into(), seowon);
    game.districts.get_mut(site).unwrap().kind = "seowon".into();
    game.districts.get_mut(site).unwrap().pillaged = true;
    let physical = game.districts.get(site).unwrap().clone();
    let other = game.players.ids().find(|id| *id != actor).unwrap();
    c6_sim::engine::transfer_city(&rules, &mut game, cities[0], other).unwrap();
    assert_eq!(
        pricing::context(&rules, &game, other)
            .unwrap()
            .copies
            .get("campus"),
        Some(&1)
    );
    assert_eq!(pricing::context(&rules, &game, other).unwrap().completed, 1);
    assert_eq!(pricing::context(&rules, &game, actor).unwrap().completed, 0);
    let captured = game.districts.get(site).unwrap();
    assert_eq!(captured.kind, "campus");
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
        .get_mut("campus")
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
    assert!(!context.unlocked.contains("campus"));
    assert_eq!(context.completed, 0);
    assert!(context.copies.is_empty());
    // Losing count eligibility never removes/heals/reprices the inherited site.
    let retained = game.districts.get(site).unwrap();
    assert_eq!(retained.kind, "campus");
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
        kind: "theater_square".into(),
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
    for (key, def) in &mut rules.districts {
        def.discount_count = key == "campus";
    }
    complete(&rules, &mut game, cities[0], "campus");
    pricing::refresh(&rules, &mut game, actor);
    // One family can never be underrepresented relative to its own complete copies.
    assert_eq!(quote(&rules, &game, cities[1], "campus"), 10_000);
    rules.districts.get_mut("holy_site").unwrap().discount_count = true;
    pricing::refresh(&rules, &mut game, actor);
    assert_eq!(quote(&rules, &game, cities[1], "holy_site"), 10_000); // B < A
    complete(&rules, &mut game, cities[1], "campus");
    pricing::refresh(&rules, &mut game, actor);
    assert_eq!(quote(&rules, &game, cities[0], "holy_site"), 6_000);
    assert_eq!(
        pricing::cost(&rules, &game, cities[0], "holy_site", true),
        Some(10_000)
    );
    let target = item(&rules, &game, cities[0], "holy_site");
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
        .get_mut("theater_square")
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
    complete(&sim.rules, &mut sim.game, cities[1], "holy_site");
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
    complete(&sim.rules, &mut sim.game, cities[0], "theater_square");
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
        complete(&rules, &mut game, cities[0], "theater_square");
        assert_eq!(pricing::context(&rules, &game, actor).unwrap().completed, 4);
        assert_eq!(quote(&rules, &game, cities[1], "theater_square"), 6_000);
        let target = item(&rules, &game, cities[1], "theater_square");
        governor(&mut game, actor, cities[1], faith);
        let charge = 6_000 * if faith { 2 } else { 4 };
        game.players.get_mut(actor).unwrap().gold = charge;
        game.players.get_mut(actor).unwrap().faith = charge;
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
        assert!(sim.decision_frame().unwrap().action_space().contains(&cmd));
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
            quote(&sim.rules, &sim.game, cities[1], "theater_square"),
            10_000
        );
    }
}

#[test]
fn preserve_contributes_and_thanh_does_not_during_executed_completion() {
    let (mut rules, mut game, actor, cities) = fixture();
    let stock = Ruleset::stock();
    let mut preserve = stock.districts["preserve"].clone();
    preserve.requirements = Default::default();
    preserve.research_scaling = false;
    rules.districts.insert("preserve".into(), preserve);
    let mut thanh = stock.districts["thanh"].clone();
    thanh.requirements = Default::default();
    rules.districts.insert("thanh".into(), thanh);
    // Retain the completed foreign kind through a physical capture-style fixture.
    let id = complete(&rules, &mut game, cities[0], "campus");
    game.districts.get_mut(id).unwrap().kind = "thanh".into();
    complete(&rules, &mut game, cities[0], "holy_site");
    complete(&rules, &mut game, cities[1], "campus");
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
    complete(&rules, &mut game, cities[1], "preserve");
    pricing::refresh(&rules, &mut game, actor);
    let context = pricing::context(&rules, &game, actor).unwrap();
    assert_eq!(context.unlocked.len(), 4);
    assert_eq!(context.completed, 3);
    assert_eq!(context.copies.get("preserve"), Some(&1));
    assert!(!context.copies.contains_key("encampment"));
    assert_eq!(quote(&rules, &game, cities[0], "theater_square"), 10_000);
}

#[test]
fn city_loss_raze_and_a_new_free_owner_refresh_only_affected_history_and_preserve_lock() {
    let (rules, mut game, actor, cities) = fixture();
    seed(&rules, &mut game, actor, cities, false);
    let target = item(&rules, &game, cities[1], "theater_square");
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
    complete(&rules, &mut game, cities[0], "campus");
    pricing::initialize(&rules, &mut game);
    assert_eq!(pricing::context(&rules, &game, actor).unwrap().completed, 0);
    let mut delayed = game.clone();
    pricing::refresh(&rules, &mut delayed, actor);
    complete(&rules, &mut delayed, cities[1], "campus");
    pricing::initialize(&rules, &mut delayed);
    assert_eq!(
        pricing::context(&rules, &delayed, actor).unwrap().completed,
        1
    );
    assert_eq!(
        pricing::context(&rules, &delayed, actor)
            .unwrap()
            .copies
            .get("campus"),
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
    let mut replacement = rules.unique_content["seowon"].clone();
    replacement.replaces = Some("seowon".into());
    rules.unique_content.insert("campus".into(), replacement);
    assert!(pricing::family(&rules, "campus").is_none());
    assert!(pricing::family(&rules, "seowon").is_none());
    assert!(pricing::quote(&rules, &context, StartEra::Ancient, "campus", false).is_none());
    let error = Simulator::new(Arc::new(rules), game)
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("cyclic district replacement"), "{error}");
}

#[test]
fn diplomatic_quarter_reservation_blocks_other_cities_and_production_awards_one_envoy() {
    let (rules, mut game, actor, [host, other]) = fixture();
    let kind = "diplomatic_quarter";
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("mathematics".into());
    governor(&mut game, actor, other, false);
    game.players.get_mut(actor).unwrap().gold = 100_000;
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
        assert!(
            sim.decision_frame()
                .unwrap()
                .action_space()
                .contains(command)
        );
    }
    sim.execute(actor, select_quarter.clone()).unwrap();
    sim.execute(actor, select_scout(host)).unwrap();
    assert_eq!(envoys(&sim), before);
    for command in alternatives {
        assert!(
            !sim.decision_frame()
                .unwrap()
                .action_space()
                .contains(&command)
        );
        assert_eq!(
            sim.execute(actor, command).unwrap_err(),
            c6_sim::engine::Error::Invalid("Diplomatic Quarter already present in empire".into())
        );
    }
    assert!(
        sim.decision_frame()
            .unwrap()
            .action_space()
            .contains(&select_quarter)
    );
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
        },
    );
    assert_eq!(envoys(&restored), before + 1);
}

#[test]
fn purchased_diplomatic_quarter_awards_envoy_only_beside_its_city_center() {
    for adjacent in [true, false] {
        let (rules, mut game, actor, [host, _]) = fixture();
        let kind = "diplomatic_quarter";
        let player = game.players.get_mut(actor).unwrap();
        player.technologies.insert("mathematics".into());
        player.gold = 100_000;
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
        assert!(
            sim.decision_frame()
                .unwrap()
                .action_space()
                .contains(&purchase)
        );
        sim.execute(actor, purchase).unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().unassigned_envoys,
            before + u32::from(adjacent)
        );
    }
}
