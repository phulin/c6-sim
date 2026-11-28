//! Military Engineer work and recruitment through the external-policy contract.
use c6_sim::city_economy::FoodBank;
use c6_sim::model::DistrictKind;
use c6_sim::{
    MovementPoints, Simulator, city_economy,
    civilization::{ContentKind, UniqueContent},
    engine::{Command, Currency, complete_city_production, grant_building},
    ids::{CityId, DistrictId, PlayerId, PlotId, UnitId},
    model::{District, Feature, Improvement, Production, Terrain, Unit, UnitActivity},
    production::{self, QueueEdit},
    query,
    rules::{Ruleset, UnitDef},
    setup::{GameConfig, new_game},
    tactics::RepairTarget,
    visibility,
};
use std::sync::Arc;

#[path = "support/owner_activation.rs"]
mod owner_activation;

fn fixture(resource: &str) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    fixture_with_rules(resource, Ruleset::stock())
}

fn authored_fixture(resource: &str) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    let mut rules = Ruleset::stock();
    rules.id = "authored-engineer".into();
    fixture_with_rules(resource, rules)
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
        kind: "military_engineer".into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 2,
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
fn stock_military_engineer_can_clear_features_but_cannot_harvest_resources() {
    let (mut sim, actor, city, engineer, plot) = fixture("rice");
    let harvest = command(engineer, city);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.feature = Some(Feature::Marsh);
    tile.original_vegetation =
        c6_sim::model::OriginalVegetation::Intact(c6_sim::model::VegetationKind::Marsh);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("irrigation".into());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let clear = Command::RemoveFeature { builder: engineer };
    let view = sim.player_view().unwrap();
    let options = view.worker_options(engineer);
    assert!(!options.contains(&harvest));
    assert!(options.contains(&clear));
    assert_rejected(&mut sim, actor, harvest);
    sim.execute(actor, clear).unwrap();
    assert_eq!(sim.game.units.get(engineer).unwrap().charges, 1);
    assert!(sim.game.board.get(plot).unwrap().feature.is_none());
    assert_eq!(
        sim.game.board.get(plot).unwrap().resource.as_deref(),
        Some("rice")
    );
}

#[test]
fn authored_engineer_credits_all_three_yield_types_and_consumes_work_activation() {
    for resource in ["rice", "stone", "copper"] {
        let (mut sim, actor, city, engineer, plot) = authored_fixture(resource);
        let grant = amount(&sim, actor, resource);
        let threshold = city_economy::growth_threshold(1);
        sim.game.cities.get_mut(city).unwrap().food =
            FoodBank::from_raw_q8(FoodBank::from_hundredths(threshold).raw_q8() - 1);
        sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Marsh);
        let gold = sim.game.players.get(actor).unwrap().gold.cents();
        let rng = serde_json::to_string(&sim.game.rng).unwrap();
        let action = command(engineer, city);
        let view = sim.player_view().unwrap();
        assert!(view.worker_options(engineer).contains(&action));
        assert!(sim.validate(actor, &action).is_ok());
        sim.execute(actor, action).unwrap();
        let c = sim.game.cities.get(city).unwrap();
        match resource {
            "rice" => {
                assert_eq!(c.population, 2);
                assert_eq!(
                    c.food.raw_q8(),
                    FoodBank::from_hundredths(grant).raw_q8() - 1
                );
            }
            "stone" => assert_eq!(c.production_bank.overflow, grant),
            "copper" => assert_eq!(
                sim.game.players.get(actor).unwrap().gold.cents(),
                gold + grant
            ),
            _ => unreachable!(),
        }
        let unit = sim.game.units.get(engineer).unwrap();
        assert_eq!(unit.charges, 1);
        assert!(unit.movement.is_empty());
        assert_eq!(unit.activity, UnitActivity::Active);
        assert!(sim.game.board.get(plot).unwrap().resource.is_none());
        assert_eq!(
            sim.game.board.get(plot).unwrap().feature,
            Some(Feature::Marsh)
        );
        assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
    }
}

#[test]
fn authored_engineer_last_charge_completes_production_and_removes_unit_from_lifecycle() {
    let (mut sim, actor, city, engineer, _) = authored_fixture("stone");
    sim.game.units.get_mut(engineer).unwrap().charges = 1;
    sim.game.systems.tactics.units.entry(engineer).or_default();
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    let cost = sim.rules.units["scout"].cost;
    production::add(&sim.rules, &mut sim.game, city, cost - 1).unwrap();
    let grant = amount(&sim, actor, "stone");
    sim.execute(actor, command(engineer, city)).unwrap();
    assert!(sim.game.units.get(engineer).is_none());
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .units
            .contains(&engineer)
    );
    assert!(!sim.game.systems.tactics.units.contains_key(&engineer));
    assert!(sim.game.cities.get(city).unwrap().production.is_none());
    assert_eq!(
        sim.game.cities.get(city).unwrap().production_bank.overflow,
        grant - 1
    );
    assert!(
        sim.game
            .units
            .iter()
            .any(|(_, u)| u.kind == "scout" && u.owner == actor)
    );
}

#[test]
fn authored_engineer_harvest_gates_match_observed_choices_and_rejections_are_atomic() {
    let (base, actor, city, engineer, plot) = authored_fixture("rice");
    for case in 0..12 {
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
                sim.game.units.get_mut(engineer).unwrap().charges = 0;
            }
            2 => {
                sim.game.units.get_mut(engineer).unwrap().movement = MovementPoints::ZERO;
            }
            3 => {
                sim.game.board.get_mut(plot).unwrap().owner = None;
            }
            4 => {
                sim.game
                    .cities
                    .get_mut(city)
                    .unwrap()
                    .territory
                    .remove(&plot);
            }
            5 => {
                sim.game.board.get_mut(plot).unwrap().resource = Some("silver".into());
            }
            6 => {
                sim.game.board.get_mut(plot).unwrap().resource = Some("iron".into());
            }
            7 => {
                sim.game.board.get_mut(plot).unwrap().resource = None;
            }
            8 | 9 => {
                sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                    kind: "farm".into(),
                    pillaged: case == 9,
                });
            }
            10 => {
                let p = sim.game.players.get_mut(actor).unwrap();
                p.civilization = "maori".into();
                p.leader = "kupe".into();
            }
            11 => {
                let mut rules = (*sim.rules).clone();
                rules.resources.get_mut("rice").unwrap().reveal_technology =
                    Some("future_tech".into());
                sim.rules = Arc::new(rules);
            }
            _ => unreachable!(),
        }
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let action = command(engineer, city);
        let view = sim.player_view().unwrap();
        assert!(
            !view.worker_options(engineer).contains(&action),
            "case {case}"
        );
        assert_rejected(&mut sim, actor, action);
    }
}

#[test]
fn authored_capability_without_builder_improvement_or_inheritance() {
    let (base, actor, city, engineer, plot) = authored_fixture("rice");
    assert!(base.rules.units["military_engineer"].can_harvest_resources);
    assert!(!base.rules.units["military_engineer"].can_improve);
    for improvement in ["farm", "mine"] {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert("mining".into());
        if improvement == "mine" {
            let tile = sim.game.board.get_mut(plot).unwrap();
            tile.hills = true;
            tile.resource = Some("copper".into());
        }
        let action = Command::ImproveTile {
            builder: engineer,
            plot,
            improvement: improvement.into(),
        };
        let view = sim.player_view().unwrap();
        assert!(!view.worker_options(engineer).contains(&action));
        assert_rejected(
            &mut sim,
            actor,
            Command::ImproveTile {
                builder: engineer,
                plot,
                improvement: improvement.into(),
            },
        );
    }
    for kind in ["military_engineer", "builder", "warrior"] {
        for enabled in [false, true] {
            let mut sim = Simulator {
                rules: base.rules.clone(),
                game: base.game.clone(),
            };
            let mut rules = (*sim.rules).clone();
            rules.units.get_mut(kind).unwrap().can_harvest_resources = enabled;
            sim.rules = Arc::new(rules);
            let u = sim.game.units.get_mut(engineer).unwrap();
            u.kind = kind.into();
            // Earned maintenance abilities do not grant installed harvesting permission.
            u.inherited_worker.repair = true;
            u.inherited_worker.clear_features = vec![Feature::Marsh];
            u.inherited_worker.survives_last_charge = true;
            let action = command(engineer, city);
            let view = sim.player_view().unwrap();
            assert_eq!(view.worker_options(engineer).contains(&action), enabled);
            assert_eq!(sim.validate(actor, &action).is_ok(), enabled);
            if enabled {
                sim.execute(actor, action).unwrap();
            } else {
                assert_rejected(&mut sim, actor, action);
            }
        }
    }
}

#[test]
fn capability_defaults_false_and_snapshot_requires_matching_installed_rules() {
    let mut legacy = serde_json::to_value(&Ruleset::stock().units["military_engineer"]).unwrap();
    assert_eq!(legacy["required_local_building"], "armory");
    legacy
        .as_object_mut()
        .unwrap()
        .remove("can_harvest_resources");
    legacy
        .as_object_mut()
        .unwrap()
        .remove("required_local_building");
    let legacy_unit = serde_json::from_value::<UnitDef>(legacy).unwrap();
    assert!(!legacy_unit.can_harvest_resources);
    assert!(legacy_unit.required_local_building.is_none());
    let (mut sim, actor, city, engineer, _) = authored_fixture("copper");
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    sim.execute(actor, command(engineer, city)).unwrap();
    restored.execute(actor, command(engineer, city)).unwrap();
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    let mut changed = (*sim.rules).clone();
    changed
        .units
        .get_mut("military_engineer")
        .unwrap()
        .can_harvest_resources = false;
    assert!(Simulator::from_snapshot_json(Arc::new(changed), &snapshot).is_err());
}

fn recruitment_fixture() -> (Simulator, PlayerId, CityId, DistrictId) {
    let (mut sim, actor, city, _, plot) = fixture("rice");
    let district = sim.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::Encampment,
        construction_cost: sim.rules.districts[DistrictKind::Encampment].cost,
        ..Default::default()
    });
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.district = Some(district);
    tile.resource = None;
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert("military_engineering".into());
    player.research.selected = Some("mining".into());
    player.civic_research.selected = Some("code_of_laws".into());
    player.gold.set_cents(100_000);
    assert!(grant_building(&sim.rules, &mut sim.game, city, "barracks").unwrap());
    (sim, actor, city, district)
}

fn select(city: CityId, production: &Production) -> Command {
    Command::SetProduction {
        city,
        production: production.clone(),
    }
}

fn append(city: CityId, item: &Production) -> Command {
    Command::EditProductionQueue {
        city,
        edit: QueueEdit::Append { item: item.clone() },
    }
}

fn set_armory_pillaged(sim: &mut Simulator, district: DistrictId, pillaged: bool) {
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("armory", pillaged);
}

fn credit_remaining(sim: &mut Simulator, city: CityId, item: &Production) {
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, item).unwrap();
    let remaining = cost.saturating_sub(production::progress(&sim.game, city));
    production::add(&sim.rules, &mut sim.game, city, remaining).unwrap();
}

#[test]
fn recruitment_choices_and_commands_require_an_intact_local_armory() {
    let (mut sim, actor, city, district) = recruitment_fixture();
    let engineer = Production::Unit("military_engineer".into());
    let purchase = Command::Purchase {
        city,
        item: engineer.clone(),
        currency: Currency::Gold,
    };
    let commands = [
        select(city, &engineer),
        append(city, &engineer),
        purchase.clone(),
    ];
    sim.execute(actor, select(city, &Production::Unit("scout".into())))
        .unwrap();

    let check = |sim: &mut Simulator, error: Option<&str>| {
        let view = sim.player_view().unwrap();
        let choices = view.action_space().unwrap();
        for result in [
            query::can_produce(&sim.rules, &sim.game, city, &engineer),
            query::can_purchase(&sim.rules, &sim.game, city, &engineer, false),
        ] {
            assert_eq!(result.is_ok(), error.is_none(), "{result:?}");
        }
        for command in &commands {
            assert_eq!(choices.contains(command), error.is_none(), "{command:?}");
            if let Some(reason) = error {
                assert!(
                    sim.validate(actor, command)
                        .unwrap_err()
                        .to_string()
                        .contains(reason)
                );
                assert_rejected(sim, actor, command.clone());
            } else {
                sim.validate(actor, command).unwrap();
            }
        }
    };
    check(&mut sim, Some("intact Armory in this city"));
    assert!(grant_building(&sim.rules, &mut sim.game, city, "armory").unwrap());
    set_armory_pillaged(&mut sim, district, true);
    check(&mut sim, Some("intact Armory in this city"));
    set_armory_pillaged(&mut sim, district, false);
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    check(&mut sim, None);
    sim.game.districts.get_mut(district).unwrap().pillaged = false;

    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.remove("military_engineering");
    check(&mut sim, Some("research requirements missing"));
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("military_engineering".into());
    check(&mut sim, None);

    let other = sim.game.cities.insert(c6_sim::model::City {
        owner: actor,
        ..Default::default()
    });
    assert!(
        query::can_produce(&sim.rules, &sim.game, other, &engineer)
            .unwrap_err()
            .contains("Armory")
    );
    sim.game.cities.remove(other);

    let rules = Arc::make_mut(&mut sim.rules);
    rules
        .buildings
        .insert("test_armory".into(), rules.buildings["armory"].clone());
    rules.unique_content.insert(
        "test_armory".into(),
        UniqueContent {
            kind: ContentKind::Building,
            constructible: true,
            civilization: None,
            leader: None,
            replaces: Some("armory".into()),
        },
    );
    let buildings = &mut sim.game.districts.get_mut(district).unwrap().buildings;
    buildings.remove("armory");
    buildings.install("test_armory".into());
    check(&mut sim, Some("intact Armory in this city"));
    let buildings = &mut sim.game.districts.get_mut(district).unwrap().buildings;
    buildings.remove("test_armory");
    buildings.install("armory".into());
    check(&mut sim, None);
    let existing = sim.game.players.get(actor).unwrap().units.clone();
    let gold = sim.game.players.get(actor).unwrap().gold.cents();
    let price = query::purchase_cost(&sim.rules, &sim.game, actor, city, &engineer, false).unwrap();
    sim.execute(actor, purchase).unwrap();
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents(),
        gold - price
    );
    let recruits: Vec<_> = sim
        .game
        .units
        .iter()
        .filter(|(id, unit)| !existing.contains(id) && unit.owner == actor)
        .map(|(_, unit)| (unit.kind.as_str(), unit.charges))
        .collect();
    assert_eq!(recruits, [("military_engineer", 2)]);
}

#[test]
fn queued_engineer_is_dropped_when_the_armory_is_pillaged() {
    let (mut sim, actor, city, district) = recruitment_fixture();
    let scout = Production::Unit("scout".into());
    let engineer = Production::Unit("military_engineer".into());
    let repair = Production::Repair(RepairTarget::Building {
        district,
        building: "armory".into(),
    });
    let complete = |sim: &mut Simulator| {
        complete_city_production(&sim.rules, &mut sim.game, city, &mut Vec::new())
    };
    assert!(grant_building(&sim.rules, &mut sim.game, city, "armory").unwrap());
    sim.execute(actor, select(city, &engineer)).unwrap();
    let invested = 1_000;
    production::add(&sim.rules, &mut sim.game, city, invested).unwrap();
    sim.execute(actor, select(city, &scout)).unwrap();
    sim.execute(actor, append(city, &engineer)).unwrap();
    set_armory_pillaged(&mut sim, district, true);
    credit_remaining(&mut sim, city, &scout);
    assert!(complete(&mut sim));
    let c = sim.game.cities.get(city).unwrap();
    assert!(c.production.is_none());
    assert!(c.production_bank.queue.is_empty());
    assert_eq!(c.production_bank.invested(&engineer), invested);
    let retry = Command::EditProductionQueue {
        city,
        edit: QueueEdit::Retry,
    };
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&retry)
    );
    assert_rejected(&mut sim, actor, retry);

    sim.execute(actor, select(city, &repair)).unwrap();
    credit_remaining(&mut sim, city, &repair);
    assert!(complete(&mut sim));
    assert!(sim.game.cities.get(city).unwrap().production.is_none());
    sim.execute(actor, select(city, &engineer)).unwrap();
    assert_eq!(production::progress(&sim.game, city), invested);
}

#[test]
fn selected_engineer_work_is_banked_when_the_armory_becomes_unavailable() {
    let complete = |sim: &mut Simulator, city| {
        complete_city_production(&sim.rules, &mut sim.game, city, &mut Vec::new())
    };
    for armory_removed in [false, true] {
        let (mut sim, actor, city, district) = recruitment_fixture();
        let engineer = Production::Unit("military_engineer".into());
        assert!(grant_building(&sim.rules, &mut sim.game, city, "armory").unwrap());
        sim.execute(actor, select(city, &engineer)).unwrap();

        // A separately pillaged Encampment does not prevent training work.
        sim.game.districts.get_mut(district).unwrap().pillaged = true;
        let invested = 1_000;
        production::add(&sim.rules, &mut sim.game, city, invested).unwrap();
        assert_eq!(production::progress(&sim.game, city), invested);
        sim.game.districts.get_mut(district).unwrap().pillaged = false;
        if armory_removed {
            sim.game
                .districts
                .get_mut(district)
                .unwrap()
                .buildings
                .remove("armory");
        } else {
            set_armory_pillaged(&mut sim, district, true);
        }

        let assert_suspended = |sim: &Simulator| {
            let c = sim.game.cities.get(city).unwrap();
            assert!(c.production.is_none());
            assert!(c.production_bank.queue.is_empty());
            assert_eq!(c.production_bank.invested(&engineer), invested);
        };
        let mut upkeep = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        owner_activation::next_activation(&mut upkeep, actor);
        assert_suspended(&upkeep);

        credit_remaining(&mut sim, city, &engineer);
        assert_suspended(&sim);
        assert!(!complete(&mut sim, city));

        if armory_removed {
            assert!(grant_building(&sim.rules, &mut sim.game, city, "armory").unwrap());
        } else {
            let repair = Production::Repair(RepairTarget::Building {
                district,
                building: "armory".into(),
            });
            sim.execute(actor, select(city, &repair)).unwrap();
            credit_remaining(&mut sim, city, &repair);
            assert!(complete(&mut sim, city));
        }
        assert_suspended(&sim);
        sim.execute(actor, select(city, &engineer)).unwrap();
        assert_eq!(production::progress(&sim.game, city), invested);
        credit_remaining(&mut sim, city, &engineer);
        assert!(complete(&mut sim, city));
        assert_eq!(
            sim.game
                .units
                .iter()
                .filter(|(_, unit)| unit.owner == actor && unit.kind == "military_engineer")
                .map(|(_, unit)| unit.charges)
                .collect::<Vec<_>>(),
            [2, 2]
        );
    }
}
