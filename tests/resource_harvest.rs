//! Resource harvest yields and the external-policy contract.
use c6_sim::action_space::resolves;
use c6_sim::city_economy::FoodBank;
use c6_sim::{
    MovementPoints, Simulator, city_economy,
    engine::{Command, Obligation},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, Feature, Governor, Improvement, Production, Terrain, Unit},
    production, query,
    rules::{HarvestYield, ResourceClass, ResourceHarvest, Ruleset},
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture(resource: &str) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    fixture_with_rules(resource, Ruleset::stock())
}

fn fixture_with_rules(
    resource: &str,
    rules: Ruleset,
) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    let rules = Arc::new(rules);
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, found).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .board
        .neighbors(center)
        .into_iter()
        .find(|p| {
            sim.game
                .board
                .get(*p)
                .is_some_and(|t| t.city.is_none() && t.district.is_none())
        })
        .unwrap();
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(plot);
    let river = sim.game.board.get(plot).unwrap().river;
    *sim.game.board.get_mut(plot).unwrap() = c6_sim::model::Plot {
        owner: Some(actor),
        terrain: Terrain::Grassland,
        river,
        resource: Some(resource.into()),
        ..Default::default()
    };
    let builder = sim.game.units.insert(Unit {
        owner: actor,
        kind: "builder".into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 3,
        ..Default::default()
    });
    let p = sim.game.players.get_mut(actor).unwrap();
    p.units.push(builder);
    if let Some(harvest) = sim.rules.resources[resource].harvest.as_ref() {
        p.technologies.insert(harvest.technology.clone());
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, city, builder, plot)
}

fn command(builder: UnitId, city: CityId) -> Command {
    Command::HarvestResource {
        builder,
        city: Some(city),
    }
}

fn amount(sim: &Simulator, actor: PlayerId, resource: &str) -> i32 {
    let progress =
        city_economy::research_progress_percent(&sim.rules, sim.game.players.get(actor).unwrap());
    sim.rules.resources[resource]
        .harvest
        .as_ref()
        .unwrap()
        .base_yield
        * (100 + 9 * progress)
        / 10_000
        * 100
}

fn assert_rejected(sim: &mut Simulator, actor: PlayerId, command: Command) {
    let before = serde_json::to_string(&sim.game).unwrap();
    assert!(sim.validate(actor, &command).is_err());
    assert!(sim.execute(actor, command).is_err());
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);
}

#[test]
fn catalog_has_individual_harvest_definitions_and_custom_metadata_is_validated() {
    let rules = Ruleset::stock();
    for (resource, tech, kind, base) in [
        ("wheat", "pottery", HarvestYield::Food, 2000),
        ("rice", "pottery", HarvestYield::Food, 2000),
        ("bananas", "irrigation", HarvestYield::Food, 2000),
        ("cattle", "animal_husbandry", HarvestYield::Food, 2000),
        ("sheep", "animal_husbandry", HarvestYield::Food, 2000),
        ("deer", "animal_husbandry", HarvestYield::Production, 2000),
        ("stone", "masonry", HarvestYield::Production, 2000),
        ("copper", "mining", HarvestYield::Gold, 4000),
        ("fish", "celestial_navigation", HarvestYield::Food, 2000),
        ("crabs", "celestial_navigation", HarvestYield::Gold, 4000),
    ] {
        assert_eq!(
            rules.resources[resource].harvest.as_ref().unwrap(),
            &ResourceHarvest {
                technology: tech.into(),
                yield_kind: kind,
                base_yield: base
            }
        );
    }
    assert!(
        rules
            .resources
            .values()
            .filter(|r| r.class != ResourceClass::Bonus)
            .all(|r| r.harvest.is_none())
    );

    let (sim, _, _, _, _) = fixture("rice");
    for (class, base_yield, technology) in [
        (ResourceClass::Luxury, 2000, "pottery"),
        (ResourceClass::Bonus, 0, "pottery"),
        (ResourceClass::Bonus, 2000, "unknown"),
    ] {
        let mut rules = (*sim.rules).clone();
        let resource = rules.resources.get_mut("rice").unwrap();
        resource.class = class;
        resource.harvest = Some(ResourceHarvest {
            technology: technology.into(),
            base_yield,
            yield_kind: HarvestYield::Food,
        });
        assert!(Simulator::new(Arc::new(rules), sim.game.clone()).is_err());
    }
}

#[test]
fn food_credits_bank_grows_once_keeps_overflow_and_preserves_feature_and_rng() {
    let (mut sim, actor, city, builder, plot) = fixture("rice");
    sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Marsh);
    let expected = amount(&sim, actor, "rice");
    sim.game.cities.get_mut(city).unwrap().food = FoodBank::from_raw_q8(15 * 256 - 1);
    // Food grants bypass upkeep consumption and housing/amenity growth percentages.
    sim.game.cities.get_mut(city).unwrap().amenities_bonus = -10;
    assert_eq!(city_economy::growth_percent(&sim.rules, &sim.game, city), 0);
    let rng = serde_json::to_string(&sim.game.rng).unwrap();
    sim.execute(actor, command(builder, city)).unwrap();
    let c = sim.game.cities.get(city).unwrap();
    assert_eq!(c.population, 2);
    assert_eq!(
        c.food.raw_q8(),
        FoodBank::from_hundredths(expected).raw_q8() - 1
    );
    assert_eq!(
        sim.game.board.get(plot).unwrap().feature,
        Some(Feature::Marsh)
    );
    assert!(sim.game.board.get(plot).unwrap().resource.is_none());
    assert_eq!(sim.game.units.get(builder).unwrap().charges, 2);
    assert!(sim.game.units.get(builder).unwrap().movement.is_empty());
    assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
}

#[test]
fn rice_harvest_caps_only_above_the_next_growth_threshold() {
    let (mut sim, actor, city, builder, _) = fixture("rice");
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .governors
        .push(Governor {
            kind: "magnus".into(),
            city: Some(city),
            established_turn: sim.game.turn,
            ..Default::default()
        });
    sim.game.cities.get_mut(city).unwrap().governor = Some("magnus".into());
    let harvest = amount(&sim, actor, "rice") * 150 / 10_000 * 100;
    let stored = 1500 + 2400 - harvest;
    assert!((0..1500).contains(&stored));
    let base = sim.game;
    for (extra_q8, expected_food) in [(0, 24), (1, 23)] {
        let mut sim = Simulator::new(sim.rules.clone(), base.clone()).unwrap();
        sim.game.cities.get_mut(city).unwrap().food =
            FoodBank::from_raw_q8(FoodBank::from_hundredths(stored).raw_q8() + extra_q8);

        sim.execute(actor, command(builder, city)).unwrap();

        let c = sim.game.cities.get(city).unwrap();
        assert_eq!((c.population, c.food.raw_q8()), (2, expected_food * 256));
    }
}

#[test]
fn custom_definition_drives_yield_and_harvest_caps_large_food_overflow() {
    let (mut sim, actor, city, builder, plot) = fixture("rice");
    let mut rules = (*sim.rules).clone();
    let mut custom = rules.resources["rice"].clone();
    custom.harvest = Some(ResourceHarvest {
        technology: "pottery".into(),
        yield_kind: HarvestYield::Food,
        base_yield: 50000,
    });
    rules.resources.insert("custom_crop".into(), custom);
    sim.rules = Arc::new(rules);
    sim.game.board.get_mut(plot).unwrap().resource = Some("custom_crop".into());
    sim.execute(actor, command(builder, city)).unwrap();
    let c = sim.game.cities.get(city).unwrap();
    assert_eq!(c.population, 2);
    assert_eq!(city_economy::growth_threshold_for_game(&sim.game, 2), 2400);
    assert_eq!(c.food.raw_q8(), 23 * 256);
}

#[test]
fn gold_goes_to_owner_and_magnus_requires_establishment_at_beneficiary() {
    let (base, actor, city, builder, _) = fixture("copper");
    let grant = amount(&base, actor, "copper");
    for (established, multiplier) in [(false, 100), (true, 150)] {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        let turn = sim.game.turn;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .governors
            .push(Governor {
                kind: "magnus".into(),
                city: Some(city),
                established_turn: turn + u32::from(!established),
                ..Default::default()
            });
        let gold = sim.game.players.get(actor).unwrap().gold.cents();
        sim.execute(actor, command(builder, city)).unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents(),
            gold + grant * multiplier / 10_000 * 100
        );
        assert_eq!(
            sim.game.cities.get(city).unwrap().food,
            base.game.cities.get(city).unwrap().food
        );
    }
}

#[test]
fn sea_resources_use_celestial_navigation_and_yield_types() {
    for resource in ["fish", "crabs"] {
        let (mut sim, actor, city, builder, plot) = fixture(resource);
        sim.game.cities.get_mut(city).unwrap().population = 5;
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        sim.game.units.get_mut(builder).unwrap().embarked = true;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .remove("celestial_navigation");
        assert_rejected(&mut sim, actor, command(builder, city));
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert("celestial_navigation".into());
        let grant = amount(&sim, actor, resource);
        let food = sim.game.cities.get(city).unwrap().food;
        let gold = sim.game.players.get(actor).unwrap().gold.cents();
        sim.execute(actor, command(builder, city)).unwrap();
        if resource == "crabs" {
            assert_eq!(
                sim.game.players.get(actor).unwrap().gold.cents(),
                gold + grant
            );
        } else {
            assert_eq!(
                sim.game.cities.get(city).unwrap().food.raw_q8(),
                food.raw_q8() + FoodBank::from_hundredths(grant).raw_q8()
            );
        }
    }
}

#[test]
fn production_finishes_immediately_with_item_bonus_and_only_raw_overflow() {
    for remaining in [1001, 3000, 9000] {
        let (mut sim, actor, city, builder, plot) = fixture("stone");
        sim.game.units.get_mut(builder).unwrap().charges = 1;
        // A large neutral item and an installed custom +100% production policy.
        let mut rules = (*sim.rules).clone();
        rules.units.get_mut("scout").unwrap().cost = 10000;
        rules.policies.insert(
            "harvest_policy".into(),
            c6_sim::rules::PolicyDef {
                effects: vec![c6_sim::ordinary_content::PolicyEffect::Production(
                    c6_sim::ordinary_content::ProductionSelector::Unit("scout".into()),
                    100,
                )],
                ..Default::default()
            },
        );
        sim.rules = Arc::new(rules);
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .policies
            .insert("harvest_policy".into());
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: Production::Unit("scout".into()),
            },
        )
        .unwrap();
        production::add(&sim.rules, &mut sim.game, city, 10000 - remaining).unwrap();
        let base = amount(&sim, actor, "stone");
        let modified = query::production_yield(&sim.rules, &sim.game, city, base);
        assert_eq!(modified, base * 2);
        sim.execute(actor, command(builder, city)).unwrap();
        assert!(sim.game.units.get(builder).is_none());
        assert!(
            !sim.game
                .players
                .get(actor)
                .unwrap()
                .units
                .contains(&builder)
        );
        assert!(sim.game.board.get(plot).unwrap().resource.is_none());
        let c = sim.game.cities.get(city).unwrap();
        if modified >= remaining {
            assert!(c.production.is_none());
            assert_eq!(c.production_bank.overflow, (base - remaining).max(0));
            assert!(
                sim.player_view()
                    .unwrap()
                    .obligations()
                    .contains(&Obligation::Production(city))
            );
            assert!(
                sim.game
                    .units
                    .iter()
                    .any(|(_, u)| u.owner == actor && u.kind == "scout")
            );
        } else {
            assert_eq!(
                production::progress(&sim.game, city),
                10000 - remaining + modified
            );
        }
    }
}

#[test]
fn production_without_order_credits_overflow_and_last_charge_cleans_lifecycle_state() {
    let (mut sim, actor, city, builder, _) = fixture("deer");
    sim.game.units.get_mut(builder).unwrap().charges = 1;
    let grant = amount(&sim, actor, "deer");
    sim.game.systems.tactics.units.entry(builder).or_default();
    sim.execute(actor, command(builder, city)).unwrap();
    assert_eq!(
        sim.game.cities.get(city).unwrap().production_bank.overflow,
        grant
    );
    assert!(sim.game.units.get(builder).is_none());
    assert!(!sim.game.systems.tactics.units.contains_key(&builder));
}

#[test]
fn rejected_commands_are_atomic_for_prerequisites_ownership_charges_and_restrictions() {
    let (base, actor, city, builder, plot) = fixture("rice");
    for case in 0..14 {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        match case {
            0 => {
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .technologies
                    .remove("pottery");
            }
            1 => {
                sim.game.units.get_mut(builder).unwrap().charges = 0;
            }
            2 => {
                sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::ZERO;
            }
            3 => {
                sim.game.units.get_mut(builder).unwrap().kind = "warrior".into();
            }
            4 => {
                sim.game.units.get_mut(builder).unwrap().owner = PlayerId(1);
            }
            5 => {
                sim.game.board.get_mut(plot).unwrap().owner = None;
            }
            6 => {
                sim.game.players.get_mut(actor).unwrap().cities.clear();
            }
            7 => {
                sim.game.board.get_mut(plot).unwrap().district = Some(c6_sim::ids::DistrictId(99));
            }
            8 => {
                sim.game.board.get_mut(plot).unwrap().wonder = Some("pyramids".into());
            }
            9 => {
                sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                    kind: "farm".into(),
                    pillaged: true,
                });
            }
            10 => {
                sim.game.board.get_mut(plot).unwrap().resource = Some("iron".into());
            }
            11 => {
                sim.game.board.get_mut(plot).unwrap().resource = Some("silver".into());
            }
            12 => {
                sim.game.systems.air.fallout.insert(plot, sim.game.turn + 2);
            }
            13 => {
                let p = sim.game.players.get_mut(actor).unwrap();
                p.civilization = "maori".into();
                p.leader = "kupe".into();
            }
            _ => unreachable!(),
        }
        assert_rejected(&mut sim, actor, command(builder, city));
    }
    let mut sim = base;
    assert_rejected(&mut sim, actor, command(builder, CityId(999)));
}

#[test]
fn stock_harvest_uses_the_owning_city_before_nearest_city_and_uses_owner_order_for_ties() {
    let (mut sim, actor, city, builder, original) = fixture("deer");
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .board
        .neighbors(original)
        .into_iter()
        .find(|&plot| sim.game.board.distance(plot, center) == Some(2))
        .unwrap();
    *sim.game.board.get_mut(plot).unwrap() = sim.game.board.get(original).unwrap().clone();
    sim.game.board.get_mut(original).unwrap().resource = None;
    sim.game.units.get_mut(builder).unwrap().plot = plot;
    let owning_city = sim.game.cities.get_mut(city).unwrap();
    owning_city.territory.insert(plot);
    owning_city.worked_plots.remove(&plot);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let adjacent = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|&neighbor| neighbor != center)
        .unwrap();
    let other = sim.game.cities.insert(City {
        owner: actor,
        plot: adjacent,
        population: 1,
        ..Default::default()
    });
    // Player city order can differ from arena ID order when native city slots are reused.
    let player = sim.game.players.get_mut(actor).unwrap();
    player.cities.insert(0, other);
    player.governors.push(Governor {
        kind: "magnus".into(),
        city: Some(other),
        established_turn: sim.game.turn,
        ..Default::default()
    });

    let test_destination = |sim: &mut Simulator, expected: CityId, rejected: CityId| {
        let expected = command(builder, expected);
        let rejected = command(builder, rejected);
        let view = sim.player_view().unwrap();
        let options = view.worker_options(builder);
        assert!(options.contains(&expected));
        assert!(!options.contains(&rejected));
        let action_space = view.action_space().unwrap();
        assert!(action_space.contains(&expected));
        assert!(!action_space.contains(&rejected));
        assert_rejected(sim, actor, rejected);
        sim.validate(actor, &expected).unwrap();
    };
    test_destination(&mut sim, city, other);

    // Authored rules still require the explicitly requested city's territory.
    let mut authored = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    Arc::make_mut(&mut authored.rules).id = "authored-harvest".into();
    authored
        .game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .remove(&plot);
    assert_rejected(&mut authored, actor, command(builder, other));

    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .remove(&plot);
    let tied = sim
        .game
        .board
        .neighbors(adjacent)
        .into_iter()
        .find(|&candidate| {
            candidate != center && sim.game.board.distance(plot, candidate) == Some(2)
        })
        .unwrap();
    sim.game.cities.get_mut(other).unwrap().plot = tied;
    test_destination(&mut sim, other, city);
    let grant = amount(&sim, actor, "deer");
    sim.execute(actor, command(builder, other)).unwrap();
    // Nearest-city fallback does not supply Magnus for resource harvest.
    assert_eq!(
        sim.game.cities.get(other).unwrap().production_bank.overflow,
        grant
    );
    assert_eq!(
        sim.game.cities.get(city).unwrap().production_bank.overflow,
        0
    );
}

#[test]
fn stock_harvest_automatically_resolves_omitted_city_and_reads_legacy_commands() {
    let (mut explicit, actor, city, builder, _) = fixture("deer");
    let cmd = command(builder, city);
    let explicit_json = serde_json::json!({
        "HarvestResource": { "builder": builder.0, "city": city.0 }
    });
    assert_eq!(serde_json::to_value(&cmd).unwrap(), explicit_json);
    let cmd: Command = serde_json::from_value(explicit_json).unwrap();
    let automatic_json = serde_json::json!({ "HarvestResource": { "builder": builder.0 } });
    let automatic: Command = serde_json::from_value(automatic_json.clone()).unwrap();
    assert_eq!(serde_json::to_value(&automatic).unwrap(), automatic_json);
    assert!(explicit.player_view().unwrap().allows(&automatic).unwrap());

    let mut authored = Simulator {
        rules: explicit.rules.clone(),
        game: explicit.game.clone(),
    };
    Arc::make_mut(&mut authored.rules).id = "authored-harvest".into();
    assert_rejected(&mut authored, actor, automatic.clone());

    let snapshot = explicit.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(explicit.rules.clone(), &snapshot).unwrap();
    explicit.execute(actor, cmd).unwrap();
    replay.execute(actor, automatic).unwrap();
    assert_eq!(
        explicit.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

#[test]
fn stock_resource_harvest_without_a_city_removes_the_resource_without_gold() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let builder = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .unwrap()
        .settler;
    let unit = sim.game.units.get_mut(builder).unwrap();
    unit.kind = "builder".into();
    unit.charges = 1;
    let plot = unit.plot;
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.owner = Some(actor);
    tile.resource = Some("copper".into());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("mining".into());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let gold = sim.game.players.get(actor).unwrap().gold.cents();
    let cmd = Command::HarvestResource {
        builder,
        city: None,
    };
    assert!(
        sim.player_view()
            .unwrap()
            .worker_options(builder)
            .contains(&cmd)
    );
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&cmd)
    );
    sim.execute(actor, cmd).unwrap();
    assert!(sim.game.board.get(plot).unwrap().resource.is_none());
    assert!(!sim.game.units.contains(builder));
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), gold);
}

#[test]
fn decision_advertisement_uses_known_resource_without_neighbor_visibility_and_roundtrips() {
    let (mut sim, actor, city, builder, plot) = fixture("rice");
    let action = command(builder, city);
    let neighbor = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| *p != sim.game.cities.get(city).unwrap().plot)
        .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&neighbor);
    let before = serde_json::to_string(&sim.game).unwrap();
    let view = sim.player_view().unwrap();
    assert!(!view.is_visible(neighbor));
    assert!(view.worker_options(builder).contains(&action));
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);

    for (resource, charges) in [(None, 1), (Some("rice".into()), 0)] {
        let mut altered = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
        altered.game.board.get_mut(plot).unwrap().resource = resource;
        altered.game.units.get_mut(builder).unwrap().charges = charges;
        visibility::refresh_visibility(&altered.rules, &mut altered.game);
        assert!(
            !altered
                .player_view()
                .unwrap()
                .worker_options(builder)
                .contains(&action)
        );
        assert_rejected(&mut altered, actor, action.clone());
    }

    let json = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    for run in [&mut sim, &mut replay] {
        run.execute(actor, action.clone()).unwrap();
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );

    let (mut hidden, actor, city, builder, plot) = fixture("rice");
    let mut rules = (*hidden.rules).clone();
    rules.resources.get_mut("rice").unwrap().reveal_technology = Some("radio".into());
    hidden.rules = Arc::new(rules);
    visibility::refresh_visibility(&hidden.rules, &mut hidden.game);
    let action = command(builder, city);
    let view = hidden.player_view().unwrap();
    assert!(view.known_plot(plot).unwrap().resource.is_none());
    assert!(!view.worker_options(builder).contains(&action));
    assert!(
        !hidden
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&action)
    );
    assert_rejected(&mut hidden, actor, action);
}

#[test]
fn rules_digest_binds_harvest_metadata_without_game_schema_change() {
    let (sim, _, _, _, _) = fixture("rice");
    let json = sim.snapshot_json().unwrap();
    let mut changed = (*sim.rules).clone();
    changed
        .resources
        .get_mut("rice")
        .unwrap()
        .harvest
        .as_mut()
        .unwrap()
        .base_yield += 100;
    assert!(Simulator::from_snapshot_json(Arc::new(changed), &json).is_err());
}

#[test]
fn progression_uses_the_more_advanced_installed_research_tree() {
    let (base, actor, city, builder, _) = fixture("copper");
    for completed in [0, 17, base.rules.civics.len()] {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        let p = sim.game.players.get_mut(actor).unwrap();
        p.civics = sim.rules.civics.keys().take(completed).cloned().collect();
        let progress = (p.technologies.len() * 100 / sim.rules.technologies.len())
            .max(completed * 100 / sim.rules.civics.len());
        let expected = 40 * (100 + 9 * progress as i32) / 100 * 100;
        let gold = p.gold.cents();
        let choices = sim.player_view().unwrap().action_space().unwrap();
        if let Some(policies) = choices.families.iter().find_map(|family| {
            if let c6_sim::action_space::ActionFamily::PolicyLoadout(options) = &family.choices {
                options.first_change()
            } else {
                None
            }
        }) {
            sim.execute(actor, Command::SetPolicies { policies })
                .unwrap();
        }
        sim.execute(actor, command(builder, city)).unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents(),
            gold + expected
        );
    }
}

#[test]
fn legacy_resource_metadata_defaults_to_unsupported_harvesting() {
    let (mut sim, actor, city, builder, _) = fixture("rice");
    let mut rules = (*sim.rules).clone();
    let value = &mut serde_json::to_value(&rules.resources["rice"]).unwrap();
    value.as_object_mut().unwrap().remove("harvest");
    rules.resources.insert(
        "rice".into(),
        serde_json::from_value(value.clone()).unwrap(),
    );
    sim.rules = Arc::new(rules);
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command(builder, city))
    );
    assert_rejected(&mut sim, actor, command(builder, city));
}

#[test]
fn quick_and_epic_speed_floor_before_magnus() {
    let (base, actor, city, builder, _) = fixture("copper");
    // The 43 Gold Standard yield becomes 28 on Quick and 64 on Epic.
    for (speed, expected) in [(67, 4_200), (150, 9_600)] {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        sim.game.systems.environment.speed_percent = speed;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .governors
            .push(Governor {
                kind: "magnus".into(),
                city: Some(city),
                established_turn: 0,
                ..Default::default()
            });
        let gold = sim.game.players.get(actor).unwrap().gold.cents();
        sim.execute(actor, command(builder, city)).unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents(),
            gold + expected
        );
    }
}

fn remove_improvement(builder: UnitId) -> Command {
    Command::RemoveImprovement { builder }
}

#[test]
fn improvement_removal_is_charge_free_and_preserves_the_rest_of_the_tile() {
    for pillaged in [false, true] {
        let (mut sim, actor, city, builder, plot) = fixture("rice");
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.improvement = Some(Improvement {
            kind: "farm".into(),
            pillaged,
        });
        tile.feature = Some(Feature::Marsh);
        tile.road = c6_sim::RouteTier::Ancient;
        tile.route_pillaged = true;
        // Free work does not use the charge-requiring builder validator.
        sim.game.units.get_mut(builder).unwrap().charges = 0;
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let rng = serde_json::to_string(&sim.game.rng).unwrap();
        let food = sim.game.cities.get(city).unwrap().food;
        let gold = sim.game.players.get(actor).unwrap().gold.cents();
        let housing = city_economy::housing_hundredths(&sim.rules, &sim.game, city);
        let command = remove_improvement(builder);
        let json = sim.snapshot_json().unwrap();
        let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
        for run in [&mut sim, &mut restored] {
            assert!(
                run.player_view()
                    .unwrap()
                    .action_space()
                    .unwrap()
                    .contains(&command)
            );
            run.execute(actor, command.clone()).unwrap();
            let tile = run.game.board.get(plot).unwrap();
            assert!(tile.improvement.is_none());
            assert_eq!(tile.resource.as_deref(), Some("rice"));
            assert_eq!(tile.feature, Some(Feature::Marsh));
            assert_eq!(tile.road, c6_sim::RouteTier::Ancient);
            assert!(tile.route_is_pillaged());
            let unit = run.game.units.get(builder).unwrap();
            assert_eq!(unit.charges, 0);
            assert!(unit.movement.is_empty());
            assert_eq!(run.game.cities.get(city).unwrap().food, food);
            assert_eq!(run.game.players.get(actor).unwrap().gold.cents(), gold);
            assert_eq!(serde_json::to_string(&run.game.rng).unwrap(), rng);
            let removed_housing = city_economy::housing_hundredths(&run.rules, &run.game, city);
            assert_eq!(removed_housing, housing - if pillaged { 0 } else { 50 });
        }
        assert_eq!(
            sim.snapshot_json().unwrap(),
            restored.snapshot_json().unwrap()
        );
    }
}

fn next_activation(sim: &mut Simulator, actor: PlayerId) {
    let started = sim.game.turn;
    for _ in 0..40 {
        let current = sim.game.active_player;
        let view = sim.player_view().unwrap();
        let next = if sim.validate(current, &Command::EndTurn).is_ok() {
            Command::EndTurn
        } else {
            view.action_space()
                .unwrap()
                .representative_commands()
                .into_iter()
                .find(|command| {
                    view.obligations()
                        .iter()
                        .any(|need| resolves(need, command))
                })
                .unwrap()
        };
        sim.execute(current, next).unwrap();
        if sim.game.turn > started && sim.game.active_player == actor {
            return;
        }
    }
    panic!("did not reach the next activation");
}

#[test]
fn improved_resource_requires_two_explicit_actions_across_activations() {
    let (mut sim, actor, city, builder, plot) = fixture("copper");
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let harvest = command(builder, city);
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&harvest)
    );
    assert_rejected(&mut sim, actor, harvest.clone());
    let charges = sim.game.units.get(builder).unwrap().charges;
    sim.execute(actor, remove_improvement(builder)).unwrap();
    assert_eq!(sim.game.units.get(builder).unwrap().charges, charges);
    assert_rejected(&mut sim, actor, harvest.clone());
    next_activation(&mut sim, actor);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&harvest)
    );
    let grant = amount(&sim, actor, "copper");
    let gold = sim.game.players.get(actor).unwrap().gold.cents();
    sim.execute(actor, harvest).unwrap();
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents(),
        gold + grant
    );
    assert_eq!(sim.game.units.get(builder).unwrap().charges, charges - 1);
    assert!(sim.game.board.get(plot).unwrap().resource.is_none());
}

#[test]
fn removal_uses_installed_work_capability_and_known_site_facts() {
    let (mut sim, actor, _, builder, plot) = fixture("rice");
    for kind in ["builder", "military_engineer", "legion", "toa", "nau"] {
        assert!(sim.rules.units[kind].can_remove_improvements);
    }
    assert!(!sim.rules.units["military_engineer"].can_improve);
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    sim.game.units.get_mut(builder).unwrap().kind = "legion".into();
    sim.game.units.get_mut(builder).unwrap().charges = 1;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let action = remove_improvement(builder);
    assert!(
        sim.player_view()
            .unwrap()
            .worker_options(builder)
            .contains(&action)
    );
    let mut bare = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
    bare.game.board.get_mut(plot).unwrap().improvement = None;
    visibility::refresh_visibility(&bare.rules, &mut bare.game);
    assert!(
        !bare
            .player_view()
            .unwrap()
            .worker_options(builder)
            .contains(&action)
    );
    assert_rejected(&mut bare, actor, action.clone());
    let mut spent = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
    spent.game.units.get_mut(builder).unwrap().movement = MovementPoints::ZERO;
    assert!(
        !spent
            .player_view()
            .unwrap()
            .worker_options(builder)
            .contains(&action)
    );
    assert_rejected(&mut spent, actor, action.clone());
    sim.execute(actor, action).unwrap();
    assert_eq!(sim.game.units.get(builder).unwrap().charges, 1);
}

#[test]
fn invalid_removals_reject_without_mutation() {
    let (mut base, actor, _, builder, plot) = fixture("rice");
    base.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    for case in 0..8 {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        match case {
            0 => {
                sim.game.board.get_mut(plot).unwrap().improvement = None;
            }
            1 => {
                sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::ZERO;
            }
            2 => {
                sim.game.units.get_mut(builder).unwrap().kind = "warrior".into();
            }
            3 => {
                sim.game.units.get_mut(builder).unwrap().owner = PlayerId(1);
            }
            4 => {
                sim.game.board.get_mut(plot).unwrap().owner = None;
            }
            5 => {
                sim.game.board.get_mut(plot).unwrap().district = Some(c6_sim::ids::DistrictId(999));
            }
            6 => {
                sim.game.systems.air.fallout.insert(plot, sim.game.turn + 1);
            }
            7 => {
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .visible
                    .remove(&plot);
            }
            _ => unreachable!(),
        }
        assert_rejected(&mut sim, actor, remove_improvement(builder));
    }
}

#[test]
fn removing_an_airstrip_settles_based_aircraft_for_each_rules_profile() {
    use c6_sim::{
        air::{self, Aircraft, Base},
        model::UnitActivity,
    };

    for (stock, capital_occupied) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut rules = Ruleset::stock();
        if !stock {
            rules.id = "authored-airfield".into();
        }
        let (mut sim, actor, capital, builder, plot) = fixture_with_rules("rice", rules);
        let evacuates = !stock && !capital_occupied;
        let center = sim.game.cities.get(capital).unwrap().plot;
        sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: "airstrip".into(),
            pillaged: false,
        });
        let mut add_aircraft = |location, base| {
            let id = sim.game.units.insert(Unit {
                owner: actor,
                kind: "fighter".into(),
                plot: location,
                hp: 100,
                movement: MovementPoints::from_whole(4),
                activity: UnitActivity::Idle,
                ..Default::default()
            });
            sim.game.players.get_mut(actor).unwrap().units.push(id);
            sim.game
                .systems
                .air
                .aircraft
                .insert(id, Aircraft { base, patrol: None });
            id
        };
        let aircraft = add_aircraft(plot, Base::Airstrip(plot));
        let capital_aircraft = capital_occupied.then(|| add_aircraft(center, Base::City(capital)));
        let patrol = stock.then(|| add_aircraft(center, Base::Airstrip(plot)));
        if let Some(id) = patrol {
            sim.game.systems.air.aircraft.get_mut(&id).unwrap().patrol = Some(center);
            sim.game.units.get_mut(id).unwrap().activity = UnitActivity::Attacked;
        }
        sim.game.systems.tactics.units.entry(aircraft).or_default();
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let before_rng = sim.game.rng.clone();
        let before_roster = sim.game.players.get(actor).unwrap().units.clone();
        assert_eq!(
            air::base_info(&sim.rules, &sim.game, Base::City(capital))
                .unwrap()
                .2,
            1
        );
        air::validate_state(&sim.rules, &sim.game).unwrap();

        sim.execute(actor, remove_improvement(builder)).unwrap();
        assert!(sim.game.board.get(plot).unwrap().improvement.is_none());
        assert!(sim.game.units.contains(builder));
        assert!(sim.game.units.get(builder).unwrap().movement.is_empty());
        assert_eq!(sim.game.units.get(builder).unwrap().charges, 3);
        assert_eq!(sim.game.rng, before_rng);
        assert!(!air::can_deploy(&sim.rules, &sim.game, actor, plot));
        assert_eq!(
            air::can_deploy(&sim.rules, &sim.game, actor, center),
            stock && !capital_occupied
        );
        assert_eq!(
            sim.game
                .systems
                .air
                .aircraft
                .values()
                .filter(|a| a.base == Base::Airstrip(plot))
                .count(),
            if stock { 2 } else { 0 }
        );

        if stock {
            for (id, expected_plot, activity) in [
                (aircraft, plot, UnitActivity::Idle),
                (patrol.unwrap(), center, UnitActivity::Attacked),
            ] {
                let unit = sim.game.units.get(id).unwrap();
                assert_eq!((unit.plot, unit.activity), (expected_plot, activity));
                assert_eq!(unit.movement, MovementPoints::from_whole(4));
            }
            assert_eq!(sim.game.players.get(actor).unwrap().units, before_roster);
        } else if !evacuates {
            assert!(!sim.game.units.contains(aircraft));
            assert!(!sim.game.systems.air.aircraft.contains_key(&aircraft));
            assert!(!sim.game.systems.tactics.units.contains_key(&aircraft));
            let mut expected_roster = before_roster;
            expected_roster.retain(|id| *id != aircraft);
            assert_eq!(sim.game.players.get(actor).unwrap().units, expected_roster);
        } else {
            let evacuated = sim.game.units.get(aircraft).unwrap();
            assert_eq!(evacuated.owner, actor);
            assert_eq!(evacuated.plot, center);
            assert_eq!(evacuated.hp, 100);
            assert_eq!(evacuated.movement, MovementPoints::ZERO);
            assert_eq!(evacuated.activity, UnitActivity::Active);
            assert_eq!(sim.game.players.get(actor).unwrap().units, before_roster);
            assert!(sim.game.systems.tactics.units.contains_key(&aircraft));
            assert_eq!(
                sim.game.systems.air.aircraft[&aircraft],
                Aircraft {
                    base: Base::City(capital),
                    patrol: None
                }
            );
        }
        if let Some(capital_aircraft) = capital_aircraft {
            let survivor = sim.game.units.get(capital_aircraft).unwrap();
            assert_eq!(survivor.plot, center);
            assert_eq!(survivor.movement, MovementPoints::from_whole(4));
            assert_eq!(survivor.activity, UnitActivity::Idle);
            assert_eq!(
                sim.game.systems.air.aircraft[&capital_aircraft],
                Aircraft {
                    base: Base::City(capital),
                    patrol: None
                }
            );
        }
        assert_eq!(
            sim.game
                .systems
                .air
                .aircraft
                .values()
                .filter(|a| a.base == Base::City(capital))
                .count(),
            usize::from(capital_occupied || evacuates)
        );
        air::validate_state(&sim.rules, &sim.game).unwrap();
        let snapshot = sim.snapshot_json().unwrap();
        let mut loaded = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        assert_eq!(loaded.snapshot_json().unwrap(), snapshot);
        assert_eq!(loaded.game.rng, before_rng);
        assert_eq!(loaded.game.units.contains(aircraft), stock || evacuates);
        if stock && !capital_occupied {
            loaded
                .execute(
                    actor,
                    Command::System(c6_sim::systems::SystemCommand::Air(air::Command::Rebase {
                        unit: aircraft,
                        base: Base::City(capital),
                    })),
                )
                .unwrap();
            assert_eq!(loaded.game.units.get(aircraft).unwrap().plot, center);
            assert_eq!(
                loaded.game.systems.air.aircraft[&aircraft].base,
                Base::City(capital)
            );
        }
    }
}

#[path = "support/government.rs"]
mod government_fixture;
#[test]
fn stock_gold_harvest_bypasses_anarchy_income_suppression() {
    for stock in [true, false] {
        let (mut sim, actor, city, builder, plot) = fixture("copper");
        if !stock {
            Arc::make_mut(&mut sim.rules).id = "authored-harvest".into();
        }
        government_fixture::enter(&sim.rules, &mut sim.game, actor);
        let gold = sim.game.players.get(actor).unwrap().gold.cents();
        let rng = sim.game.rng.clone();
        let charges = sim.game.units.get(builder).unwrap().charges;
        let expected = if stock {
            amount(&sim, actor, "copper")
        } else {
            0
        };
        sim.execute(actor, command(builder, city)).unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents(),
            gold + expected
        );
        assert!(sim.game.board.get(plot).unwrap().resource.is_none());
        assert_eq!(sim.game.units.get(builder).unwrap().charges, charges - 1);
        assert_eq!(sim.game.rng, rng);
    }
}
