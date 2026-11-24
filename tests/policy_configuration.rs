//! Political configuration timing, pricing, and available commands.
use c6_sim::{
    Command, Simulator,
    action_space::{ActionFamily, PolicyLoadoutOptions, PolicyOption},
    engine::{self, Obligation},
    government::{self, ConfigurationKind as Kind, ConfigurationPricing},
    ids::*,
    model::*,
    ordinary_content,
    rng::Rng,
    rules::{GovernmentDef, PolicyDef, PolicySlot, Requirements, Ruleset},
    setup::{GameConfig, GameSpeed, new_game},
};
use std::{collections::BTreeSet, sync::Arc};
const A: PlayerId = PlayerId(0);
fn rules() -> Ruleset {
    let mut r = Ruleset::stock();
    r.id = "authored-policy-configuration-fixture".into();
    r.policies.clear();
    for (key, slot) in [
        ("m1", PolicySlot::Military),
        ("m2", PolicySlot::Military),
        ("e1", PolicySlot::Economic),
        ("e2", PolicySlot::Economic),
    ] {
        r.policies.insert(
            key.into(),
            PolicyDef {
                slot,
                requirements: Requirements {
                    civic: Some("code_of_laws".into()),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }
    for key in ["gov_a", "gov_b", "gov_c"] {
        r.governments.insert(
            key.into(),
            GovernmentDef {
                military_slots: 1,
                economic_slots: 1,
                ..Default::default()
            },
        );
    }
    r
}
fn fixture(r: Ruleset) -> Simulator {
    fixture_at_speed(r, GameSpeed::Standard)
}
fn fixture_at_speed(r: Ruleset, game_speed: GameSpeed) -> Simulator {
    let game = new_game(
        &r,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            game_speed,
            ..Default::default()
        },
    )
    .unwrap();
    Simulator::new(Arc::new(r), game).unwrap()
}
fn grant(s: &mut Simulator, key: &str, civic: bool) -> bool {
    engine::grant_research(&s.rules, &mut s.game, A, key, civic).unwrap()
}
fn set(s: &mut Simulator, cards: &[&str]) {
    s.execute(
        A,
        Command::SetPolicies {
            policies: cards.iter().map(|k| (*k).into()).collect(),
        },
    )
    .unwrap();
}
fn quote(s: &Simulator, kind: Kind) -> government::ConfigurationQuote {
    government::configuration_quote(&s.rules, &s.game, A, kind).unwrap()
}
fn reject_pure(s: &mut Simulator, command: Command) {
    let before = serde_json::to_vec(&s.game).unwrap();
    assert!(s.validate(A, &command).is_err());
    assert!(s.execute(A, command).is_err());
    assert_eq!(before, serde_json::to_vec(&s.game).unwrap());
}
#[test]
fn civic_opportunity_complete_commit_price_debit_and_rejection_purity() {
    let mut s = fixture(rules());
    assert!(grant(&mut s, "code_of_laws", true));
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    for cards in [vec![], vec!["m1"], vec!["m1", "m1"], vec!["m1", "m2"]] {
        reject_pure(
            &mut s,
            Command::SetPolicies {
                policies: cards.into_iter().map(str::to_owned).collect(),
            },
        );
    }
    s.game.players.get_mut(A).unwrap().gold.set_cents(30_000);
    set(&mut s, &["m1", "e1"]);
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    assert_eq!(quote(&s, Kind::Policies).gold_cost, 10_500);
    reject_pure(
        &mut s,
        Command::SetPolicies {
            policies: vec!["e1".into(), "m1".into()],
        },
    );
    set(&mut s, &["m2", "e1"]);
    assert_eq!(s.game.players.get(A).unwrap().gold.cents(), 19_500);
    s.game.players.get_mut(A).unwrap().gold.set_cents(10_499);
    reject_pure(
        &mut s,
        Command::SetPolicies {
            policies: vec!["m2".into(), "e2".into()],
        },
    );
    assert!(!grant(&mut s, "code_of_laws", true));
    assert!(!s.game.players.get(A).unwrap().free_configuration);
}
#[test]
fn government_quote_ignores_repair_and_accompanying_cards_are_free() {
    let mut s = fixture(rules());
    grant(&mut s, "code_of_laws", true);
    s.game.players.get_mut(A).unwrap().gold.set_cents(50_000);
    s.execute(
        A,
        Command::SetGovernment {
            government: "gov_a".into(),
        },
    )
    .unwrap();
    assert_eq!(s.game.players.get(A).unwrap().gold.cents(), 50_000);
    assert_eq!(quote(&s, Kind::Policies).gold_cost, 0);
    assert_eq!(quote(&s, Kind::Government).gold_cost, 10_500);
    // Government changes remain available through the card-repair blocker but pay their own quote.
    s.execute(
        A,
        Command::SetGovernment {
            government: "gov_b".into(),
        },
    )
    .unwrap();
    assert_eq!(s.game.players.get(A).unwrap().gold.cents(), 39_500);
    set(&mut s, &["m1", "e1"]);
    assert_eq!(s.game.players.get(A).unwrap().gold.cents(), 39_500);
    s.execute(
        A,
        Command::SetGovernment {
            government: "gov_c".into(),
        },
    )
    .unwrap();
    assert_eq!(s.game.players.get(A).unwrap().gold.cents(), 29_000);
    let loadout = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
    assert_eq!(loadout.current, BTreeSet::from(["m1".into()]));
    assert!(loadout.repair_required && !loadout.effects_enabled);
}

#[test]
fn adoption_uses_civic_cost_old_slot_order_and_old_wildcard_placement() {
    use ordinary_content::PolicyEffect;

    let mut r = rules();
    let old = r.governments.get_mut("chiefdom").unwrap();
    old.military_slots = 3;
    old.wildcard_slots = 1;
    r.governments.get_mut("gov_a").unwrap().wildcard_slots = 3;
    r.policies.get_mut("m2").unwrap().requirements.civic = Some("craftsmanship".into());
    let mut m3 = r.policies["m2"].clone();
    m3.effects.push(PolicyEffect::NoSettlers);
    r.policies.insert("m3".into(), m3);
    r.policies.insert("m4".into(), r.policies["m1"].clone());
    let mut s = fixture(r);
    grant(&mut s, "code_of_laws", true);
    grant(&mut s, "craftsmanship", true);
    s.game.players.get_mut(A).unwrap().gold.set_cents(50_000);
    set(&mut s, &["m3", "m1", "m2", "m4", "e1"]);
    assert!(
        ordinary_content::active_policy_effects(&s.rules, &s.game, A)
            .next()
            .is_some()
    );

    s.execute(
        A,
        Command::SetGovernment {
            government: "gov_a".into(),
        },
    )
    .unwrap();
    let snapshot = s.snapshot_json().unwrap();
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(s.snapshot_json().unwrap(), snapshot);
    let loadout = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
    assert_eq!(
        loadout.current,
        BTreeSet::from(["m3".into(), "e1".into(), "m4".into()])
    );
    assert!(ordinary_content::policy_has_active_bit(&s.game, A, "m3"));
    assert!(!ordinary_content::policy_has_active_bit(&s.game, A, "m2"));
    assert!(
        ordinary_content::active_policy_effects(&s.rules, &s.game, A)
            .next()
            .is_none()
    );
    assert!(!ordinary_content::no_settlers_for_player(
        &s.rules,
        s.game.players.get(A).unwrap(),
    ));
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );

    set(&mut s, &["m3", "e1", "m4", "m2", "m1"]);
    assert!(
        ordinary_content::active_policy_effects(&s.rules, &s.game, A)
            .any(|effect| effect == &PolicyEffect::NoSettlers)
    );
    assert!(ordinary_content::no_settlers_for_player(
        &s.rules,
        s.game.players.get(A).unwrap(),
    ));
    assert!(
        !s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
}

#[test]
fn adoption_visits_base_slots_before_a_leader_slot_grant() {
    let mut s = fixture(rules());
    grant(&mut s, "code_of_laws", true);
    let player = s.game.players.get_mut(A).unwrap();
    player.civilization = "germany".into();
    player.leader = "frederick_barbarossa".into();
    player.gold.set_cents(50_000);
    set(&mut s, &["m1", "m2", "e1"]);
    s.execute(
        A,
        Command::SetGovernment {
            government: "gov_a".into(),
        },
    )
    .unwrap();
    let loadout = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
    assert_eq!(loadout.slots, [2, 1, 0, 0]);
    assert_eq!(loadout.current, BTreeSet::from(["m1".into(), "e1".into()]));
    assert!(!ordinary_content::policy_has_active_bit(&s.game, A, "m2"));
}

#[test]
fn rejected_carry_leaves_a_hole_and_keeps_the_active_bit_after_confirmation() {
    let mut r = rules();
    r.governments.get_mut("chiefdom").unwrap().military_slots = 2;
    r.governments.get_mut("gov_a").unwrap().military_slots = 2;
    r.policies.get_mut("m1").unwrap().eligibility.government = Some("chiefdom".into());
    let mut s = fixture(r);
    grant(&mut s, "code_of_laws", true);
    s.game.players.get_mut(A).unwrap().gold.set_cents(50_000);
    set(&mut s, &["m1", "m2", "e1"]);
    s.execute(
        A,
        Command::SetGovernment {
            government: "gov_a".into(),
        },
    )
    .unwrap();
    let policies = &s.game.players.get(A).unwrap().policies;
    assert!(!policies.contains("m1"));
    assert_eq!(
        serde_json::to_value(policies).unwrap()["slots"][0],
        serde_json::json!([null, "m2"])
    );
    assert!(ordinary_content::policy_has_active_bit(&s.game, A, "m1"));
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, "m1"),
        Err("policy already active".into())
    );

    let options = s
        .player_view()
        .unwrap()
        .policy_loadout_options()
        .unwrap()
        .unwrap();
    assert_eq!(options.first_change(), Some(vec!["e1".into(), "m2".into()]));
    set(&mut s, &["m2", "e1"]);
    assert!(ordinary_content::policy_has_active_bit(&s.game, A, "m1"));
    assert!(!s.game.players.get(A).unwrap().policies.contains("m1"));
    assert!(ordinary_content::policy_effects_enabled(
        &s.rules, &s.game, A
    ));
}

#[test]
fn return_adoption_buffers_legacy_assignments_through_anarchy() {
    let mut s = fixture(rules());
    grant(&mut s, "code_of_laws", true);
    s.game.players.get_mut(A).unwrap().gold.set_cents(50_000);
    for key in ["gov_a", "gov_b", "gov_a"] {
        s.execute(
            A,
            Command::SetGovernment {
                government: key.into(),
            },
        )
        .unwrap();
        if !s.game.players.get(A).unwrap().in_anarchy() {
            // Authored arrays and older snapshots carry without physical slot metadata.
            s.game.players.get_mut(A).unwrap().policies = ["m2".into(), "e1".into()].into();
        }
    }
    assert!(s.game.players.get(A).unwrap().policies.is_empty());
    assert!(!ordinary_content::policy_has_active_bit(&s.game, A, "m2"));
    let snapshot = s.snapshot_json().unwrap();
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    for _ in 0..6 {
        let actor = s.game.active_player;
        ready_end(&mut s, actor);
        s.execute(actor, Command::EndTurn).unwrap();
    }
    assert!(!s.game.players.get(A).unwrap().in_anarchy());
    assert!(s.game.players.get(A).unwrap().policies.contains("m2"));
    assert!(!ordinary_content::policy_effects_enabled(
        &s.rules, &s.game, A
    ));
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
}
#[test]
fn government_unlock_stays_free_after_confirming_policies_in_chiefdom() {
    let mut r = rules();
    let mut land_surveyors = Ruleset::stock().policies["land_surveyors"].clone();
    land_surveyors.eligibility.obsolete_by.clear();
    r.policies.insert("land_surveyors".into(), land_surveyors);
    let mut s = fixture(r);
    grant(&mut s, "code_of_laws", true);
    set(&mut s, &["m1", "e1"]);
    let old_snapshot = s.snapshot_json().unwrap();
    assert!(!old_snapshot.contains("free_government_destinations"));
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &old_snapshot).unwrap();
    assert_eq!(old_snapshot, s.snapshot_json().unwrap());
    grant(&mut s, "early_empire", true);
    grant(&mut s, "political_philosophy", true);
    set(&mut s, &["m1", "land_surveyors"]);
    s.game.players.get_mut(A).unwrap().gold.set_cents(1234);

    let change = Command::SetGovernment {
        government: "classical_republic".into(),
    };
    let older = Command::SetGovernment {
        government: "gov_a".into(),
    };
    let snapshot = s.snapshot_json().unwrap();
    assert!(snapshot.contains("free_government_destinations"));
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(snapshot, s.snapshot_json().unwrap());
    assert_eq!(quote(&s, Kind::Government).gold_cost, 11_500);
    let paid_policy_fee = quote(&s, Kind::Policies).gold_cost;
    assert!(paid_policy_fee > 1234);
    let view = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
    assert_eq!(view.government_quote, Some(quote(&s, Kind::Government)));
    assert_eq!(
        view.free_government_destinations,
        BTreeSet::from([
            "autocracy".into(),
            "classical_republic".into(),
            "oligarchy".into(),
        ]),
    );
    let waived =
        government::government_configuration_quote(&s.rules, &s.game, A, "classical_republic")
            .unwrap();
    assert!(waived.free_opportunity && waived.affordable);
    assert_eq!(waived.gold_cost, 0);
    let actions = s.player_view().unwrap().action_space().unwrap();
    assert!(actions.contains(&change));
    assert!(!actions.contains(&older));
    reject_pure(&mut s, older);
    s.execute(A, change).unwrap();
    assert_eq!(quote(&s, Kind::Policies).gold_cost, 0);
    assert_eq!(quote(&s, Kind::Government).gold_cost, 11_500);
    assert!(
        ordinary_content::policy_loadout(&s.rules, &s.game, A)
            .unwrap()
            .free_government_destinations
            .is_empty()
    );
    // The stock American civilization converts its diplomatic slot to a second wildcard.
    set(&mut s, &["e1", "e2", "m1", "m2"]);
    assert_eq!(s.game.players.get(A).unwrap().gold.cents(), 1234);
    assert_eq!(quote(&s, Kind::Policies).gold_cost, paid_policy_fee);
    assert!(!grant(&mut s, "political_philosophy", true));
    assert_eq!(
        government::government_configuration_quote(&s.rules, &s.game, A, "autocracy")
            .unwrap()
            .gold_cost,
        11_500
    );
}
#[test]
fn provisional_curve_speed_rounding_zero_and_overflow() {
    let p = ConfigurationPricing::default();
    for (speed, expected) in [
        (0, 11_500),
        (50, 5750),
        (67, 7705),
        (100, 11_500),
        (150, 17_250),
        (300, 34_500),
    ] {
        assert_eq!(
            government::paid_configuration_cost(&p, 3, speed).unwrap(),
            expected
        );
    }
    assert_eq!(
        government::paid_configuration_cost(
            &ConfigurationPricing {
                base_gold: 1,
                per_completed_civic_gold: 0
            },
            0,
            67
        )
        .unwrap(),
        1
    );
    assert_eq!(
        government::paid_configuration_cost(
            &ConfigurationPricing {
                base_gold: 0,
                per_completed_civic_gold: 0
            },
            usize::MAX,
            u32::MAX
        )
        .unwrap(),
        0
    );
    assert!(
        government::paid_configuration_cost(
            &ConfigurationPricing {
                base_gold: -1,
                per_completed_civic_gold: 0
            },
            0,
            100
        )
        .is_err()
    );
    assert!(government::paid_configuration_cost(&p, usize::MAX, u32::MAX).is_err());
    let mut r = rules();
    r.political_configuration_pricing.base_gold = -1;
    let game = new_game(&r, GameConfig::default()).unwrap();
    assert!(Simulator::new(Arc::new(r), game).is_err());
}

#[test]
fn paid_policy_unlock_scales_each_amount_before_decay_and_rounding() {
    use government::paid_policy_unlock_cost;

    for (speed, maximum, after_two_turns, minimum) in [
        (50, 5_000, 4_000, 1_000),
        (67, 7_500, 5_500, 1_500),
        (100, 10_000, 8_000, 2_000),
        (150, 15_000, 12_000, 3_000),
        (300, 30_000, 24_000, 6_000),
    ] {
        assert_eq!(paid_policy_unlock_cost(speed, 0, 0).unwrap(), maximum);
        assert_eq!(
            paid_policy_unlock_cost(speed, 0, 2).unwrap(),
            after_two_turns
        );
        assert_eq!(
            paid_policy_unlock_cost(speed, 0, u32::MAX).unwrap(),
            minimum
        );
    }
    assert_eq!(paid_policy_unlock_cost(100, 20, 3).unwrap(), 19_500);
    assert_eq!(paid_policy_unlock_cost(100, 20, 20).unwrap(), 5_500);
    // Quick at 1% scales to 81/10/16 Gold. Deferring the individual floors
    // gives a different result after two decay turns.
    assert_eq!(paid_policy_unlock_cost(67, 1, 2).unwrap(), 6_000);
    assert_eq!(paid_policy_unlock_cost(67, 1, 20).unwrap(), 1_500);
    assert_eq!(paid_policy_unlock_cost(0, 20, 3).unwrap(), 19_500);
    assert!(paid_policy_unlock_cost(125, 0, 0).is_err());
}

#[test]
fn paid_policy_unlock_reads_distinct_saved_game_speeds() {
    for (speed, expected) in [
        (GameSpeed::Online, 5_000),
        (GameSpeed::Quick, 8_000),
        (GameSpeed::Standard, 10_500),
        (GameSpeed::Epic, 16_000),
        (GameSpeed::Marathon, 32_500),
    ] {
        let mut s = fixture_at_speed(rules(), speed);
        grant(&mut s, "code_of_laws", true);
        assert_eq!(quote(&s, Kind::Policies).gold_cost, 0);
        set(&mut s, &["m1", "e1"]);
        assert_eq!(quote(&s, Kind::Policies).gold_cost, expected);
        assert_eq!(
            quote(&s, Kind::Government).gold_cost,
            (10_500_u32 * speed.percent()).div_ceil(100) as i32
        );
    }
}

#[test]
fn paid_policy_unlock_quote_debit_and_decay_use_confirmed_loadouts_across_snapshots() {
    let mut s = fixture(rules());
    grant(&mut s, "code_of_laws", true);
    let turn = s.game.turn;
    set(&mut s, &["m1", "e1"]);
    assert_eq!(
        s.game.players.get(A).unwrap().last_policy_change_turn,
        Some(turn)
    );
    let civic_progress = (100 / s.rules.civics.len()) as i32;
    let civic_fee = (100 + 9 * civic_progress) / 5 * 500;
    assert_eq!(quote(&s, Kind::Policies).gold_cost, civic_fee);

    for player in [A, PlayerId(1)] {
        ready_end(&mut s, player);
        s.execute(player, Command::EndTurn).unwrap();
    }
    assert_eq!(s.game.turn, turn + 1);
    assert_eq!(quote(&s, Kind::Policies).gold_cost, civic_fee);
    for technology in [
        "mining",
        "animal_husbandry",
        "sailing",
        "astrology",
        "irrigation",
    ] {
        grant(&mut s, technology, false);
    }
    let tech_progress = (500 / s.rules.technologies.len()) as i32;
    assert!(tech_progress > civic_progress);
    let maximum = 100 + 9 * tech_progress;
    let max_fee = maximum / 5 * 500;
    assert_eq!(quote(&s, Kind::Policies).gold_cost, max_fee);

    s.execute(A, Command::EndTurn).unwrap();
    s.execute(PlayerId(1), Command::EndTurn).unwrap();
    assert_eq!(s.game.turn, turn + 2);
    let discounted_fee = (maximum - maximum / 10) / 5 * 500;
    let cmd = Command::SetPolicies {
        policies: vec!["m2".into(), "e1".into()],
    };
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .gold
        .set_cents(discounted_fee - 1);
    reject_pure(&mut s, cmd.clone());
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .gold
        .set_cents(discounted_fee);
    let snapshot = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    let view = restored.player_view().unwrap();
    let observed = view.policy_loadout_options().unwrap().unwrap().quote;
    assert_eq!(observed, quote(&restored, Kind::Policies));
    assert_eq!(observed.gold_cost, discounted_fee);
    assert!(observed.affordable);
    assert!(view.allows(&cmd).unwrap());
    restored.execute(A, cmd).unwrap();
    assert_eq!(restored.game.players.get(A).unwrap().gold.cents(), 0);
    assert_eq!(
        restored
            .game
            .players
            .get(A)
            .unwrap()
            .last_policy_change_turn,
        Some(turn + 2)
    );
    assert_eq!(quote(&restored, Kind::Policies).gold_cost, max_fee);

    let mut old: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let player = old["game"]["players"]["slots"][0].as_object_mut().unwrap();
    player.insert(
        "last_policy_change_turn".into(),
        serde_json::json!(turn + 3),
    );
    assert!(Simulator::from_snapshot_json(s.rules.clone(), &old.to_string()).is_err());
    let player = old["game"]["players"]["slots"][0].as_object_mut().unwrap();
    player.remove("last_policy_change_turn");
    let old = Simulator::from_snapshot_json(s.rules.clone(), &old.to_string()).unwrap();
    assert_eq!(quote(&old, Kind::Policies).gold_cost, max_fee);
}

#[test]
fn repeatable_grants_reopen_but_count_one_identity_and_technology_does_not() {
    let mut s = fixture(rules());
    grant(&mut s, "code_of_laws", true);
    set(&mut s, &["m1", "e1"]);
    grant(&mut s, "pottery", false);
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    grant(&mut s, "future_civic", true);
    set(&mut s, &["m2", "e1"]);
    let paid_policy_fee = quote(&s, Kind::Policies).gold_cost;
    assert!(paid_policy_fee > 0);
    grant(&mut s, "future_civic", true);
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert_eq!(s.game.players.get(A).unwrap().civics.len(), 2);
    set(&mut s, &["m1", "e2"]);
    assert_eq!(quote(&s, Kind::Policies).gold_cost, paid_policy_fee);
}
#[test]
fn ineligible_cards_are_retained_pending_external_repair_and_snapshot_roundtrip() {
    let mut r = rules();
    r.policies.get_mut("m1").unwrap().eligibility.max_era = Era::Ancient;
    r.policies.get_mut("m1").unwrap().effects = vec![ordinary_content::PolicyEffect::NoSettlers];
    let mut s = fixture(r);
    grant(&mut s, "code_of_laws", true);
    set(&mut s, &["m1", "e1"]);
    assert!(ordinary_content::no_settlers(&s.rules, &s.game, A));
    s.game.world.era = Era::Classical;
    assert!(!ordinary_content::no_settlers(&s.rules, &s.game, A));
    assert!(s.game.players.get(A).unwrap().policies.contains("m1"));
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert_eq!(quote(&s, Kind::Policies).gold_cost, 0);
    assert_eq!(quote(&s, Kind::Government).gold_cost, 10_500);
    reject_pure(&mut s, Command::EndTurn);
    let snapshot = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(snapshot, restored.snapshot_json().unwrap());
    set(&mut restored, &["m2", "e1"]);
    assert!(
        !restored
            .player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    // Required state is also checked directly without assuming Store's wire representation.
    let mut player = serde_json::to_value(s.game.players.get(A).unwrap()).unwrap();
    player.as_object_mut().unwrap().remove("free_configuration");
    assert!(serde_json::from_value::<Player>(player).is_err());
}
#[test]
fn configuration_quotes_complete_families_and_zero_catalog_do_not_deadlock() {
    let mut s = fixture(rules());
    grant(&mut s, "code_of_laws", true);
    let before = serde_json::to_vec(&s.game).unwrap();
    let view = s.player_view().unwrap();
    let policies = view.policy_loadout_options().unwrap().unwrap();
    assert_eq!(policies.maximum_cards, 2);
    assert_eq!(policies.quote, quote(&s, Kind::Policies));
    assert_eq!(
        view.government_option("gov_a"),
        Some(quote(&s, Kind::Government)),
    );
    let space = view.action_space().unwrap();
    assert_eq!(before, serde_json::to_vec(&s.game).unwrap());
    assert!(space.contains(&Command::SetPolicies {
        policies: vec!["m1".into(), "e1".into()]
    }));
    assert!(!space.contains(&Command::SetPolicies { policies: vec![] }));
    let mut rng = Rng::new(17);
    for family in &space.families {
        if let ActionFamily::PolicyLoadout(options) = &family.choices {
            for _ in 0..100 {
                let target = options.sample(&mut rng).unwrap();
                assert_eq!(target.len(), 2);
                assert!(
                    s.validate(A, &Command::SetPolicies { policies: target })
                        .is_ok()
                );
            }
        }
    }
    let mut r = rules();
    r.policies.clear();
    let empty = fixture(r);
    assert!(
        !empty
            .player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert_eq!(
        ordinary_content::policy_loadout(&empty.rules, &empty.game, A)
            .unwrap()
            .maximum_cards,
        0
    );
}
#[test]
fn maximum_matching_and_fallback_find_only_complete_changes() {
    for (slots, expected_rank) in [
        ([2, 0, 0, 0], 2),
        ([1, 1, 0, 1], 3),
        ([0, 0, 0, 3], 3),
        ([8, 8, 8, 8], 4),
        ([0; 4], 0),
    ] {
        let cards = vec![
            PolicyOption {
                key: "m1".into(),
                slot: PolicySlot::Military,
            },
            PolicyOption {
                key: "m2".into(),
                slot: PolicySlot::Military,
            },
            PolicyOption {
                key: "e1".into(),
                slot: PolicySlot::Economic,
            },
            PolicyOption {
                key: "w1".into(),
                slot: PolicySlot::Wildcard,
            },
        ];
        let maximum = ordinary_content::maximum_policy_cards(slots, cards.iter().map(|c| c.slot));
        assert_eq!(maximum, expected_rank);
        let mut options = PolicyLoadoutOptions {
            slots,
            cards,
            maximum_cards: maximum,
            current: BTreeSet::new(),
            quote: government::ConfigurationQuote {
                gold_cost: 0,
                affordable: true,
                free_opportunity: false,
                repair_required: false,
            },
        };
        let mut targets = Vec::new();
        for mask in 0..16 {
            let target: Vec<_> = options
                .cards
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, c)| c.key.clone())
                .collect();
            if options.contains(&target) {
                targets.push(target);
            }
        }
        assert_eq!(options.first_change().is_some(), !targets.is_empty());
        for current in targets.clone() {
            options.current = current.into_iter().collect();
            let alternative = targets
                .iter()
                .any(|t| t.iter().cloned().collect::<BTreeSet<_>>() != options.current);
            assert_eq!(options.first_change().is_some(), alternative);
            if let Some(target) = options.sample(&mut Rng::new(9)) {
                assert!(options.contains(&target));
            }
        }
    }
}

fn ready_end(s: &mut Simulator, actor: PlayerId) {
    // Trusted fixture setup selects unfinished tracks; tested transitions still use EndTurn.
    let p = s.game.players.get_mut(actor).unwrap();
    p.research.selected = Some("pottery".into());
    p.civic_research.selected = Some(
        if p.civics.contains("code_of_laws") {
            "craftsmanship"
        } else {
            "code_of_laws"
        }
        .into(),
    );
    for city in p.cities.clone() {
        c6_sim::production::select(
            &s.rules,
            &mut s.game,
            city,
            Production::Unit("scout".into()),
        )
        .unwrap();
    }
}

#[test]
fn advertised_configuration_follows_authoritative_obligation_priorities() {
    use c6_sim::{
        research::ResearchKind,
        systems::{CaptureDisposition, PendingCapture, SystemCommand},
    };

    let mut s = fixture(rules());
    let (city, _) = found_city(&mut s);
    grant(&mut s, "code_of_laws", true);
    let rival = PlayerId(1);
    s.game.systems.pending_captures.insert(
        city,
        PendingCapture {
            captor: A,
            previous_owner: rival,
        },
    );

    let capture = Command::System(SystemCommand::ResolveCapturedCity {
        city,
        disposition: CaptureDisposition::Keep,
    });
    let government = Command::SetGovernment {
        government: "gov_a".into(),
    };
    let research = Command::ChooseResearch {
        technology: "pottery".into(),
    };
    let civic = Command::ChooseCivic {
        civic: "craftsmanship".into(),
    };
    let destination = Command::ChooseResearchDestination {
        kind: ResearchKind::Technology,
        destination: "pottery".into(),
    };
    let rejection = |sim: &mut Simulator, command: &Command, message: &str| {
        let error = engine::Error::Invalid(message.into());
        assert_eq!(sim.validate(A, command), Err(error.clone()));
        assert_eq!(sim.execute(A, command.clone()).unwrap_err(), error);
    };

    let view = s.player_view().unwrap();
    let commands = view.action_space().unwrap().representative_commands();
    assert_eq!(commands, std::slice::from_ref(&capture));
    rejection(
        &mut s,
        &government,
        "resolve captured city disposition before other actions",
    );
    s.execute(A, capture).unwrap();

    let view = s.player_view().unwrap();
    let commands = view.action_space().unwrap().representative_commands();
    assert!(commands.contains(&government));
    assert!(commands.iter().all(|command| matches!(
        command,
        Command::SetGovernment { .. } | Command::SetPolicies { .. }
    )));
    rejection(
        &mut s,
        &research,
        "resolve policy loadout before other actions",
    );
    rejection(
        &mut s,
        &civic,
        "resolve policy loadout before other actions",
    );
    set(&mut s, &["m1", "e1"]);

    let view = s.player_view().unwrap();
    assert!(view.allows(&research).unwrap());
    assert!(view.allows(&destination).unwrap());
    assert!(!view.can_end_turn());
    rejection(&mut s, &Command::EndTurn, "mandatory decisions remain");

    ready_end(&mut s, A);
    assert!(s.player_view().unwrap().can_end_turn());
    assert!(s.validate(A, &Command::EndTurn).is_ok());
}

#[test]
fn end_turn_expires_old_opportunity_and_incoming_completion_opens_new_one() {
    let mut r = rules();
    r.governments.get_mut("gov_a").unwrap().requirements.civic = Some("foreign_trade".into());
    r.governments.get_mut("gov_b").unwrap().requirements.civic = Some("craftsmanship".into());
    let mut s = fixture(r);
    let found = s
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    s.execute(A, found).unwrap();
    grant(&mut s, "code_of_laws", true);
    set(&mut s, &["m1", "e1"]);
    grant(&mut s, "foreign_trade", true);
    ready_end(&mut s, A);
    ready_end(&mut s, PlayerId(1));
    // One full own activation without a new trigger expires the old bit.
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert!(
        s.game
            .players
            .get(A)
            .unwrap()
            .free_government_destinations
            .contains("gov_a")
    );
    s.execute(A, Command::EndTurn).unwrap();
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    assert!(
        s.game
            .players
            .get(A)
            .unwrap()
            .free_government_destinations
            .is_empty()
    );
    let other = s.game.active_player;
    s.execute(other, Command::EndTurn).unwrap();
    assert_eq!(s.game.active_player, A);
    // A nearly funded civic completes when its owner next receives Culture.
    let cost = c6_sim::research::full_cost(
        &s.rules,
        &s.game,
        c6_sim::research::ResearchKind::Civic,
        "craftsmanship",
    )
    .unwrap();
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .civic_research
        .investments
        .insert("craftsmanship".into(), cost - 1);
    s.execute(A, Command::EndTurn).unwrap();
    assert!(
        !s.game
            .players
            .get(A)
            .unwrap()
            .civics
            .contains("craftsmanship")
    );
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    let other = s.game.active_player;
    s.execute(other, Command::EndTurn).unwrap();
    assert_eq!(s.game.active_player, A);
    assert!(
        s.game
            .players
            .get(A)
            .unwrap()
            .civics
            .contains("craftsmanship")
    );
    assert!(s.game.players.get(A).unwrap().free_configuration);
    set(&mut s, &["m2", "e1"]);
    for (destination, price) in [("gov_a", 11_500), ("gov_b", 0)] {
        assert_eq!(
            government::government_configuration_quote(&s.rules, &s.game, A, destination)
                .unwrap()
                .gold_cost,
            price
        );
    }
}
#[test]
fn instant_selected_civic_publishes_free_opportunity_without_advancing_activation() {
    let mut s = fixture(rules());
    s.game.players.get_mut(A).unwrap().civic_research.overflow = 100_000.into();
    let rng = serde_json::to_vec(&s.game.rng).unwrap();
    s.execute(
        A,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
    assert_eq!(s.game.active_player, A);
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert_eq!(rng, serde_json::to_vec(&s.game.rng).unwrap());
    set(&mut s, &["m1", "e1"]);
    assert!(!s.game.players.get(A).unwrap().free_configuration);
}
#[test]
fn world_era_opportunity_and_dark_age_departure_use_world_context() {
    let mut r = rules();
    r.policies.get_mut("m1").unwrap().eligibility.dark_age = true;
    let mut s = fixture(r);
    grant(&mut s, "code_of_laws", true);
    s.game.systems.environment.eras.get_mut(&A).unwrap().age = c6_sim::environment::Age::Dark;
    set(&mut s, &["m1", "e1"]);
    // Player era alone does not open a configuration opportunity.
    grant(&mut s, "rocketry", false);
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    s.game.turn = 100;
    s.game.players.get_mut(A).unwrap().era_score = 100;
    c6_sim::environment::on_round(&s.rules, &mut s.game);
    assert_eq!(s.game.world.era, Era::Classical);
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert!(s.game.players.get(A).unwrap().policies.contains("m1"));
}
#[test]
fn insufficient_catalog_is_complete_and_new_eligibility_requires_external_fill() {
    let mut r = rules();
    r.policies.retain(|key, _| key == "m1");
    let mut s = fixture(r);
    grant(&mut s, "code_of_laws", true);
    set(&mut s, &["m1"]);
    assert!(
        !s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert_eq!(
        ordinary_content::policy_loadout(&s.rules, &s.game, A)
            .unwrap()
            .maximum_cards,
        1
    );
    let mut r = rules();
    r.policies.get_mut("e1").unwrap().requirements.civic = Some("craftsmanship".into());
    r.policies.get_mut("e2").unwrap().requirements.civic = Some("craftsmanship".into());
    let mut s = fixture(r);
    grant(&mut s, "code_of_laws", true);
    set(&mut s, &["m1"]);
    grant(&mut s, "craftsmanship", true);
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert_eq!(quote(&s, Kind::Policies).gold_cost, 0);
    set(&mut s, &["m1", "e1"]);
}

fn found_city(s: &mut Simulator) -> (CityId, Vec<PlotId>) {
    found_city_as(s, A)
}

fn found_city_as(s: &mut Simulator, actor: PlayerId) -> (CityId, Vec<PlotId>) {
    let command = s
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    s.execute(actor, command).unwrap();
    let city = s.game.players.get(actor).unwrap().cities[0];
    let center = s.game.cities.get(city).unwrap().plot;
    let plots = s.game.board.neighbors(center);
    s.game.cities.get_mut(city).unwrap().population = 10;
    for plot in &plots {
        s.game.cities.get_mut(city).unwrap().territory.insert(*plot);
        let tile = s.game.board.get_mut(*plot).unwrap();
        tile.owner = Some(actor);
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.hills = false;
        tile.resource = None;
        tile.improvement = None;
    }
    (city, plots)
}
fn complete_physical(s: &mut Simulator, city: CityId, item: Production) {
    c6_sim::production::select(&s.rules, &mut s.game, city, item.clone()).unwrap();
    let cost = c6_sim::query::production_cost_in_city(&s.rules, &s.game, city, &item).unwrap();
    c6_sim::production::add(&s.rules, &mut s.game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut vec![]
    ));
    if s.player_view()
        .unwrap()
        .obligations()
        .contains(&Obligation::PolicyLoadout)
    {
        return;
    }
    // A harmless checked command drains the actual queued completion callbacks.
    let old = s.game.cities.get(city).unwrap().focus;
    let focus = if old == CitizenFocus::Food {
        CitizenFocus::Production
    } else {
        CitizenFocus::Food
    };
    s.execute(A, Command::SetCitizenFocus { city, focus })
        .unwrap();
}
#[test]
fn physical_plaza_building_opens_opportunity_but_district_and_repair_do_not() {
    let mut r = rules();
    r.governments.get_mut("gov_a").unwrap().tier = 1;
    let mut s = fixture(r);
    let (city, plots) = found_city(&mut s);
    grant(&mut s, "code_of_laws", true);
    grant(&mut s, "state_workforce", true);
    s.execute(
        A,
        Command::SetGovernment {
            government: "gov_a".into(),
        },
    )
    .unwrap();
    set(&mut s, &["m1", "e1"]);
    complete_physical(
        &mut s,
        city,
        Production::District {
            kind: "government_plaza".into(),
            plot: plots[0],
            layout: Default::default(),
        },
    );
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    complete_physical(&mut s, city, Production::Building("ancestral_hall".into()));
    assert!(s.game.players.get(A).unwrap().free_configuration);
    set(&mut s, &["m2", "e1"]);
    let district = s.game.board.get(plots[0]).unwrap().district.unwrap();
    s.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("ancestral_hall", true);
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    complete_physical(
        &mut s,
        city,
        Production::Repair(c6_sim::tactics::RepairTarget::Building {
            district,
            building: "ancestral_hall".into(),
        }),
    );
    assert!(!s.game.players.get(A).unwrap().free_configuration);
}
#[test]
fn physical_wonder_slot_gain_and_transfer_suspend_overcapacity_until_repair() {
    let mut r = rules();
    r.policies.get_mut("m1").unwrap().effects = vec![ordinary_content::PolicyEffect::NoSettlers];
    // A bounded fixture wonder uses the stock slot capability and ordinary physical lifecycle.
    let mut wonder = r.wonders["forbidden_city"].clone();
    wonder.requirements = Default::default();
    r.wonders.insert("configuration_wonder".into(), wonder);
    let mut s = fixture(r);
    let (city, plots) = found_city(&mut s);
    grant(&mut s, "code_of_laws", true);
    set(&mut s, &["m1", "e1"]);
    complete_physical(
        &mut s,
        city,
        Production::Wonder {
            kind: "configuration_wonder".into(),
            plot: plots[0],
            layout: Default::default(),
        },
    );
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert_eq!(
        ordinary_content::policy_slots(&s.rules, &s.game, A).unwrap(),
        [1, 1, 0, 1]
    );
    set(&mut s, &["m1", "e1", "e2"]);
    assert!(ordinary_content::no_settlers(&s.rules, &s.game, A));
    s.game
        .systems
        .congress
        .active
        .push(c6_sim::congress::Enactment {
            resolution: c6_sim::congress::Resolution::PolicyTreaty,
            side: c6_sim::congress::Side::A,
            target: c6_sim::congress::Target::Policy("m1".into()),
            expires: 1000,
        });
    assert_eq!(c6_sim::congress::policy_favor(&s.rules, &s.game, A), 1);
    // Existing city ownership transition transfers the installed wonder's slot source.
    engine::transfer_city(&s.rules, &mut s.game, city, PlayerId(1)).unwrap();
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert!(s.game.players.get(PlayerId(1)).unwrap().free_configuration);
    assert_eq!(s.game.players.get(A).unwrap().policies.len(), 3);
    assert_eq!(c6_sim::congress::policy_favor(&s.rules, &s.game, A), 0);
    assert!(!ordinary_content::no_settlers(&s.rules, &s.game, A));
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert!(!ordinary_content::policy_effects_enabled(
        &s.rules, &s.game, A
    ));
    let snapshot = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    set(&mut restored, &["m1", "e1"]);
    assert_eq!(
        c6_sim::congress::policy_favor(&restored.rules, &restored.game, A),
        1
    );
    assert!(ordinary_content::no_settlers(
        &restored.rules,
        &restored.game,
        A
    ));
}

fn slot_wonder_rules() -> Ruleset {
    let mut r = rules();
    for (key, slot) in [("d1", PolicySlot::Diplomatic), ("w1", PolicySlot::Wildcard)] {
        r.policies.insert(
            key.into(),
            PolicyDef {
                slot,
                ..r.policies["m1"].clone()
            },
        );
    }
    r.governments
        .insert("gov_a".into(), GovernmentDef::default());
    for key in ["alhambra", "big_ben", "forbidden_city", "potala_palace"] {
        let wonder = r.wonders.get_mut(key).unwrap();
        wonder.requirements = Default::default();
        wonder.placement.clear();
    }
    r
}

fn complete_slot_wonder(s: &mut Simulator, city: CityId, plot: PlotId, kind: &str) {
    complete_physical(
        s,
        city,
        Production::Wonder {
            kind: kind.into(),
            plot,
            layout: Default::default(),
        },
    );
}

#[test]
fn repeated_wildcard_detach_removes_the_first_record_and_survives_replay() {
    use PolicySlot::{Military, Wildcard};

    let mut s = fixture(slot_wonder_rules());
    s.game.world.victory_conditions = VictoryConditions::from_enabled([VictoryKind::Score]);
    let b = PlayerId(1);
    let player = s.game.players.get_mut(A).unwrap();
    player.civilization = "greece".into();
    player.leader = "pericles".into();

    let (home, home_plots) = found_city(&mut s);
    ready_end(&mut s, A);
    s.execute(A, Command::EndTurn).unwrap();
    let (away, away_plots) = found_city_as(&mut s, b);
    ready_end(&mut s, b);
    s.execute(b, Command::EndTurn).unwrap();
    engine::transfer_city(&s.rules, &mut s.game, away, A).unwrap();

    complete_slot_wonder(&mut s, home, home_plots[0], "alhambra");
    complete_slot_wonder(&mut s, away, away_plots[0], "forbidden_city");
    assert_eq!(
        s.game.players.get(A).unwrap().policy_slot_grants.as_deref(),
        Some([Wildcard, Military, Wildcard].as_slice())
    );
    let snapshot = s.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    let mut legacy_game = replay.game.clone();
    legacy_game.players.get_mut(A).unwrap().policy_slot_grants = None;
    let mut legacy_mutation = Simulator::new(s.rules.clone(), legacy_game).unwrap();

    for sim in [&mut s, &mut replay, &mut legacy_mutation] {
        for (recipient, expected) in [
            (b, [Military, Wildcard].as_slice()),
            (A, [Military, Wildcard, Wildcard].as_slice()),
            (b, [Military, Wildcard].as_slice()),
        ] {
            engine::transfer_city(&sim.rules, &mut sim.game, away, recipient).unwrap();
            assert_eq!(
                sim.game
                    .players
                    .get(A)
                    .unwrap()
                    .policy_slot_grants
                    .as_deref(),
                Some(expected)
            );
        }
        grant(sim, "code_of_laws", true);
        set(sim, &["m1", "m2", "e1", "w1"]);
        sim.game.players.get_mut(A).unwrap().gold.set_cents(50_000);
    }
    let snapshot = s.snapshot_json().unwrap();
    assert_eq!(replay.snapshot_json().unwrap(), snapshot);
    assert_eq!(legacy_mutation.snapshot_json().unwrap(), snapshot);

    let mut authored: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    authored["game"]["players"]["slots"][0]["policy_slot_grants"] = serde_json::json!(["Military"]);
    let invalid = Simulator::from_snapshot_json(s.rules.clone(), &authored.to_string())
        .err()
        .unwrap();
    assert!(
        invalid
            .to_string()
            .contains("policy slot grants do not match active effects")
    );
    authored["game"]["players"]["slots"][0]
        .as_object_mut()
        .unwrap()
        .remove("policy_slot_grants");
    let mut legacy = Simulator::from_snapshot_json(s.rules.clone(), &authored.to_string()).unwrap();

    for (sim, expected) in [(&mut s, "m1"), (&mut replay, "m1"), (&mut legacy, "w1")] {
        sim.execute(
            A,
            Command::SetGovernment {
                government: "gov_a".into(),
            },
        )
        .unwrap();
        let loadout = ordinary_content::policy_loadout(&sim.rules, &sim.game, A).unwrap();
        assert_eq!(loadout.slots, [1, 0, 0, 1]);
        assert_eq!(loadout.current, BTreeSet::from([expected.into()]));
    }
    assert_eq!(s.snapshot_json().unwrap(), replay.snapshot_json().unwrap());
}

#[test]
fn multi_wonder_transfer_uses_buildings_registration_order_for_policy_carry() {
    use PolicySlot::{Diplomatic, Economic, Military, Wildcard};

    let mut s = fixture(slot_wonder_rules());
    let player = s.game.players.get_mut(A).unwrap();
    player.civilization = "rome".into();
    player.leader = "trajan".into();
    let (city, plots) = found_city(&mut s);
    for (kind, plot) in ["big_ben", "potala_palace", "forbidden_city", "alhambra"]
        .into_iter()
        .zip(plots)
    {
        complete_slot_wonder(&mut s, city, plot, kind);
    }
    assert_eq!(
        s.game.players.get(A).unwrap().policy_slot_grants.as_deref(),
        Some([Economic, Diplomatic, Wildcard, Military].as_slice())
    );

    let b = PlayerId(1);
    for (old_owner, recipient) in [(A, b), (b, A)] {
        engine::transfer_city(&s.rules, &mut s.game, city, recipient).unwrap();
        assert_eq!(
            s.game
                .players
                .get(old_owner)
                .unwrap()
                .policy_slot_grants
                .as_deref(),
            Some([].as_slice())
        );
        assert_eq!(
            s.game
                .players
                .get(recipient)
                .unwrap()
                .policy_slot_grants
                .as_deref(),
            Some([Military, Wildcard, Diplomatic, Economic].as_slice())
        );
    }
    grant(&mut s, "code_of_laws", true);
    set(&mut s, &["m1", "m2", "e1", "e2", "d1", "w1"]);
    s.game.players.get_mut(A).unwrap().gold.set_cents(50_000);
    s.execute(
        A,
        Command::SetGovernment {
            government: "gov_a".into(),
        },
    )
    .unwrap();
    let loadout = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
    assert_eq!(loadout.slots, [1, 1, 1, 1]);
    assert_eq!(
        loadout.current,
        BTreeSet::from(["m1".into(), "d1".into(), "w1".into()])
    );
}

#[test]
fn destroying_a_completed_wonder_detaches_its_policy_slot_grant() {
    let mut s = fixture(slot_wonder_rules());
    let (city, plots) = found_city(&mut s);
    let plot = plots[0];
    complete_slot_wonder(&mut s, city, plot, "forbidden_city");
    let mut direct = s.game.clone();
    c6_sim::production::wonder_site_removed(&s.rules, &mut direct, plot);
    let direct = Simulator::new(s.rules.clone(), direct).unwrap();
    s.game
        .systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .lowland = Some(0);
    s.game.world.co2 = i32::MAX;
    c6_sim::environment::on_round(&s.rules, &mut s.game);

    for sim in [&s, &direct] {
        assert!(!sim.game.world.wonders.contains_key("forbidden_city"));
        assert_eq!(
            sim.game
                .players
                .get(A)
                .unwrap()
                .policy_slot_grants
                .as_deref(),
            Some([].as_slice())
        );
        assert_eq!(
            ordinary_content::policy_slots(&sim.rules, &sim.game, A).unwrap(),
            [1, 1, 0, 0]
        );
    }
}

#[test]
fn congress_slot_resolution_activation_and_expiry_open_opportunities() {
    use c6_sim::congress::{self as c, Agenda, Command as C, Resolution, Session, Side, Target};
    let mut rules = rules();
    for key in ["e3", "e4"] {
        rules
            .policies
            .insert(key.into(), rules.policies["e2"].clone());
    }
    let mut s = fixture(rules);
    grant(&mut s, "code_of_laws", true);
    for (_, p) in s.game.players.iter_mut() {
        p.civics.insert("political_philosophy".into());
        p.government = "oligarchy".into();
        p.diplomatic_favor = 1000;
    }
    set(&mut s, &["m1", "m2", "e1", "e2"]);
    s.game.phase = c6_sim::model::Phase::WorldCongress(c6_sim::congress::VotingSession::Regular);
    s.game.systems.congress.session = Some(Session {
        opened: s.game.turn,
        participants: vec![A, PlayerId(1)],
        agenda: vec![Agenda {
            resolution: Resolution::WorldIdeology,
            ballots: Default::default(),
        }],
    });
    for actor in [A, PlayerId(1)] {
        let vote = C::Vote {
            agenda: 0,
            side: Side::A,
            target: Target::Government("oligarchy".into()),
            votes: 1,
        };
        c::validate(&s.rules, &s.game, actor, &vote).unwrap();
        c::apply(&s.rules, &mut s.game, actor, vote);
    }
    s.game.active_player = A;
    assert_eq!(
        ordinary_content::policy_slots(&s.rules, &s.game, A).unwrap(),
        [2, 1, 0, 2]
    );
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert!(s.game.players.get(PlayerId(1)).unwrap().free_configuration);
    set(&mut s, &["m1", "m2", "e1", "e2", "e3"]);
    s.game.players.get_mut(A).unwrap().gold.set_cents(50_000);
    let replacement = assert_configuration_choices(&s).unwrap();
    assert_eq!(replacement.slots, [2, 1, 0, 2]);
    assert_eq!(replacement.maximum_cards, 5);
    assert!(!replacement.quote.repair_required);
    let expiry = s
        .game
        .systems
        .congress
        .active
        .iter()
        .find(|e| e.resolution == Resolution::WorldIdeology)
        .unwrap()
        .expires;
    s.game.turn = expiry;
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    c::on_round(&s.rules, &mut s.game);
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert_eq!(
        ordinary_content::policy_slots(&s.rules, &s.game, A).unwrap(),
        [2, 1, 0, 1]
    );
    assert!(!ordinary_content::policy_effects_enabled(
        &s.rules, &s.game, A
    ));
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    let repair = assert_configuration_choices(&s).unwrap();
    assert_eq!(repair.slots, [2, 1, 0, 1]);
    assert_eq!(repair.current.len(), 5);
    assert_eq!(repair.maximum_cards, 4);
    assert!(repair.quote.repair_required);
    set(&mut s, &["m1", "m2", "e1", "e2"]);
    assert!(ordinary_content::policy_effects_enabled(
        &s.rules, &s.game, A
    ));
}

#[test]
fn zero_cost_government_is_usable_and_purchase_discounts_do_not_change_configuration() {
    let mut r = rules();
    r.governments
        .get_mut("chiefdom")
        .unwrap()
        .abilities
        .gold_purchase_discount = 100;
    let mut s = fixture(r.clone());
    grant(&mut s, "code_of_laws", true);
    set(&mut s, &["m1", "e1"]);
    assert_eq!(quote(&s, Kind::Policies).gold_cost, 10_500);
    s.game.players.get_mut(A).unwrap().gold.set_cents(0);
    reject_pure(
        &mut s,
        Command::SetGovernment {
            government: "gov_a".into(),
        },
    );
    r.political_configuration_pricing = ConfigurationPricing {
        base_gold: 0,
        per_completed_civic_gold: 0,
    };
    let mut s = fixture(r);
    s.game.players.get_mut(A).unwrap().gold.set_cents(0);
    grant(&mut s, "code_of_laws", true);
    set(&mut s, &["m1", "e1"]);
    reject_pure(
        &mut s,
        Command::SetPolicies {
            policies: vec!["m2".into(), "e2".into()],
        },
    );
    s.execute(
        A,
        Command::SetGovernment {
            government: "gov_a".into(),
        },
    )
    .unwrap();
    set(&mut s, &["m1", "e2"]);
    assert_eq!(s.game.players.get(A).unwrap().gold.cents(), 0);
}

#[test]
fn zero_eligible_catalog_repairs_retained_invalid_card_with_changed_empty_loadout() {
    let mut r = rules();
    r.policies.retain(|key, _| key == "m1");
    let mut s = fixture(r);
    let p = s.game.players.get_mut(A).unwrap();
    p.policies.insert("m1".into());
    p.free_configuration = true;
    let snapshot = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    let view = restored.player_view().unwrap();
    let options = view.policy_loadout_options().unwrap().unwrap();
    assert_eq!(options.maximum_cards, 0);
    assert!(options.quote.repair_required);
    assert_eq!(options.first_change(), Some(vec![]));
    let command = Command::SetPolicies { policies: vec![] };
    assert!(view.allows(&command).unwrap());
    let rng = serde_json::to_vec(&restored.game.rng).unwrap();
    restored.execute(A, command).unwrap();
    assert!(restored.game.players.get(A).unwrap().policies.is_empty());
    assert!(!restored.game.players.get(A).unwrap().free_configuration);
    assert!(
        !restored
            .player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert_eq!(rng, serde_json::to_vec(&restored.game.rng).unwrap());
}

#[test]
fn no_civics_does_not_hide_an_unconditional_custom_policy_repair() {
    let mut r = rules();
    r.policies.get_mut("m1").unwrap().requirements = Default::default();
    let mut s = fixture(r);
    assert!(s.game.players.get(A).unwrap().civics.is_empty());
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    let rng = serde_json::to_vec(&s.game.rng).unwrap();
    set(&mut s, &["m1"]);
    assert!(s.game.players.get(A).unwrap().civics.is_empty());
    assert!(
        !s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert_eq!(rng, serde_json::to_vec(&s.game.rng).unwrap());
}

#[test]
fn policy_diagnostics_keep_owned_custom_reasons_and_anarchy_precedence() {
    let mut r = rules();
    r.policies
        .get_mut("m1")
        .unwrap()
        .eligibility
        .unsupported_reason = Some("custom unsupported clause".into());
    let mut s = fixture(r);
    let before = serde_json::to_vec(&s.game).unwrap();
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, PlayerId(9999), "missing"),
        Err("unknown policy player".into())
    );
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, "missing"),
        Err("unknown policy".into())
    );
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, "m1"),
        Err("policy research or resource requirements unmet".into())
    );
    assert_eq!(before, serde_json::to_vec(&s.game).unwrap());
    grant(&mut s, "code_of_laws", true);
    let reason = "unsupported policy: custom unsupported clause";
    let before = serde_json::to_vec(&s.game).unwrap();
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, "m1"),
        Err(reason.into())
    );
    let view = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
    assert_eq!(
        view.cards
            .iter()
            .find(|c| c.key == "m1")
            .unwrap()
            .unavailable_reason
            .as_deref(),
        Some(reason)
    );
    assert_eq!(before, serde_json::to_vec(&s.game).unwrap());
    s.game.players.get_mut(A).unwrap().gold.set_cents(50_000);
    s.execute(
        A,
        Command::SetGovernment {
            government: "gov_a".into(),
        },
    )
    .unwrap();
    s.execute(
        A,
        Command::SetGovernment {
            government: "chiefdom".into(),
        },
    )
    .unwrap();
    assert!(s.game.players.get(A).unwrap().in_anarchy());
    let before = serde_json::to_vec(&s.game).unwrap();
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, "missing"),
        Err("policy slotting unavailable during anarchy".into())
    );
    assert_eq!(before, serde_json::to_vec(&s.game).unwrap());
}

fn assert_configuration_choices(s: &Simulator) -> Option<PolicyLoadoutOptions> {
    let view = s.player_view().unwrap();
    let space = view.action_space().unwrap();
    let advertised = space
        .representative_commands()
        .into_iter()
        .filter_map(|command| match command {
            Command::SetGovernment { government } => {
                let quote =
                    government::government_configuration_quote(&s.rules, &s.game, A, &government)
                        .unwrap();
                Some((government, quote))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(view.government_options(), advertised);
    for government in s
        .rules
        .governments
        .keys()
        .map(String::as_str)
        .chain(["missing"])
    {
        let command = Command::SetGovernment {
            government: government.into(),
        };
        let selectable = space.contains(&command);
        assert_eq!(view.allows(&command).unwrap(), selectable, "{command:?}");
        assert_eq!(s.validate(A, &command).is_ok(), selectable, "{command:?}");
        assert_eq!(
            view.government_option(government).as_ref(),
            advertised
                .iter()
                .find_map(|(key, quote)| (key == government).then_some(quote)),
            "{command:?}"
        );
    }

    let options = view.policy_loadout_options().unwrap();
    let advertised = space.families.iter().find_map(|family| {
        let ActionFamily::PolicyLoadout(options) = &family.choices else {
            return None;
        };
        let policies = options.first_change()?;
        space
            .contains(&Command::SetPolicies { policies })
            .then_some(options)
    });
    assert_eq!(options.as_ref(), advertised);
    for cards in [
        &[][..],
        &["m1"],
        &["m1", "m1"],
        &["e1", "e2"],
        &["e1", "m1"],
        &["e2", "m2"],
        &["m1", "e1", "e2"],
        &["missing", "e1"],
    ] {
        let policies: Vec<_> = cards.iter().map(|&card| card.into()).collect();
        let command = Command::SetPolicies {
            policies: policies.clone(),
        };
        let selectable = space.contains(&command);
        assert_eq!(view.allows(&command).unwrap(), selectable, "{command:?}");
        assert_eq!(s.validate(A, &command).is_ok(), selectable, "{command:?}");
        assert_eq!(
            options
                .as_ref()
                .is_some_and(|options| options.contains(&policies)),
            selectable,
            "{command:?}"
        );
    }
    options
}

#[test]
fn scoped_configuration_choices_match_action_space_across_free_paid_and_anarchy() {
    let mut s = fixture(rules());
    assert!(grant(&mut s, "code_of_laws", true));
    let repair = assert_configuration_choices(&s).unwrap();
    assert_eq!(repair.quote.gold_cost, 0);
    assert!(repair.quote.free_opportunity && repair.quote.repair_required);

    set(&mut s, &["m1", "e1"]);
    s.game.players.get_mut(A).unwrap().gold.set_cents(0);
    assert!(assert_configuration_choices(&s).is_none());

    s.game.turn += 4;
    let paid = quote(&s, Kind::Policies);
    assert!(paid.gold_cost < 10_500);
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .gold
        .set_cents(paid.gold_cost - 1);
    assert!(assert_configuration_choices(&s).is_none());
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .gold
        .set_cents(paid.gold_cost);
    let replacement = assert_configuration_choices(&s).unwrap();
    assert_eq!(replacement.quote, quote(&s, Kind::Policies));
    assert!(!replacement.quote.free_opportunity && !replacement.quote.repair_required);

    let player = s.game.players.get_mut(A).unwrap();
    player.policies.remove("e1");
    player.policies.insert("m2".into());
    player.gold.set_cents(0);
    let repair = assert_configuration_choices(&s).unwrap();
    assert_eq!(repair.current.len(), repair.maximum_cards);
    assert!(repair.quote.repair_required && !repair.quote.free_opportunity);
    assert_eq!(repair.quote.gold_cost, 0);
    set(&mut s, &["m1", "e1"]);

    assert!(grant(&mut s, "political_philosophy", true));
    set(&mut s, &["m2", "e1"]);
    s.game.players.get_mut(A).unwrap().gold.set_cents(0);
    assert!(assert_configuration_choices(&s).is_none());
    let view = s.player_view().unwrap();
    assert_eq!(
        view.government_options()
            .iter()
            .map(|(government, quote)| (government.as_str(), quote.gold_cost))
            .collect::<Vec<_>>(),
        [
            ("autocracy", 0),
            ("classical_republic", 0),
            ("oligarchy", 0)
        ]
    );

    s.game.players.get_mut(A).unwrap().gold.set_cents(50_000);
    for government in ["gov_a", "chiefdom"] {
        s.execute(
            A,
            Command::SetGovernment {
                government: government.into(),
            },
        )
        .unwrap();
    }
    assert!(s.game.players.get(A).unwrap().in_anarchy());
    assert!(assert_configuration_choices(&s).is_none());
    assert!(s.player_view().unwrap().government_options().is_empty());
}

fn stock_configuration_fixture() -> Simulator {
    let mut s = fixture(Ruleset::stock());
    assert!(grant(&mut s, "code_of_laws", true));
    assert!(grant(&mut s, "political_philosophy", true));
    for actor in [A, PlayerId(1)] {
        ready_end(&mut s, actor);
    }
    s
}

fn government_order(key: &str) -> Command {
    Command::SetGovernment {
        government: key.into(),
    }
}

fn policy_order(cards: &[&str]) -> Command {
    Command::SetPolicies {
        policies: cards.iter().copied().map(str::to_owned).collect(),
    }
}

fn first_policy_order(s: &Simulator) -> Command {
    let view = s.player_view().unwrap();
    let policies = view
        .policy_loadout_options()
        .unwrap()
        .unwrap()
        .first_change()
        .unwrap();
    Command::SetPolicies { policies }
}

fn finish_round(s: &mut Simulator) {
    s.execute(A, Command::EndTurn).unwrap();
    s.execute(PlayerId(1), Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(s);
}

#[test]
fn stock_direct_civic_selection_is_allowed_with_policies_pending() {
    use c6_sim::research::ResearchKind;

    let mut s = fixture(Ruleset::stock());
    s.execute(
        A,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    assert!(grant(&mut s, "code_of_laws", true));

    let civic = Command::ChooseCivic {
        civic: "craftsmanship".into(),
    };
    let view = s.player_view().unwrap();
    assert!(view.obligations().contains(&Obligation::PolicyLoadout));
    assert!(view.obligations().contains(&Obligation::Civic));
    assert!(view.allows(&civic).unwrap());
    assert!(view.research_options(ResearchKind::Civic).contains(&civic));
    assert!(view.action_space().unwrap().contains(&civic));
    assert!(!view.can_end_turn());

    let destination = Command::ChooseResearchDestination {
        kind: ResearchKind::Civic,
        destination: "craftsmanship".into(),
    };
    let unavailable = Command::ChooseCivic {
        civic: "political_philosophy".into(),
    };
    for command in [destination, unavailable] {
        assert!(!s.player_view().unwrap().allows(&command).unwrap());
        reject_pure(&mut s, command);
    }
    s.validate(A, &civic).unwrap();
    s.execute(A, civic).unwrap();

    let view = s.player_view().unwrap();
    assert_eq!(view.obligations(), &[Obligation::PolicyLoadout]);
    assert!(!view.can_end_turn());
    reject_pure(&mut s, Command::EndTurn);
    set(&mut s, &["discipline", "urban_planning"]);
    assert_eq!(
        s.game
            .players
            .get(A)
            .unwrap()
            .civic_research
            .selected
            .as_deref(),
        Some("craftsmanship")
    );
    assert!(s.player_view().unwrap().can_end_turn());
    s.execute(A, Command::EndTurn).unwrap();
}

#[test]
fn stock_paid_unlock_is_explicit_and_shared_with_government() {
    let mut s = stock_configuration_fixture();
    set(&mut s, &["discipline", "urban_planning"]);
    finish_round(&mut s);
    let change = government_order("oligarchy");
    let replace = policy_order(&["discipline", "god_king"]);
    let fee = government::policy_unlock_quote(&s.rules, &s.game, A)
        .unwrap()
        .gold_cost;
    let changed_turn = s.game.players.get(A).unwrap().last_policy_change_turn;
    assert!(fee > 0);
    s.game.players.get_mut(A).unwrap().gold.set_cents(fee - 1);
    reject_pure(&mut s, Command::UnlockPolicies);
    assert!(s.player_view().unwrap().policy_unlock_option().is_none());

    s.game.players.get_mut(A).unwrap().gold.set_cents(fee);
    let view = s.player_view().unwrap();
    assert!(view.allows(&Command::UnlockPolicies).unwrap());
    assert!(
        view.action_space()
            .unwrap()
            .contains(&Command::UnlockPolicies)
    );
    assert_eq!(view.policy_unlock_option().unwrap().gold_cost, fee);
    assert!(view.government_options().is_empty());
    assert!(view.policy_loadout_options().unwrap().is_none());
    reject_pure(&mut s, change.clone());
    reject_pure(&mut s, replace.clone());

    s.execute(A, Command::UnlockPolicies).unwrap();
    let player = s.game.players.get(A).unwrap();
    assert_eq!(player.gold.cents(), 0);
    assert_eq!(player.last_policy_change_turn, changed_turn);
    reject_pure(&mut s, Command::UnlockPolicies);
    s.execute(A, replace).unwrap();
    s.execute(A, change).unwrap();
    let player = s.game.players.get(A).unwrap();
    assert_eq!(player.gold.cents(), 0);
    assert_eq!(player.last_policy_change_turn, None);
    assert_eq!(player.last_government_adoption_turn, Some(s.game.turn));
    assert!(player.free_configuration);
}

#[test]
fn stock_civic_opens_old_destinations_and_adoption_reopens_policy_confirmation() {
    let mut s = stock_configuration_fixture();
    set(&mut s, &["discipline", "urban_planning"]);
    let initial_turn = s.game.turn;
    s.execute(A, Command::EndTurn).unwrap();
    assert!(s.game.players.get(A).unwrap().free_configuration);
    s.execute(PlayerId(1), Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(&mut s);
    assert_eq!(s.game.turn, initial_turn + 1);
    assert!(!s.game.players.get(A).unwrap().free_configuration);

    assert!(grant(&mut s, "military_tradition", true));
    let change = government_order("classical_republic");
    let replace = policy_order(&["discipline", "god_king"]);
    assert_eq!(
        s.player_view()
            .unwrap()
            .government_option("classical_republic")
            .unwrap()
            .gold_cost,
        0
    );
    let gold = s.game.players.get(A).unwrap().gold.cents();
    s.execute(A, replace).unwrap();
    reject_pure(&mut s, policy_order(&["discipline", "urban_planning"]));
    s.execute(A, change).unwrap();
    let policy_fill = first_policy_order(&s);
    s.execute(A, policy_fill).unwrap();
    reject_pure(&mut s, government_order("autocracy"));
    assert!(s.player_view().unwrap().government_options().is_empty());
    assert_eq!(s.game.players.get(A).unwrap().gold.cents(), gold);

    let snapshot = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    reject_pure(&mut restored, government_order("autocracy"));
    let mut old: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    old["game"]["players"]["slots"][0]
        .as_object_mut()
        .unwrap()
        .remove("last_government_adoption_turn");
    let old = Simulator::from_snapshot_json(s.rules.clone(), &old.to_string()).unwrap();
    assert!(
        old.game
            .players
            .get(A)
            .unwrap()
            .last_government_adoption_turn
            .is_none()
    );
}

#[test]
fn stock_vacancy_only_opens_policy_edit_and_keeps_the_same_turn_lock() {
    let mut s = stock_configuration_fixture();
    let player = s.game.players.get_mut(A).unwrap();
    player.free_configuration = false;
    player.gold.set_cents(100_000);
    assert!(
        s.player_view()
            .unwrap()
            .policy_loadout_options()
            .unwrap()
            .is_some()
    );
    reject_pure(&mut s, Command::UnlockPolicies);
    reject_pure(&mut s, government_order("oligarchy"));
    set(&mut s, &["discipline", "urban_planning"]);
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .policies
        .remove("urban_planning");
    reject_pure(&mut s, policy_order(&["discipline", "god_king"]));
    reject_pure(&mut s, Command::UnlockPolicies);
    assert!(
        !s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert!(s.player_view().unwrap().can_end_turn());
}

#[test]
fn stock_anarchy_return_reopens_policy_access_and_stamps_adoption_turn() {
    let mut s = stock_configuration_fixture();
    s.execute(A, government_order("oligarchy")).unwrap();
    let fill = first_policy_order(&s);
    s.execute(A, fill).unwrap();
    finish_round(&mut s);
    assert!(grant(&mut s, "military_tradition", true));
    s.execute(A, government_order("chiefdom")).unwrap();
    let end_turn = s.game.turn + 3;
    let player = s.game.players.get_mut(A).unwrap();
    assert_eq!(
        player.government_phase,
        government::GovernmentPhase::StockAnarchy { end_turn }
    );
    player.free_configuration = false;
    reject_pure(&mut s, Command::UnlockPolicies);
    reject_pure(&mut s, government_order("autocracy"));

    while s.game.turn < end_turn {
        finish_round(&mut s);
    }
    let player = s.game.players.get(A).unwrap();
    assert!(!player.in_anarchy());
    assert!(player.free_configuration);
    assert_eq!(player.last_policy_change_turn, None);
    assert_eq!(player.last_government_adoption_turn, Some(s.game.turn));
    assert_eq!(player.policies.len(), 1);
    assert!(!ordinary_content::policy_effects_enabled(
        &s.rules, &s.game, A
    ));
    reject_pure(&mut s, government_order("autocracy"));
    let fill = first_policy_order(&s);
    s.execute(A, fill).unwrap();
    assert!(ordinary_content::policy_effects_enabled(
        &s.rules, &s.game, A
    ));
}

#[test]
fn stock_first_adoption_and_idle_civic_access_are_distinct() {
    let mut s = stock_configuration_fixture();
    let p = s.game.players.get_mut(A).unwrap();
    p.free_configuration = false;
    p.government.clear();
    p.government_history.clear();
    let snapshot = s.snapshot_json().unwrap();
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(s.game.players.get(A).unwrap().active_government(), None);
    s.execute(A, government_order("chiefdom")).unwrap();
    assert_eq!(
        s.game.players.get(A).unwrap().active_government(),
        Some("chiefdom")
    );
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    let fill = first_policy_order(&s);
    s.execute(A, fill).unwrap();
    reject_pure(&mut s, government_order("autocracy"));

    s.execute(A, Command::EndTurn).unwrap();
    s.game.players.get_mut(A).unwrap().civic_research.selected = None;
    s.execute(PlayerId(1), Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(&mut s);
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert!(
        s.player_view()
            .unwrap()
            .government_option("autocracy")
            .is_some()
    );
}

#[test]
fn stock_legacy_snapshot_uses_its_civic_unlock_for_old_destinations() {
    let mut s = stock_configuration_fixture();
    set(&mut s, &["discipline", "urban_planning"]);
    finish_round(&mut s);
    let snapshot = s.snapshot_json().unwrap();
    let mut old: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    old["game"]["players"]["slots"][0]["free_government_destinations"] =
        serde_json::json!(["autocracy"]);
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &old.to_string()).unwrap();
    reject_pure(&mut restored, Command::UnlockPolicies);
    restored.execute(A, government_order("oligarchy")).unwrap();
    assert!(restored.game.players.get(A).unwrap().free_configuration);
}

#[test]
fn stock_age_transition_grants_access_on_the_owners_culture_settlement() {
    use c6_sim::environment::Age;

    let mut s = stock_configuration_fixture();
    set(&mut s, &["discipline", "urban_planning"]);
    let turn = s.game.turn;
    let other = PlayerId(1);
    let environment = &mut s.game.systems.environment;
    environment.world_era_transition_turn = Some(turn + 1);
    for actor in [A, other] {
        let era = environment.eras.get_mut(&actor).unwrap();
        era.start_score = 0;
        era.dark_threshold = 0;
        era.golden_threshold = 10;
    }
    environment.eras.get_mut(&A).unwrap().age = Age::Golden;
    s.game.players.get_mut(A).unwrap().era_score = 10;
    assert!(!s.game.players.get(other).unwrap().free_configuration);

    finish_round(&mut s);
    assert_eq!(s.game.systems.environment.world_era_started, turn + 1);
    assert_eq!(s.game.systems.environment.eras[&A].age, Age::Golden);
    assert_eq!(s.game.systems.environment.eras[&other].age, Age::Normal);
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert_eq!(
        s.game.players.get(A).unwrap().last_policy_change_turn,
        Some(turn)
    );
    assert!(!s.game.players.get(other).unwrap().free_configuration);
}
