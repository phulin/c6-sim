//! Approximate contiguous-unlock field progression, from public player reports.
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command, GameConfig, Simulator,
    civilization::{CivilizationSelection, ContentKind, UniqueContent},
    diplomacy::Quest,
    ids::{PlayerId, UnitId},
    model::UnitActivity,
    rules::Ruleset,
    setup::new_game_with_roster,
    unit_economy::{self, UpgradeQuote},
    visibility::refresh_visibility,
};
use std::sync::Arc;

fn fixture() -> (Simulator, PlayerId, UnitId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 1,
            city_states: 2,
            barbarians: false,
            tribal_villages: false,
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
    player.gold = 1_000_000;
    player
        .resources
        .extend([("iron".into(), 100), ("niter".into(), 100)]);
    let city = player.cities[0];
    let unit = player
        .units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == "warrior")
        .unwrap();
    sim.game.units.get_mut(unit).unwrap().plot = sim.game.cities.get(city).unwrap().plot;
    refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, unit)
}

fn unlock(sim: &mut Simulator, actor: PlayerId, kinds: &[&str]) {
    for kind in kinds {
        let def = &sim.rules.units[*kind];
        let player = sim.game.players.get_mut(actor).unwrap();
        player
            .technologies
            .extend(def.requirements.technology.clone());
        player.civics.extend(def.requirements.civic.clone());
    }
    configuration_fixture::repair(sim, actor);
}
fn plan(sim: &Simulator, actor: PlayerId, unit: UnitId) -> Result<(String, UpgradeQuote), String> {
    let policies = c6_sim::ordinary_content::active_policy_keys(&sim.rules, &sim.game, actor)
        .cloned()
        .collect();
    unit_economy::plan_upgrade_at_speed(
        &sim.rules,
        sim.game.units.get(unit).unwrap(),
        sim.game.players.get(actor).unwrap(),
        true,
        &policies,
        unit_economy::adapter::upgrade_facts(&sim.game, unit),
        c6_sim::environment::speed_percent(&sim.game),
    )
    .map(|p| (p.target.into(), p.quote))
}
fn admitted(sim: &Simulator, actor: PlayerId, unit: UnitId, expected: bool) {
    let command = Command::UpgradeUnit { unit };
    let frame = sim.decision_frame().unwrap();
    assert_eq!(frame.action_space().contains(&command), expected);
    assert_eq!(
        unit_economy::observed_upgrades(&sim.rules, frame.observation()).contains(&command),
        expected
    );
    assert_eq!(sim.validate(actor, &command).is_ok(), expected);
    assert_eq!(plan(sim, actor, unit).is_ok(), expected);
}
fn rejects_atomically(sim: &mut Simulator, actor: PlayerId, unit: UnitId, message: &str) {
    admitted(sim, actor, unit, false);
    let before = sim.snapshot_json().unwrap();
    let error = sim
        .execute(actor, Command::UpgradeUnit { unit })
        .unwrap_err();
    assert!(error.to_string().contains(message), "{error}");
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn chain_quotes_original_to_final_once_and_preserves_unit_and_rng() {
    for target in ["man_at_arms", "musketman"] {
        let (mut sim, actor, unit) = fixture();
        unlock(&mut sim, actor, &["swordsman", "man_at_arms"]);
        if target == "musketman" {
            unlock(&mut sim, actor, &[target]);
        }
        let u = sim.game.units.get_mut(unit).unwrap();
        u.hp = 63;
        u.experience = 41;
        u.charges = 2;
        u.training_experience_percent = 25;
        u.training_movement_bonus = 1;
        u.standing_order = c6_sim::model::StandingOrder::Fortify;
        u.promotions.insert("battlecry".into());
        u.fortified = true;
        let original = u.clone();
        let city_state = *sim
            .game
            .systems
            .diplomacy
            .city_states
            .keys()
            .next()
            .unwrap();
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .envoys
            .insert(city_state, 3);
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
            });
        let levy = serde_json::to_value(&sim.game.systems.diplomacy.levies).unwrap();
        let ids = sim.game.players.get(actor).unwrap().units.clone();
        let rng = sim.game.rng.clone();
        admitted(&sim, actor, unit, true);
        let (selected, quote) = plan(&sim, actor, unit).unwrap();
        assert_eq!(selected, target);
        assert_eq!(
            quote,
            unit_economy::upgrade_quote(
                &sim.rules.units["warrior"],
                &sim.rules.units[target],
                Default::default(),
                Default::default()
            )
        );
        let player = sim.game.players.get(actor).unwrap().clone();
        let report = sim.execute(actor, Command::UpgradeUnit { unit }).unwrap();
        assert_eq!(
            report
                .events
                .iter()
                .filter(|e| e.contains("upgraded"))
                .count(),
            1
        );
        let upgraded = sim.game.units.get(unit).unwrap();
        assert_eq!(
            (
                upgraded.kind.as_str(),
                upgraded.owner,
                upgraded.plot,
                upgraded.hp,
                upgraded.experience,
                &upgraded.promotions
            ),
            (
                selected.as_str(),
                original.owner,
                original.plot,
                original.hp,
                original.experience,
                &original.promotions
            )
        );
        assert_eq!(
            (
                upgraded.charges,
                upgraded.embarked,
                upgraded.training_experience_percent,
                upgraded.training_movement_bonus
            ),
            (
                original.charges,
                original.embarked,
                original.training_experience_percent,
                original.training_movement_bonus
            )
        );
        assert_eq!(upgraded.standing_order, c6_sim::model::StandingOrder::None);
        assert!(upgraded.movement.is_empty());
        assert_eq!(upgraded.attacks_remaining, 0);
        assert_eq!(upgraded.activity, UnitActivity::Active);
        assert!(!upgraded.fortified);
        assert_eq!(sim.game.players.get(actor).unwrap().units, ids);
        assert_eq!(
            sim.game.players.get(actor).unwrap().gold,
            player.gold - quote.gold
        );
        let payment = quote.resource.unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().resources[&payment.resource],
            player.resources[&payment.resource] - payment.amount
        );
        assert_eq!(sim.game.rng, rng);
        assert_eq!(
            serde_json::to_value(&sim.game.systems.diplomacy.levies).unwrap(),
            levy
        );
    }
}

#[test]
fn final_funding_failure_does_not_fall_back_or_mutate_pending_quests() {
    let (mut sim, actor, unit) = fixture();
    unlock(&mut sim, actor, &["swordsman", "man_at_arms", "musketman"]);
    for state in sim.game.systems.diplomacy.city_states.values_mut() {
        state
            .quests
            .insert(actor, Quest::TrainUnit("swordsman".into()));
    }
    let quote = plan(&sim, actor, unit).unwrap().1;
    let payment = quote.resource.as_ref().unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(payment.resource.clone(), payment.amount - 1);
    rejects_atomically(&mut sim, actor, unit, "insufficient");
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(payment.resource.clone(), payment.amount);
    sim.game.players.get_mut(actor).unwrap().gold = quote.gold - 1;
    rejects_atomically(&mut sim, actor, unit, "insufficient");
    sim.game.players.get_mut(actor).unwrap().gold = quote.gold;
    admitted(&sim, actor, unit, true);
    sim.execute(actor, Command::UpgradeUnit { unit }).unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().kind, "musketman");
    assert_eq!(sim.game.players.get(actor).unwrap().gold, 0);
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources[&payment.resource],
        0
    );
}

#[test]
fn first_research_gap_rejects_and_later_gap_stops_at_last_unlocked_edge() {
    let (mut sim, actor, unit) = fixture();
    unlock(&mut sim, actor, &["man_at_arms", "musketman"]);
    rejects_atomically(&mut sim, actor, unit, "research");
    unlock(&mut sim, actor, &["swordsman"]);
    let gap = sim.rules.units["man_at_arms"]
        .requirements
        .technology
        .clone()
        .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove(&gap);
    assert_eq!(plan(&sim, actor, unit).unwrap().0, "swordsman");
    admitted(&sim, actor, unit, true);
    sim.execute(actor, Command::UpgradeUnit { unit }).unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().kind, "swordsman");
}

fn unique_rules(sim: &mut Simulator) {
    let rules = Arc::make_mut(&mut sim.rules);
    let mut actual = rules.units["swordsman"].clone();
    actual.requirements.technology = Some("pottery".into());
    actual.requirements.civic = Some("craftsmanship".into());
    actual.upgrades_to = Some("musketman".into());
    actual.cost += 1234;
    rules.units.insert("test_unique".into(), actual);
    rules.unique_content.insert(
        "test_unique".into(),
        UniqueContent {
            constructible: true,
            kind: ContentKind::Unit,
            civilization: Some("america".into()),
            leader: None,
            replaces: Some("swordsman".into()),
        },
    );
}
#[test]
fn actual_owner_replacement_uses_own_research_cost_and_successor() {
    let (mut sim, actor, unit) = fixture();
    unique_rules(&mut sim);
    unlock(&mut sim, actor, &["swordsman", "man_at_arms", "musketman"]);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove("pottery");
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .remove("craftsmanship");
    rejects_atomically(&mut sim, actor, unit, "research");
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("pottery".into());
    rejects_atomically(&mut sim, actor, unit, "research");
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("craftsmanship".into());
    configuration_fixture::repair(&mut sim, actor);
    let gunpowder = sim.rules.units["musketman"]
        .requirements
        .technology
        .clone()
        .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove(&gunpowder);
    let (target, quote) = plan(&sim, actor, unit).unwrap();
    assert_eq!(target, "test_unique");
    assert_eq!(
        quote,
        unit_economy::upgrade_quote(
            &sim.rules.units["warrior"],
            &sim.rules.units["test_unique"],
            Default::default(),
            Default::default()
        )
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(gunpowder);
    let apprenticeship = sim.rules.units["man_at_arms"]
        .requirements
        .technology
        .clone()
        .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove(&apprenticeship);
    admitted(&sim, actor, unit, true);
    sim.execute(actor, Command::UpgradeUnit { unit }).unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().kind, "musketman");
}

#[test]
fn invalid_reachable_graph_rejects_instead_of_partially_upgrading() {
    for edge in ["warrior", "swordsman", "missing_unit"] {
        let (mut sim, actor, unit) = fixture();
        unlock(&mut sim, actor, &["swordsman", "man_at_arms"]);
        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut("man_at_arms")
            .unwrap()
            .upgrades_to = Some(edge.into());
        rejects_atomically(
            &mut sim,
            actor,
            unit,
            if edge == "missing_unit" {
                "unknown upgrade"
            } else {
                "cycle"
            },
        );
    }
    let (mut sim, actor, unit) = fixture();
    unique_rules(&mut sim);
    unlock(&mut sim, actor, &["test_unique"]);
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("test_unique")
        .unwrap()
        .upgrades_to = Some("swordsman".into());
    rejects_atomically(&mut sim, actor, unit, "cycle");
}

#[test]
fn endpoint_resources_and_formation_discounts_are_applied_once() {
    for same_resource in [false, true] {
        let (mut sim, actor, unit) = fixture();
        unlock(&mut sim, actor, &["swordsman", "man_at_arms", "musketman"]);
        if same_resource {
            let cost = sim.rules.units["musketman"].resource_cost.clone();
            Arc::make_mut(&mut sim.rules)
                .units
                .get_mut("warrior")
                .unwrap()
                .resource_cost = cost;
        }
        // Intermediate iron is neither needed nor paid by an endpoint quote.
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .resources
            .insert("iron".into(), 0);
        sim.game
            .systems
            .tactics
            .units
            .entry(unit)
            .or_default()
            .formation = 3;
        // The fixture supplies policies with no slot/unlock requirements so this
        // test exercises the shared quote's discounts through real commands.
        let rules = Arc::make_mut(&mut sim.rules);
        for policy in ["professional_army", "retinues"] {
            let def = rules.policies.get_mut(policy).unwrap();
            def.requirements = Default::default();
            def.eligibility = Default::default();
        }
        rules.policies.get_mut("retinues").unwrap().slot = c6_sim::rules::PolicySlot::Economic;
        sim.game.players.get_mut(actor).unwrap().policies.clear();
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .policies
            .extend(["professional_army".into(), "retinues".into()]);
        let facts = unit_economy::adapter::upgrade_facts(&sim.game, unit);
        let (_, quote) = plan(&sim, actor, unit).unwrap();
        let expected = unit_economy::upgrade_quote(
            &sim.rules.units["warrior"],
            &sim.rules.units["musketman"],
            unit_economy::policy_upgrade_discount(
                &sim.rules,
                &sim.game.players.get(actor).unwrap().policies,
            ),
            facts,
        );
        assert_eq!(quote, expected);
        assert_eq!(
            quote.gold,
            (1000 + 2 * (sim.rules.units["musketman"].cost - sim.rules.units["warrior"].cost)) * 3
                / 1000
                * 500
        );
        assert_eq!(quote.resource.is_none(), same_resource);
        let iron = sim.game.players.get(actor).unwrap().resources["iron"];
        let niter = sim.game.players.get(actor).unwrap().resources["niter"];
        let gold = sim.game.players.get(actor).unwrap().gold;
        admitted(&sim, actor, unit, true);
        sim.execute(actor, Command::UpgradeUnit { unit }).unwrap();
        assert_eq!(sim.game.players.get(actor).unwrap().gold, gold - quote.gold);
        assert_eq!(sim.game.players.get(actor).unwrap().resources["iron"], iron);
        assert_eq!(
            sim.game.players.get(actor).unwrap().resources["niter"],
            niter - quote.resource.map_or(0, |p| p.amount)
        );
        assert_eq!(c6_sim::tactics::formation(&sim.game, unit), 3);
    }
}

#[test]
fn training_hard_stops_do_not_block_field_chain_and_only_final_quest_completes() {
    let (mut sim, actor, unit) = fixture();
    unlock(&mut sim, actor, &["swordsman", "man_at_arms", "musketman"]);
    let rules = Arc::make_mut(&mut sim.rules);
    for kind in ["warrior", "swordsman", "man_at_arms", "musketman"] {
        rules.units.get_mut(kind).unwrap().obsolete_technology = Some("iron_working".into());
    }
    let states: Vec<_> = sim
        .game
        .systems
        .diplomacy
        .city_states
        .keys()
        .copied()
        .collect();
    sim.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&states[0])
        .unwrap()
        .quests
        .insert(actor, Quest::TrainUnit("man_at_arms".into()));
    sim.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&states[1])
        .unwrap()
        .quests
        .insert(actor, Quest::TrainUnit("musketman".into()));
    let envoys = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .envoys
        .get(&states[1])
        .copied()
        .unwrap_or(0);
    admitted(&sim, actor, unit, true);
    sim.execute(actor, Command::UpgradeUnit { unit }).unwrap();
    assert_eq!(
        sim.game.systems.diplomacy.city_states[&states[0]]
            .quests
            .get(&actor),
        Some(&Quest::TrainUnit("man_at_arms".into()))
    );
    assert!(
        !sim.game.systems.diplomacy.city_states[&states[1]]
            .quests
            .contains_key(&actor)
    );
    assert_eq!(
        sim.game.players.get(actor).unwrap().envoys[&states[1]],
        envoys + 1
    );
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, Command::UpgradeUnit { unit }).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn snapshot_continuation_uses_identical_target_quote_result_and_exemption() {
    let (mut sim, actor, unit) = fixture();
    unlock(&mut sim, actor, &["swordsman", "man_at_arms", "musketman"]);
    sim.game
        .systems
        .civilization
        .units
        .entry(unit)
        .or_default()
        .resource_exempt = true;
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(plan(&sim, actor, unit), plan(&restored, actor, unit));
    assert!(plan(&sim, actor, unit).unwrap().1.resource.is_none());
    admitted(&restored, actor, unit, true);
    sim.execute(actor, Command::UpgradeUnit { unit }).unwrap();
    restored
        .execute(actor, Command::UpgradeUnit { unit })
        .unwrap();
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert!(unit_economy::adapter::upgrade_facts(&sim.game, unit).resource_exempt);
}

#[test]
fn field_upgrade_uses_current_production_prices_at_game_speed() {
    use c6_sim::{model::Production, ordinary_content::PolicyEffect, setup::GameSpeed};
    let (mut sim, actor, unit) = fixture();
    sim.game.systems.environment.speed_percent = GameSpeed::Quick.percent();
    unlock(&mut sim, actor, &["swordsman"]);
    let rules = Arc::make_mut(&mut sim.rules);
    let policy = rules.policies.get_mut("discipline").unwrap();
    policy.requirements = Default::default();
    policy.eligibility = Default::default();
    policy.effects = vec![PolicyEffect::UnitProductionCostPercent(100)];
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert("discipline".into());
    configuration_fixture::repair(&mut sim, actor);
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let cost = |kind: &str| {
        c6_sim::query::production_cost_in_city(
            &sim.rules,
            &sim.game,
            city,
            &Production::Unit(kind.into()),
        )
        .unwrap()
    };
    let expected = (670 + 2 * (cost("swordsman") - cost("warrior"))) / 500 * 500;
    assert_eq!(expected, 14_000);
    sim.game.players.get_mut(actor).unwrap().gold = expected - 1;
    rejects_atomically(&mut sim, actor, unit, "insufficient gold");
    sim.game.players.get_mut(actor).unwrap().gold = expected;
    admitted(&sim, actor, unit, true);
    assert_eq!(plan(&sim, actor, unit).unwrap().1.gold, expected);
    sim.execute(actor, Command::UpgradeUnit { unit }).unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().gold, 0);
}

#[test]
fn minimum_gold_precedes_levy_discount_and_final_rounding() {
    use c6_sim::setup::GameSpeed;
    for (levied, expected) in [(false, 500), (true, 0)] {
        let (mut sim, actor, unit) = fixture();
        sim.game.systems.environment.speed_percent = GameSpeed::Online.percent();
        unlock(&mut sim, actor, &["swordsman"]);
        let rules = Arc::make_mut(&mut sim.rules);
        rules.units.get_mut("swordsman").unwrap().cost = rules.units["warrior"].cost;
        if levied {
            let player = sim.game.players.get_mut(actor).unwrap();
            player.civilization = "hungary".into();
            player.leader = "matthias_corvinus".into();
            let city_state = sim.game.players.ids().find(|id| *id != actor).unwrap();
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
                });
        }
        if expected != 0 {
            sim.game.players.get_mut(actor).unwrap().gold = expected - 1;
            rejects_atomically(&mut sim, actor, unit, "insufficient gold");
        }
        sim.game.players.get_mut(actor).unwrap().gold = expected;
        admitted(&sim, actor, unit, true);
        assert_eq!(plan(&sim, actor, unit).unwrap().1.gold, expected);
        sim.execute(actor, Command::UpgradeUnit { unit }).unwrap();
        assert_eq!(sim.game.players.get(actor).unwrap().gold, 0);
    }
}
