//! Independent approximate GS stock catalog; no base-game or native-parity claim.
use c6_sim::{
    Command, Simulator, action_space,
    culture::{self, Class, Payment},
    engine::{Error, Obligation},
    ids::PlayerId,
    ordinary_content::{self, CityCondition, PolicyEffect},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
    yields::Yields,
};
use std::sync::Arc;

const A: PlayerId = PlayerId(0);
const REMOVED: &str = "Meritocracy was removed in Rise and Fall and Gathering Storm; unavailable in the stock GS-oriented profile";
const CLOSED_RACE: &str = "policy requires an open Great Person race";

fn fixture(rules: Ruleset) -> Simulator {
    let mut game = new_game(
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
    let p = game.players.get_mut(A).unwrap();
    p.civics
        .extend(["code_of_laws", "civil_service"].map(str::to_owned));
    p.free_configuration = true;
    Simulator::new(Arc::new(rules), game).unwrap()
}

fn command(economic: &str) -> Command {
    Command::SetPolicies {
        policies: vec!["discipline".into(), economic.into()],
    }
}

fn found_city(s: &mut Simulator) -> c6_sim::ids::CityId {
    let found = s
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
        .unwrap();
    s.execute(A, found).unwrap();
    s.game.players.get(A).unwrap().cities[0]
}

fn unlock_policy(s: &mut Simulator, actor: PlayerId, policy: &str) {
    let civic = s.rules.policies[policy].requirements.civic.clone().unwrap();
    s.game.players.get_mut(actor).unwrap().civics.insert(civic);
}

fn skip_people(s: &mut Simulator, class: Class, keep: Option<&str>) {
    s.game.systems.culture.skipped.extend(
        culture::roster()
            .iter()
            .filter(|person| person.class == class && Some(person.id.as_str()) != keep)
            .map(|person| person.id.clone()),
    );
}

fn recruit(s: &mut Simulator, class: Class) {
    let person = culture::candidate(&s.game, class).unwrap();
    let points = culture::recruitment_cost(&s.game, A, person);
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .great_people_points
        .insert(class.key().into(), points);
    s.execute(
        A,
        Command::System(SystemCommand::Culture(culture::Command::Recruit {
            class,
            payment: Payment::Points,
        })),
    )
    .unwrap();
}

#[test]
fn stock_great_person_policies_use_their_documented_race() {
    let rules = Ruleset::stock();
    for (key, class) in [
        ("inspiration", Class::Scientist),
        ("invention", Class::Engineer),
        ("laissez_faire", Class::Merchant),
        ("literary_tradition", Class::Writer),
        ("military_organization", Class::General),
        ("navigation", Class::Admiral),
        ("revelation", Class::Prophet),
        ("symphonies", Class::Musician),
        ("traveling_merchants", Class::Merchant),
    ] {
        let mut s = fixture(rules.clone());
        unlock_policy(&mut s, A, key);
        if key == "laissez_faire" {
            skip_people(&mut s, Class::Admiral, None);
        }
        assert_eq!(
            ordinary_content::policy_allowed(&s.rules, &s.game, A, key),
            Ok(()),
            "{key}"
        );
        skip_people(&mut s, class, None);
        assert_eq!(
            ordinary_content::policy_allowed(&s.rules, &s.game, A, key),
            Err(CLOSED_RACE.into()),
            "{key}"
        );
    }
    let mut s = fixture(rules);
    unlock_policy(&mut s, A, "nobel_prize");
    skip_people(&mut s, Class::Scientist, None);
    skip_people(&mut s, Class::Engineer, None);
    assert_eq!(s.rules.policies["nobel_prize"].name, "Science Foundations");
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, "nobel_prize"),
        Ok(())
    );
}

#[test]
fn final_great_general_disables_slotted_card_until_external_repair() {
    let mut rules = Ruleset::stock();
    rules
        .governments
        .get_mut("chiefdom")
        .unwrap()
        .wildcard_slots = 1;
    let mut s = fixture(rules);
    let policy = "military_organization";
    unlock_policy(&mut s, A, policy);
    let loadout = |economic, wildcard| Command::SetPolicies {
        policies: vec![
            "discipline".into(),
            str::to_owned(economic),
            str::to_owned(wildcard),
        ],
    };
    s.execute(A, loadout("god_king", policy)).unwrap();
    found_city(&mut s);
    let last = culture::candidate(&s.game, Class::General).unwrap();
    skip_people(&mut s, Class::General, Some(&last.id));
    let movement_effect = PolicyEffect::MovementUnit("great_general".into(), 2);
    assert!(
        ordinary_content::active_policy_effects(&s.rules, &s.game, A)
            .any(|effect| effect == &movement_effect)
    );

    recruit(&mut s, Class::General);
    assert!(culture::candidate(&s.game, Class::General).is_none());
    let snapshot = s.snapshot_json().unwrap();
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert!(
        !ordinary_content::active_policy_effects(&s.rules, &s.game, A)
            .any(|effect| effect == &movement_effect)
    );
    assert!(
        ordinary_content::active_policy_keys(&s.rules, &s.game, A).any(|key| key == "god_king")
    );
    let observation = visibility::observe_with_rules(&s.rules, &s.game, A).unwrap();
    assert!(!ordinary_content::observed_policy_active(
        &observation,
        policy
    ));
    let view = observation.domains.ordinary_content.as_ref().unwrap();
    assert!(view.current.contains(policy));
    assert!(view.repair_required);
    assert_eq!(
        view.cards
            .iter()
            .find(|card| card.key == policy)
            .unwrap()
            .unavailable_reason
            .as_deref(),
        Some(CLOSED_RACE)
    );
    let policy_quote = view.policy_quote.as_ref().unwrap();
    assert_eq!(policy_quote.gold_cost, 0);
    assert!(!policy_quote.free_opportunity);
    assert!(view.government_quote.as_ref().unwrap().gold_cost > 0);
    assert!(s.decision().mandatory.contains(&Obligation::PolicyLoadout));
    let space = action_space::from_observation(&s.rules, &observation);
    let expired = loadout("urban_planning", policy);
    let replacement = loadout("god_king", "urban_planning");
    assert!(!space.contains(&expired));
    assert!(space.contains(&replacement));
    assert!(matches!(s.execute(A, expired), Err(Error::Invalid(reason)) if reason == CLOSED_RACE));
    assert_eq!(s.snapshot_json().unwrap(), snapshot);
    s.execute(A, replacement).unwrap();
    assert!(!s.decision().mandatory.contains(&Obligation::PolicyLoadout));
}

#[test]
fn revelation_expires_for_recruiter_while_rivals_can_still_use_it() {
    let mut s = fixture(Ruleset::stock());
    let rival = PlayerId(1);
    let policy = "revelation";
    unlock_policy(&mut s, A, policy);
    unlock_policy(&mut s, rival, policy);
    s.execute(A, command("god_king")).unwrap();
    found_city(&mut s);
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, policy),
        Ok(())
    );
    recruit(&mut s, Class::Prophet);
    assert!(culture::candidate(&s.game, Class::Prophet).is_some());
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, policy),
        Err("policy requires the ability to recruit a Great Prophet".into())
    );
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, rival, policy),
        Ok(())
    );
}

#[test]
fn stock_removed_card_is_observable_but_cannot_be_selected_atomically() {
    let rules = Ruleset::stock();
    let definition = &rules.policies["meritocracy"];
    assert_eq!(
        definition.eligibility.unsupported_reason.as_deref(),
        Some(REMOVED)
    );
    assert!(definition.effects.is_empty());
    let mut s = fixture(rules);
    let before = serde_json::to_vec(&s.game).unwrap();
    let reason = format!("unsupported policy: {REMOVED}");
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, "meritocracy"),
        Err(reason.clone())
    );
    let observation = visibility::observe_with_rules(&s.rules, &s.game, A).unwrap();
    let loadout = observation.domains.ordinary_content.as_ref().unwrap();
    let card = loadout
        .cards
        .iter()
        .find(|c| c.key == "meritocracy")
        .unwrap();
    assert_eq!(card.unavailable_reason.as_deref(), Some(reason.as_str()));
    assert!(
        !action_space::from_observation(&s.rules, &observation).contains(&command("meritocracy"))
    );
    assert!(s.validate(A, &command("meritocracy")).is_err());
    assert!(s.execute(A, command("meritocracy")).is_err());
    // Serialization includes authoritative state and every RNG stream.
    assert_eq!(before, serde_json::to_vec(&s.game).unwrap());
}

#[test]
fn restored_removed_card_has_no_fresh_effects_and_external_policy_repairs_it() {
    let mut s = fixture(Ruleset::stock());
    s.execute(A, command("god_king")).unwrap();
    let city = found_city(&mut s);
    // Model a persisted loadout from an older/custom catalog, without silently dropping it.
    s.game.players.get_mut(A).unwrap().policies = ["discipline", "meritocracy"]
        .map(str::to_owned)
        .into_iter()
        .collect();
    let snapshot = s.snapshot_json().unwrap();
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    let before = serde_json::to_vec(&s.game).unwrap();
    let retained_yields = query::city_yields(&s.rules, &s.game, city);
    assert_eq!(
        ordinary_content::active_policy_effects(&s.rules, &s.game, A).count(),
        s.rules.policies["discipline"].effects.len()
    );
    let observation = visibility::observe_with_rules(&s.rules, &s.game, A).unwrap();
    let loadout = observation.domains.ordinary_content.as_ref().unwrap();
    assert!(loadout.current.contains("meritocracy"));
    assert!(loadout.repair_required);
    assert!(s.decision().mandatory.contains(&Obligation::PolicyLoadout));
    let space = action_space::from_observation(&s.rules, &observation);
    assert!(space.contains(&command("god_king")));
    assert_eq!(before, serde_json::to_vec(&s.game).unwrap());
    let mut without_card = s.game.clone();
    without_card
        .players
        .get_mut(A)
        .unwrap()
        .policies
        .remove("meritocracy");
    assert_eq!(
        retained_yields,
        query::city_yields(&s.rules, &without_card, city)
    );
    let rng = serde_json::to_vec(&s.game.rng).unwrap();
    s.execute(A, command("god_king")).unwrap();
    assert!(
        !s.game
            .players
            .get(A)
            .unwrap()
            .policies
            .contains("meritocracy")
    );
    assert!(!s.decision().mandatory.contains(&Obligation::PolicyLoadout));
    assert_eq!(rng, serde_json::to_vec(&s.game.rng).unwrap());
}

#[test]
fn custom_rules_can_redeclare_retained_key_without_a_runtime_name_exception() {
    let mut rules = Ruleset::stock();
    let card = rules.policies.get_mut("meritocracy").unwrap();
    card.eligibility.unsupported_reason = None;
    // A custom effect, deliberately not a claim to implement base-game Meritocracy.
    card.effects = vec![PolicyEffect::CityYields(
        CityCondition::All,
        Yields {
            culture: 700,
            ..Yields::ZERO
        },
    )];
    let mut s = fixture(rules);
    assert_eq!(
        ordinary_content::policy_allowed(&s.rules, &s.game, A, "meritocracy"),
        Ok(())
    );
    s.execute(A, command("meritocracy")).unwrap();
    let city = found_city(&mut s);
    let enabled = query::city_yields(&s.rules, &s.game, city).culture;
    let mut disabled = s.game.clone();
    disabled
        .players
        .get_mut(A)
        .unwrap()
        .policies
        .remove("meritocracy");
    assert_eq!(
        enabled - query::city_yields(&s.rules, &disabled, city).culture,
        700
    );
    // The installed eligibility declaration still controls this same custom effect.
    Arc::make_mut(&mut s.rules)
        .policies
        .get_mut("meritocracy")
        .unwrap()
        .eligibility
        .unsupported_reason = Some(REMOVED.into());
    assert_eq!(
        query::city_yields(&s.rules, &s.game, city),
        query::city_yields(&s.rules, &disabled, city)
    );
}
