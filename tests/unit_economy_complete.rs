use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use super::owner_activation::next_activation;
use c6_sim::{
    Command, GameConfig, Simulator,
    civilization::CivilizationSelection,
    engine::{Currency, complete_city_production},
    ids::{CityId, PlayerId},
    model::{PlayerKind, Production, VictoryConditions, VictoryKind},
    modifier::{Operation, UpgradeCostChannel, UpgradeCostModifier, UpgradeCostRecipient, Value},
    ordinary_content::PolicyEffect,
    production,
    rules::Ruleset,
    setup::{GameSpeed, new_game_with_roster},
    unit_economy::{self, UpgradeDiscount, UpgradeFacts},
    visibility::refresh_visibility,
};
use std::sync::Arc;

fn fixture() -> (Simulator, PlayerId, CityId) {
    fixture_with_city_states(0)
}

fn fixture_with_city_states(city_states: u32) -> (Simulator, PlayerId, CityId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 1,
            city_states,
            barbarians: false,
            victory_conditions: VictoryConditions::from_enabled(
                VictoryKind::ALL
                    .into_iter()
                    .filter(|&kind| kind != VictoryKind::Domination),
            ),
            ..Default::default()
        },
        &[CivilizationSelection {
            civilization: "america".into(),
            leader: rules.civilizations["america"].default_leader.clone(),
        }],
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let settler = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == "settler")
        .unwrap();
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Capital".into(),
        },
    )
    .unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert("iron_working".into());
    let city = player.cities[0];
    (sim, actor, city)
}

fn set_funds(sim: &mut Simulator, actor: PlayerId, gold: i32, iron: i32) {
    let player = sim.game.players.get_mut(actor).unwrap();
    player.gold.set_cents(gold);
    player.resources.insert("iron".into(), iron);
}

fn stock(sim: &Simulator, actor: PlayerId) -> i32 {
    sim.game.players.get(actor).unwrap().resources["iron"]
}

fn observed_construction(sim: &Simulator, actor: PlayerId, command: &Command) -> bool {
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), actor);
    view.allows(command).unwrap()
}

#[test]
fn standard_speed_upgrade_examples_and_formations_use_base_production_difference() {
    let rules = Ruleset::stock();
    let warrior = &rules.units["warrior"];
    let swordsman = &rules.units["swordsman"];
    for (key, gold) in [
        ("swordsman", 11_000),
        ("hypaspist", 13_000),
        ("legion", 15_000),
    ] {
        let quote = unit_economy::upgrade_quote(
            warrior,
            &rules.units[key],
            UpgradeDiscount::default(),
            UpgradeFacts::default(),
        );
        assert_eq!(quote.gold, gold, "{key}");
    }
    for size in [2, 3] {
        let quote = unit_economy::upgrade_quote(
            warrior,
            swordsman,
            UpgradeDiscount::default(),
            UpgradeFacts {
                formation_size: size,
                ..Default::default()
            },
        );
        assert_eq!(quote.gold, 11_000 * i32::from(size));
        assert_eq!(quote.resource.unwrap().amount, 20 * i32::from(size));
    }
    let cards = ["professional_army".to_owned(), "retinues".to_owned()].into();
    let quote = unit_economy::upgrade_quote(
        warrior,
        swordsman,
        unit_economy::policy_upgrade_discount(&rules, &cards),
        UpgradeFacts::default(),
    );
    assert_eq!(quote.gold, 5_500);
    assert_eq!(quote.resource.unwrap().amount, 10);
    assert!(
        unit_economy::upgrade_quote(
            swordsman,
            &rules.units["man_at_arms"],
            UpgradeDiscount::default(),
            UpgradeFacts::default()
        )
        .resource
        .is_none()
    );
    assert!(swordsman.requirements.resource.is_none());
    assert!(rules.units["rough_rider"].resource_cost.is_none());
}

#[test]
fn rejected_upgrade_preserves_both_balances_and_owned_choices_use_the_same_quote() {
    for (policy, civic, legacy, gold, iron) in [
        (None, None, false, 11_000, 20),
        (
            Some("professional_army"),
            Some("mercenaries"),
            false,
            5_500,
            20,
        ),
        (Some("retinues"), Some("mercenaries"), false, 11_000, 10),
        (
            Some("force_modernization"),
            Some("urbanization"),
            false,
            5_500,
            10,
        ),
        (
            Some("force_modernization"),
            Some("urbanization"),
            true,
            5_500,
            10,
        ),
    ] {
        let (mut sim, actor, city) = fixture();
        if let (Some(policy), Some(civic)) = (policy, civic) {
            if legacy {
                Arc::make_mut(&mut sim.rules)
                    .policies
                    .get_mut(policy)
                    .unwrap()
                    .effects = legacy_upgrade_effects();
            }
            sim.game
                .players
                .get_mut(actor)
                .unwrap()
                .civics
                .insert(civic.into());
            configuration_fixture::select(&mut sim, actor, &[policy]);
        }
        let id = sim
            .game
            .players
            .get(actor)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|id| sim.game.units.get(*id).unwrap().kind == "warrior")
            .unwrap();
        sim.game.units.get_mut(id).unwrap().plot = sim.game.cities.get(city).unwrap().plot;
        refresh_visibility(&sim.rules, &mut sim.game);
        let command = Command::UpgradeUnit { unit: id };

        for (gold, iron) in [(gold, 0), (gold, iron - 1), (gold - 1, iron)] {
            set_funds(&mut sim, actor, gold, iron);
            let before = sim.snapshot_json().unwrap();
            assert!(sim.player_view().unwrap().upgrade_option(id).is_none());
            assert!(sim.execute(actor, command.clone()).is_err());
            assert_eq!(sim.snapshot_json().unwrap(), before);
        }
        set_funds(&mut sim, actor, gold, iron);
        let plan = sim.player_view().unwrap().upgrade_option(id).unwrap();
        assert_eq!(plan.target, "swordsman");
        assert_eq!(plan.quote.gold, gold);
        assert_eq!(plan.quote.resource.unwrap().amount, iron);
        let id = upgrade_replacement::upgrade(&mut sim, actor, id);
        assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 0);
        assert_eq!(stock(&sim, actor), 0);
        assert_eq!(sim.game.units.get(id).unwrap().kind, "swordsman");
    }
}

fn legacy_upgrade_effects() -> Vec<PolicyEffect> {
    serde_json::from_str(r#"[{"UpgradeGoldDiscount":50},{"UpgradeResourceDiscount":50}]"#).unwrap()
}

#[test]
fn typed_and_legacy_upgrade_discounts_share_rounding_and_independent_caps() {
    let mut rules = Ruleset::stock();
    let cards = ["force_modernization".to_owned()].into();
    let quote = |rules: &Ruleset| {
        unit_economy::upgrade_quote_at_speed(
            &rules.units["warrior"],
            &rules.units["swordsman"],
            unit_economy::policy_upgrade_discount(rules, &cards),
            UpgradeFacts {
                levied_discount: 25,
                ..Default::default()
            },
            GameSpeed::Quick.percent(),
        )
    };
    let typed = quote(&rules);
    assert_eq!(typed.gold, 2_500);
    // Quick speed gives 13 Iron, the card rounds 6.5 up to 7, and the levy rounds 5.25 up to 6.
    assert_eq!(typed.resource.as_ref().unwrap().amount, 6);

    let effects = &mut rules
        .policies
        .get_mut("force_modernization")
        .unwrap()
        .effects;
    let stock = std::mem::replace(effects, legacy_upgrade_effects());
    assert_eq!(quote(&rules), typed);

    let effects = &mut rules
        .policies
        .get_mut("force_modernization")
        .unwrap()
        .effects;
    effects.extend(stock);
    effects.extend(legacy_upgrade_effects());
    assert_eq!(
        unit_economy::policy_upgrade_discount(&rules, &cards),
        UpgradeDiscount {
            gold: 100,
            resource: 100
        },
    );
    let free = quote(&rules);
    assert_eq!(free.gold, 500);
    assert!(free.resource.is_none());
}

#[test]
fn stock_field_upgrade_applies_raven_king_before_policy_cost_reduction() {
    for (acquisition, levied, policy, civic, expected) in [
        (20, false, None, None, 13),
        (20, true, None, None, 3),
        (20, false, Some("retinues"), Some("mercenaries"), 7),
        (20, true, Some("retinues"), Some("mercenaries"), 2),
        (
            20,
            true,
            Some("force_modernization"),
            Some("urbanization"),
            2,
        ),
        (1, true, Some("retinues"), Some("mercenaries"), 0),
    ] {
        let (mut sim, actor, city) = fixture_with_city_states(1);
        let player = sim.game.players.get_mut(actor).unwrap();
        let unit = player
            .units
            .iter()
            .copied()
            .find(|id| sim.game.units.get(*id).unwrap().kind == "warrior")
            .unwrap();
        sim.game.units.get_mut(unit).unwrap().plot = sim.game.cities.get(city).unwrap().plot;
        sim.game.systems.environment.speed_percent = GameSpeed::Quick.percent();
        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut("swordsman")
            .unwrap()
            .resource_cost
            .as_mut()
            .unwrap()
            .acquisition = acquisition;
        if levied {
            player.civilization = "hungary".into();
            player.leader = "matthias_corvinus".into();
            let city_state = *sim
                .game
                .systems
                .diplomacy
                .city_states
                .keys()
                .next()
                .unwrap();
            player.envoys.insert(city_state, 3);
            sim.game
                .systems
                .diplomacy
                .levies
                .push(c6_sim::diplomacy::ArmyLevy {
                    city_state,
                    controller: actor,
                    units: vec![unit],
                    expires: sim.game.turn + 30,
                    paid: 10,
                    returned: false,
                    stock_turns_remaining: None,
                });
        }
        if let (Some(policy), Some(civic)) = (policy, civic) {
            sim.game
                .players
                .get_mut(actor)
                .unwrap()
                .civics
                .insert(civic.into());
            configuration_fixture::select(&mut sim, actor, &[policy]);
        }
        refresh_visibility(&sim.rules, &mut sim.game);
        if expected > 0 {
            set_funds(&mut sim, actor, 1_000_000, expected - 1);
            let before = sim.snapshot_json().unwrap();
            assert!(sim.player_view().unwrap().upgrade_option(unit).is_none());
            assert!(sim.execute(actor, Command::UpgradeUnit { unit }).is_err());
            assert_eq!(sim.snapshot_json().unwrap(), before);
        }
        set_funds(&mut sim, actor, 1_000_000, expected);
        let plan = sim.player_view().unwrap().upgrade_option(unit).unwrap_or_else(|| {
            panic!(
                "acquisition {acquisition}, levied {levied}, policy {policy:?}, expected {expected}: {:?}",
                sim.validate(actor, &Command::UpgradeUnit { unit }),
            )
        });
        assert_eq!(
            plan.quote.resource.map_or(0, |payment| payment.amount),
            expected
        );
        let replacement = upgrade_replacement::upgrade(&mut sim, actor, unit);
        assert_eq!(sim.game.units.get(replacement).unwrap().kind, "swordsman");
        assert_eq!(
            c6_sim::diplomacy::is_levied_unit(&sim.game, replacement),
            levied
        );
        assert_eq!(stock(&sim, actor), 0);
    }
}

#[test]
fn upgrade_card_definitions_require_bounded_fee_discount_percentages() {
    let (sim, _, _) = fixture();
    let mut rules = (*sim.rules).clone();
    let value = |percent| Value::UpgradeCostDiscount {
        channel: UpgradeCostChannel::Gold,
        percent,
    };
    let effect = |operation| {
        PolicyEffect::UpgradeCostModifier(UpgradeCostModifier {
            recipient: UpgradeCostRecipient::OwnedUnitUpgrade,
            operation,
        })
    };
    let stock = effect(Operation::AddPercent(value(50)));
    assert_eq!(
        rules.policies["professional_army"].effects.as_slice(),
        std::slice::from_ref(&stock),
    );
    assert_eq!(
        serde_json::from_value::<PolicyEffect>(serde_json::to_value(&stock).unwrap()).unwrap(),
        stock
    );

    for operation in [
        Operation::Add(value(50)),
        Operation::AddPercent(Value::Gold(50)),
        Operation::AddPercent(value(-1)),
        Operation::AddPercent(value(101)),
    ] {
        rules.policies.get_mut("professional_army").unwrap().effects[0] = effect(operation);
        assert_eq!(
            c6_sim::validation::validate_game(&rules, &sim.game),
            Err("invalid policy effect: professional_army".into()),
        );
    }
}

#[test]
fn training_payment_survives_switch_snapshot_and_completion_at_zero_stock() {
    let (mut sim, actor, city) = fixture();
    let item = Production::Unit("swordsman".into());
    let train = Command::SetProduction {
        city,
        production: item.clone(),
    };
    set_funds(&mut sim, actor, 0, 19);
    let before = sim.snapshot_json().unwrap();
    assert!(!observed_construction(&sim, actor, &train));
    assert!(sim.execute(actor, train.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    set_funds(&mut sim, actor, 0, 20);
    assert!(observed_construction(&sim, actor, &train));
    sim.execute(actor, train.clone()).unwrap();
    assert_eq!(stock(&sim, actor), 20);
    assert_eq!(
        sim.game.players.get(actor).unwrap().reserved_resources["iron"],
        20
    );
    production::add(&sim.rules, &mut sim.game, city, 900).unwrap();
    assert_eq!(stock(&sim, actor), 0);
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();

    assert!(observed_construction(&sim, actor, &train));
    sim.execute(actor, train.clone()).unwrap();
    let entry = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .production_bank
        .investment(&item)
        .unwrap();
    assert_eq!(entry.invested, 900);
    assert!(entry.upfront_resources.is_empty());
    production::add(&sim.rules, &mut sim.game, city, 8_100).unwrap();
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
    assert_eq!(stock(&sim, actor), 0);
    assert!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .investment(&item)
            .is_none()
    );
    assert!(sim.execute(actor, train).is_err());
}

fn vacate_starting_warrior(sim: &mut Simulator, actor: PlayerId, city: CityId) {
    let home = sim.game.cities.get(city).unwrap();
    let reserve = home
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != home.plot
                && sim
                    .game
                    .board
                    .get(plot)
                    .is_some_and(c6_sim::query::is_passable_land)
        })
        .unwrap();
    for (_, unit) in sim.game.units.iter_mut() {
        if unit.owner == actor && unit.kind == "warrior" && unit.plot == home.plot {
            unit.plot = reserve;
        }
    }
}

#[test]
fn purchasing_a_separate_copy_requires_its_own_stock_and_gold() {
    let (mut sim, actor, city) = fixture();
    vacate_starting_warrior(&mut sim, actor, city);
    let item = Production::Unit("swordsman".into());
    set_funds(&mut sim, actor, 100_000, 20);
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    let purchase = Command::Purchase {
        city,
        item: item.clone(),
        currency: Currency::Gold,
    };
    let before = sim.snapshot_json().unwrap();
    assert!(!observed_construction(&sim, actor, &purchase));
    assert!(sim.execute(actor, purchase.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    set_funds(&mut sim, actor, 0, 40);
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, purchase.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    set_funds(&mut sim, actor, 100_000, 40);
    assert!(observed_construction(&sim, actor, &purchase));
    sim.execute(actor, purchase).unwrap();
    assert_eq!(stock(&sim, actor), 20);
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 64_000);
    let city = sim.game.cities.get(city).unwrap();
    assert_eq!(city.production.as_ref(), Some(&item));
    assert_eq!(
        sim.game.players.get(actor).unwrap().reserved_resources["iron"],
        20
    );
}

#[test]
fn unit_fuel_records_each_nonpositive_work_update_and_successful_acquisition() {
    let (mut sim, actor, city) = fixture();
    vacate_starting_warrior(&mut sim, actor, city);
    let rules = Arc::make_mut(&mut sim.rules);
    rules
        .units
        .get_mut("swordsman")
        .unwrap()
        .resource_cost
        .as_mut()
        .unwrap()
        .resource = "oil".into();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.resources.insert("oil".into(), 100);
    player.technologies.insert("advanced_power_cells".into());
    player.civics.insert("mercenaries".into());
    player.gold.set_cents(100_000);
    let warrior = player
        .units
        .iter()
        .copied()
        .find(|&id| sim.game.units.get(id).unwrap().kind == "warrior")
        .unwrap();
    configuration_fixture::select(&mut sim, actor, &["retinues"]);
    let initial_footprint = c6_sim::environment::cumulative_carbon_footprint(&sim.game, actor);
    let footprint = |sim: &Simulator| {
        c6_sim::environment::cumulative_carbon_footprint(&sim.game, actor) - initial_footprint
    };
    let order = Production::Unit("swordsman".into());
    let select = Command::SetProduction {
        city,
        production: order.clone(),
    };
    sim.execute(actor, select.clone()).unwrap();
    production::add(&sim.rules, &mut sim.game, city, 0).unwrap();
    assert_eq!(footprint(&sim), 9);
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    let saved = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    sim.execute(actor, select).unwrap();
    production::add(&sim.rules, &mut sim.game, city, 1).unwrap();
    assert_eq!(footprint(&sim), 19);
    production::sabotage(&mut sim.game, city);
    production::add(&sim.rules, &mut sim.game, city, 1).unwrap();
    assert_eq!(footprint(&sim), 29);

    let purchase = Command::Purchase {
        city,
        item: order,
        currency: Currency::Gold,
    };
    sim.execute(actor, purchase).unwrap();
    assert_eq!(footprint(&sim), 39);
    sim.game.units.get_mut(warrior).unwrap().plot = sim.game.cities.get(city).unwrap().plot;
    refresh_visibility(&sim.rules, &mut sim.game);
    let upgrade = Command::UpgradeUnit { unit: warrior };
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("oil".into(), 9);
    assert!(sim.execute(actor, upgrade.clone()).is_err());
    assert_eq!(footprint(&sim), 39);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("oil".into(), 10);
    upgrade_replacement::upgrade(&mut sim, actor, warrior);
    assert_eq!(sim.game.players.get(actor).unwrap().resources["oil"], 0);
    assert_eq!(footprint(&sim), 43);
}

fn ready_to_settle(sim: &mut Simulator, actor: PlayerId, city: CityId) {
    configuration_fixture::repair(sim, actor);
    let p = sim.game.players.get_mut(actor).unwrap();
    p.research.selected = Some("pottery".into());
    p.civic_research.selected = Some("code_of_laws".into());
    if sim.game.cities.get(city).unwrap().production.is_none() {
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: Production::Unit("scout".into()),
            },
        )
        .unwrap();
    }
}

fn add_unit(
    sim: &mut Simulator,
    actor: PlayerId,
    kind: &str,
    plot: c6_sim::ids::PlotId,
) -> c6_sim::ids::UnitId {
    let id = sim.game.units.insert(c6_sim::model::Unit {
        owner: actor,
        kind: kind.into(),
        plot,
        hp: 50,
        movement: c6_sim::MovementPoints::from_whole(sim.rules.units[kind].movement),
        attacks_remaining: 1,
        activity: c6_sim::model::UnitActivity::Idle,
        fortified: true,
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(id);
    id
}

fn add_district(
    sim: &mut Simulator,
    city: CityId,
    plot: c6_sim::ids::PlotId,
    kind: DistrictKind,
    building: &str,
) {
    let id = sim.game.districts.insert(c6_sim::model::District {
        city,
        plot,
        kind,
        buildings: [building.into()].into(),
        construction: production::ConstructionStatus::Complete,
        ..Default::default()
    });
    sim.game.cities.get_mut(city).unwrap().districts.push(id);
    sim.game.board.get_mut(plot).unwrap().district = Some(id);
}

#[test]
fn gold_maintenance_policies_apply_once_per_eligible_unit_after_formation_scaling() {
    use c6_sim::{
        environment::Age,
        model::Era,
        ordinary_content::{PolicyEffect, unit_maintenance_reduction},
    };

    let (mut sim, actor, city) = fixture();
    Arc::make_mut(&mut sim.rules).id = "authored-gold-maintenance".into();
    sim.game.ruleset_id = sim.rules.id.clone();
    let center = sim.game.cities.get(city).unwrap().plot;
    let warrior = sim.game.players.get(actor).unwrap().units[0];
    sim.game
        .systems
        .tactics
        .units
        .entry(warrior)
        .or_default()
        .formation = 2;
    let rules = Arc::make_mut(&mut sim.rules);
    rules
        .governments
        .get_mut("chiefdom")
        .unwrap()
        .wildcard_slots = 1;
    rules.units.get_mut("warrior").unwrap().maintenance = 101;
    rules.units.get_mut("builder").unwrap().maintenance = 50;
    let archer = rules.units.get_mut("archer").unwrap();
    archer.melee = 0;
    archer.maintenance = 0;
    for kind in ["archer", "builder", "spy"] {
        add_unit(&mut sim, actor, kind, center);
    }
    let upkeep = |sim: &Simulator| {
        (
            unit_economy::total_gold_maintenance(&sim.rules, &sim.game, actor),
            unit_maintenance_reduction(&sim.rules, &sim.game, actor),
        )
    };
    // 101 Gold hundredths become 152 in a Corps, alongside the Builder and Spy.
    assert_eq!(upkeep(&sim), (602, 0));

    let player = sim.game.players.get_mut(actor).unwrap();
    player.civics.insert("state_workforce".into());
    player.policies.insert("conscription".into());
    assert_eq!(upkeep(&sim), (352, 100));

    sim.game.world.era = Era::Industrial;
    sim.game
        .systems
        .environment
        .eras
        .entry(actor)
        .or_default()
        .age = Age::Dark;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.policies.insert("elite_forces".into());
    // Elite Forces adds 200 each to the Corps and the ranged-only Archer.
    // The same card leaves the Spy and Builder exempt from its surcharge.
    assert_eq!(upkeep(&sim), (652, 100));

    let player = sim.game.players.get_mut(actor).unwrap();
    player.civics.insert("mobilization".into());
    player.policies.remove("conscription");
    player.policies.insert("levee_en_masse".into());
    assert_eq!(upkeep(&sim), (352, 200));

    let rules = Arc::make_mut(&mut sim.rules);
    for (key, effect) in [
        ("elite_forces", r#"{"CombatMaintenance":200}"#),
        ("levee_en_masse", r#"{"UnitMaintenanceReduction":200}"#),
    ] {
        rules.policies.get_mut(key).unwrap().effects =
            vec![serde_json::from_str::<PolicyEffect>(effect).unwrap()];
    }
    assert_eq!(upkeep(&sim), (352, 200));

    let rules = Arc::make_mut(&mut sim.rules);
    rules.units.get_mut("warrior").unwrap().maintenance = i32::MAX;
    rules.units.get_mut("spy").unwrap().maintenance = 399;
    assert_eq!(
        unit_economy::gold_maintenance(&rules.units["warrior"], 150, 200, 200),
        i32::MAX - 200
    );
    assert_eq!(upkeep(&sim), (i32::MAX - 1, 200));

    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("spy")
        .unwrap()
        .maintenance += 2;
    assert_eq!(upkeep(&sim), (i32::MAX, 200));
}

#[test]
fn stock_gold_rounds_corps_upkeep_before_the_owner_adjustment() {
    use c6_sim::{environment::Age, model::Era};

    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    add_unit(&mut sim, actor, "builder", center);
    let warrior = sim.game.players.get(actor).unwrap().units[0];
    sim.game
        .systems
        .tactics
        .units
        .entry(warrior)
        .or_default()
        .formation = 2;
    let rules = Arc::make_mut(&mut sim.rules);
    rules.units.get_mut("warrior").unwrap().maintenance = 300;
    rules
        .governments
        .get_mut("chiefdom")
        .unwrap()
        .wildcard_slots = 1;
    let upkeep =
        |sim: &Simulator| unit_economy::total_gold_maintenance(&sim.rules, &sim.game, actor);
    assert_eq!(upkeep(&sim), 500);

    sim.game.world.era = Era::Industrial;
    sim.game
        .systems
        .environment
        .eras
        .entry(actor)
        .or_default()
        .age = Age::Dark;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert("elite_forces".into());
    assert_eq!(upkeep(&sim), 700);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("state_workforce".into());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert("conscription".into());
    assert_eq!(upkeep(&sim), 600);
}

#[test]
fn strategic_income_connects_revealed_sites_and_can_exceed_capacity_until_end_turn() {
    use c6_sim::model::{Improvement, Terrain};
    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let sites: Vec<_> = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .filter(|plot| *plot != center)
        .take(3)
        .collect();
    let iron_tech = sim.rules.resources["iron"]
        .reveal_technology
        .clone()
        .unwrap();
    let oil_tech = sim.rules.resources["oil"]
        .reveal_technology
        .clone()
        .unwrap();
    let p = sim.game.players.get_mut(actor).unwrap();
    p.technologies.remove(&iron_tech);
    p.technologies.remove(&oil_tech);
    sim.game.board.get_mut(center).unwrap().resource = Some("iron".into());
    for (site, pillaged) in [(sites[0], false), (sites[1], true)] {
        let tile = sim.game.board.get_mut(site).unwrap();
        tile.terrain = Terrain::Coast;
        tile.resource = Some("oil".into());
        tile.improvement = Some(Improvement {
            kind: "offshore_oil_rig".into(),
            pillaged,
        });
    }
    let unowned = sim
        .game
        .board
        .ids()
        .find(|plot| {
            sim.game
                .board
                .get(*plot)
                .is_some_and(|tile| tile.owner.is_none())
        })
        .unwrap();
    let tile = sim.game.board.get_mut(unowned).unwrap();
    tile.terrain = Terrain::Coast;
    tile.resource = Some("oil".into());
    tile.improvement = Some(Improvement {
        kind: "offshore_oil_rig".into(),
        pillaged: false,
    });
    let income = unit_economy::resource_income(&sim.rules, &sim.game, actor);
    assert!(!income.contains_key("iron"));
    assert!(!income.contains_key("oil"));

    let p = sim.game.players.get_mut(actor).unwrap();
    p.technologies.extend([iron_tech, oil_tech]);
    p.resources.insert("iron".into(), 59);
    p.policies.insert("equestrian_orders".into());
    let civic = sim.rules.policies["equestrian_orders"]
        .requirements
        .civic
        .clone()
        .unwrap();
    c6_sim::engine::grant_research(&sim.rules, &mut sim.game, actor, &civic, true).unwrap();
    add_district(
        &mut sim,
        city,
        sites[2],
        DistrictKind::Encampment,
        "barracks",
    );
    let income = unit_economy::resource_income(&sim.rules, &sim.game, actor);
    assert_eq!(income["iron"], 2);
    assert_eq!(income["oil"], 3);
    unit_economy::settle_resources(&sim.rules, &mut sim.game, actor);
    assert_eq!(stock(&sim, actor), 61);
    assert_eq!(sim.game.players.get(actor).unwrap().resources["oil"], 3);
}

#[test]
fn strategic_resource_cards_pay_per_extracting_deposit_and_preserve_legacy_rates() {
    use c6_sim::{
        model::{Improvement, Terrain},
        modifier::{Operation, StrategicResourceIncomeModifier, StrategicResourceSource, Value},
        ordinary_content::{PolicyEffect, resource_accumulation_bonus},
    };

    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let keys = [
        "horses", "iron", "niter", "coal", "aluminum", "oil", "uranium",
    ];
    let sites: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&plot| plot != center)
        .take(keys.len() + 1)
        .collect();
    for tile in &mut sim.game.board.plots {
        tile.resource = None;
    }
    for (key, &plot) in keys.into_iter().chain(["iron"]).zip(&sites) {
        let resource = &sim.rules.resources[key];
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.resource = Some(key.into());
        let (terrain, improvement) = if key == "oil" {
            (Terrain::Coast, "offshore_oil_rig")
        } else {
            (resource.valid_terrains[0], resource.improvement.as_str())
        };
        tile.terrain = terrain;
        tile.improvement = Some(Improvement {
            kind: improvement.into(),
            pillaged: false,
        });
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(plot);
        if let Some(tech) = &resource.reveal_technology {
            sim.game
                .players
                .get_mut(actor)
                .unwrap()
                .technologies
                .insert(tech.clone());
        }
    }
    sim.game.board.get_mut(center).unwrap().resource = Some("iron".into());
    let baseline = unit_economy::resource_income(&sim.rules, &sim.game, actor);
    assert_eq!(baseline["iron"], 6);

    for (policy, targeted_resources) in [
        ("drill_manuals", ["niter", "coal"]),
        ("resource_management", ["aluminum", "oil"]),
        ("equestrian_orders", ["horses", "iron"]),
    ] {
        let civic = sim.rules.policies[policy]
            .requirements
            .civic
            .clone()
            .unwrap();
        c6_sim::engine::grant_research(&sim.rules, &mut sim.game, actor, &civic, true).unwrap();
        sim.game.players.get_mut(actor).unwrap().policies = [policy.into()].into();
        let income = unit_economy::resource_income(&sim.rules, &sim.game, actor);
        for key in keys {
            let rate = i32::from(targeted_resources.contains(&key));
            let improved_deposits = if key == "iron" { 2 } else { 1 };
            assert_eq!(
                income[key],
                baseline[key] + rate * improved_deposits,
                "{policy}: {key}"
            );
            assert_eq!(
                resource_accumulation_bonus(&sim.rules, &sim.game, actor, key),
                rate
            );
        }
    }

    let rules = Arc::make_mut(&mut sim.rules);
    let effects = &mut rules.policies.get_mut("equestrian_orders").unwrap().effects;
    effects.push(serde_json::from_str(r#"{"ResourceAccumulation":[["iron","iron"],2]}"#).unwrap());
    effects.push(PolicyEffect::StrategicResourceIncomeModifier(
        StrategicResourceIncomeModifier {
            resources: vec!["iron".into()],
            source: StrategicResourceSource::ConnectedDeposit,
            operation: Operation::Add(Value::StrategicResourceIncome(4)),
        },
    ));
    assert_eq!(
        resource_accumulation_bonus(&sim.rules, &sim.game, actor, "iron"),
        7
    );
    let income = unit_economy::resource_income(&sim.rules, &sim.game, actor);
    assert_eq!(income["iron"], 26);

    let iron = sites[1];
    let tile = sim.game.board.get_mut(iron).unwrap();
    tile.improvement.as_mut().unwrap().pillaged = true;
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)["iron"],
        17
    );
    let tile = sim.game.board.get_mut(iron).unwrap();
    tile.improvement.as_mut().unwrap().pillaged = false;
    sim.game
        .systems
        .environment
        .hazards
        .entry(iron)
        .or_default()
        .flooded = true;
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)["iron"],
        17
    );
    sim.game.players.get_mut(actor).unwrap().policies.clear();
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)["iron"],
        4
    );
}

#[test]
fn fuel_is_paid_before_power_and_recovery_checks_closing_stock() {
    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let sites: Vec<_> = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .filter(|plot| *plot != center)
        .take(6)
        .collect();
    add_district(
        &mut sim,
        city,
        sites[0],
        DistrictKind::IndustrialZone,
        "oil_power_plant",
    );
    add_district(
        &mut sim,
        city,
        sites[1],
        DistrictKind::Campus,
        "research_lab",
    );
    let first = add_unit(&mut sim, actor, "tank", sites[2]);
    let second = add_unit(&mut sim, actor, "tank", sites[3]);
    let third = add_unit(&mut sim, actor, "tank", sites[4]);
    let p = sim.game.players.get_mut(actor).unwrap();
    p.gold.set_cents(100_000);
    p.resources.insert("oil".into(), 3);
    p.reserved_resources.insert("oil".into(), 2);
    p.policies.insert("conscription".into());
    let civic = sim.rules.policies["conscription"]
        .requirements
        .civic
        .clone()
        .unwrap();
    c6_sim::engine::grant_research(&sim.rules, &mut sim.game, actor, &civic, true).unwrap();
    assert_eq!(
        unit_economy::total_gold_maintenance(&sim.rules, &sim.game, actor),
        1500
    );
    ready_to_settle(&mut sim, actor, city);
    next_activation(&mut sim, actor);

    let fact = &sim.game.systems.unit_economy.upkeep[&actor]["oil"];
    assert_eq!((fact.demand, fact.paid), (3, 1));
    assert_eq!(fact.units, [first, second, third].into());
    let power = c6_sim::environment::effective_power(&sim.rules, &sim.game, city);
    assert!(power.demand > 0);
    assert_eq!(power.supplied, 0);
    assert_eq!(sim.game.players.get(actor).unwrap().resources["oil"], 2);
    assert_eq!(sim.game.world.co2, 980);
    assert_eq!(
        c6_sim::environment::cumulative_carbon_footprint(&sim.game, actor),
        0
    );
    assert_eq!(sim.game.units.get(first).unwrap().hp, 65);
    for tank in [first, second, third] {
        assert_eq!(
            unit_economy::shortage_strength(&sim.rules, &sim.game, tank),
            -13
        );
    }

    let snapshot = sim.snapshot_json().unwrap();
    let wire: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let facts = &wire["game"]["systems"]["unit_economy"]["upkeep"][actor.0.to_string()];
    assert_eq!(facts["oil"]["demand"], 3);
    assert_eq!(facts["oil"]["paid"], 1);
    let unbound = serde_json::from_value(wire["game"].clone()).unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for game in [&unbound, &restored.game] {
        assert_eq!(
            unit_economy::shortage_strength(&sim.rules, game, first),
            -13
        );
        assert!(unit_economy::can_heal(&sim.rules, game, first));
        assert_eq!(
            game.players.get(actor).unwrap().available_resource("oil"),
            0
        );
    }

    let fresh = add_unit(&mut sim, actor, "tank", sites[5]);
    assert_eq!(
        unit_economy::shortage_strength(&sim.rules, &sim.game, fresh),
        0
    );
    let p = sim.game.players.get_mut(actor).unwrap();
    p.reserved_resources.clear();
    p.resources.insert("oil".into(), 4);
    p.technologies.insert("advanced_power_cells".into());
    assert_eq!(
        unit_economy::shortage_strength(&sim.rules, &sim.game, first),
        -13
    );
    ready_to_settle(&mut sim, actor, city);
    next_activation(&mut sim, actor);
    assert_eq!(sim.game.world.co2, 980 + 4 * 490);
    assert_eq!(
        c6_sim::environment::cumulative_carbon_footprint(&sim.game, actor),
        1
    );
    assert_eq!(sim.game.players.get(actor).unwrap().resources["oil"], 0);
    assert_eq!(
        unit_economy::shortage_strength(&sim.rules, &sim.game, first),
        0
    );
    assert_eq!(sim.game.units.get(first).unwrap().hp, 80);
    assert!(!unit_economy::can_heal(&sim.rules, &sim.game, first));
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(
        restored.game.systems.unit_economy.upkeep,
        sim.game.systems.unit_economy.upkeep
    );
}

#[test]
fn strategic_upkeep_reads_foreign_catalog_reservations_by_name() {
    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let tanks = [
        add_unit(&mut sim, actor, "tank", center),
        add_unit(&mut sim, actor, "tank", center),
    ];
    let mut foreign_rules = (*sim.rules).clone();
    foreign_rules.resources.insert(
        "aaa_custom_resource".into(),
        sim.rules.resources["oil"].clone(),
    );
    let mut foreign_game = c6_sim::setup::new_game(
        &foreign_rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut reservations = std::mem::take(
        &mut foreign_game
            .players
            .get_mut(actor)
            .unwrap()
            .reserved_resources,
    );
    reservations.insert("oil".into(), 3);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.resources.insert("oil".into(), 4);
    player.reserved_resources = reservations;
    let mut unbound = serde_json::from_str(&serde_json::to_string(&sim.game).unwrap()).unwrap();

    for game in [&mut sim.game, &mut unbound] {
        unit_economy::settle_resources(&sim.rules, game, actor);
        let fact = &game.systems.unit_economy.upkeep[&actor]["oil"];
        assert_eq!((fact.demand, fact.paid), (2, 1));
        assert_eq!(fact.units, tanks.into());
        let player = game.players.get(actor).unwrap();
        assert_eq!(player.resources["oil"], 3);
        assert_eq!(player.reserved_resources["oil"], 3);
        assert_eq!(
            unit_economy::shortage_strength(&sim.rules, game, tanks[0]),
            -10
        );
        assert!(unit_economy::can_heal(&sim.rules, game, tanks[0]));
    }
}

#[test]
fn shortage_quantizes_the_unpaid_fraction_before_scaling_combat_strength() {
    let (mut sim, actor, city) = fixture();
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("tank")
        .unwrap()
        .resource_cost
        .as_mut()
        .unwrap()
        .upkeep = 20;
    let plot = sim.game.cities.get(city).unwrap().plot;
    let tank = add_unit(&mut sim, actor, "tank", plot);
    for (stock, penalty) in [(0, -20), (18, -1), (19, 0), (20, 0)] {
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .resources
            .insert("oil".into(), stock);
        unit_economy::settle_resources(&sim.rules, &mut sim.game, actor);
        assert_eq!(
            unit_economy::shortage_strength(&sim.rules, &sim.game, tank),
            penalty,
            "stock {stock}"
        );
    }
}

#[test]
fn connected_oil_fuels_upkeep_without_allowing_recovery_at_zero_stock() {
    use c6_sim::model::{Improvement, Terrain};

    let (mut sim, actor, city) = fixture();
    // Refining predates this deposit, so the opening stock excludes a revelation credit.
    let reveal = sim.rules.resources["oil"]
        .reveal_technology
        .clone()
        .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(reveal);
    let center = sim.game.cities.get(city).unwrap().plot;
    let sites: Vec<_> = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .filter(|&plot| plot != center)
        .take(4)
        .collect();
    for tile in &mut sim.game.board.plots {
        if tile.resource.as_deref() == Some("oil") {
            tile.resource = None;
        }
    }
    let tile = sim.game.board.get_mut(sites[0]).unwrap();
    tile.terrain = Terrain::Plains;
    tile.resource = Some("oil".into());
    tile.improvement = Some(Improvement {
        kind: "oil_well".into(),
        pillaged: false,
    });
    let tanks: Vec<_> = sites
        .into_iter()
        .map(|site| add_unit(&mut sim, actor, "tank", site))
        .collect();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(100_000);
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor)["oil"],
        3
    );

    for _ in 0..2 {
        ready_to_settle(&mut sim, actor, city);
        assert_eq!(
            sim.game
                .players
                .get(actor)
                .unwrap()
                .available_resource("oil"),
            0
        );
        next_activation(&mut sim, actor);
        let fact = &sim.game.systems.unit_economy.upkeep[&actor]["oil"];
        assert_eq!((fact.demand, fact.paid), (4, 3));
        assert_eq!(sim.game.players.get(actor).unwrap().resources["oil"], 0);
        for &id in &tanks {
            assert_eq!(
                unit_economy::shortage_strength(&sim.rules, &sim.game, id),
                -5
            );
            assert_eq!(sim.game.units.get(id).unwrap().hp, 50);
        }
    }
}

#[test]
fn hattusa_grants_once_in_owner_settlement_for_revealed_unconnected_deposits() {
    let (mut sim, actor, city) = fixture_with_city_states(1);
    let &state_id = sim
        .game
        .systems
        .diplomacy
        .city_states
        .keys()
        .next()
        .unwrap();
    sim.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&state_id)
        .unwrap()
        .identity = c6_sim::diplomacy::CityStateIdentity::Other("hattusa".into());
    let iron_tech = sim.rules.resources["iron"]
        .reveal_technology
        .clone()
        .unwrap();
    let p = sim.game.players.get_mut(actor).unwrap();
    p.technologies.insert(iron_tech);
    p.envoys.insert(state_id, 3);
    let center = sim.game.cities.get(city).unwrap().plot;
    let site = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|plot| *plot != center)
        .unwrap();
    let tile = sim.game.board.get_mut(site).unwrap();
    tile.resource = Some("iron".into());
    tile.improvement = None;
    sim.game
        .systems
        .culture
        .people_effects
        .resource_income
        .insert(
            actor,
            [
                ("iron".into(), 5),
                ("unknown_ore".into(), 7),
                ("uranium".into(), -1),
            ]
            .into(),
        );
    let income = unit_economy::resource_income(&sim.rules, &sim.game, actor);
    assert_eq!(income["iron"], 7);
    assert!(!income.contains_key("unknown_ore"));
    assert!(!income.contains_key("uranium"));

    let saved_grants = r#"{"iron":5,"unknown_ore":7,"uranium":-1}"#;
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    assert_eq!(
        serde_json::to_string(&sim.game.systems.culture.people_effects.resource_income[&actor])
            .unwrap(),
        saved_grants,
    );
    assert_eq!(
        unit_economy::resource_income(&sim.rules, &sim.game, actor),
        income
    );
    ready_to_settle(&mut sim, actor, city);
    sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, state_id);
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .resources
            .contains_key("iron")
    );
    sim.execute(state_id, Command::EndTurn).unwrap();
    let free_cities = sim
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, actor);
    assert_eq!(stock(&sim, actor), 7);
}

#[test]
fn mixed_orders_consume_their_prepared_operation_only() {
    let (mut sim, actor, city) = fixture();
    set_funds(&mut sim, actor, 100_000, 20);
    let player = sim.game.players.get(actor).unwrap();
    let warrior = player
        .units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == "warrior")
        .unwrap();
    let center = sim.game.cities.get(city).unwrap().plot;
    sim.game.units.get_mut(warrior).unwrap().plot = center;
    refresh_visibility(&sim.rules, &mut sim.game);

    let destination = {
        let view = sim.player_view().unwrap();
        view.move_unit_destinations(warrior)
            .into_iter()
            .find(|&plot| view.is_visible(plot))
            .unwrap()
    };
    // The destination is already visible, but sight from it can name an unseen River.
    // Settle that discovery during setup, then restore the Warrior's starting sight.
    sim.game.units.get_mut(warrior).unwrap().plot = destination;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.game.units.get_mut(warrior).unwrap().plot = center;
    refresh_visibility(&sim.rules, &mut sim.game);

    let site = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != center
                && plot != destination
                && sim
                    .game
                    .board
                    .get(plot)
                    .is_some_and(c6_sim::query::is_passable_land)
        })
        .unwrap();
    add_district(&mut sim, city, site, DistrictKind::Encampment, "barracks");
    let district = sim.game.board.get(site).unwrap().district.unwrap();
    sim.game.districts.get_mut(district).unwrap().fortification = Some(Default::default());
    refresh_visibility(&sim.rules, &mut sim.game);

    let item = Production::Unit("swordsman".into());
    let step = Command::MoveUnit {
        unit: warrior,
        to: destination,
    };
    let selection = Command::SetProduction {
        city,
        production: item.clone(),
    };
    let purchase = Command::Purchase {
        city,
        item: item.clone(),
        currency: Currency::Gold,
    };
    let upgrade = Command::UpgradeUnit { unit: warrior };
    let origin = sim.snapshot_json().unwrap();
    let rng = sim.game.rng.clone();
    let view = sim.player_view().unwrap();

    for command in [step, selection, purchase, upgrade] {
        assert!(view.allows(&command).unwrap(), "{command:?}");
        sim.validate(actor, &command).unwrap();
        assert_eq!(sim.snapshot_json().unwrap(), origin);

        let mut branch = Simulator::from_snapshot_json(sim.rules.clone(), &origin).unwrap();
        let report = branch.execute(actor, command.clone()).unwrap();
        assert_eq!(branch.game.rng, rng, "{command:?}");
        let city_data = branch.game.cities.get(city).unwrap();
        let player = branch.game.players.get(actor).unwrap();
        let original_unit = branch.game.units.get(warrior);
        match command {
            Command::MoveUnit { to, .. } => {
                assert_eq!(
                    report.movement.as_ref().unwrap().result,
                    c6_sim::engine::MovementResult::Moved { to }
                );
                assert_eq!(original_unit.unwrap().plot, to);
                assert_eq!((player.gold.cents(), stock(&branch, actor)), (100_000, 20));
                assert!(city_data.production.is_none());
            }
            Command::SetProduction { .. } => {
                assert_eq!(city_data.production.as_ref(), Some(&item));
                assert_eq!(player.reserved_resources["iron"], 20);
                assert_eq!((player.gold.cents(), stock(&branch, actor)), (100_000, 20));
                assert_eq!(original_unit.unwrap().kind, "warrior");
            }
            Command::Purchase { .. } => {
                assert_eq!((player.gold.cents(), stock(&branch, actor)), (64_000, 0));
                assert!(city_data.production.is_none());
                assert_eq!(original_unit.unwrap().kind, "warrior");
                assert!(player.units.iter().any(|id| {
                    *id != warrior && branch.game.units.get(*id).unwrap().kind == "swordsman"
                }));
            }
            Command::UpgradeUnit { .. } => {
                assert_eq!((player.gold.cents(), stock(&branch, actor)), (89_000, 0));
                assert!(original_unit.is_none());
                assert!(!player.units.contains(&warrior));
                assert!(
                    player
                        .units
                        .iter()
                        .any(|id| branch.game.units.get(*id).unwrap().kind == "swordsman")
                );
                assert!(city_data.production.is_none());
            }
            _ => unreachable!(),
        }
        if !matches!(command, Command::MoveUnit { .. }) {
            assert!(report.movement.is_none());
            let spent = branch.snapshot_json().unwrap();
            assert!(branch.validate(actor, &command).is_err());
            assert!(branch.execute(actor, command).is_err());
            assert_eq!(branch.snapshot_json().unwrap(), spent);
        }
    }
}
