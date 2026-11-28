//! Independent approximate GS stock catalog; no base-game or native-parity claim.
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::action_space::resolves;
use c6_sim::{
    Command, MovementPoints, Simulator,
    culture::{self, Class, Payment},
    engine::{Error, Obligation},
    ids::{PlayerId, PlotId},
    model::{Feature, Terrain},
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
    p.civic_research.selected = None;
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

fn end_turn(s: &mut Simulator) {
    let actor = s.game.active_player;
    loop {
        let view = s.player_view().unwrap();
        if view.obligations().is_empty() {
            break;
        }
        let command = view
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|command| {
                view.obligations()
                    .iter()
                    .any(|need| resolves(need, command))
            })
            .unwrap_or_else(|| panic!("unfilled obligations: {:?}", view.obligations()));
        s.execute(actor, command).unwrap();
    }
    s.execute(actor, Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(s);
}

#[test]
fn military_organization_grants_actual_great_general_movement() {
    let mut rules = Ruleset::stock();
    rules
        .governments
        .get_mut("chiefdom")
        .unwrap()
        .wildcard_slots = 1;
    let mut s = fixture(rules);
    let loadout = |wildcard: &str| Command::SetPolicies {
        policies: ["discipline", "god_king", wildcard]
            .map(str::to_owned)
            .to_vec(),
    };
    let policy = "military_organization";
    unlock_policy(&mut s, A, policy);
    s.execute(A, loadout("urban_planning")).unwrap();
    let capital = found_city(&mut s);
    end_turn(&mut s);
    end_turn(&mut s);
    let origin = s.game.cities.get(capital).unwrap().plot;
    let adjacent: Vec<_> = s
        .game
        .board
        .neighbors(origin)
        .into_iter()
        .filter(|plot| {
            s.game
                .board
                .get(*plot)
                .is_some_and(|tile| !query::is_water(tile))
        })
        .collect();
    let (approach, rough) = adjacent
        .iter()
        .find_map(|&approach| {
            adjacent
                .iter()
                .copied()
                .find(|&plot| s.game.board.distance(approach, plot) == Some(1))
                .map(|rough| (approach, rough))
        })
        .unwrap();
    let spare: Vec<_> = s
        .game
        .board
        .neighbors(origin)
        .into_iter()
        .filter(|plot| {
            ![approach, rough].contains(plot) && !s.game.units.iter().any(|(_, u)| u.plot == *plot)
        })
        .collect();
    let (staging, coast) = (spare[0], spare[1]);
    for id in [approach, rough, staging] {
        let tile = s.game.board.get_mut(id).unwrap();
        tile.terrain = Terrain::Grassland;
        vegetation_fixture::clear_feature(tile);
        tile.feature = (id == rough).then_some(Feature::Woods);
        tile.hills = id != staging;
        assert!(s.game.board.set_river(origin, id, false));
    }
    assert!(s.game.board.set_river(approach, rough, true));
    let tile = s.game.board.get_mut(coast).unwrap();
    tile.terrain = Terrain::Coast;
    vegetation_fixture::clear_feature(tile);
    tile.hills = false;
    visibility::refresh_visibility(&s.rules, &mut s.game);

    let movement = |s: &Simulator, person| culture::person_position(&s.game, person).unwrap().1;
    let points = MovementPoints::from_whole;
    let move_person = |person, to: PlotId| {
        Command::System(SystemCommand::Culture(culture::Command::MovePerson {
            person,
            to,
        }))
    };
    recruit(&mut s, Class::General);
    assert_eq!(movement(&s, 0), points(4));
    s.execute(A, move_person(0, staging)).unwrap();
    s.game.players.get_mut(A).unwrap().free_configuration = true;
    s.execute(A, loadout(policy)).unwrap();
    assert_eq!(movement(&s, 0), points(3));

    recruit(&mut s, Class::General);
    recruit(&mut s, Class::Admiral);
    assert_eq!(movement(&s, 1), points(6));
    assert_eq!(movement(&s, 2), points(4));
    assert!(ordinary_content::active_policy_keys(&s.rules, &s.game, A).any(|key| key == policy));
    let long_step = move_person(1, rough);
    s.execute(A, move_person(1, approach)).unwrap();
    assert_eq!(movement(&s, 1), points(4));
    assert_eq!(
        culture::person_move_cost(&s.rules, &s.game, 1, rough),
        points(5)
    );

    let snapshot = s.snapshot_json().unwrap();
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert_eq!(movement(&s, 1), points(4));
    assert!(
        !s.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&long_step)
    );
    assert!(s.validate(A, &long_step).is_err());

    end_turn(&mut s);
    assert_eq!(movement(&s, 0), points(3));
    assert_eq!(movement(&s, 1), points(4));
    end_turn(&mut s);
    assert_eq!(s.game.active_player, A);
    assert_eq!(movement(&s, 0), points(6));
    assert_eq!(movement(&s, 1), points(6));
    assert_eq!(movement(&s, 2), points(4));
    assert!(
        s.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&long_step)
    );
    assert!(s.validate(A, &long_step).is_ok());
    s.execute(A, long_step).unwrap();
    assert_eq!(movement(&s, 1), points(1));

    s.game.players.get_mut(A).unwrap().free_configuration = true;
    s.execute(A, loadout("urban_planning")).unwrap();
    assert_eq!(movement(&s, 1), points(1));
    end_turn(&mut s);
    end_turn(&mut s);
    assert_eq!(movement(&s, 0), points(4));
    assert_eq!(movement(&s, 1), points(4));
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
    end_turn(&mut s);
    end_turn(&mut s);
    let last = culture::candidate(&s.game, Class::General).unwrap();
    skip_people(&mut s, Class::General, Some(&last.id));
    let movement_effect = PolicyEffect::MovementGreatPerson(Class::General, 2);
    assert!(
        ordinary_content::active_policy_effects(&s.rules, &s.game, A)
            .any(|effect| effect == &movement_effect)
    );

    recruit(&mut s, Class::General);
    assert!(culture::candidate(&s.game, Class::General).is_none());
    assert_eq!(
        culture::person_position(&s.game, 0).unwrap().1,
        MovementPoints::from_whole(4)
    );
    let snapshot = s.snapshot_json().unwrap();
    let mut s = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert!(
        !ordinary_content::active_policy_effects(&s.rules, &s.game, A)
            .any(|effect| effect == &movement_effect)
    );
    assert!(
        ordinary_content::active_policy_keys(&s.rules, &s.game, A).any(|key| key == "god_king")
    );
    assert!(!ordinary_content::active_policy_keys(&s.rules, &s.game, A).any(|key| key == policy));
    let view = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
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
    assert!(view.government_quote.is_none());
    let choices = s.player_view().unwrap();
    assert!(choices.obligations().contains(&Obligation::PolicyLoadout));
    let expired = loadout("urban_planning", policy);
    let replacement = loadout("god_king", "urban_planning");
    assert!(!choices.allows(&expired).unwrap());
    assert!(choices.allows(&replacement).unwrap());
    assert!(matches!(s.execute(A, expired), Err(Error::Invalid(reason)) if reason == CLOSED_RACE));
    assert_eq!(s.snapshot_json().unwrap(), snapshot);
    s.execute(A, replacement).unwrap();
    assert!(
        !s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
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
    let loadout = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
    let card = loadout
        .cards
        .iter()
        .find(|c| c.key == "meritocracy")
        .unwrap();
    assert_eq!(card.unavailable_reason.as_deref(), Some(reason.as_str()));
    assert!(
        !s.player_view()
            .unwrap()
            .allows(&command("meritocracy"))
            .unwrap()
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
    end_turn(&mut s);
    end_turn(&mut s);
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
    let loadout = ordinary_content::policy_loadout(&s.rules, &s.game, A).unwrap();
    assert!(loadout.current.contains("meritocracy"));
    assert!(loadout.repair_required);
    let choices = s.player_view().unwrap();
    assert!(choices.obligations().contains(&Obligation::PolicyLoadout));
    assert!(choices.allows(&command("god_king")).unwrap());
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
    assert!(
        !s.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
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
