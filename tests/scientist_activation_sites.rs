//! Independent public-prose approximation; these are simulator contract tests.
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::systems::SystemCommand;
use c6_sim::{
    action_space::ActionFamily,
    culture::{
        self, Command as CultureCommand, Person, PersonLocation, Slot, Target, Work, WorkKind,
    },
    diplomacy::{Alliance, AllianceKind, Terms, Treaty},
    engine::{Command, Error, Simulator},
    ids::*,
    model::*,
    production::ConstructionStatus,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;
const ACTOR: PlayerId = PlayerId(0);
const HOST: PlayerId = PlayerId(1);
fn fixture(key: &str, foreign: bool) -> (Simulator, CityId, DistrictId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    for actor in [ACTOR, HOST] {
        sim.game.active_player = actor;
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
                name: format!("Site {actor:?}"),
            },
        )
        .unwrap();
    }
    sim.game.active_player = ACTOR;
    let owner = if foreign { HOST } else { ACTOR };
    let city = sim.game.players.get(owner).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| *p != center && sim.game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    let district = sim.game.districts.insert(District {
        city,
        plot,
        kind: if foreign { "campus" } else { "theater_square" }.into(),
        buildings: if foreign {
            Default::default()
        } else {
            ["amphitheater".into(), "archaeological_museum".into()].into()
        },
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(plot).unwrap().district = Some(district);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .insert(plot);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .insert(center);
    sim.game.players.get_mut(ACTOR).unwrap().met.insert(HOST);
    sim.game.systems.culture.people.push(Person {
        definition: key.into(),
        owner: ACTOR,
        charges: 1,
        activations: 0,
        charge_grants: Default::default(),
        location: PersonLocation::OnMap {
            plot,
            movement: c6_sim::MovementPoints::from_whole(4),
            embarked: false,
        },
    });
    // Settle callbacks/knowledge for the explicitly installed fixture infrastructure.
    sim.execute(
        ACTOR,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    sim.game.players.get_mut(ACTOR).unwrap().research.selected = None;
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .civic_research
        .selected = None;
    (sim, city, district)
}
fn borders(sim: &mut Simulator, from: PlayerId, to: PlayerId) {
    sim.game.systems.diplomacy.treaties.push(Treaty {
        agreement: 0,
        from,
        to,
        terms: Terms {
            open_borders: true,
            ..Default::default()
        },
        until: sim.game.turn + 30,
    });
}
fn command(target: Target) -> Command {
    Command::System(SystemCommand::Culture(CultureCommand::Activate {
        person: 0,
        target,
    }))
}
fn options(sim: &Simulator) -> Vec<CultureCommand> {
    let mut view = visibility::observe_with_rules(&sim.rules, &sim.game, ACTOR).unwrap();
    view.domains.tactics = None;
    view.domains.diplomacy = None;
    culture::action_options(&sim.rules, &view)
        .into_iter()
        .flat_map(|family| match family.choices {
            ActionFamily::Culture(c) => c,
            _ => vec![],
        })
        .filter(|c| matches!(c, CultureCommand::Activate { person: 0, .. }))
        .collect()
}
fn rejected(sim: &mut Simulator, target: Target) {
    let before = sim.snapshot_json().unwrap();
    let activation = command(target);
    let error = Error::Invalid("culture command prerequisites unmet or ability unsupported".into());
    assert_eq!(sim.validate(ACTOR, &activation), Err(error.clone()));
    assert_eq!(sim.execute(ACTOR, activation).unwrap_err(), error);
    assert_eq!(sim.snapshot_json().unwrap(), before);
}
fn artifact(sim: &mut Simulator, city: CityId, index: u8) {
    sim.game.systems.culture.works.push(Work {
        name: format!("Artifact {index}"),
        creator: "other_creator".into(),
        kind: WorkKind::Artifact,
        era: Era::Ancient,
        origin: HOST,
        location: Slot {
            city,
            building: "archaeological_museum".into(),
            index,
        }.into(),
    });
}
#[test]
fn mead_foreign_site_credits_actor_and_never_completes_host_production() {
    for kind in ["campus", "seowon", "observatory"] {
        let (mut sim, city, district) = fixture("margaret_mead", true);
        sim.game.districts.get_mut(district).unwrap().kind = kind.into();
        borders(&mut sim, HOST, ACTOR);
        sim.game.cities.get_mut(city).unwrap().production =
            Some(Production::Unit("warrior".into()));
        // An already-ready host item must remain pending, even though Mead targets its city.
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .production_bank
            .investments
            .push(c6_sim::production::ProductionInvestment {
                item: Production::Unit("warrior".into()),
                invested: 1_000_000,
                completion_overflow: None,
                upfront_resources: Default::default(),
                pending_unit_carbon_payer: None,
                started_turn: sim.game.turn,
            });
        let host = serde_json::to_value(sim.game.players.get(HOST).unwrap()).unwrap();
        let host_city = serde_json::to_value(sim.game.cities.get(city).unwrap()).unwrap();
        let rng = serde_json::to_value((
            &sim.game.rng,
            &sim.game.systems.culture.people_effects.race_rng,
        ))
        .unwrap();
        let before = sim.snapshot_json().unwrap();
        let choices = options(&sim);
        assert!(choices.contains(&CultureCommand::Activate {
            person: 0,
            target: Target::District(district)
        }));
        assert!(choices.contains(&CultureCommand::Activate {
            person: 0,
            target: Target::City(city)
        }));
        let activation = command(Target::City(city));
        sim.validate(ACTOR, &activation).unwrap();
        assert_eq!(before, sim.snapshot_json().unwrap());
        let science = sim.game.players.get(ACTOR).unwrap().research.overflow;
        let culture = sim.game.players.get(ACTOR).unwrap().civic_research.overflow;
        let report = sim.execute(ACTOR, activation).unwrap();
        assert!(
            report
                .events
                .iter()
                .any(|event| event == "culture action completed")
        );
        assert_eq!(
            sim.game.players.get(ACTOR).unwrap().research.overflow,
            science + 100_000
        );
        assert_eq!(
            sim.game.players.get(ACTOR).unwrap().civic_research.overflow,
            culture + 100_000
        );
        assert_eq!(
            serde_json::to_value(sim.game.players.get(HOST).unwrap()).unwrap(),
            host
        );
        assert_eq!(
            serde_json::to_value(sim.game.cities.get(city).unwrap()).unwrap(),
            host_city
        );
        assert_eq!(
            serde_json::to_value((
                &sim.game.rng,
                &sim.game.systems.culture.people_effects.race_rng
            ))
            .unwrap(),
            rng
        );
        assert_eq!(sim.game.systems.culture.people[0].charges, 0);
        assert_eq!(sim.game.systems.culture.people[0].activations, 1);
        assert!(sim.game.systems.culture.people[0].on_map().is_none());
        rejected(&mut sim, Target::District(district));
    }
}
#[test]
fn mead_rejects_implicit_reverse_expired_hostile_and_nonphysical_sites() {
    let (mut sim, city, district) = fixture("margaret_mead", true);
    assert!(options(&sim).is_empty()); // Early-era entry alone is insufficient.
    rejected(&mut sim, Target::District(district));
    borders(&mut sim, ACTOR, HOST);
    assert!(options(&sim).is_empty());
    rejected(&mut sim, Target::District(district));
    borders(&mut sim, HOST, ACTOR);
    assert!(!options(&sim).is_empty());
    sim.game.diplomacy.relation_mut(ACTOR, HOST).at_war = true;
    rejected(&mut sim, Target::District(district));
    assert!(options(&sim).is_empty());
    sim.game.diplomacy.relation_mut(ACTOR, HOST).at_war = false;
    sim.game
        .systems
        .diplomacy
        .treaties
        .last_mut()
        .unwrap()
        .until = sim.game.turn;
    rejected(&mut sim, Target::District(district));
    assert!(options(&sim).is_empty());
    sim.game
        .systems
        .diplomacy
        .treaties
        .last_mut()
        .unwrap()
        .until = sim.game.turn + 30;
    let plot = sim.game.districts.get(district).unwrap().plot;
    let center = sim.game.cities.get(city).unwrap().plot;
    rejected(&mut sim, Target::Plot(center));
    let own = sim.game.players.get(ACTOR).unwrap().cities[0];
    rejected(&mut sim, Target::City(own));
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    rejected(&mut sim, Target::Plot(plot));
    assert!(options(&sim).is_empty());
    sim.game.districts.get_mut(district).unwrap().pillaged = false;
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
    rejected(&mut sim, Target::District(district));
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Complete;
    sim.game.systems.culture.people[0].location = PersonLocation::OnMap {
        plot: center,
        movement: c6_sim::MovementPoints::from_whole(4),
        embarked: false,
    };
    rejected(&mut sim, Target::District(district));
    rejected(&mut sim, Target::City(city));
    assert!(options(&sim).is_empty());
}
#[test]
fn mary_counts_current_local_inventory_and_keeps_empire_artifact_tourism() {
    for count in [1u8, 2] {
        let (mut sim, city, district) = fixture("mary_leakey", false);
        assert!(options(&sim).is_empty());
        rejected(&mut sim, Target::District(district));
        for index in 0..count {
            artifact(&mut sim, city, index);
        }
        assert!(!options(&sim).is_empty());
        sim.game
            .districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged("archaeological_museum", true);
        assert!(!options(&sim).is_empty());
        sim.game
            .districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged("archaeological_museum", false);
        let before = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
        assert_eq!(options(&sim), options(&restored));
        let tourism = culture::tourism_with_rules(&sim.rules, &sim.game, ACTOR);
        let rng = serde_json::to_value((
            &sim.game.rng,
            &sim.game.systems.culture.people_effects.race_rng,
        ))
        .unwrap();
        let science = sim.game.players.get(ACTOR).unwrap().research.overflow;
        sim.execute(ACTOR, command(Target::District(district)))
            .unwrap();
        assert_eq!(
            sim.game.players.get(ACTOR).unwrap().research.overflow,
            science + i32::from(count) * 35_000
        );
        assert_eq!(sim.game.systems.culture.people[0].charges, 0);
        assert_eq!(sim.game.systems.culture.people[0].activations, 1);
        assert!(culture::tourism_with_rules(&sim.rules, &sim.game, ACTOR) >= tourism * 3);
        assert_eq!(
            serde_json::to_value((
                &sim.game.rng,
                &sim.game.systems.culture.people_effects.race_rng
            ))
            .unwrap(),
            rng
        );
    }
}
#[test]
fn missing_private_domains_and_current_inventory_changes_fail_closed() {
    let (mut sim, city, district) = fixture("mary_leakey", false);
    artifact(&mut sim, city, 0);
    let before = sim.snapshot_json().unwrap();
    let mut view = visibility::observe_with_rules(&sim.rules, &sim.game, ACTOR).unwrap();
    view.domains
        .culture
        .as_mut()
        .unwrap()
        .actions
        .as_mut()
        .unwrap()
        .activation_sites
        .clear();
    assert!(culture::action_options(&sim.rules, &view).into_iter().all(|f| !matches!(f.choices, ActionFamily::Culture(ref commands) if commands.iter().any(|c|matches!(c,CultureCommand::Activate {person:0,..})))));
    view.domains.culture = None;
    assert!(culture::action_options(&sim.rules, &view).is_empty());
    assert_eq!(before, sim.snapshot_json().unwrap());
    if let c6_sim::culture::WorkLocation::Slotted(slot) = &mut sim.game.systems.culture.works[0].location { slot.city = sim.game.players.get(HOST).unwrap().cities[0]; }
    assert!(options(&sim).is_empty());
    rejected(&mut sim, Target::District(district));
    if let c6_sim::culture::WorkLocation::Slotted(slot) = &mut sim.game.systems.culture.works[0].location { slot.city = city; }
    assert!(!options(&sim).is_empty());
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    assert!(options(&sim).is_empty());
}
#[test]
fn mead_alliance_support_and_snapshot_continuation() {
    let (mut sim, _city, district) = fixture("margaret_mead", true);
    sim.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(ACTOR, HOST),
        Alliance {
            a: ACTOR,
            b: HOST,
            kind: AllianceKind::Research,
            experience: 0,
            until: sim.game.turn + 30,
            boost_elapsed: 0,
        },
    );
    assert!(!options(&sim).is_empty());
    let before = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    assert_eq!(options(&sim), options(&restored));
    sim.execute(ACTOR, command(Target::District(district)))
        .unwrap();
    restored
        .execute(ACTOR, command(Target::District(district)))
        .unwrap();
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
}

#[test]
fn mead_suzerain_qualifies_but_other_city_state_and_own_campus_do_not() {
    let (mut sim, city, district) = fixture("margaret_mead", true);
    sim.game.players.get_mut(HOST).unwrap().kind = PlayerKind::CityState;
    assert!(options(&sim).is_empty());
    rejected(&mut sim, Target::City(city));
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .envoys
        .insert(HOST, 3);
    assert_eq!(c6_sim::diplomacy::suzerain(&sim.game, HOST), Some(ACTOR));
    assert!(!options(&sim).is_empty());
    sim.execute(ACTOR, command(Target::District(district)))
        .unwrap();
    let (mut sim, city, district) = fixture("margaret_mead", false);
    sim.game.districts.get_mut(district).unwrap().kind = "campus".into();
    assert!(options(&sim).is_empty());
    rejected(&mut sim, Target::City(city));
}
#[test]
fn mead_visible_current_site_facts_are_bounded_and_missing_facts_fail_closed() {
    let (mut sim, _city, district) = fixture("margaret_mead", true);
    borders(&mut sim, HOST, ACTOR);
    let plot = sim.game.districts.get(district).unwrap().plot;
    let before = sim.snapshot_json().unwrap();
    for _ in 0..3 {
        assert!(!options(&sim).is_empty());
    }
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let view = visibility::observe_with_rules(&sim.rules, &sim.game, ACTOR).unwrap();
    let sites = &view
        .domains
        .culture
        .unwrap()
        .actions
        .unwrap()
        .activation_sites;
    assert_eq!(sites.len(), 1);
    assert_eq!(sites[&plot].artifacts, 0);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .remove(&plot);
    assert!(options(&sim).is_empty());
    // Observation hides infrastructure; authoritative execution still knows the occupied site.
    assert!(
        sim.validate(ACTOR, &command(Target::District(district)))
            .is_ok()
    );
}
#[test]
fn mary_uses_any_valid_city_slot_and_work_move_changes_options_immediately() {
    let (mut sim, city, district) = fixture("mary_leakey", false);
    artifact(&mut sim, city, 0);
    if let c6_sim::culture::WorkLocation::Slotted(slot) = &mut sim.game.systems.culture.works[0].location { slot.building = "palace".into(); }
    assert!(!options(&sim).is_empty());
    sim.game.systems.culture.destroyed_works.insert(0);
    assert!(options(&sim).is_empty());
    rejected(&mut sim, Target::District(district));
    sim.game.systems.culture.destroyed_works.remove(&0);
    // Keep the match active after transferring the second capital so the Great Work can move.
    sim.game.world.victory_conditions = VictoryConditions::from_enabled(
        VictoryKind::ALL
            .into_iter()
            .filter(|&kind| kind != VictoryKind::Domination),
    );
    let other = sim.game.players.get(HOST).unwrap().cities[0];
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, other, ACTOR).unwrap();
    let other_plot = sim
        .game
        .cities
        .get(other)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| sim.game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    let other_district = sim.game.districts.insert(District {
        city: other,
        plot: other_plot,
        kind: "theater_square".into(),
        buildings: ["archaeological_museum".into()].into(),
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(other)
        .unwrap()
        .districts
        .push(other_district);
    sim.game.board.get_mut(other_plot).unwrap().district = Some(other_district);
    artifact(&mut sim, other, 1);
    artifact(&mut sim, other, 2);

    sim.execute(
        ACTOR,
        Command::System(SystemCommand::Culture(CultureCommand::MoveWork {
            work: 0,
            to: Slot {
                city: other,
                building: "archaeological_museum".into(),
                index: 0,
            },
        })),
    )
    .unwrap();
    assert!(options(&sim).is_empty());
    rejected(&mut sim, Target::District(district));
    sim.execute(
        ACTOR,
        Command::System(SystemCommand::Culture(CultureCommand::MoveWork {
            work: 0,
            to: Slot {
                city,
                building: "palace".into(),
                index: 0,
            },
        })),
    )
    .unwrap();
    assert!(!options(&sim).is_empty());
    sim.game.districts.get_mut(district).unwrap().kind = "acropolis".into();
    let center = sim.game.cities.get(city).unwrap().plot;
    rejected(&mut sim, Target::Plot(center));
    sim.execute(
        ACTOR,
        command(Target::Plot(sim.game.districts.get(district).unwrap().plot)),
    )
    .unwrap();
    let tourism = culture::tourism_sources(&sim.rules, &sim.game, ACTOR).secular;
    artifact(&mut sim, city, 0);
    assert_eq!(
        culture::tourism_sources(&sim.rules, &sim.game, ACTOR).secular - tourism,
        900
    );
}
#[test]
fn mead_research_completion_yields_next_external_decision() {
    let (mut sim, _city, district) = fixture("margaret_mead", true);
    borders(&mut sim, HOST, ACTOR);
    sim.execute(
        ACTOR,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    sim.execute(
        ACTOR,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
    sim.execute(ACTOR, command(Target::District(district)))
        .unwrap();
    let player = sim.game.players.get(ACTOR).unwrap();
    assert!(player.technologies.contains("pottery"));
    assert!(player.civics.contains("code_of_laws"));
    assert!(player.research.selected.is_none());
    assert!(player.civic_research.selected.is_none());
    assert!(
        sim.decision()
            .mandatory
            .contains(&c6_sim::engine::Obligation::Research)
    );
    assert!(
        sim.decision()
            .mandatory
            .contains(&c6_sim::engine::Obligation::Civic)
    );
    // Code of Laws also yields an explicit policy configuration decision.
    configuration_fixture::repair(&mut sim, ACTOR);
    assert!(
        sim.validate(
            ACTOR,
            &Command::ChooseResearch {
                technology: "animal_husbandry".into()
            }
        )
        .is_ok()
    );
    assert!(sim.game.flow.pending_events.is_empty());
}

#[test]
fn mary_foreign_wrong_family_unbuilt_and_pillaged_sites_reject_but_pillaged_inventory_counts() {
    let (mut sim, city, district) = fixture("mary_leakey", false);
    artifact(&mut sim, city, 0);
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
    rejected(&mut sim, Target::District(district));
    assert!(options(&sim).is_empty());
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Complete;
    sim.game.districts.get_mut(district).unwrap().kind = "campus".into();
    rejected(&mut sim, Target::City(city));
    sim.game.districts.get_mut(district).unwrap().kind = "theater_square".into();
    sim.game.cities.get_mut(city).unwrap().owner = HOST;
    rejected(&mut sim, Target::District(district));
    assert!(options(&sim).is_empty());
    sim.game.cities.get_mut(city).unwrap().owner = ACTOR;
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    rejected(&mut sim, Target::District(district));
    sim.game.districts.get_mut(district).unwrap().pillaged = false;
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("archaeological_museum", true);
    let science = sim.game.players.get(ACTOR).unwrap().research.overflow;
    assert!(!options(&sim).is_empty());
    sim.execute(ACTOR, command(Target::District(district)))
        .unwrap();
    assert_eq!(
        sim.game.players.get(ACTOR).unwrap().research.overflow,
        science + 35_000
    );
}

#[test]
fn contextual_sites_follow_installed_custom_replacement_metadata() {
    use c6_sim::civilization::{ContentKind, UniqueContent};
    for (person, family, foreign) in [
        ("margaret_mead", "campus", true),
        ("mary_leakey", "theater_square", false),
    ] {
        let (mut sim, city, district) = fixture(person, foreign);
        if foreign {
            borders(&mut sim, HOST, ACTOR);
        } else {
            artifact(&mut sim, city, 0);
        }
        let actual = "fixture_contextual_replacement";
        let rules = Arc::make_mut(&mut sim.rules);
        rules
            .districts
            .insert(actual.into(), rules.districts[family].clone());
        rules.unique_content.insert(
            actual.into(),
            UniqueContent {
                kind: ContentKind::District,
                civilization: None,
                leader: None,
                constructible: true,
                replaces: Some(family.into()),
            },
        );
        sim.game.districts.get_mut(district).unwrap().kind = actual.into();
        let plot = sim.game.districts.get(district).unwrap().plot;
        let view = visibility::observe_with_rules(&sim.rules, &sim.game, ACTOR).unwrap();
        assert_eq!(
            view.domains
                .culture
                .unwrap()
                .actions
                .unwrap()
                .activation_sites[&plot]
                .family,
            family
        );
        assert!(!options(&sim).is_empty());
        assert!(
            sim.validate(ACTOR, &command(Target::District(district)))
                .is_ok()
        );
        // The physical district key is unchanged: editing installed metadata alone
        // must immediately change observed options and authoritative admission.
        Arc::make_mut(&mut sim.rules)
            .unique_content
            .get_mut(actual)
            .unwrap()
            .replaces = Some("commercial_hub".into());
        let view = visibility::observe_with_rules(&sim.rules, &sim.game, ACTOR).unwrap();
        assert_eq!(
            view.domains
                .culture
                .unwrap()
                .actions
                .unwrap()
                .activation_sites[&plot]
                .family,
            "commercial_hub"
        );
        assert!(options(&sim).is_empty());
        rejected(&mut sim, Target::District(district));
        Arc::make_mut(&mut sim.rules)
            .unique_content
            .get_mut(actual)
            .unwrap()
            .replaces = Some(family.into());
        sim.execute(ACTOR, command(Target::District(district)))
            .unwrap();
        assert_eq!(sim.game.systems.culture.people[0].charges, 0);
    }
}
