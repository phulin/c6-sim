//! Public-rule approximation: typed revelation and ordinary water archaeology.
use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    culture::{self, Command as Dig, Site, SiteKind, Slot},
    engine::{Command, Simulator},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;
fn fixture() -> (Simulator, CityId, UnitId, PlayerId) {
    let rules = Arc::new(Ruleset::stock());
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
    let mut sim = Simulator::new(rules, game).unwrap();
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
    let district_plot = *sim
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
        plot: district_plot,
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
    sim.game.board.get_mut(district_plot).unwrap().district = Some(district);
    let unit = sim.game.units.insert(Unit {
        owner: actor,
        kind: "archaeologist".into(),
        hp: 100,
        plot: center,
        charges: 3,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(unit);
    sim.game
        .systems
        .culture
        .archaeologist_museum
        .insert(unit, city);
    (sim, city, unit, actor)
}
fn site(sim: &mut Simulator, plot: PlotId, kind: SiteKind) {
    sim.game.systems.culture.sites.insert(
        plot,
        Site {
            kind,
            era: Era::Classical,
            civilizations: vec![PlayerId(0), PlayerId(1)],
            provenance: None,
        },
    );
}
fn dig(unit: UnitId, plot: PlotId) -> Dig {
    Dig::Dig { unit, site: plot }
}
fn choose(sim: &mut Simulator, actor: PlayerId, origin: PlayerId) {
    sim.execute(
        actor,
        Command::System(c6_sim::systems::SystemCommand::Culture(
            Dig::ChooseArtifactOrigin { origin },
        )),
    )
    .unwrap();
}
fn has_choice(sim: &Simulator, command: &Dig) -> bool {
    let Dig::Dig { unit, .. } = command else {
        panic!("expected an excavation");
    };
    sim.player_view()
        .unwrap()
        .culture_options(culture::DecisionScope::Unit(*unit))
        .iter()
        .any(|choice| choice.command == *command)
}
#[test]
fn borrowed_excavation_requires_a_current_civic_revealed_site() {
    let (mut sim, _, unit, actor) = fixture();
    configuration_fixture::repair(&mut sim, actor);
    let plot = sim.game.units.get(unit).unwrap().plot;
    site(&mut sim, plot, SiteKind::Antiquity);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let order = dig(unit, plot);
    let command = Command::System(c6_sim::systems::SystemCommand::Culture(order.clone()));
    let compare = |sim: &Simulator, allowed| {
        let view = sim.player_view().unwrap();
        let named = view.action_space().unwrap();
        assert_eq!(named.contains(&command), allowed);
        assert_eq!(view.allows(&command).unwrap(), allowed);
        assert_eq!(
            view.culture_options(culture::DecisionScope::Unit(unit))
                .iter()
                .any(|choice| choice.command == order),
            allowed,
        );
    };
    compare(&sim, false);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("natural_history".into());
    compare(&sim, true);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&plot);
    compare(&sim, false);
}

use c6_sim::diplomacy::{self as d, PromiseKind, Terms, Treaty};
fn foreign() -> (Simulator, CityId, UnitId, PlayerId, PlotId) {
    let (mut sim, city, unit, actor) = fixture();
    let from = sim.game.units.get(unit).unwrap().plot;
    let plot = sim
        .game
        .board
        .neighbors(from)
        .into_iter()
        .find(|p| {
            let tile = sim.game.board.get(*p).unwrap();
            tile.city.is_none()
                && tile.district.is_none()
                && !sim.game.units.iter().any(|(_, u)| u.plot == *p)
        })
        .unwrap();
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .remove(&plot);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .worked_plots
        .remove(&plot);
    let other = PlayerId(1);
    for p in [actor, other] {
        let player = sim.game.players.get_mut(p).unwrap();
        player.civics.insert("early_empire".into());
        player.civics.insert("natural_history".into());
        player.diplomatic_favor = 200;
        player.met.insert(if p == actor { other } else { actor });
        player.visible.insert(plot);
        player.discovered.insert(plot);
    }
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.owner = Some(other);
    tile.terrain = Terrain::Grassland;
    tile.hills = false;
    tile.feature = None;
    tile.city = None;
    tile.district = None;
    tile.improvement = None;
    tile.wonder = None;
    configuration_fixture::repair(&mut sim, actor);
    sim.game.active_player = other;
    configuration_fixture::repair(&mut sim, other);
    sim.game.active_player = actor;
    site(&mut sim, plot, SiteKind::Antiquity);
    sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::from_whole(10);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, city, unit, actor, plot)
}
fn grant(sim: &mut Simulator, from: PlayerId, to: PlayerId) {
    let agreement = sim.game.systems.diplomacy.offers.len() as u32;
    let give = Terms {
        open_borders: true,
        ..Default::default()
    };
    sim.game.systems.diplomacy.offers.push(d::Offer {
        proposer: from,
        target: to,
        give: give.clone(),
        receive: Terms::default(),
        alliance_renewal: None,
        duration: 30,
        expires: sim.game.turn + 10,
        resolved: true,
        outcome: Some(d::OfferOutcome::Accepted),
    });
    for (from, to, terms) in [(from, to, give), (to, from, Terms::default())] {
        sim.game.systems.diplomacy.treaties.push(Treaty {
            agreement,
            from,
            to,
            until: sim.game.turn + 30,
            terms,
        });
    }
}
fn move_to(sim: &mut Simulator, actor: PlayerId, unit: UnitId, plot: PlotId) {
    sim.game.active_player = actor;
    sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::from_whole(10);
    sim.execute(actor, Command::MoveUnit { unit, to: plot })
        .unwrap();
}
fn excavation(
    sim: &mut Simulator,
    unit: UnitId,
    actor: PlayerId,
    plot: PlotId,
) -> c6_sim::engine::Report {
    sim.game.active_player = actor;
    sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    let command = dig(unit, plot);
    assert!(has_choice(sim, &command));
    let report = sim
        .execute(
            actor,
            Command::System(c6_sim::systems::SystemCommand::Culture(command)),
        )
        .unwrap();
    choose(sim, actor, PlayerId(1));
    report
}
fn diplomacy(sim: &mut Simulator, actor: PlayerId, cmd: d::Command) {
    sim.game.active_player = actor;
    sim.execute(
        actor,
        Command::System(c6_sim::systems::SystemCommand::Diplomacy(cmd)),
    )
    .unwrap();
}
fn request(sim: &mut Simulator, actor: PlayerId, victim: PlayerId, kind: PromiseKind) {
    diplomacy(
        sim,
        victim,
        d::Command::RequestPromise {
            target: actor,
            kind,
        },
    );
}
fn respond(sim: &mut Simulator, actor: PlayerId, index: u32, accept: bool) {
    diplomacy(
        sim,
        actor,
        d::Command::RespondPromise {
            promise: index,
            accept,
        },
    );
}
fn fresh(sim: &mut Simulator, unit: UnitId, plot: PlotId) {
    // A distinct site, not resetting an exhausted site's identity.
    sim.game.units.get_mut(unit).unwrap().plot = plot;
    site(sim, plot, SiteKind::Antiquity);
    sim.game.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    let owner = sim.game.units.get(unit).unwrap().owner;
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .visible
        .insert(plot);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
}
fn next_site(sim: &Simulator) -> PlotId {
    sim.game
        .board
        .plots
        .iter()
        .enumerate()
        .map(|(i, p)| (PlotId(i as u32), p))
        .find(|(id, p)| {
            p.city.is_none()
                && p.owner.is_none()
                && p.district.is_none()
                && !sim.game.systems.culture.exhausted_sites.contains(id)
                && !sim.game.systems.culture.sites.contains_key(id)
                && !sim.game.units.iter().any(|(_, u)| u.plot == *id)
                && p.terrain == Terrain::Grassland
        })
        .unwrap()
        .0
}
fn roundtrip(sim: &mut Simulator) {
    // Production snapshot path includes full state validation, not just a serde clone.
    let data = sim.snapshot_json().unwrap();
    *sim = Simulator::from_snapshot_json(sim.rules.clone(), &data).unwrap();
}
#[test]
fn real_foreign_digs_acceptance_rewards_and_retirement_are_once_only() {
    let (mut sim, city, unit, actor, plot) = foreign();
    grant(&mut sim, PlayerId(1), actor);
    move_to(&mut sim, actor, unit, plot);
    let mut rng = sim.game.rng.clone();
    rng.gameplay.below(5).unwrap();
    sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    let report = sim
        .execute(
            actor,
            Command::System(c6_sim::systems::SystemCommand::Culture(dig(unit, plot))),
        )
        .unwrap();
    assert_eq!(sim.game.systems.diplomacy.incidents.len(), 1);
    assert_eq!(sim.game.systems.diplomacy.incidents[0].victim, PlayerId(1));
    assert_eq!(d::grievances(&sim.game, PlayerId(1), actor), 0);
    assert_eq!(sim.game.systems.culture.works[0].origin, actor);
    choose(&mut sim, actor, PlayerId(1));
    assert_eq!(report.events.first().unwrap(), "culture action completed");
    assert!(
        report
            .events
            .iter()
            .any(|e| e == "Research boost: combustion")
    );
    assert_eq!(report.movement, None);
    assert_eq!(sim.game.rng, rng);
    let culture = &sim.game.systems.culture;
    assert!(!culture.sites.contains_key(&plot));
    assert!(culture.exhausted_sites.contains(&plot));
    let artifact = &culture.works[0];
    assert_eq!(artifact.kind, culture::WorkKind::Artifact);
    assert_eq!(artifact.era, Era::Classical);
    assert_eq!(artifact.origin, PlayerId(1));
    let to = Slot {
        city,
        building: "archaeological_museum".into(),
        index: 0,
    };
    assert_eq!(artifact.location.slot(), Some(&to));
    assert_eq!(culture.archaeologist_museum.get(&unit), Some(&city));
    let archaeologist = sim.game.units.get(unit).unwrap();
    assert_eq!(archaeologist.charges, 2);
    assert!(archaeologist.movement.is_empty());
    let moments = &sim.game.systems.environment.historic_moments[&actor];
    assert!(moments.contains(&format!("artifact:{}", plot.0)));
    assert!(!moments.contains("first-shipwreck"));
    assert_eq!(sim.game.systems.diplomacy.incidents.len(), 1);
    assert_eq!(sim.game.systems.diplomacy.incidents[0].victim, PlayerId(1));
    assert_eq!(d::grievances(&sim.game, PlayerId(1), actor), 0);
    let before = serde_json::to_string(&sim.game).unwrap();
    assert!(
        sim.execute(
            actor,
            Command::System(c6_sim::systems::SystemCommand::Culture(dig(unit, plot)))
        )
        .is_err()
    );
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);
    request(&mut sim, actor, PlayerId(1), PromiseKind::StopDigging);
    roundtrip(&mut sim);
    respond(&mut sim, actor, 0, true);
    roundtrip(&mut sim);
    for expected in [100, 125] {
        let next = next_site(&sim);
        fresh(&mut sim, unit, next);
        excavation(&mut sim, unit, actor, next);
        assert_eq!(d::grievances(&sim.game, PlayerId(1), actor), expected);
        roundtrip(&mut sim);
    }
    assert!(!sim.game.units.contains(unit));
    assert!(
        !sim.game
            .systems
            .culture
            .archaeologist_museum
            .contains_key(&unit)
    );
    assert_eq!(sim.game.systems.culture.works.len(), 3);
    assert_eq!(sim.game.systems.diplomacy.incidents.len(), 3);
    assert_eq!(sim.game.systems.diplomacy.promises[0].offenses, 2);
}
#[test]
fn entry_direction_current_revocation_and_failed_dig_are_atomic() {
    let (mut sim, _, unit, actor, plot) = foreign();
    let move_cmd = Command::MoveUnit { unit, to: plot };
    assert!(sim.execute(actor, move_cmd.clone()).is_err());
    grant(&mut sim, actor, PlayerId(1));
    assert!(sim.execute(actor, move_cmd).is_err());
    grant(&mut sim, PlayerId(1), actor);
    move_to(&mut sim, actor, unit, plot);
    sim.game.systems.diplomacy.treaties.clear();
    let command = dig(unit, plot);
    assert!(!has_choice(&sim, &command));
    let before = serde_json::to_string(&sim.game).unwrap();
    assert!(
        sim.execute(
            actor,
            Command::System(c6_sim::systems::SystemCommand::Culture(command.clone()))
        )
        .is_err()
    );
    assert_eq!(before, serde_json::to_string(&sim.game).unwrap());
    grant(&mut sim, PlayerId(1), actor);
    sim.execute(
        actor,
        Command::System(c6_sim::systems::SystemCommand::Culture(command)),
    )
    .unwrap();
    let invalid = Dig::ChooseArtifactOrigin {
        origin: PlayerId(999),
    };
    let before = serde_json::to_string(&sim.game).unwrap();
    assert!(
        sim.execute(
            actor,
            Command::System(c6_sim::systems::SystemCommand::Culture(invalid))
        )
        .is_err()
    );
    assert_eq!(before, serde_json::to_string(&sim.game).unwrap());
}
#[test]
fn terracotta_is_owned_unit_permission_and_does_not_grant_other_civilians_access() {
    let (mut sim, city, unit, actor, plot) = foreign();
    sim.game
        .world
        .wonders
        .insert(WonderKind::TerracottaArmy, city);
    let wonder_plot = sim.game.cities.get(city).unwrap().plot;
    sim.game.board.get_mut(wonder_plot).unwrap().wonder = Some(WonderKind::TerracottaArmy);
    let caps = c6_sim::query::movement_capabilities(&sim.rules, &sim.game, unit).unwrap();
    assert!(caps.archaeologist_borders);
    let sparse: c6_sim::query::MovementCapabilities =
        serde_json::from_str(r#"{"domain":"Land","can_embark":false,"can_enter_ocean":false}"#)
            .unwrap();
    assert!(!sparse.archaeologist_borders);
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&Command::MoveUnit { unit, to: plot })
            .unwrap()
    );
    assert!(!d::has_open_borders(
        &sim.rules,
        &sim.game,
        PlayerId(1),
        actor
    ));
    let old_kind = sim.game.units.get(unit).unwrap().kind.clone();
    sim.game.units.get_mut(unit).unwrap().kind = "builder".into();
    assert!(!c6_sim::query::can_enter(&sim.rules, &sim.game, unit, plot));
    assert!(
        !c6_sim::query::movement_capabilities(&sim.rules, &sim.game, unit)
            .unwrap()
            .archaeologist_borders
    );
    sim.game.units.get_mut(unit).unwrap().kind = old_kind;
    move_to(&mut sim, actor, unit, plot);
    excavation(&mut sim, unit, actor, plot);
    assert_eq!(sim.game.systems.diplomacy.incidents.len(), 1);
}
#[test]
fn territorial_owner_awareness_is_not_contact_or_artifact_origin() {
    let (mut sim, _, unit, actor, plot) = foreign();
    grant(&mut sim, PlayerId(1), actor);
    for who in [actor, PlayerId(1)] {
        sim.game.players.get_mut(who).unwrap().met.clear();
    }
    move_to(&mut sim, actor, unit, plot);
    sim.game.active_player = actor;
    sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    sim.execute(
        actor,
        Command::System(c6_sim::systems::SystemCommand::Culture(dig(unit, plot))),
    )
    .unwrap();
    choose(&mut sim, actor, actor);
    assert_eq!(sim.game.systems.culture.works[0].origin, actor);
    assert!(
        !sim.game
            .players
            .get(PlayerId(1))
            .unwrap()
            .met
            .contains(&actor)
    );
    sim.game.active_player = PlayerId(1);
    let victim_view = sim.player_view().unwrap();
    assert_eq!(victim_view.diplomatic_incidents().count(), 1);
    sim.game.active_player = actor;
    assert!(
        sim.player_view()
            .unwrap()
            .diplomatic_incidents()
            .next()
            .is_none()
    );
    assert!(
        d::validate(
            &sim.rules,
            &sim.game,
            PlayerId(1),
            &d::Command::RequestPromise {
                target: actor,
                kind: PromiseKind::StopDigging
            }
        )
        .is_err()
    );
}
#[test]
fn same_round_fresh_incidents_pending_and_resolved_supersession_share_all_kinds() {
    for kind in [PromiseKind::StopDigging, PromiseKind::StopSettling] {
        let (mut sim, _, _, actor, _) = foreign();
        let victim = PlayerId(1);
        d::record_diplomatic_incident(&mut sim.game, actor, victim, kind);
        request(&mut sim, actor, victim, kind);
        d::record_diplomatic_incident(&mut sim.game, actor, victim, kind);
        assert_eq!(d::grievances(&sim.game, victim, actor), 0); // Pending has no undertaking.
        respond(&mut sim, actor, 0, false);
        assert_eq!(d::grievances(&sim.game, victim, actor), 25);
        d::record_diplomatic_incident(&mut sim.game, actor, victim, kind);
        assert_eq!(d::grievances(&sim.game, victim, actor), 50);
        request(&mut sim, actor, victim, kind); // Same round; occurrence, not timestamp.
        assert_eq!(sim.game.systems.diplomacy.promises[1].source_occurrence, 3);
        d::record_diplomatic_incident(&mut sim.game, actor, victim, kind);
        assert_eq!(d::grievances(&sim.game, victim, actor), 75); // Old refusal remains active.
        respond(&mut sim, actor, 1, true);
        d::record_diplomatic_incident(&mut sim.game, actor, victim, kind);
        assert_eq!(d::grievances(&sim.game, victim, actor), 175); // Only new acceptance.
        assert_eq!(sim.game.systems.diplomacy.promises[0].offenses, 2);
        assert_eq!(sim.game.systems.diplomacy.promises[1].offenses, 1);
        roundtrip(&mut sim);
        sim.game.turn = sim.game.systems.diplomacy.promises[1].expires;
        d::record_diplomatic_incident(&mut sim.game, actor, victim, kind);
        assert_eq!(d::grievances(&sim.game, victim, actor), 175);
    }
}
#[test]
fn unanswered_expiry_refunds_once_and_required_binding_is_validated() {
    let (mut sim, _, _, actor, _) = foreign();
    d::record_diplomatic_incident(&mut sim.game, actor, PlayerId(1), PromiseKind::StopDigging);
    request(&mut sim, actor, PlayerId(1), PromiseKind::StopDigging);
    sim.game.turn = sim.game.systems.diplomacy.promises[0].expires;
    let favor = sim.game.players.get(PlayerId(1)).unwrap().diplomatic_favor;
    d::on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.game.players.get(PlayerId(1)).unwrap().diplomatic_favor,
        favor + 30
    );
    d::on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.game.players.get(PlayerId(1)).unwrap().diplomatic_favor,
        favor + 30
    );
    let mut bad = sim.game.clone();
    bad.systems.diplomacy.promises[0].source_occurrence = 0;
    assert!(d::validate_state(&sim.rules, &bad).is_err());
    let mut value = serde_json::to_value(&sim.game.systems.diplomacy.promises[0]).unwrap();
    value.as_object_mut().unwrap().remove("source_occurrence");
    assert!(serde_json::from_value::<d::Promise>(value).is_err());
}

#[test]
fn existing_permission_policy_applies_to_entry_and_dig_with_documented_incident_exclusions() {
    for (case, allowed, incident) in [
        ("closed", false, false),
        ("pre_early_empire", true, true),
        ("alliance", true, true),
        ("war", true, false),
        ("city_state_pre", true, false),
        ("city_state_closed", false, false),
        ("dead", true, false),
        ("own", true, false),
        ("unowned", true, false),
    ] {
        let (mut sim, _, unit, actor, plot) = foreign();
        match case {
            "pre_early_empire" => {
                sim.game
                    .players
                    .get_mut(PlayerId(1))
                    .unwrap()
                    .civics
                    .remove("early_empire");
            }
            "alliance" => {
                sim.game.diplomacy.relation_mut(actor, PlayerId(1)).alliance = true;
            }
            "war" => {
                sim.game.diplomacy.relation_mut(actor, PlayerId(1)).at_war = true;
            }
            "city_state_pre" | "city_state_closed" => {
                sim.game.players.get_mut(PlayerId(1)).unwrap().kind = PlayerKind::CityState;
                if case == "city_state_pre" {
                    sim.game
                        .players
                        .get_mut(actor)
                        .unwrap()
                        .civics
                        .remove("early_empire");
                }
            }
            "dead" => {
                // Keep the excavation playable after this fixture removes the only rival.
                sim.game.world.victory_conditions = VictoryConditions::from_enabled(
                    VictoryKind::ALL
                        .into_iter()
                        .filter(|kind| *kind != VictoryKind::Domination),
                );
                sim.game.players.get_mut(PlayerId(1)).unwrap().alive = false;
                grant(&mut sim, PlayerId(1), actor);
            }
            "own" => {
                sim.game.board.get_mut(plot).unwrap().owner = Some(actor);
            }
            "unowned" => {
                sim.game.board.get_mut(plot).unwrap().owner = None;
            }
            _ => {}
        }
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let order = Command::MoveUnit { unit, to: plot };
        assert_eq!(
            sim.validate(actor, &order).is_ok(),
            allowed,
            "{case}: {:?}",
            sim.validate(actor, &order)
        );
        assert_eq!(
            sim.player_view().unwrap().allows(&order).unwrap(),
            allowed,
            "observed {case}"
        );
        if allowed {
            move_to(&mut sim, actor, unit, plot);
            excavation(&mut sim, unit, actor, plot);
            assert_eq!(
                !sim.game.systems.diplomacy.incidents.is_empty(),
                incident,
                "{case}"
            );
        }
    }
}

#[test]
fn terracotta_escort_checks_each_member_and_stale_border_observations_remain_conditional() {
    let (mut sim, city, unit, actor, plot) = foreign();
    sim.game
        .world
        .wonders
        .insert(WonderKind::TerracottaArmy, city);
    let from = sim.game.units.get(unit).unwrap().plot;
    let order = Command::MoveUnit { unit, to: plot };
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    let military = sim.game.units.insert(Unit {
        owner: actor,
        kind: "warrior".into(),
        hp: 100,
        plot: from,
        movement: c6_sim::MovementPoints::from_whole(10),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .units
        .push(military);
    sim.execute(
        actor,
        Command::System(c6_sim::systems::SystemCommand::Tactics(
            c6_sim::tactics::Command::LinkEscort {
                military,
                civilian: unit,
            },
        )),
    )
    .unwrap();
    assert!(c6_sim::query::can_enter(&sim.rules, &sim.game, unit, plot));
    assert!(!c6_sim::query::can_enter(
        &sim.rules, &sim.game, military, plot
    ));
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(plot));
    assert!(!view.allows(&order).unwrap());
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, order.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let player = sim.game.players.get_mut(actor).unwrap();
    assert!(player.visible.remove(&plot));
    let view = sim.player_view().unwrap();
    assert_eq!(view.known_plot(plot).unwrap().owner, Some(PlayerId(1)));
    assert!(view.allows(&order).unwrap());
    assert_eq!(view.move_unit_remaining(unit, plot), None);
    let player = sim.game.players.get_mut(actor).unwrap();
    let remembered = player.known_plots.remove(&plot).unwrap();
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    let player = sim.game.players.get_mut(actor).unwrap();
    player.known_plots.insert(plot, remembered);
    player.visible.insert(plot);
    grant(&mut sim, PlayerId(1), actor);
    let view = sim.player_view().unwrap();
    assert!(view.allows(&order).unwrap());
    assert!(view.move_unit_remaining(unit, plot).is_some());
    move_to(&mut sim, actor, unit, plot);
    assert_eq!(sim.game.units.get(military).unwrap().plot, plot);
}

#[test]
fn actual_refused_digs_allow_later_same_round_requests_without_stacking() {
    let (mut sim, _, unit, actor, plot) = foreign();
    let victim = PlayerId(1);
    grant(&mut sim, victim, actor);
    move_to(&mut sim, actor, unit, plot);
    excavation(&mut sim, unit, actor, plot);
    request(&mut sim, actor, victim, PromiseKind::StopDigging);
    respond(&mut sim, actor, 0, false);
    roundtrip(&mut sim);
    let next = next_site(&sim);
    fresh(&mut sim, unit, next);
    excavation(&mut sim, unit, actor, next);
    assert_eq!(d::grievances(&sim.game, victim, actor), 50);
    sim.game.active_player = victim;
    let req = Command::System(c6_sim::systems::SystemCommand::Diplomacy(
        d::Command::RequestPromise {
            target: actor,
            kind: PromiseKind::StopDigging,
        },
    ));
    assert!(sim.player_view().unwrap().allows(&req).unwrap());
    request(&mut sim, actor, victim, PromiseKind::StopDigging);
    respond(&mut sim, actor, 1, false);
    let next = next_site(&sim);
    fresh(&mut sim, unit, next);
    excavation(&mut sim, unit, actor, next);
    assert_eq!(d::grievances(&sim.game, victim, actor), 100);
    assert_eq!(sim.game.systems.diplomacy.promises[0].offenses, 1);
    assert_eq!(sim.game.systems.diplomacy.promises[1].offenses, 1);
    roundtrip(&mut sim);
}

#[test]
fn excavation_prerequisite_failures_preserve_full_game_and_rng() {
    for failure in [
        "occupied museum",
        "home",
        "charge",
        "movement",
        "site",
        "revelation",
        "visibility",
        "closed borders",
    ] {
        let (mut sim, city, unit, actor, plot) = foreign();
        grant(&mut sim, PlayerId(1), actor);
        move_to(&mut sim, actor, unit, plot);
        sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
        let cmd = dig(unit, plot);
        match failure {
            "occupied museum" => {
                for index in 0..3 {
                    sim.game.systems.culture.works.push(culture::Work {
                        name: "Occupied".into(),
                        creator: "other site".into(),
                        kind: culture::WorkKind::Artifact,
                        era: Era::Ancient,
                        origin: actor,
                        location: Slot {
                            city,
                            building: "archaeological_museum".into(),
                            index,
                        }
                        .into(),
                    });
                }
            }
            "home" => {
                sim.game.systems.culture.archaeologist_museum.remove(&unit);
            }
            "charge" => {
                sim.game.units.get_mut(unit).unwrap().charges = 0;
            }
            "movement" => {
                sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::ZERO;
            }
            "site" => {
                sim.game.systems.culture.sites.remove(&plot);
            }
            "revelation" => {
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .civics
                    .remove("natural_history");
            }
            "visibility" => {
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .visible
                    .remove(&plot);
            }
            "closed borders" => {
                sim.game.systems.diplomacy.treaties.clear();
            }
            _ => unreachable!(),
        }
        let before = serde_json::to_string(&sim.game).unwrap();
        let error = culture::validate(&sim.rules, &sim.game, actor, &cmd).unwrap_err();
        let direct_events = culture::apply(&sim.rules, &mut sim.game, actor, cmd.clone());
        assert_eq!(direct_events, vec![error], "{failure}");
        assert_eq!(
            serde_json::to_string(&sim.game).unwrap(),
            before,
            "{failure}"
        );
        assert!(
            sim.execute(
                actor,
                Command::System(c6_sim::systems::SystemCommand::Culture(cmd))
            )
            .is_err(),
            "{failure}"
        );
        assert_eq!(
            serde_json::to_string(&sim.game).unwrap(),
            before,
            "{failure}"
        );
    }
}

#[test]
fn expired_newer_resolution_never_reactivates_old_history_or_move_troops_callbacks() {
    let (mut sim, _, _, actor, plot) = foreign();
    let victim = PlayerId(1);
    let kind = PromiseKind::MoveTroops;
    d::record_diplomatic_incident(&mut sim.game, actor, victim, kind);
    request(&mut sim, actor, victim, kind);
    respond(&mut sim, actor, 0, true);
    d::record_promise_offense(&mut sim.game, actor, victim, kind);
    assert_eq!(sim.game.systems.diplomacy.promises[0].offenses, 0);
    sim.game.turn = sim.game.systems.diplomacy.promises[0]
        .accepted_turn
        .unwrap()
        + 10;
    d::record_promise_offense(&mut sim.game, actor, victim, kind);
    assert_eq!(d::grievances(&sim.game, victim, actor), 100);
    sim.game.turn = sim.game.systems.diplomacy.promises[0].expires;
    d::record_diplomatic_incident(&mut sim.game, actor, victim, kind);
    request(&mut sim, actor, victim, kind);
    respond(&mut sim, actor, 1, false);
    // Admit older overlapping history while retaining its genuine source occurrence.
    sim.game.systems.diplomacy.promises[0].expires = 100;
    sim.game.systems.diplomacy.promises[0].broken = None;
    roundtrip(&mut sim);
    d::record_diplomatic_incident(&mut sim.game, actor, victim, kind);
    assert_eq!(d::grievances(&sim.game, victim, actor), 150);
    assert_eq!(sim.game.systems.diplomacy.promises[0].offenses, 1);
    sim.game.turn = sim.game.systems.diplomacy.promises[1].expires;
    d::record_diplomatic_incident(&mut sim.game, actor, victim, kind);
    assert_eq!(d::grievances(&sim.game, victim, actor), 150);
    // Request eligibility must also ignore the superseded accepted row.
    request(&mut sim, actor, victim, kind);
    assert_eq!(sim.game.systems.diplomacy.promises.len(), 3);
    respond(&mut sim, actor, 2, true);
    let military = sim.game.units.insert(Unit {
        owner: actor,
        kind: "warrior".into(),
        hp: 100,
        plot,
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .units
        .push(military);
    sim.game
        .players
        .get_mut(victim)
        .unwrap()
        .visible
        .insert(plot);
    sim.game.turn = sim.game.systems.diplomacy.promises[2]
        .accepted_turn
        .unwrap()
        + 10;
    d::on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.systems.diplomacy.promises[0].offenses, 1);
    assert_eq!(sim.game.systems.diplomacy.promises[2].offenses, 1);
    assert_eq!(
        sim.game.systems.diplomacy.promises[2].broken,
        Some(sim.game.turn)
    );
}

fn finish_activation(sim: &mut Simulator) {
    let actor = sim.game.active_player;
    for _ in 0..12 {
        if sim.validate(actor, &Command::EndTurn).is_ok() {
            sim.execute(actor, Command::EndTurn).unwrap();
            return;
        }
        let view = sim.player_view().unwrap();
        let choice = view
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|c| {
                view.obligations().iter().any(|need| {
                    matches!(
                        (need, c),
                        (
                            c6_sim::engine::Obligation::Research,
                            Command::ChooseResearch { .. }
                        ) | (
                            c6_sim::engine::Obligation::Civic,
                            Command::ChooseCivic { .. }
                        ) | (
                            c6_sim::engine::Obligation::Production(_),
                            Command::SetProduction { .. }
                        ) | (
                            c6_sim::engine::Obligation::PolicyLoadout,
                            Command::SetPolicies { .. }
                        )
                    )
                })
            })
            .expect("fixture only needs ordinary external upkeep choices");
        sim.execute(actor, choice).unwrap();
    }
    panic!("fixture failed to finish activation");
}
#[test]
fn dig_pending_request_resume_and_real_end_turn_do_not_choose_a_response() {
    let (mut sim, _, unit, actor, plot) = foreign();
    grant(&mut sim, PlayerId(1), actor);
    move_to(&mut sim, actor, unit, plot);
    excavation(&mut sim, unit, actor, plot);
    roundtrip(&mut sim); // Extracted state before request.
    request(&mut sim, actor, PlayerId(1), PromiseKind::StopDigging);
    roundtrip(&mut sim);
    let round = sim.game.turn;
    finish_activation(&mut sim);
    let free_cities = sim.game.active_player;
    assert_eq!(
        sim.game.players.get(free_cities).unwrap().kind,
        PlayerKind::FreeCities
    );
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.turn, round + 1);
    assert_eq!(sim.game.active_player, actor);
    finish_activation(&mut sim);
    assert_eq!(sim.game.systems.diplomacy.promises[0].accepted, None);
    assert_eq!(sim.game.systems.diplomacy.incidents.len(), 1);
    assert_eq!(d::grievances(&sim.game, PlayerId(1), actor), 0);
    roundtrip(&mut sim);
}
