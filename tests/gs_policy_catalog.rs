//! Independent approximate GS stock catalog; no base-game or native-parity claim.
use c6_sim::{
    Command, Simulator, action_space,
    engine::Obligation,
    ids::PlayerId,
    ordinary_content::{self, CityCondition, PolicyEffect},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
    yields::Yields,
};
use std::sync::Arc;

const A: PlayerId = PlayerId(0);
const REMOVED: &str = "Meritocracy was removed in Rise and Fall and Gathering Storm; unavailable in the stock GS-oriented profile";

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
