//! Independently authored approximate harvest behavior and external-policy contract.
use c6_sim::{
    MovementPoints, Simulator, action_space, city_economy,
    engine::Command,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Feature, Improvement, Production, Terrain, Unit, UnitActivity},
    production,
    rules::{Ruleset, UnitDef},
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture(resource: &str) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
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
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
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
    Command::HarvestResource { builder, city }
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
        / 100
}

fn assert_rejected(sim: &mut Simulator, actor: PlayerId, command: Command) {
    let before = serde_json::to_string(&sim.game).unwrap();
    assert!(sim.validate(actor, &command).is_err());
    assert!(sim.execute(actor, command).is_err());
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);
}

#[test]
fn engineer_credits_all_three_yield_types_and_consumes_work_activation() {
    for resource in ["rice", "stone", "copper"] {
        let (mut sim, actor, city, engineer, plot) = fixture(resource);
        let grant = amount(&sim, actor, resource);
        let threshold = city_economy::growth_threshold(1);
        sim.game.cities.get_mut(city).unwrap().food = threshold - 1;
        sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Marsh);
        let gold = sim.game.players.get(actor).unwrap().gold;
        let rng = serde_json::to_string(&sim.game.rng).unwrap();
        let action = command(engineer, city);
        let view = visibility::observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
        assert!(action_space::from_observation(&sim.rules, &view).contains(&action));
        assert!(sim.validate(actor, &action).is_ok());
        sim.execute(actor, action).unwrap();
        let c = sim.game.cities.get(city).unwrap();
        match resource {
            "rice" => {
                assert_eq!(c.population, 2);
                assert_eq!(c.food, grant - 1);
            }
            "stone" => assert_eq!(c.production_bank.overflow, grant),
            "copper" => assert_eq!(sim.game.players.get(actor).unwrap().gold, gold + grant),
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
fn engineer_last_charge_completes_production_and_removes_unit_from_lifecycle() {
    let (mut sim, actor, city, engineer, _) = fixture("stone");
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
fn engineer_harvest_gates_match_observed_choices_and_rejections_are_atomic() {
    let (base, actor, city, engineer, plot) = fixture("rice");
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
        let view = visibility::observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
        assert!(
            !action_space::from_observation(&sim.rules, &view).contains(&action),
            "case {case}"
        );
        assert_rejected(&mut sim, actor, action);
    }
}

#[test]
fn installed_capability_is_authority_without_builder_improvement_or_inheritance() {
    let (base, actor, city, engineer, plot) = fixture("rice");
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
        let view = visibility::observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
        assert!(!action_space::from_observation(&sim.rules, &view).contains(&action));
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
            let view = visibility::observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
            assert_eq!(
                action_space::from_observation(&sim.rules, &view).contains(&action),
                enabled
            );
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
    legacy
        .as_object_mut()
        .unwrap()
        .remove("can_harvest_resources");
    assert!(
        !serde_json::from_value::<UnitDef>(legacy)
            .unwrap()
            .can_harvest_resources
    );
    let (mut sim, actor, city, engineer, _) = fixture("copper");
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
