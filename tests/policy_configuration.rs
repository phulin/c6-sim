//! Political configuration timing, pricing, and available commands.
use c6_sim::modifier::recipient::{Modifier as PolicyModifier, PlayerModifier};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/vegetation.rs"]
mod vegetation_fixture;

use c6_sim::model::BuildingKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::{
    Command, Simulator,
    action_space::{ActionFamily, PolicyLoadoutOptions},
    engine::{self, Obligation},
    government::{self, ConfigurationKind as Kind},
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
    r.policies.clear();
    for (key, slot) in [
        (PolicyKind::Agoge, PolicySlot::Military),
        (PolicyKind::Bastions, PolicySlot::Military),
        (PolicyKind::Aesthetics, PolicySlot::Economic),
        (PolicyKind::Caravansaries, PolicySlot::Economic),
    ] {
        r.policies.insert(
            key,
            PolicyDef {
                slot,
                requirements: Requirements {
                    civic: Some(CivicId::CodeOfLaws),
                    ..Default::default()
                },
                ..Default::default()
            },
        );
    }
    for key in [
        GovernmentKind::MerchantRepublic,
        GovernmentKind::Monarchy,
        GovernmentKind::Theocracy,
    ] {
        r.governments.insert(
            key,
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
fn grant(s: &mut Simulator, key: &ResearchKey, civic: bool) -> bool {
    engine::grant_research(&s.rules, &mut s.game, A, key, civic).unwrap()
}
fn set(s: &mut Simulator, cards: &[PolicyKind]) {
    s.execute(
        A,
        Command::SetPolicies {
            policies: cards.to_vec(),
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
fn adoption_is_free_through_a_policy_repair_but_locks_out_a_second_change() {
    let mut s = fixture(rules());
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    let amount = 50_000;
    s.game.players.get_mut(A).unwrap().gold.set_cents(amount);
    assert_eq!(quote(&s, Kind::Government).gold_cost, 0);
    s.execute(A, government_order(GovernmentKind::MerchantRepublic))
        .unwrap();
    assert_eq!(quote(&s, Kind::Policies).gold_cost, 0);
    assert!(government::configuration_quote(&s.rules, &s.game, A, Kind::Government).is_err());
    reject_pure(&mut s, government_order(GovernmentKind::Monarchy));
    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
    assert_eq!(s.game.players.get(A).unwrap().gold.cents(), amount);
    finish_round(&mut s);
    assert!(grant(
        &mut s,
        &ResearchKey::Civic(CivicId::ForeignTrade),
        true
    ));
    assert_eq!(quote(&s, Kind::Government).gold_cost, 0);
    s.execute(A, government_order(GovernmentKind::Monarchy))
        .unwrap();
    assert_eq!(s.game.players.get(A).unwrap().gold.cents(), amount);
}

#[test]
fn adoption_uses_civic_cost_old_slot_order_and_old_wildcard_placement() {
    let mut r = rules();
    let old = r.governments.get_mut(GovernmentKind::Chiefdom).unwrap();
    old.military_slots = 3;
    old.wildcard_slots = 1;
    r.governments
        .get_mut(GovernmentKind::MerchantRepublic)
        .unwrap()
        .wildcard_slots = 3;
    r.policies
        .get_mut(PolicyKind::Bastions)
        .unwrap()
        .requirements
        .civic = Some(CivicId::Craftsmanship);
    let mut m3 = r.policies[PolicyKind::Bastions].clone();
    m3.modifiers.push(PolicyModifier::Player(
        PlayerModifier::CityFoundingProhibited,
    ));
    r.policies.insert(PolicyKind::Chivalry, m3);
    r.policies.insert(
        PolicyKind::Conscription,
        r.policies[PolicyKind::Agoge].clone(),
    );
    let mut s = fixture(r);
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    grant(&mut s, &ResearchKey::Civic(CivicId::Craftsmanship), true);
    s.game.players.get_mut(A).unwrap().gold.set_cents(50_000);
    set(
        &mut s,
        &[
            PolicyKind::Chivalry,
            PolicyKind::Agoge,
            PolicyKind::Bastions,
            PolicyKind::Conscription,
            PolicyKind::Aesthetics,
        ],
    );
    assert!(ordinary_content::city_founding_prohibited(
        &s.rules, &s.game, A
    ));

    s.execute(
        A,
        Command::SetGovernment {
            government: GovernmentKind::MerchantRepublic,
        },
    )
    .unwrap();
    let snapshot = s.snapshot_json().unwrap();
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(s.snapshot_json().unwrap(), snapshot);
    let loadout = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
    assert_eq!(
        loadout.current,
        BTreeSet::from([
            PolicyKind::Chivalry,
            PolicyKind::Aesthetics,
            PolicyKind::Conscription
        ])
    );
    assert!(ordinary_content::policy_has_active_bit(
        &s.game,
        A,
        PolicyKind::Chivalry
    ));
    assert!(!ordinary_content::policy_has_active_bit(
        &s.game,
        A,
        PolicyKind::Bastions
    ));
    assert!(!ordinary_content::city_founding_prohibited(
        &s.rules, &s.game, A
    ));
    assert!(!ordinary_content::city_founding_prohibited_for_player(
        &s.rules,
        s.game.players.get(A).unwrap(),
    ));
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );

    set(
        &mut s,
        &[
            PolicyKind::Chivalry,
            PolicyKind::Aesthetics,
            PolicyKind::Conscription,
            PolicyKind::Bastions,
            PolicyKind::Agoge,
        ],
    );
    assert!(ordinary_content::city_founding_prohibited(
        &s.rules, &s.game, A
    ));
    assert!(ordinary_content::city_founding_prohibited_for_player(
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
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    let player = s.game.players.get_mut(A).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Germany));
    player.leader = Some(LeaderKind::FrederickBarbarossa);
    player.gold.set_cents(50_000);
    set(
        &mut s,
        &[
            PolicyKind::Agoge,
            PolicyKind::Bastions,
            PolicyKind::Aesthetics,
        ],
    );
    s.execute(
        A,
        Command::SetGovernment {
            government: GovernmentKind::MerchantRepublic,
        },
    )
    .unwrap();
    let loadout = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
    assert_eq!(loadout.slots, [2, 1, 0, 0]);
    assert_eq!(
        loadout.current,
        BTreeSet::from([PolicyKind::Agoge, PolicyKind::Aesthetics])
    );
    assert!(!ordinary_content::policy_has_active_bit(
        &s.game,
        A,
        PolicyKind::Bastions
    ));
}

#[test]
fn government_unlock_stays_free_after_confirming_policies_in_chiefdom() {
    let mut s = fixture(rules());
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
    let snapshot = s.snapshot_json().unwrap();
    assert!(!snapshot.contains("free_government_destinations"));
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(snapshot, s.snapshot_json().unwrap());
    assert_eq!(quote(&s, Kind::Government).gold_cost, 0);
    let adopt = government_order(GovernmentKind::MerchantRepublic);
    assert!(
        s.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&adopt)
    );
    s.game.players.get_mut(A).unwrap().gold.set_cents(0);
    s.execute(A, adopt).unwrap();
    assert_eq!(s.game.players.get(A).unwrap().gold.cents(), 0);
    set(&mut s, &[PolicyKind::Bastions, PolicyKind::Aesthetics]);
    assert!(
        s.game
            .players
            .get(A)
            .unwrap()
            .policies
            .contains(PolicyKind::Bastions)
    );
}
#[test]
fn paid_policy_unlock_prices_clamp_progress_and_long_elapsed_turns() {
    let cost = government::paid_policy_unlock_cost;
    assert_eq!(cost(0, -1, 0), cost(100, 0, 0));
    assert_eq!(cost(100, 101, 0), cost(100, 100, 0));
    assert_eq!(cost(300, 100, u32::MAX), Ok(60_000));
    assert!(cost(u32::MAX, 100, 0).is_err());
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
        grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
        assert_eq!(quote(&s, Kind::Policies).gold_cost, 0);
        set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
        assert_eq!(quote(&s, Kind::Policies).gold_cost, 0);
        finish_round(&mut s);
        let snapshot = s.snapshot_json().unwrap();
        let s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
        assert_eq!(quote(&s, Kind::Policies).gold_cost, expected);
        assert!(government::configuration_quote(&s.rules, &s.game, A, Kind::Government).is_err());
    }
}

#[test]
fn paid_policy_unlock_quote_debit_and_decay_use_confirmed_loadouts_across_snapshots() {
    let mut s = fixture(rules());
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    let turn = s.game.turn;
    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
    assert_eq!(
        s.game.players.get(A).unwrap().last_policy_change_turn,
        Some(turn)
    );
    let civic_progress = (100 / s.rules.civics.len()) as i32;
    let civic_fee = (100 + 9 * civic_progress) / 5 * 500;
    assert_eq!(quote(&s, Kind::Policies).gold_cost, 0);

    finish_round(&mut s);
    assert_eq!(s.game.turn, turn + 1);
    assert_eq!(quote(&s, Kind::Policies).gold_cost, civic_fee);
    for technology in [
        &ResearchKey::Technology(TechnologyId::Mining),
        &ResearchKey::Technology(TechnologyId::AnimalHusbandry),
        &ResearchKey::Technology(TechnologyId::Sailing),
        &ResearchKey::Technology(TechnologyId::Astrology),
        &ResearchKey::Technology(TechnologyId::Irrigation),
    ] {
        grant(&mut s, technology, false);
    }
    let tech_progress = (500 / s.rules.technologies.len()) as i32;
    assert!(tech_progress > civic_progress);
    let maximum = 100 + 9 * tech_progress;
    let max_fee = maximum / 5 * 500;
    assert_eq!(quote(&s, Kind::Policies).gold_cost, max_fee);

    finish_round(&mut s);
    assert_eq!(s.game.turn, turn + 2);
    let discounted_fee = (maximum - maximum / 10) / 5 * 500;
    let cmd = Command::SetPolicies {
        policies: vec![PolicyKind::Bastions, PolicyKind::Aesthetics],
    };
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .gold
        .set_cents(discounted_fee - 1);
    reject_pure(&mut s, Command::UnlockPolicies);
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .gold
        .set_cents(discounted_fee);
    let snapshot = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    let view = restored.player_view().unwrap();
    assert!(view.policy_loadout_options().unwrap().is_none());
    let observed = view.policy_unlock_option().unwrap();
    assert_eq!(observed, quote(&restored, Kind::Policies));
    assert_eq!(observed.gold_cost, discounted_fee);
    assert!(observed.affordable);
    assert!(view.allows(&Command::UnlockPolicies).unwrap());
    assert!(!view.allows(&cmd).unwrap());
    restored.execute(A, Command::UnlockPolicies).unwrap();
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
    assert_eq!(quote(&restored, Kind::Policies).gold_cost, 0);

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
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
    finish_round(&mut s);
    grant(
        &mut s,
        &ResearchKey::Technology(TechnologyId::Pottery),
        false,
    );
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    grant(&mut s, &ResearchKey::Civic(CivicId::FutureCivic), true);
    set(&mut s, &[PolicyKind::Bastions, PolicyKind::Aesthetics]);
    finish_round(&mut s);
    let paid_policy_fee = quote(&s, Kind::Policies).gold_cost;
    assert!(paid_policy_fee > 0);
    grant(&mut s, &ResearchKey::Civic(CivicId::FutureCivic), true);
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert_eq!(s.game.players.get(A).unwrap().civics.len(), 2);
    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Caravansaries]);
    finish_round(&mut s);
    assert_eq!(quote(&s, Kind::Policies).gold_cost, paid_policy_fee);
}
#[test]
fn ineligible_cards_are_retained_pending_external_repair_and_snapshot_roundtrip() {
    let mut r = rules();
    r.policies
        .get_mut(PolicyKind::Agoge)
        .unwrap()
        .eligibility
        .max_era = Era::Ancient;
    r.policies
        .get_mut(PolicyKind::Agoge)
        .unwrap()
        .modifiers
        .push(PolicyModifier::Player(
            PlayerModifier::CityFoundingProhibited,
        ));
    let mut s = fixture(r);
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
    assert!(ordinary_content::city_founding_prohibited(
        &s.rules, &s.game, A
    ));
    s.game.world.era = Era::Classical;
    assert!(!ordinary_content::city_founding_prohibited(
        &s.rules, &s.game, A
    ));
    assert!(
        s.game
            .players
            .get(A)
            .unwrap()
            .policies
            .contains(PolicyKind::Agoge)
    );
    let snapshot = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(snapshot, restored.snapshot_json().unwrap());
    assert!(
        restored
            .player_view()
            .unwrap()
            .policy_loadout_options()
            .unwrap()
            .is_none()
    );
    restored.game.turn += 1;
    set(
        &mut restored,
        &[PolicyKind::Bastions, PolicyKind::Aesthetics],
    );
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
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    let before = serde_json::to_vec(&s.game).unwrap();
    let view = s.player_view().unwrap();
    let policies = view.policy_loadout_options().unwrap().unwrap();
    assert_eq!(policies.maximum_cards, 2);
    assert_eq!(policies.quote, quote(&s, Kind::Policies));
    assert_eq!(
        view.government_option(GovernmentKind::MerchantRepublic),
        Some(quote(&s, Kind::Government)),
    );
    let space = view.action_space().unwrap();
    assert_eq!(before, serde_json::to_vec(&s.game).unwrap());
    assert!(space.contains(&Command::SetPolicies {
        policies: vec![PolicyKind::Agoge, PolicyKind::Aesthetics]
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

fn ready_end(s: &mut Simulator, actor: PlayerId) {
    // Trusted fixture setup selects unfinished tracks; tested transitions still use EndTurn.
    let p = s.game.players.get_mut(actor).unwrap();
    p.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    p.civic_research.selected = Some(
        if p.civics.contains(&CivicId::CodeOfLaws) {
            CivicId::Craftsmanship
        } else {
            CivicId::CodeOfLaws
        }
        .into(),
    );
    for city in p.cities.clone() {
        c6_sim::production::select(
            &s.rules,
            &mut s.game,
            city,
            Production::Unit(UnitKind::Scout.into()),
        )
        .unwrap();
    }
}

#[test]
fn advertised_configuration_follows_authoritative_obligation_priorities() {
    use c6_sim::systems::{CaptureDisposition, PendingCapture, SystemCommand};

    let mut s = fixture(rules());
    let (city, _) = found_city(&mut s);
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    s.game.systems.pending_captures.insert(
        city,
        PendingCapture {
            captor: A,
            previous_owner: PlayerId(1),
        },
    );
    ready_end(&mut s, A);
    s.game.players.get_mut(A).unwrap().civic_research.selected = None;
    let capture = Command::System(SystemCommand::ResolveCapturedCity {
        city,
        disposition: CaptureDisposition::Keep,
    });
    let government = government_order(GovernmentKind::MerchantRepublic);
    let research = Command::ChooseResearch {
        technology: TechnologyId::Mining,
    };
    let civic = Command::ChooseCivic {
        civic: CivicId::Craftsmanship,
    };

    let view = s.player_view().unwrap();
    let space = view.action_space().unwrap();
    for command in [&capture, &government, &civic] {
        assert!(space.contains(command));
        assert!(s.validate(A, command).is_ok());
    }
    assert!(!space.contains(&research));
    reject_pure(&mut s, research.clone());
    reject_pure(&mut s, Command::EndTurn);

    s.execute(A, civic).unwrap();
    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
    reject_pure(&mut s, Command::EndTurn);
    s.execute(A, capture).unwrap();
    assert!(s.player_view().unwrap().allows(&research).unwrap());
    assert!(s.validate(A, &Command::EndTurn).is_ok());
}

#[test]
fn end_turn_expires_old_opportunity_and_incoming_completion_opens_new_one() {
    use c6_sim::research::{self, ResearchKind};
    let mut r = rules();
    r.governments
        .get_mut(GovernmentKind::MerchantRepublic)
        .unwrap()
        .requirements
        .civic = Some(CivicId::ForeignTrade);
    r.governments
        .get_mut(GovernmentKind::Monarchy)
        .unwrap()
        .requirements
        .civic = Some(CivicId::Craftsmanship);
    let mut s = fixture(r);
    found_city(&mut s);
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    grant(&mut s, &ResearchKey::Civic(CivicId::ForeignTrade), true);
    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
    ready_end(&mut s, A);
    finish_round(&mut s);
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    assert!(
        government::government_configuration_quote(
            &s.rules,
            &s.game,
            A,
            GovernmentKind::MerchantRepublic
        )
        .is_err()
    );

    let cost = research::full_cost(
        &s.rules,
        &s.game,
        ResearchKind::Civic,
        &ResearchKey::Civic(CivicId::Craftsmanship),
    )
    .unwrap();
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .civic_research
        .investments
        .insert(ResearchKey::Civic(CivicId::Craftsmanship), cost - 1);
    finish_round(&mut s);
    assert!(
        s.game
            .players
            .get(A)
            .unwrap()
            .civics
            .contains(&CivicId::Craftsmanship)
    );
    assert!(s.game.players.get(A).unwrap().free_configuration);
    for destination in [GovernmentKind::MerchantRepublic, GovernmentKind::Monarchy] {
        assert_eq!(
            government::government_configuration_quote(&s.rules, &s.game, A, destination)
                .unwrap()
                .gold_cost,
            0
        );
    }
}
#[test]
fn civic_completion_at_culture_settlement_publishes_a_free_opportunity() {
    let mut s = fixture(rules());
    let research = &mut s.game.players.get_mut(A).unwrap().civic_research;
    research.selected = None;
    research.overflow = 100_000.into();
    let rng = serde_json::to_vec(&s.game.rng).unwrap();
    s.execute(
        A,
        Command::ChooseCivic {
            civic: CivicId::CodeOfLaws,
        },
    )
    .unwrap();
    assert!(
        !s.game
            .players
            .get(A)
            .unwrap()
            .civics
            .contains(&CivicId::CodeOfLaws)
    );
    c6_sim::research::credit_income(
        &s.rules,
        &mut s.game,
        A,
        c6_sim::research::ResearchKind::Civic,
        0,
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
    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
    assert!(s.game.players.get(A).unwrap().free_configuration);
}
#[test]
fn world_era_opportunity_and_dark_age_departure_use_world_context() {
    use c6_sim::environment::Age;
    let mut r = rules();
    r.policies
        .get_mut(PolicyKind::Agoge)
        .unwrap()
        .eligibility
        .dark_age = true;
    let mut s = fixture(r);
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    s.game.systems.environment.eras.get_mut(&A).unwrap().age = Age::Dark;
    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
    finish_round(&mut s);
    grant(
        &mut s,
        &ResearchKey::Technology(TechnologyId::Rocketry),
        false,
    );
    assert!(!s.game.players.get(A).unwrap().free_configuration);

    let turn = s.game.turn;
    let environment = &mut s.game.systems.environment;
    environment.world_era_transition_turn = Some(turn + 1);
    let era = environment.eras.get_mut(&A).unwrap();
    era.start_score = 0;
    era.dark_threshold = 0;
    era.golden_threshold = 10;
    s.game.players.get_mut(A).unwrap().era_score = 10;
    finish_round(&mut s);
    assert_eq!(s.game.systems.environment.world_era_started, turn + 1);
    assert_eq!(s.game.systems.environment.eras[&A].age, Age::Heroic);
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert!(
        s.game
            .players
            .get(A)
            .unwrap()
            .policies
            .contains(PolicyKind::Agoge)
    );
    assert!(!ordinary_content::policy_allowed(&s.rules, &s.game, A, PolicyKind::Agoge).is_ok());
}
#[test]
fn insufficient_catalog_is_complete_and_new_eligibility_requires_external_fill() {
    let mut r = rules();
    r.policies.retain(|key, _| key == PolicyKind::Agoge);
    let mut s = fixture(r);
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    set(&mut s, &[PolicyKind::Agoge]);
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
    r.policies
        .get_mut(PolicyKind::Aesthetics)
        .unwrap()
        .requirements
        .civic = Some(CivicId::Craftsmanship);
    r.policies
        .get_mut(PolicyKind::Caravansaries)
        .unwrap()
        .requirements
        .civic = Some(CivicId::Craftsmanship);
    let mut s = fixture(r);
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    set(&mut s, &[PolicyKind::Agoge]);
    finish_round(&mut s);
    grant(&mut s, &ResearchKey::Civic(CivicId::Craftsmanship), true);
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert_eq!(quote(&s, Kind::Policies).gold_cost, 0);
    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
}

fn found_city(s: &mut Simulator) -> (CityId, Vec<PlotId>) {
    found_city_as(s, A)
}

fn found_city_as(s: &mut Simulator, actor: PlayerId) -> (CityId, Vec<PlotId>) {
    crate::founding::found_first_city(s, actor);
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
    r.policies.insert(
        PolicyKind::ColonialOffices,
        r.policies[PolicyKind::Caravansaries].clone(),
    );
    r.policies.insert(
        PolicyKind::GovOligarchy,
        Ruleset::stock().policies[PolicyKind::GovOligarchy].clone(),
    );
    let mut s = fixture(r);
    let (city, plots) = found_city(&mut s);
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    grant(&mut s, &ResearchKey::Civic(CivicId::StateWorkforce), true);
    grant(
        &mut s,
        &ResearchKey::Civic(CivicId::PoliticalPhilosophy),
        true,
    );
    s.execute(
        A,
        Command::SetGovernment {
            government: GovernmentKind::Oligarchy,
        },
    )
    .unwrap();
    set(
        &mut s,
        &[
            PolicyKind::Agoge,
            PolicyKind::Bastions,
            PolicyKind::Aesthetics,
            PolicyKind::Caravansaries,
        ],
    );
    ready_end(&mut s, A);
    finish_round(&mut s);
    complete_physical(
        &mut s,
        city,
        Production::District {
            kind: DistrictKind::GovernmentPlaza,
            plot: plots[0],
            layout: Default::default(),
        },
    );
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    complete_physical(
        &mut s,
        city,
        Production::Building(BuildingKind::AncestralHall),
    );
    assert!(s.game.players.get(A).unwrap().free_configuration);
    set(
        &mut s,
        &[
            PolicyKind::Agoge,
            PolicyKind::Bastions,
            PolicyKind::Aesthetics,
            PolicyKind::ColonialOffices,
        ],
    );
    ready_end(&mut s, A);
    finish_round(&mut s);
    let district = s.game.board.get(plots[0]).unwrap().district.unwrap();
    s.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::AncestralHall, true);
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    complete_physical(
        &mut s,
        city,
        Production::Repair(c6_sim::tactics::RepairTarget::Building {
            district,
            building: BuildingKind::AncestralHall,
        }),
    );
    assert!(!s.game.players.get(A).unwrap().free_configuration);
}
#[test]
fn physical_wonder_slot_gain_and_transfer_suspend_overcapacity_until_repair() {
    let mut r = rules();
    r.policies
        .get_mut(PolicyKind::Agoge)
        .unwrap()
        .modifiers
        .push(PolicyModifier::Player(
            PlayerModifier::CityFoundingProhibited,
        ));
    // A bounded fixture wonder uses the stock slot capability and ordinary physical lifecycle.
    let mut wonder = r.wonders[WonderKind::ForbiddenCity].clone();
    wonder.requirements = Default::default();
    r.wonders.insert(WonderKind::ForbiddenCity, wonder);
    let mut s = fixture(r);
    s.game.world.victory_conditions = VictoryConditions::from_enabled([VictoryKind::Score]);
    let (city, plots) = found_city(&mut s);
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
    complete_physical(
        &mut s,
        city,
        Production::Wonder {
            kind: WonderKind::ForbiddenCity,
            plot: plots[0],
            layout: Default::default(),
        },
    );
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert_eq!(
        ordinary_content::policy_slots(&s.rules, &s.game, A).unwrap(),
        [1, 1, 0, 1]
    );
    set(
        &mut s,
        &[
            PolicyKind::Agoge,
            PolicyKind::Aesthetics,
            PolicyKind::Caravansaries,
        ],
    );
    assert!(ordinary_content::city_founding_prohibited(
        &s.rules, &s.game, A
    ));
    s.game
        .systems
        .congress
        .active
        .push(c6_sim::congress::Enactment {
            resolution: c6_sim::congress::Resolution::PolicyTreaty,
            side: c6_sim::congress::Side::A,
            target: c6_sim::congress::Target::Policy(PolicyKind::Agoge),
            expires: 1000,
        });
    assert_eq!(c6_sim::congress::policy_favor(&s.rules, &s.game, A), 1);
    // Existing city ownership transition transfers the installed wonder's slot source.
    engine::transfer_city(&s.rules, &mut s.game, city, PlayerId(1)).unwrap();
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert!(s.game.players.get(PlayerId(1)).unwrap().free_configuration);
    assert_eq!(s.game.players.get(A).unwrap().policies.len(), 3);
    assert_eq!(c6_sim::congress::policy_favor(&s.rules, &s.game, A), 0);
    assert!(!ordinary_content::city_founding_prohibited(
        &s.rules, &s.game, A
    ));
    assert!(!ordinary_content::policy_effects_enabled(
        &s.rules, &s.game, A
    ));
    let snapshot = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    restored.game.turn += 1;
    set(&mut restored, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
    assert_eq!(
        c6_sim::congress::policy_favor(&restored.rules, &restored.game, A),
        1
    );
    assert!(ordinary_content::city_founding_prohibited(
        &restored.rules,
        &restored.game,
        A
    ));
}

fn slot_wonder_rules() -> Ruleset {
    let mut r = rules();
    for (key, slot) in [
        (PolicyKind::DiplomaticLeague, PolicySlot::Diplomatic),
        (PolicyKind::Inspiration, PolicySlot::Wildcard),
    ] {
        r.policies.insert(
            key,
            PolicyDef {
                slot,
                ..r.policies[PolicyKind::Agoge].clone()
            },
        );
    }
    r.governments
        .insert(GovernmentKind::MerchantRepublic, GovernmentDef::default());
    for key in [
        WonderKind::Alhambra,
        WonderKind::BigBen,
        WonderKind::ForbiddenCity,
        WonderKind::PotalaPalace,
    ] {
        let wonder = r.wonders.get_mut(key).unwrap();
        wonder.requirements = Default::default();
        wonder.placement.clear();
    }
    r
}

fn complete_slot_wonder(s: &mut Simulator, city: CityId, plot: PlotId, kind: WonderKind) {
    complete_physical(
        s,
        city,
        Production::Wonder {
            kind,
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
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Greece));
    player.leader = Some(LeaderKind::Pericles);

    let (home, home_plots) = found_city(&mut s);
    ready_end(&mut s, A);
    s.execute(A, Command::EndTurn).unwrap();
    let (away, away_plots) = found_city_as(&mut s, b);
    ready_end(&mut s, b);
    s.execute(b, Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(&mut s);
    engine::transfer_city(&s.rules, &mut s.game, away, A).unwrap();

    complete_slot_wonder(&mut s, home, home_plots[0], WonderKind::Alhambra);
    complete_slot_wonder(&mut s, away, away_plots[0], WonderKind::ForbiddenCity);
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
        grant(sim, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
        set(
            sim,
            &[
                PolicyKind::Agoge,
                PolicyKind::Bastions,
                PolicyKind::Aesthetics,
                PolicyKind::Inspiration,
            ],
        );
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

    for (sim, expected) in [
        (&mut s, PolicyKind::Agoge),
        (&mut replay, PolicyKind::Agoge),
        (&mut legacy, PolicyKind::Inspiration),
    ] {
        sim.execute(
            A,
            Command::SetGovernment {
                government: GovernmentKind::MerchantRepublic,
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
    s.game.world.victory_conditions = VictoryConditions::from_enabled([VictoryKind::Score]);
    let player = s.game.players.get_mut(A).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
    player.leader = Some(LeaderKind::Trajan);
    let (city, plots) = found_city(&mut s);
    for (kind, plot) in [
        WonderKind::BigBen,
        WonderKind::PotalaPalace,
        WonderKind::ForbiddenCity,
        WonderKind::Alhambra,
    ]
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
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    set(
        &mut s,
        &[
            PolicyKind::Agoge,
            PolicyKind::Bastions,
            PolicyKind::Aesthetics,
            PolicyKind::Caravansaries,
            PolicyKind::DiplomaticLeague,
            PolicyKind::Inspiration,
        ],
    );
    s.game.players.get_mut(A).unwrap().gold.set_cents(50_000);
    s.execute(
        A,
        Command::SetGovernment {
            government: GovernmentKind::MerchantRepublic,
        },
    )
    .unwrap();
    let loadout = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
    assert_eq!(loadout.slots, [1, 1, 1, 1]);
    assert_eq!(
        loadout.current,
        BTreeSet::from([
            PolicyKind::Agoge,
            PolicyKind::DiplomaticLeague,
            PolicyKind::Inspiration
        ])
    );
}

#[test]
fn destroying_a_completed_wonder_detaches_its_policy_slot_grant() {
    let mut s = fixture(slot_wonder_rules());
    let (city, plots) = found_city(&mut s);
    let plot = plots[0];
    complete_slot_wonder(&mut s, city, plot, WonderKind::ForbiddenCity);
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
    vegetation_fixture::advance_climate_to(&s.rules, &mut s.game, 7);

    for sim in [&s, &direct] {
        assert!(
            !sim.game
                .world
                .wonders
                .contains_key(&WonderKind::ForbiddenCity)
        );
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
    for key in [PolicyKind::ColonialOffices, PolicyKind::ColonialTaxes] {
        rules
            .policies
            .insert(key, rules.policies[PolicyKind::Caravansaries].clone());
    }
    let mut s = fixture(rules);
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    for (_, p) in s.game.players.iter_mut() {
        p.civics.insert(CivicId::PoliticalPhilosophy);
        p.government = Some(GovernmentKind::Oligarchy);
        p.diplomatic_favor = 1000;
    }
    set(
        &mut s,
        &[
            PolicyKind::Agoge,
            PolicyKind::Bastions,
            PolicyKind::Aesthetics,
            PolicyKind::Caravansaries,
        ],
    );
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
            target: Target::Government(GovernmentKind::Oligarchy),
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
    set(
        &mut s,
        &[
            PolicyKind::Agoge,
            PolicyKind::Bastions,
            PolicyKind::Aesthetics,
            PolicyKind::Caravansaries,
            PolicyKind::ColonialOffices,
        ],
    );
    s.game.players.get_mut(A).unwrap().gold.set_cents(50_000);
    assert!(assert_configuration_choices(&s).is_none());
    s.game.turn += 1;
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
    s.game.players.get_mut(A).unwrap().free_configuration = false;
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
    set(
        &mut s,
        &[
            PolicyKind::Agoge,
            PolicyKind::Bastions,
            PolicyKind::Aesthetics,
            PolicyKind::Caravansaries,
        ],
    );
    assert!(ordinary_content::policy_effects_enabled(
        &s.rules, &s.game, A
    ));
}

#[test]
fn no_civics_does_not_hide_an_unconditional_custom_policy_repair() {
    let mut r = rules();
    r.policies.get_mut(PolicyKind::Agoge).unwrap().requirements = Default::default();
    let mut s = fixture(r);
    assert!(s.game.players.get(A).unwrap().civics.is_empty());
    assert!(
        s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    let rng = serde_json::to_vec(&s.game.rng).unwrap();
    set(&mut s, &[PolicyKind::Agoge]);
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
        .get_mut(PolicyKind::Agoge)
        .unwrap()
        .eligibility
        .unsupported_reason = Some("custom unsupported clause".into());
    let mut s = fixture(r);
    let before = serde_json::to_vec(&s.game).unwrap();
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, PlayerId(9999), PolicyKind::Survey),
        Err("unknown policy player".into())
    );
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, PolicyKind::Survey),
        Err("unknown policy".into())
    );
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, PolicyKind::Agoge),
        Err("policy research or resource requirements unmet".into())
    );
    assert_eq!(before, serde_json::to_vec(&s.game).unwrap());
    grant(&mut s, &ResearchKey::Civic(CivicId::CodeOfLaws), true);
    let reason = "unsupported policy: custom unsupported clause";
    let before = serde_json::to_vec(&s.game).unwrap();
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, PolicyKind::Agoge),
        Err(reason.into())
    );
    let view = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
    assert_eq!(
        view.cards
            .iter()
            .find(|c| c.key == PolicyKind::Agoge)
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
            government: GovernmentKind::MerchantRepublic,
        },
    )
    .unwrap();
    s.game.turn += 1;
    s.execute(
        A,
        Command::SetGovernment {
            government: GovernmentKind::Chiefdom,
        },
    )
    .unwrap();
    assert!(s.game.players.get(A).unwrap().in_anarchy());
    let before = serde_json::to_vec(&s.game).unwrap();
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, PolicyKind::Survey),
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
                    government::government_configuration_quote(&s.rules, &s.game, A, government)
                        .unwrap();
                Some((government, quote))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(view.government_options(), advertised);
    for &government in GovernmentKind::ALL {
        let command = Command::SetGovernment { government };
        let selectable = space.contains(&command);
        assert_eq!(view.allows(&command).unwrap(), selectable, "{command:?}");
        assert_eq!(s.validate(A, &command).is_ok(), selectable, "{command:?}");
        assert_eq!(
            view.government_option(government).as_ref(),
            advertised
                .iter()
                .find_map(|(key, quote)| (*key == government).then_some(quote)),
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
        &[PolicyKind::Agoge],
        &[PolicyKind::Agoge, PolicyKind::Agoge],
        &[PolicyKind::Aesthetics, PolicyKind::Caravansaries],
        &[PolicyKind::Aesthetics, PolicyKind::Agoge],
        &[PolicyKind::Caravansaries, PolicyKind::Bastions],
        &[
            PolicyKind::Agoge,
            PolicyKind::Aesthetics,
            PolicyKind::Caravansaries,
        ],
        &[PolicyKind::Survey, PolicyKind::Aesthetics],
    ] {
        let policies: Vec<_> = cards.to_vec();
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
    assert!(grant(
        &mut s,
        &ResearchKey::Civic(CivicId::CodeOfLaws),
        true
    ));
    let repair = assert_configuration_choices(&s).unwrap();
    assert_eq!(repair.quote.gold_cost, 0);
    assert!(repair.quote.free_opportunity && repair.quote.repair_required);

    set(&mut s, &[PolicyKind::Agoge, PolicyKind::Aesthetics]);
    finish_round(&mut s);
    let fee = government::policy_unlock_quote(&s.rules, &s.game, A)
        .unwrap()
        .gold_cost;
    s.game.players.get_mut(A).unwrap().gold.set_cents(fee);
    assert!(assert_configuration_choices(&s).is_none());
    s.execute(A, Command::UnlockPolicies).unwrap();
    let replacement = assert_configuration_choices(&s).unwrap();
    assert_eq!(replacement.quote, quote(&s, Kind::Policies));
    assert_eq!(replacement.quote.gold_cost, 0);
    set(&mut s, &[PolicyKind::Bastions, PolicyKind::Aesthetics]);
    s.execute(A, government_order(GovernmentKind::MerchantRepublic))
        .unwrap();
    s.game.turn += 1;
    s.execute(A, government_order(GovernmentKind::Chiefdom))
        .unwrap();
    assert!(s.game.players.get(A).unwrap().in_anarchy());
    assert!(assert_configuration_choices(&s).is_none());
    assert!(s.player_view().unwrap().government_options().is_empty());
}

fn stock_configuration_fixture() -> Simulator {
    let mut s = fixture(Ruleset::stock());
    assert!(grant(
        &mut s,
        &ResearchKey::Civic(CivicId::CodeOfLaws),
        true
    ));
    assert!(grant(
        &mut s,
        &ResearchKey::Civic(CivicId::PoliticalPhilosophy),
        true
    ));
    for actor in [A, PlayerId(1)] {
        ready_end(&mut s, actor);
    }
    s
}

fn government_order(key: GovernmentKind) -> Command {
    Command::SetGovernment { government: key }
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
    if s.game
        .players
        .get(A)
        .unwrap()
        .civic_research
        .selected
        .is_none()
    {
        s.game.players.get_mut(A).unwrap().civic_research.selected =
            Some(ResearchKey::Civic(CivicId::Craftsmanship));
    }
    s.execute(A, Command::EndTurn).unwrap();
    s.execute(PlayerId(1), Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(s);
}

#[test]
fn stock_first_adoption_and_idle_civic_access_are_distinct() {
    let mut s = stock_configuration_fixture();
    let p = s.game.players.get_mut(A).unwrap();
    p.free_configuration = false;
    p.government = None;
    p.government_history.clear();
    let snapshot = s.snapshot_json().unwrap();
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(s.game.players.get(A).unwrap().active_government(), None);
    s.execute(A, government_order(GovernmentKind::Chiefdom))
        .unwrap();
    assert_eq!(
        s.game.players.get(A).unwrap().active_government(),
        Some(GovernmentKind::Chiefdom)
    );
    assert!(!s.game.players.get(A).unwrap().free_configuration);
    let fill = first_policy_order(&s);
    s.execute(A, fill).unwrap();
    reject_pure(&mut s, government_order(GovernmentKind::Autocracy));

    s.execute(A, Command::EndTurn).unwrap();
    s.game.players.get_mut(A).unwrap().civic_research.selected = None;
    s.execute(PlayerId(1), Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(&mut s);
    assert!(s.game.players.get(A).unwrap().free_configuration);
    assert!(
        s.player_view()
            .unwrap()
            .government_option(GovernmentKind::Autocracy)
            .is_some()
    );
}

#[test]
fn stock_legacy_snapshot_uses_its_civic_unlock_for_old_destinations() {
    let mut s = stock_configuration_fixture();
    set(&mut s, &[PolicyKind::Discipline, PolicyKind::UrbanPlanning]);
    finish_round(&mut s);
    let snapshot = s.snapshot_json().unwrap();
    let mut old: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    old["game"]["players"]["slots"][0]["free_government_destinations"] =
        serde_json::json!(["autocracy"]);
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &old.to_string()).unwrap();
    reject_pure(&mut restored, Command::UnlockPolicies);
    restored
        .execute(A, government_order(GovernmentKind::Oligarchy))
        .unwrap();
    assert!(restored.game.players.get(A).unwrap().free_configuration);
}

#[test]
fn stock_age_transition_grants_access_on_the_owners_culture_settlement() {
    use c6_sim::environment::Age;

    let mut s = stock_configuration_fixture();
    set(&mut s, &[PolicyKind::Discipline, PolicyKind::UrbanPlanning]);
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
