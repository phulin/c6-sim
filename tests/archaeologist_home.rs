//! Archaeologist recruitment, home assignment, and collection lifecycle.
use super::owner_activation::next_activation;
use c6_sim::model::DistrictKind;
use c6_sim::{
    culture::{self, Command as Culture, Slot, Work, WorkKind},
    engine::{Command, Currency, Error, Simulator},
    ids::*,
    model::*,
    production,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;
fn fixture(occupied: u8) -> (Simulator, CityId, PlayerId) {
    let rules = Ruleset::stock();
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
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
    let plot = *sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .find(|p| **p != center)
        .unwrap();
    let district = sim.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::TheaterSquare,
        buildings: ["amphitheater".into(), "archaeological_museum".into()].into(),
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(plot).unwrap().district = Some(district);
    let p = sim.game.players.get_mut(actor).unwrap();
    p.civics.insert("natural_history".into());
    p.gold.set_cents(1_000_000);
    p.research.selected = Some("pottery".into());
    p.civic_research.selected = Some("code_of_laws".into());
    sim.game
        .systems
        .culture
        .generated_site_kinds
        .insert(culture::SiteKind::Antiquity);
    for i in 0..occupied {
        artifact(&mut sim.game, city, i, actor);
    }
    (sim, city, actor)
}
fn artifact(game: &mut Game, city: CityId, index: u8, origin: PlayerId) {
    game.systems.culture.works.push(Work {
        name: format!("artifact {index}"),
        creator: "fixture".into(),
        kind: WorkKind::Artifact,
        era: Era::Ancient,
        origin,
        location: slot(city, index).into(),
    });
}
fn slot(city: CityId, index: u8) -> Slot {
    Slot {
        city,
        building: "archaeological_museum".into(),
        index,
    }
}
fn item() -> Production {
    Production::Unit("archaeologist".into())
}
fn purchase(
    sim: &mut Simulator,
    city: CityId,
    actor: PlayerId,
) -> Result<c6_sim::engine::Report, c6_sim::engine::Error> {
    sim.execute(
        actor,
        Command::Purchase {
            city,
            item: item(),
            currency: Currency::Gold,
        },
    )
}
fn unit(sim: &Simulator) -> UnitId {
    *sim.game
        .systems
        .culture
        .archaeologist_museum
        .keys()
        .next()
        .unwrap()
}
fn museum_district(sim: &Simulator, city: CityId) -> DistrictId {
    *sim.game
        .cities
        .get(city)
        .unwrap()
        .districts
        .iter()
        .find(|id| sim.game.districts.get(**id).unwrap().kind == DistrictKind::TheaterSquare)
        .unwrap()
}
#[test]
fn purchases_bind_real_source_capacity_and_block_full_or_active() {
    for occupied in 0..=3 {
        let (mut sim, city, actor) = fixture(occupied);
        if occupied == 3 {
            assert!(matches!(
                purchase(&mut sim, city, actor),
                Err(Error::Invalid(reason)) if reason.contains("no free Artifact slots")
            ));
            continue;
        }
        purchase(&mut sim, city, actor).unwrap();
        let id = unit(&sim);
        assert_eq!(sim.game.systems.culture.archaeologist_museum[&id], city);
        assert_eq!(
            sim.game.units.get(id).unwrap().charges,
            u32::from(3 - occupied)
        );
        assert!(matches!(
            purchase(&mut sim, city, actor),
            Err(Error::Invalid(reason)) if reason.contains("already supports an Archaeologist")
        ));
        assert!(matches!(
            production::select(&sim.rules, &mut sim.game, city, item()),
            Err(reason) if reason.contains("already supports an Archaeologist")
        ));
        let snapshot = sim.snapshot_json().unwrap();
        let replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        assert_eq!(replay.game.systems.culture.archaeologist_museum[&id], city);
    }
}
#[test]
fn production_credit_rechecks_active_home_and_preserves_work_for_replacement() {
    let (mut sim, city, actor) = fixture(1);
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: item(),
        },
    )
    .unwrap();
    let cost =
        c6_sim::query::production_cost_in_city(&sim.rules, &sim.game, city, &item()).unwrap();
    let partial_work = cost - 1_000;
    production::add(&sim.rules, &mut sim.game, city, partial_work).unwrap();
    purchase(&mut sim, city, actor).unwrap();
    let original = unit(&sim);
    next_activation(&mut sim, actor);
    assert_eq!(sim.game.systems.culture.archaeologist_museum.len(), 1);
    assert!(sim.game.units.contains(original));
    assert!(sim.game.cities.get(city).unwrap().production.is_none());
    assert_eq!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&item()),
        partial_work
    );
    sim.execute(actor, Command::DisbandUnit { unit: original })
        .unwrap();
    assert!(sim.game.systems.culture.archaeologist_museum.is_empty());
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: item(),
        },
    )
    .unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost - partial_work).unwrap();
    let mut trace = vec![];
    assert!(c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut trace
    ));
    let replacement = unit(&sim);
    assert_ne!(replacement, original);
    assert_eq!(sim.game.units.get(replacement).unwrap().charges, 2);
    assert!(!c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut trace
    ));
}
#[test]
fn final_dig_is_home_only_and_preserves_external_origin_and_snapshot() {
    let (mut sim, city, actor) = fixture(2);
    purchase(&mut sim, city, actor).unwrap();
    next_activation(&mut sim, actor);
    let id = unit(&sim);
    let plot = sim.game.units.get(id).unwrap().plot;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(plot);
    let other = PlayerId(1);
    let provenance = culture::ArtifactProvenance {
        artifact_type: culture::ArtifactType::LandBattle,
        actor: culture::ArtifactOrigin {
            civilization: actor,
            era: Era::Classical,
        },
        target: Some(culture::ArtifactOrigin {
            civilization: other,
            era: Era::Medieval,
        }),
    };
    sim.game.systems.culture.sites.insert(
        plot,
        culture::Site {
            kind: culture::SiteKind::Antiquity,
            era: Era::Classical,
            civilizations: vec![actor, other],
            provenance: Some(provenance),
        },
    );
    let order = |command| Command::System(c6_sim::systems::SystemCommand::Culture(command));
    let dig = order(Culture::Dig {
        unit: id,
        site: plot,
    });
    let select = order(Culture::ChooseArtifactOrigin { origin: other });
    let mut expected_rng = sim.game.rng.clone();
    let variant = expected_rng.gameplay.below(5).unwrap() as u8;
    let report = sim.execute(actor, dig).unwrap();
    assert_eq!(report.next_player, Some(actor));
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "choose an Artifact origin")
    );
    assert_eq!(sim.game.rng, expected_rng);
    assert!(!sim.game.systems.culture.sites.contains_key(&plot));
    let archaeologist = sim.game.units.get(id).unwrap();
    assert!(archaeologist.movement.is_empty());
    assert_eq!(archaeologist.charges, 1);
    assert_eq!(culture::museum_vacancies(&sim.game)[&city], 1);
    let state = &sim.game.systems.culture;
    assert_eq!(state.works[2].origin, actor);
    assert_eq!(
        state.works[2].location,
        culture::WorkLocation::CarriedByArchaeologist { unit: id }
    );
    assert_eq!(state.artifact_provenance[&2], provenance);
    assert_eq!(state.artifact_catalog_variants[&2], variant);
    assert!(!culture::work_move_allowed(&sim.game, 2));

    let choose = Culture::ChooseArtifactOrigin { origin: other };
    assert!(culture::validate(&sim.rules, &sim.game, other, &choose).is_err());
    let snapshot = sim.snapshot_json().unwrap();
    let mut invalid: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    invalid["game"]["systems"]["culture"]
        .as_object_mut()
        .unwrap()
        .remove("pending_artifact_choices");
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &invalid.to_string()).is_err());
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    replay.game.active_player = other;
    assert!(
        replay
            .player_view()
            .unwrap()
            .pending_artifact_choice()
            .is_none()
    );
    assert!(
        replay
            .player_view()
            .unwrap()
            .artifact_origin_options()
            .is_none()
    );
    replay.game.active_player = actor;
    for run in [&mut sim, &mut replay] {
        let view = run.player_view().unwrap();
        let pending = view.pending_artifact_choice().unwrap();
        assert_eq!((pending.unit, pending.site, pending.work), (id, plot, 2));
        assert_eq!(pending.origins().collect::<Vec<_>>(), [actor, other]);
        assert!(!view.culture_work_ids().any(|work| work == pending.work));
        let obligation = c6_sim::engine::Obligation::ArtifactOrigin;
        assert!(view.obligations().contains(&obligation));
        assert_eq!(
            view.artifact_origin_options().unwrap().resolves,
            [obligation]
        );
        assert!(view.allows(&select).unwrap());
        assert!(view.action_space().unwrap().contains(&select));
        assert!(!view.allows(&Command::EndTurn).unwrap());
        assert!(run.execute(actor, Command::EndTurn).is_err());
        assert!(
            run.execute(
                actor,
                order(Culture::ChooseArtifactOrigin {
                    origin: PlayerId(999)
                })
            )
            .is_err()
        );
        assert_eq!(run.snapshot_json().unwrap(), snapshot);
        let report = run.execute(actor, select.clone()).unwrap();
        assert_eq!(report.next_player, Some(actor));
        assert_eq!(run.game.rng, expected_rng);
        let view = run.player_view().unwrap();
        assert!(view.pending_artifact_choice().is_none());
        assert!(view.artifact_origin_options().is_none());
    }
    assert_eq!(sim.game.systems.culture.works[2].location, slot(city, 2));
    assert_eq!(
        sim.game.systems.culture.artifact_catalog_variants[&2],
        variant
    );
    assert!(!sim.game.units.contains(id));
    assert!(sim.game.players.get(actor).unwrap().alive);
    assert!(sim.game.systems.culture.archaeologist_museum.is_empty());
    assert!(sim.game.systems.culture.exhausted_sites.contains(&plot));
    assert!(!sim.game.systems.culture.sites.contains_key(&plot));
    assert_eq!(sim.game.systems.culture.works[2].origin, PlayerId(1));
    assert_eq!(sim.game.systems.culture.works[2].era, Era::Classical);
    assert_eq!(
        sim.game.systems.research_boosts.players[&actor].counters
            [&c6_sim::research_boosts::Historical::ArtifactExtracted],
        1
    );
    let after = sim.snapshot_json().unwrap();
    assert_eq!(after, replay.snapshot_json().unwrap());
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &after).unwrap();
    let owner = actor.0.to_string();
    let units = serde_json::to_value(&replay.game.units).unwrap();
    let held_slot = units["owner_rosters"][&owner]["slots"]
        .as_array()
        .unwrap()
        .iter()
        .position(|entry| entry["id"] == serde_json::json!(id))
        .unwrap();
    assert_eq!(
        units["owner_rosters"][&owner]["slots"][held_slot]["unit"]["kind"],
        "archaeologist"
    );
    next_activation(&mut replay, actor);
    let units = serde_json::to_value(&replay.game.units).unwrap();
    assert!(units["owner_rosters"][&owner]["slots"][held_slot].is_null());
}
#[test]
fn external_collection_changes_sync_retire_and_allow_replacement() {
    let (mut sim, city, actor) = fixture(1);
    purchase(&mut sim, city, actor).unwrap();
    let id = unit(&sim);
    artifact(&mut sim.game, city, 1, actor);
    culture::reconcile_archaeologists(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.units.get(id).unwrap().charges, 1);
    artifact(&mut sim.game, city, 2, actor);
    culture::reconcile_archaeologists(&sim.rules, &mut sim.game);
    assert!(!sim.game.units.contains(id));
    sim.game.systems.culture.destroyed_works.insert(0);
    purchase(&mut sim, city, actor).unwrap();
    assert_eq!(sim.game.units.get(unit(&sim)).unwrap().charges, 1);
}
#[test]
fn pillaged_museum_preserves_home_until_city_ownership_changes() {
    let (mut sim, city, actor) = fixture(1);
    let district = museum_district(&sim, city);
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    purchase(&mut sim, city, actor).unwrap();
    sim.game.districts.get_mut(district).unwrap().pillaged = false;
    next_activation(&mut sim, actor);
    let id = unit(&sim);
    assert!(c6_sim::engine::transfer_unit(&sim.rules, &mut sim.game, id, PlayerId(1)).is_err());
    assert_eq!(sim.game.units.get(id).unwrap().owner, actor);
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("archaeological_museum", true);
    culture::reconcile_archaeologists(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.systems.culture.archaeologist_museum[&id], city);
    assert_eq!(sim.game.units.get(id).unwrap().charges, 2);
    assert!(matches!(
        purchase(&mut sim, city, actor),
        Err(Error::Invalid(reason)) if reason.contains("requires an unpillaged Archaeological Museum")
    ));
    let snapshot = sim.snapshot_json().unwrap();
    let replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(replay.game.systems.culture.archaeologist_museum[&id], city);
    let plot = sim.game.units.get(id).unwrap().plot;
    sim.game.systems.culture.sites.insert(
        plot,
        culture::Site {
            kind: culture::SiteKind::Antiquity,
            era: Era::Ancient,
            civilizations: vec![actor],
            provenance: None,
        },
    );
    let dig = Culture::Dig {
        unit: id,
        site: plot,
    };
    assert!(
        sim.player_view()
            .unwrap()
            .culture_options(culture::DecisionScope::Unit(id))
            .iter()
            .any(|choice| choice.command == dig)
    );
    let dig = Command::System(c6_sim::systems::SystemCommand::Culture(dig));
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&dig)
    );
    sim.execute(actor, dig).unwrap();
    let view = sim.player_view().unwrap();
    let options = view.culture_options(culture::DecisionScope::Unit(id));
    let choice = Culture::ChooseArtifactOrigin { origin: actor };
    assert_eq!(options.len(), 1);
    assert_eq!(options[0].command, choice);
    sim.execute(
        actor,
        Command::System(c6_sim::systems::SystemCommand::Culture(choice)),
    )
    .unwrap();
    assert_eq!(sim.game.systems.culture.works[1].location, slot(city, 1));
    assert_eq!(sim.game.units.get(id).unwrap().charges, 1);
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("archaeological_museum", false);
    culture::reconcile_archaeologists(&sim.rules, &mut sim.game);
    assert!(matches!(
        purchase(&mut sim, city, actor),
        Err(Error::Invalid(reason)) if reason.contains("already supports an Archaeologist")
    ));
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(1)).unwrap();
    assert!(!sim.game.units.contains(id));
    assert!(sim.game.systems.culture.archaeologist_museum.is_empty());
}
#[test]
fn unbound_legacy_units_are_explicitly_rejected_and_england_uses_three_slots() {
    let (mut sim, city, actor) = fixture(0);
    sim.game.players.get_mut(actor).unwrap().civilization = "england".into();
    purchase(&mut sim, city, actor).unwrap();
    let id = unit(&sim);
    assert_eq!(sim.game.units.get(id).unwrap().charges, 3);
    assert_eq!(
        culture::slots(&sim.game, city)
            .iter()
            .filter(|s| s.building == "archaeological_museum")
            .count(),
        3
    );
    sim.game.systems.culture.archaeologist_museum.clear();
    assert!(!culture::validate_state(&sim.game).is_empty());
    assert!(Simulator::new(sim.rules.clone(), sim.game).is_err());
}
fn other_museum(sim: &mut Simulator, owner: PlayerId) -> (CityId, DistrictId) {
    let plot = sim
        .game
        .board
        .ids()
        .find(|p| {
            sim.game
                .board
                .get(*p)
                .is_some_and(|t| t.city.is_none() && t.district.is_none() && t.owner.is_none())
                && !c6_sim::query::is_water(sim.game.board.get(*p).unwrap())
        })
        .unwrap();
    let city = sim.game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 3,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().cities.push(city);
    if sim.game.players.get(owner).unwrap().capital.is_none() {
        sim.game.players.get_mut(owner).unwrap().capital = Some(city);
    }
    let d = sim.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::TheaterSquare,
        buildings: ["amphitheater".into(), "archaeological_museum".into()].into(),
        ..Default::default()
    });
    sim.game.cities.get_mut(city).unwrap().districts.push(d);
    let t = sim.game.board.get_mut(plot).unwrap();
    t.city = Some(city);
    t.owner = Some(owner);
    t.district = Some(d);
    (city, d)
}

#[test]
fn multiple_pending_digs_follow_the_live_owner_slot_order() {
    let (mut sim, first_city, actor) = fixture(0);
    purchase(&mut sim, first_city, actor).unwrap();
    let old = unit(&sim);
    let (second_city, _) = other_museum(&mut sim, actor);
    purchase(&mut sim, second_city, actor).unwrap();
    let second = *sim
        .game
        .systems
        .culture
        .archaeologist_museum
        .keys()
        .last()
        .unwrap();

    // Release one earlier owner-local slot, then insert a newer global unit there.
    sim.game.units.remove(old).unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .units
        .retain(|&id| id != old);
    culture::reconcile_archaeologists(&sim.rules, &mut sim.game);
    purchase(&mut sim, first_city, actor).unwrap();
    let first = *sim
        .game
        .systems
        .culture
        .archaeologist_museum
        .keys()
        .last()
        .unwrap();
    assert!(second < first);
    next_activation(&mut sim, actor);

    let order = |command| Command::System(c6_sim::systems::SystemCommand::Culture(command));
    let mut expected_rng = sim.game.rng.clone();
    expected_rng.gameplay.below(5).unwrap();
    expected_rng.gameplay.below(4).unwrap();
    for unit in [second, first] {
        let site = sim.game.units.get(unit).unwrap().plot;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .insert(site);
        sim.game.systems.culture.sites.insert(
            site,
            culture::Site {
                kind: culture::SiteKind::Antiquity,
                era: Era::Ancient,
                civilizations: vec![actor, PlayerId(1)],
                provenance: None,
            },
        );
        sim.execute(actor, order(Culture::Dig { unit, site }))
            .unwrap();
    }

    let choose = order(Culture::ChooseArtifactOrigin {
        origin: PlayerId(1),
    });
    assert_eq!(sim.game.rng, expected_rng);
    let view = sim.player_view().unwrap();
    assert_eq!(view.pending_artifact_choice().unwrap().unit, first);
    assert!(
        view.culture_options(culture::DecisionScope::Unit(second))
            .is_empty()
    );
    sim.execute(actor, choose.clone()).unwrap();
    assert_eq!(
        sim.game.systems.culture.works[1].location,
        slot(first_city, 0)
    );
    assert_eq!(
        sim.game.systems.culture.works[0].location,
        culture::WorkLocation::CarriedByArchaeologist { unit: second }
    );
    assert_eq!(
        sim.player_view()
            .unwrap()
            .pending_artifact_choice()
            .unwrap()
            .unit,
        second
    );
    sim.execute(actor, choose).unwrap();
    assert_eq!(
        sim.game.systems.culture.works[0].location,
        slot(second_city, 0)
    );
    assert!(
        sim.player_view()
            .unwrap()
            .pending_artifact_choice()
            .is_none()
    );
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn losing_an_archaeologist_expires_the_choice_and_preserves_catalog_identity() {
    let (mut sim, city, actor) = fixture(0);
    purchase(&mut sim, city, actor).unwrap();
    next_activation(&mut sim, actor);
    let unit = unit(&sim);
    let site = sim.game.units.get(unit).unwrap().plot;
    sim.game.systems.culture.sites.insert(
        site,
        culture::Site {
            kind: culture::SiteKind::Antiquity,
            era: Era::Ancient,
            civilizations: vec![actor],
            provenance: None,
        },
    );
    sim.execute(
        actor,
        Command::System(c6_sim::systems::SystemCommand::Culture(Culture::Dig {
            unit,
            site,
        })),
    )
    .unwrap();
    let variant = sim.game.systems.culture.artifact_catalog_variants[&0];
    sim.execute(actor, Command::DisbandUnit { unit }).unwrap();
    assert!(
        sim.player_view()
            .unwrap()
            .pending_artifact_choice()
            .is_none()
    );
    assert!(
        !sim.player_view()
            .unwrap()
            .obligations()
            .contains(&c6_sim::engine::Obligation::ArtifactOrigin)
    );
    assert_eq!(culture::museum_vacancies(&sim.game)[&city], 3);
    let snapshot = sim.snapshot_json().unwrap();
    let replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let state = &replay.game.systems.culture;
    assert!(state.destroyed_works.contains(&0));
    assert_eq!(state.works[0].origin, actor);
    assert_eq!(state.artifact_catalog_variants[&0], variant);
}

#[test]
fn choices_use_only_home_even_with_many_compatible_museums_and_no_truth_leak() {
    let (mut sim, city, actor) = fixture(0);
    purchase(&mut sim, city, actor).unwrap();
    next_activation(&mut sim, actor);
    let id = unit(&sim);
    let (other, _) = other_museum(&mut sim, actor);
    let (foreign, _) = other_museum(&mut sim, PlayerId(1));
    let foreign_plot = sim.game.cities.get(foreign).unwrap().plot;
    let foreign_unit = sim.game.units.insert(Unit {
        owner: PlayerId(1),
        kind: "archaeologist".into(),
        plot: foreign_plot,
        charges: 3,
        hp: 100,
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .units
        .push(foreign_unit);
    sim.game
        .systems
        .culture
        .archaeologist_museum
        .insert(foreign_unit, foreign);
    let plot = sim.game.units.get(id).unwrap().plot;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(plot);
    sim.game.systems.culture.sites.insert(
        plot,
        culture::Site {
            kind: culture::SiteKind::Antiquity,
            era: Era::Ancient,
            civilizations: vec![actor, PlayerId(1)],
            provenance: None,
        },
    );
    let bad = Culture::Excavate {
        unit: id,
        site: plot,
        origin: actor,
        to: slot(other, 0),
    };
    let before = serde_json::to_string(&sim.game).unwrap();
    assert!(culture::validate(&sim.rules, &sim.game, actor, &bad).is_err());
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);
    let view = sim.player_view().unwrap();
    let scope = culture::DecisionScope::Unit(id);
    let foreign_scope = culture::DecisionScope::Unit(foreign_unit);
    assert!(view.culture_scopes().contains(&scope));
    assert!(!view.culture_scopes().contains(&foreign_scope));
    assert!(view.culture_options(foreign_scope).is_empty());
    let digs = view.culture_options(scope);
    let dig = Culture::Dig {
        unit: id,
        site: plot,
    };
    assert_eq!(digs.len(), 1);
    assert_eq!(digs[0].command, dig);
    culture::validate(&sim.rules, &sim.game, actor, &dig).unwrap();
    culture::apply(&sim.rules, &mut sim.game, actor, dig);
    culture::apply(
        &sim.rules,
        &mut sim.game,
        actor,
        Culture::ChooseArtifactOrigin {
            origin: PlayerId(1),
        },
    );
    assert_eq!(sim.game.systems.culture.works[0].location, slot(city, 0));
}
#[test]
fn trade_final_fill_retires_collection_at_transaction_boundary() {
    use c6_sim::diplomacy::{self as d, Terms, WorkTransfer};
    let (mut sim, city, actor) = fixture(2);
    purchase(&mut sim, city, actor).unwrap();
    let id = unit(&sim);
    let foreign = PlayerId(1);
    let (source, _) = other_museum(&mut sim, foreign);
    for i in 0..3 {
        artifact(&mut sim.game, source, i, foreign);
    }
    for (a, b) in [(actor, foreign), (foreign, actor)] {
        sim.game.players.get_mut(a).unwrap().met.insert(b);
    }
    let offer = sim.game.systems.diplomacy.offers.len() as u32;
    d::apply_checked(
        &sim.rules,
        &mut sim.game,
        foreign,
        d::Command::Propose {
            target: actor,
            give: Terms {
                great_works: vec![WorkTransfer {
                    work: 2,
                    destination: slot(city, 2),
                }],
                ..Default::default()
            },
            receive: Default::default(),
            duration: 30,
        },
    )
    .unwrap();
    d::apply_checked(
        &sim.rules,
        &mut sim.game,
        actor,
        d::Command::Respond {
            offer,
            accept: true,
        },
    )
    .unwrap();
    assert_eq!(
        sim.game.systems.culture.works[2]
            .location
            .slot()
            .unwrap()
            .city,
        city
    );
    assert!(!sim.game.units.contains(id));
    assert!(sim.game.systems.culture.archaeologist_museum.is_empty());
}
#[test]
fn heist_final_fill_retires_collection_at_mission_batch_boundary() {
    use c6_sim::espionage::{self as e, Mission, MissionState};
    let (mut sim, city, actor) = fixture(2);
    purchase(&mut sim, city, actor).unwrap();
    let archaeologist = unit(&sim);
    // Occupy the Palace so a compatible museum vacancy is the destination.
    sim.game.systems.culture.works.push(Work {
        name: "Palace writing".into(),
        creator: "fixture".into(),
        kind: WorkKind::Writing,
        era: Era::Ancient,
        origin: actor,
        location: Slot {
            city,
            building: "palace".into(),
            index: 0,
        }
        .into(),
    });
    let foreign = PlayerId(1);
    let (source, district) = other_museum(&mut sim, foreign);
    artifact(&mut sim.game, source, 0, foreign);
    let plot = sim.game.cities.get(city).unwrap().plot;
    let spy = sim.game.units.insert(Unit {
        owner: actor,
        kind: "spy".into(),
        plot,
        hp: 100,
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(spy);
    e::on_player_turn(&sim.rules, &mut sim.game, actor);
    sim.game
        .systems
        .espionage
        .spies
        .get_mut(&spy)
        .unwrap()
        .status = MissionState::Active {
        city: source,
        owner: foreign,
        mission: Mission::GreatWorkHeist,
        district: Some(district),
        due: sim.game.turn,
    };
    for seed in 0..1000 {
        let mut rng = c6_sim::rng::Rng::new(seed);
        if rng.below(216).unwrap() == 215 {
            sim.game.rng.gameplay = c6_sim::rng::Rng::new(seed);
            break;
        }
    }
    let result = e::on_player_turn(&sim.rules, &mut sim.game, actor);
    assert!(
        result.iter().any(|s| s.contains("success=true")),
        "{result:?}"
    );
    assert_eq!(sim.game.systems.culture.works[3].location, slot(city, 2));
    assert!(!sim.game.units.contains(archaeologist));
}
#[test]
fn ready_production_requires_a_representable_home_with_vacancies() {
    for occupied in 0..=3 {
        let (mut sim, city, actor) = fixture(occupied);
        let selected = sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: item(),
            },
        );
        if occupied == 3 {
            assert!(selected.is_err());
            continue;
        }
        selected.unwrap();
        production::add(&sim.rules, &mut sim.game, city, 100_000).unwrap();
        if occupied == 2 {
            let district = museum_district(&sim, city);
            sim.game
                .districts
                .get_mut(district)
                .unwrap()
                .buildings
                .set_pillaged("archaeological_museum", true);
        }
        assert!(c6_sim::engine::complete_city_production(
            &sim.rules,
            &mut sim.game,
            city,
            &mut vec![]
        ));
        let id = unit(&sim);
        assert_eq!(
            sim.game.units.get(id).unwrap().charges,
            u32::from(3 - occupied)
        );
        assert!(sim.game.cities.get(city).unwrap().production.is_none());
        assert!(!c6_sim::engine::complete_city_production(
            &sim.rules,
            &mut sim.game,
            city,
            &mut vec![]
        ));
    }
    let (mut sim, city, actor) = fixture(2);
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: item(),
        },
    )
    .unwrap();
    production::add(&sim.rules, &mut sim.game, city, 100_000).unwrap();
    artifact(&mut sim.game, city, 2, actor);
    let before = sim.snapshot_json().unwrap();
    let mut trace = vec![];
    assert!(!c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut trace
    ));
    assert!(
        trace
            .iter()
            .any(|line| line.contains("no free Artifact slots"))
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert!(sim.game.systems.culture.archaeologist_museum.is_empty());
    assert!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&item())
            >= 100_000
    );
}
#[test]
fn purchase_requires_a_civilian_slot_and_raze_retires_the_faraway_archaeologist() {
    let (mut sim, city, actor) = fixture(0);
    sim.game.world.victory_conditions = VictoryConditions::from_enabled(
        VictoryKind::ALL
            .into_iter()
            .filter(|&kind| kind != VictoryKind::Domination),
    );
    let center = sim.game.cities.get(city).unwrap().plot;
    let blocker = sim.game.units.insert(Unit {
        owner: actor,
        kind: "builder".into(),
        plot: center,
        hp: 100,
        charges: 3,
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(blocker);
    let before = sim.snapshot_json().unwrap();
    assert!(purchase(&mut sim, city, actor).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let neighbor = sim.game.board.neighbors(center)[0];
    sim.game.units.get_mut(blocker).unwrap().plot = neighbor;
    purchase(&mut sim, city, actor).unwrap();
    let id = unit(&sim);
    assert_eq!(sim.game.units.get(id).unwrap().plot, center);
    assert_eq!(sim.game.systems.culture.archaeologist_museum[&id], city);
    let former_owner = PlayerId(1);
    let (second, _) = other_museum(&mut sim, former_owner);
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, second, actor).unwrap();
    sim.game
        .cities
        .get_mut(second)
        .unwrap()
        .owner_before_occupation = Some(former_owner);
    purchase(&mut sim, second, actor).unwrap();
    let second_unit = *sim
        .game
        .systems
        .culture
        .archaeologist_museum
        .iter()
        .find(|(_, home)| **home == second)
        .unwrap()
        .0;
    sim.game.units.get_mut(second_unit).unwrap().plot = center;
    sim.game.systems.pending_captures.insert(
        second,
        c6_sim::systems::PendingCapture {
            captor: actor,
            previous_owner: former_owner,
        },
    );
    let owner = actor.0.to_string();
    let units = serde_json::to_value(&sim.game.units).unwrap();
    let live_slot = units["owner_rosters"][&owner]["slots"]
        .as_array()
        .unwrap()
        .iter()
        .position(|entry| entry == &serde_json::json!(second_unit))
        .unwrap();
    sim.execute(
        actor,
        Command::System(c6_sim::systems::SystemCommand::ResolveCapturedCity {
            city: second,
            disposition: c6_sim::systems::CaptureDisposition::Raze,
        }),
    )
    .unwrap();
    assert!(!sim.game.units.contains(second_unit));
    assert!(sim.game.units.contains(id));
    assert!(sim.game.players.get(actor).unwrap().alive);
    let units = serde_json::to_value(&sim.game.units).unwrap();
    assert!(units["owner_rosters"][&owner]["slots"][live_slot].is_null());
}
#[test]
fn optional_generic_grant_rejects_missing_or_ineligible_source_without_mutation() {
    let (mut sim, city, actor) = fixture(0);
    let plot = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor)
        .unwrap()
        .1
        .plot;
    let outside = sim
        .game
        .board
        .ids()
        .find(|p| sim.game.board.get(*p).unwrap().city.is_none())
        .unwrap();
    let before = serde_json::to_string(&sim.game).unwrap();
    assert!(
        c6_sim::civilization::complete::spawn(
            &sim.rules,
            &mut sim.game,
            actor,
            "archaeologist",
            outside
        )
        .is_none()
    );
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);
    let center = sim.game.cities.get(city).unwrap().plot;
    assert!(
        c6_sim::civilization::complete::spawn(
            &sim.rules,
            &mut sim.game,
            actor,
            "archaeologist",
            center
        )
        .is_some()
    );
    let before = serde_json::to_string(&sim.game).unwrap();
    assert!(
        c6_sim::civilization::complete::spawn(
            &sim.rules,
            &mut sim.game,
            actor,
            "archaeologist",
            plot
        )
        .is_none()
    );
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);
}
