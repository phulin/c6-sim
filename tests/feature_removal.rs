//! Feature clearing and charged worker operations.
use c6_sim::city_economy::FoodBank;
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    MovementPoints, Simulator,
    engine::Command,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Feature, Improvement, Terrain, Unit},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;
fn fixture(feature: Feature) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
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
        resource: None,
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
    sim.game.board.get_mut(plot).unwrap().feature = Some(feature);
    sim.game.board.get_mut(plot).unwrap().original_vegetation =
        c6_sim::model::OriginalVegetation::Intact(match feature {
            Feature::Woods => c6_sim::model::VegetationKind::Woods,
            Feature::Rainforest => c6_sim::model::VegetationKind::Rainforest,
            Feature::Marsh => c6_sim::model::VegetationKind::Marsh,
            _ => unreachable!(),
        });
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, city, builder, plot)
}

fn cmd(builder: UnitId) -> Command {
    Command::RemoveFeature { builder }
}
fn tech(feature: Feature) -> &'static str {
    match feature {
        Feature::Woods => "mining",
        Feature::Rainforest => "bronze_working",
        Feature::Marsh => "irrigation",
        _ => unreachable!(),
    }
}
fn research(sim: &mut Simulator, actor: PlayerId, feature: Feature) {
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(tech(feature).into());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
}
fn scaled(sim: &Simulator, actor: PlayerId, base: i32) -> i32 {
    base * (100
        + 9 * c6_sim::city_economy::research_progress_percent(
            &sim.rules,
            sim.game.players.get(actor).unwrap(),
        ))
        / 10_000
        * 100
}

#[test]
fn each_gate_controls_observed_and_authoritative_choices_atomically() {
    for feature in [Feature::Woods, Feature::Rainforest, Feature::Marsh] {
        let (mut sim, actor, _, builder, plot) = fixture(feature);
        let before = sim.snapshot_json().unwrap();
        assert!(
            !sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&cmd(builder))
        );
        assert!(sim.validate(actor, &cmd(builder)).is_err());
        assert!(sim.execute(actor, cmd(builder)).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);
        research(&mut sim, actor, feature);
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&cmd(builder))
        );
        assert!(sim.validate(actor, &cmd(builder)).is_ok());
        sim.execute(actor, cmd(builder)).unwrap();
        assert!(sim.game.board.get(plot).unwrap().feature.is_none());
        assert_eq!(sim.game.units.get(builder).unwrap().charges, 2);
        assert_eq!(
            sim.game.units.get(builder).unwrap().activity,
            c6_sim::model::UnitActivity::Active
        );
        assert!(sim.game.units.get(builder).unwrap().movement.is_empty());
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    }
}
#[test]
fn marsh_grows_rainforest_dual_credits_and_resource_rng_survive() {
    for (feature, food, production) in [
        (Feature::Marsh, 2000, 0),
        (Feature::Rainforest, 1000, 1000),
        (Feature::Woods, 0, 2000),
    ] {
        let (mut sim, actor, city, builder, plot) = fixture(feature);
        research(&mut sim, actor, feature);
        sim.game.board.get_mut(plot).unwrap().resource = Some("deer".into());
        let threshold = c6_sim::city_economy::growth_threshold(1);
        sim.game.cities.get_mut(city).unwrap().food =
            FoodBank::from_raw_q8(FoodBank::from_hundredths(threshold).raw_q8() - 1);
        let expected_food = scaled(&sim, actor, food);
        let expected_production = scaled(&sim, actor, production);
        let rng = serde_json::to_string(&sim.game.rng).unwrap();
        sim.execute(actor, cmd(builder)).unwrap();
        let c = sim.game.cities.get(city).unwrap();
        assert_eq!(c.population, if food > 0 { 2 } else { 1 });
        assert_eq!(
            c.food.raw_q8(),
            FoodBank::from_hundredths(if food > 0 { expected_food } else { threshold }).raw_q8()
                - 1
        );
        assert_eq!(c.production_bank.overflow, expected_production);
        assert_eq!(
            sim.game.board.get(plot).unwrap().resource.as_deref(),
            Some("deer")
        );
        assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
    }
}
#[test]
fn stock_feature_removal_requires_unimproved_plot() {
    for pillaged in [false, true] {
        let (mut sim, actor, _, builder, plot) = fixture(Feature::Woods);
        research(&mut sim, actor, Feature::Woods);
        sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: "lumber_mill".into(),
            pillaged,
        });
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let before = sim.snapshot_json().unwrap();
        assert!(
            !sim.player_view()
                .unwrap()
                .worker_options(builder)
                .contains(&cmd(builder))
        );
        assert!(sim.validate(actor, &cmd(builder)).is_err());
        assert!(sim.execute(actor, cmd(builder)).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);

        Arc::make_mut(&mut sim.rules).id = "authored-feature-removal".into();
        sim.execute(actor, cmd(builder)).unwrap();
        let tile = sim.game.board.get(plot).unwrap();
        assert!(tile.feature.is_none());
        assert_eq!(tile.improvement.as_ref().unwrap().pillaged, pillaged);
    }
}

#[test]
fn stock_rainforest_credits_nearest_city_production_before_food_growth() {
    let (mut sim, actor, city, builder, plot) = fixture(Feature::Rainforest);
    research(&mut sim, actor, Feature::Rainforest);
    // Exercise the nearest-city fallback when an owned plot has no current city assignment.
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .remove(&plot);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .governors
        .push(c6_sim::model::Governor {
            kind: "magnus".into(),
            city: Some(city),
            established_turn: sim.game.turn,
            ..Default::default()
        });
    let item = c6_sim::model::Production::Unit("scout".into());
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    let cost = c6_sim::query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, city, cost - 100).unwrap();
    sim.game.cities.get_mut(city).unwrap().food = FoodBank::from_hundredths(1400);
    let grant = scaled(&sim, actor, 1000) * 150 / 10_000 * 100;
    let report = sim.execute(actor, cmd(builder)).unwrap();
    let production = report
        .events
        .iter()
        .position(|event| event.contains("scout"))
        .unwrap();
    let growth = report
        .events
        .iter()
        .position(|event| event.contains("grew to 2"))
        .unwrap();
    assert!(production < growth);
    let city = sim.game.cities.get(city).unwrap();
    assert_eq!(city.production_bank.overflow, grant - 100);
    assert_eq!(
        city.food.raw_q8(),
        FoodBank::from_hundredths(grant - 100).raw_q8()
    );
}

#[test]
fn stock_deforestation_treaty_pays_without_a_recipient_city() {
    use c6_sim::congress::{ClearableFeature, Enactment, Resolution, Side, Target};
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
    tile.feature = Some(Feature::Woods);
    tile.original_vegetation =
        c6_sim::model::OriginalVegetation::Intact(c6_sim::model::VegetationKind::Woods);
    research(&mut sim, actor, Feature::Woods);
    sim.game.systems.congress.active.push(Enactment {
        resolution: Resolution::DeforestationTreaty,
        side: Side::A,
        target: Target::Feature(ClearableFeature::Woods),
        expires: sim.game.turn + 1,
    });
    let gold = sim.game.players.get(actor).unwrap().gold.cents();
    let grant = scaled(&sim, actor, 2000);
    sim.execute(actor, cmd(builder)).unwrap();
    assert!(sim.game.board.get(plot).unwrap().feature.is_none());
    assert!(!sim.game.units.contains(builder));
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents(),
        gold + grant
    );
}

#[test]
fn woods_finishes_order_with_only_raw_overflow_and_final_charge_cleanup() {
    let (mut sim, actor, city, builder, _) = fixture(Feature::Woods);
    research(&mut sim, actor, Feature::Woods);
    sim.game.units.get_mut(builder).unwrap().charges = 1;
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: c6_sim::model::Production::Unit("scout".into()),
        },
    )
    .unwrap();
    let item = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .production
        .clone()
        .unwrap();
    let cost = c6_sim::query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, city, cost - 100).unwrap();
    let amount = scaled(&sim, actor, 2000);
    sim.execute(actor, cmd(builder)).unwrap();
    assert!(sim.game.cities.get(city).unwrap().production.is_none());
    assert_eq!(
        sim.game.cities.get(city).unwrap().production_bank.overflow,
        amount - 100
    );
    assert!(!sim.game.units.contains(builder));
    assert!(
        sim.player_view()
            .unwrap()
            .obligations()
            .contains(&c6_sim::engine::Obligation::Production(city))
    );
    assert!(
        sim.game
            .units
            .iter()
            .any(|(_, u)| u.owner == actor && u.kind == "scout")
    );
}
#[test]
fn research_speed_magnus_and_congress_use_both_scaled_yields() {
    use c6_sim::{
        congress::{ClearableFeature, Enactment, Resolution, Side, Target},
        model::Governor,
    };
    for speed in [50, 100, 150] {
        let (mut sim, actor, city, builder, _) = fixture(Feature::Rainforest);
        let p = sim.game.players.get_mut(actor).unwrap();
        p.technologies
            .extend(sim.rules.technologies.keys().cloned());
        p.governors.push(Governor {
            kind: "magnus".into(),
            city: Some(city),
            established_turn: sim.game.turn,
            ..Default::default()
        });
        sim.game.cities.get_mut(city).unwrap().population = 20;
        sim.game.systems.environment.speed_percent = speed;
        sim.game.systems.congress.active.push(Enactment {
            resolution: Resolution::DeforestationTreaty,
            side: Side::A,
            target: Target::Feature(ClearableFeature::Rainforest),
            expires: sim.game.turn + 10,
        });
        let gold = sim.game.players.get(actor).unwrap().gold.cents();
        let food = sim.game.cities.get(city).unwrap().food;
        sim.execute(actor, cmd(builder)).unwrap();
        let expected = 1000 * 10 * speed as i32 / 100 * 150 / 100;
        assert_eq!(
            sim.game.cities.get(city).unwrap().food.raw_q8(),
            food.raw_q8() + FoodBank::from_hundredths(expected).raw_q8()
        );
        assert_eq!(
            sim.game.cities.get(city).unwrap().production_bank.overflow,
            expected
        );
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold.cents(),
            gold + expected * 2
        );
    }
    let (mut sim, actor, _, builder, _) = fixture(Feature::Marsh);
    research(&mut sim, actor, Feature::Marsh);
    sim.game.systems.congress.active.push(Enactment {
        resolution: Resolution::DeforestationTreaty,
        side: Side::B,
        target: Target::Feature(ClearableFeature::Marsh),
        expires: sim.game.turn + 10,
    });
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&cmd(builder))
    );
    assert!(sim.execute(actor, cmd(builder)).is_err());
}
#[test]
fn destructive_districts_require_feature_and_resource_technology_without_reward() {
    use c6_sim::model::Production;
    for feature in [Feature::Woods, Feature::Rainforest, Feature::Marsh] {
        let (mut sim, actor, city, _, plot) = fixture(feature);
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert("writing".into());
        let command = Command::SetProduction {
            city,
            production: Production::District {
                kind: DistrictKind::Campus,
                plot,
                layout: Default::default(),
            },
        };
        assert!(sim.validate(actor, &command).is_err());
        research(&mut sim, actor, feature);
        let food = sim.game.cities.get(city).unwrap().food;
        sim.execute(actor, command).unwrap();
        assert!(sim.game.board.get(plot).unwrap().feature.is_none());
        assert_eq!(sim.game.cities.get(city).unwrap().food, food);
        assert_eq!(c6_sim::production::progress(&sim.game, city), 0);
    }
    let (mut sim, actor, city, _, plot) = fixture(Feature::Woods);
    research(&mut sim, actor, Feature::Woods);
    sim.game.board.get_mut(plot).unwrap().resource = Some("stone".into());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("writing".into());
    let command = Command::SetProduction {
        city,
        production: Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: Default::default(),
        },
    };
    assert!(sim.validate(actor, &command).is_err());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("masonry".into());
    sim.execute(actor, command).unwrap();
    assert!(sim.game.board.get(plot).unwrap().resource.is_none());
}

#[test]
fn vietnam_preserves_features_but_still_requires_bonus_resource_removal_tech() {
    use c6_sim::model::Production;
    let (mut sim, actor, city, _, plot) = fixture(Feature::Rainforest);
    let p = sim.game.players.get_mut(actor).unwrap();
    p.civilization = "vietnam".into();
    p.technologies.insert("writing".into());
    let command = Command::SetProduction {
        city,
        production: Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: Default::default(),
        },
    };
    sim.game.board.get_mut(plot).unwrap().resource = Some("stone".into());
    assert!(sim.validate(actor, &command).is_err());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("masonry".into());
    sim.execute(actor, command).unwrap();
    assert_eq!(
        sim.game.board.get(plot).unwrap().feature,
        Some(Feature::Rainforest)
    );
    assert_eq!(c6_sim::production::progress(&sim.game, city), 0);
}
#[test]
fn feature_requiring_wonder_keeps_placement_requirement_and_removal_gate() {
    use c6_sim::model::Production;
    let (mut sim, actor, city, _, plot) = fixture(Feature::Rainforest);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("guilds".into());
    configuration_fixture::repair(&mut sim, actor);
    let command = Command::SetProduction {
        city,
        production: Production::Wonder {
            kind: "chichen_itza".into(),
            plot,
            layout: Default::default(),
        },
    };
    assert!(sim.validate(actor, &command).is_err());
    research(&mut sim, actor, Feature::Rainforest);
    assert!(sim.validate(actor, &command).is_ok());
    sim.game.board.get_mut(plot).unwrap().feature = None;
    assert!(sim.validate(actor, &command).is_err());
}

#[test]
fn completing_pyramids_with_a_chop_adds_a_builder_charge_before_spending_one() {
    use c6_sim::model::Production;
    let (mut sim, actor, city, builder, plot) = fixture(Feature::Woods);
    research(&mut sim, actor, Feature::Woods);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("masonry".into());
    let target = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| {
            *p != plot
                && sim
                    .game
                    .board
                    .get(*p)
                    .is_some_and(|t| t.city.is_none() && t.district.is_none())
        })
        .unwrap();
    *sim.game.board.get_mut(target).unwrap() = c6_sim::model::Plot {
        owner: Some(actor),
        terrain: Terrain::Desert,
        ..Default::default()
    };
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let item = Production::Wonder {
        kind: "pyramids".into(),
        plot: target,
        layout: Default::default(),
    };
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    let cost = c6_sim::query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, city, cost - 100).unwrap();
    sim.game.units.get_mut(builder).unwrap().charges = 1;
    let engineer = sim.game.units.insert(Unit {
        owner: actor,
        kind: "military_engineer".into(),
        plot: target,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 2,
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .units
        .push(engineer);
    sim.execute(actor, cmd(builder)).unwrap();
    let worker = sim.game.units.get(builder).unwrap();
    assert_eq!(worker.charges, 1);
    assert!(worker.movement.is_empty());
    assert_eq!(sim.game.units.get(engineer).unwrap().charges, 2);
    assert_eq!(sim.game.world.wonders.get("pyramids"), Some(&city));
    assert!(
        sim.game
            .units
            .iter()
            .any(|(id, u)| id != builder && u.owner == actor && u.kind == "builder")
    );
}

#[test]
fn district_purchase_records_only_new_destructive_sites() {
    use c6_sim::{
        engine::Currency,
        model::{Governor, Production},
    };
    for (vietnam, placed) in [(false, false), (false, true), (true, false)] {
        let (mut sim, actor, city, _, plot) = fixture(Feature::Woods);
        let p = sim.game.players.get_mut(actor).unwrap();
        p.technologies.extend(["writing".into(), "mining".into()]);
        if vietnam {
            p.civilization = "vietnam".into();
        }
        p.gold.set_cents(10000000);
        p.governors.push(Governor {
            kind: "reyna".into(),
            city: Some(city),
            promotions: [
                "harbormaster".into(),
                "tax_collector".into(),
                "contractor".into(),
            ]
            .into(),
            established_turn: sim.game.turn,
            ..Governor::default()
        });
        sim.game.cities.get_mut(city).unwrap().governor = Some("reyna".into());
        let item = Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: Default::default(),
        };
        let before = vegetation_fixture::removed(&sim.game);
        if placed {
            c6_sim::production::select(&sim.rules, &mut sim.game, city, item.clone()).unwrap();
        }
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        sim.execute(
            actor,
            Command::Purchase {
                city,
                item,
                currency: Currency::Gold,
            },
        )
        .unwrap();
        assert_eq!(
            vegetation_fixture::removed(&sim.game),
            before + usize::from(!vietnam)
        );
        assert_eq!(
            sim.game.board.get(plot).unwrap().feature,
            if vietnam { Some(Feature::Woods) } else { None }
        );
    }
}
