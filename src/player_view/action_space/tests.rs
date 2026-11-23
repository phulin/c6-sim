use super::*;
use crate::{
    action_space::Family,
    engine::{AttackMode, AttackTarget, Obligation, Simulator},
    hex::Board,
    ids::{PlayerId, PlotId},
    model::{Plot, Production},
    production::QueueEdit,
    rules::{BuildingDef, ResearchDef, Ruleset},
    setup::{GameConfig, new_game},
    systems::{PendingCapture, SystemCommand},
};
use std::sync::Arc;

fn core_family(family: &Family) -> bool {
    matches!(
        family.choices,
        ActionFamily::Navigation(_)
            | ActionFamily::MoveTo(_)
            | ActionFamily::Attack(_)
            | ActionFamily::FoundCity(_)
            | ActionFamily::PolicyLoadout(_)
            | ActionFamily::Base(_)
            | ActionFamily::CapturedCity { .. }
    )
}

fn assert_core_parity(view: &PlayerView<'_>) -> ActionSpace {
    let actual = view.action_space().unwrap();
    let expected = crate::action_space::from_observation(view.rules, &view.export().unwrap());
    assert_eq!(actual.obligations, expected.obligations);
    let blocking = actual
        .obligations
        .iter()
        .map(Obligation::priority)
        .max()
        .filter(|priority| priority.blocking_message().is_some());
    let core_families = |space: &ActionSpace| {
        space
            .families
            .iter()
            .filter(|family| {
                core_family(family)
                    && blocking.is_none_or(|priority| {
                        family
                            .resolves
                            .iter()
                            .any(|need| need.priority() == priority)
                    })
            })
            .map(|family| format!("{family:?}"))
            .collect::<Vec<_>>()
    };
    let actual_families = core_families(&actual);
    let expected_families = core_families(&expected);
    for (index, (actual_family, expected_family)) in
        actual_families.iter().zip(&expected_families).enumerate()
    {
        assert_eq!(actual_family, expected_family, "family {index}");
    }
    assert_eq!(actual_families.len(), expected_families.len());
    actual
}

fn simulator(rules: Ruleset) -> Simulator {
    let game = new_game(
        &rules,
        GameConfig {
            seed: 42,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    Simulator::new(Arc::new(rules), game).unwrap()
}

#[test]
fn core_families_preserve_opening_and_construction_order() {
    let mut rules = Ruleset::stock();
    rules.technologies.insert(
        "authored_technology".into(),
        ResearchDef {
            cost: 100,
            ..ResearchDef::default()
        },
    );
    rules.buildings.insert(
        "authored_building".into(),
        BuildingDef {
            district: "city_center".into(),
            cost: 25,
            ..BuildingDef::default()
        },
    );
    let mut sim = simulator(rules);
    let actor = sim.game.active_player;
    let opening = assert_core_parity(&sim.player_view().unwrap());
    assert!(opening.contains(&Command::ChooseResearch {
        technology: "authored_technology".into(),
    }));
    let founder = opening
        .representative_commands()
        .into_iter()
        .find(|command| matches!(command, Command::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, founder).unwrap();

    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert("writing".into());
    player.gold = 100_000;
    let city = player.capital.unwrap();
    let output = assert_core_parity(&sim.player_view().unwrap());
    let item = Production::Building("authored_building".into());
    let append = Command::EditProductionQueue {
        city,
        edit: QueueEdit::Append { item },
    };
    assert!(output.contains(&append));
    assert!(output.obligations.contains(&Obligation::Production(city)));
    sim.execute(actor, append).unwrap();
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append {
                item: Production::Unit("warrior".into()),
            },
        },
    )
    .unwrap();
    let session = sim.decision_session();
    let queued = assert_core_parity(&session.player_view().unwrap());
    assert!(queued.contains(&Command::EditProductionQueue {
        city,
        edit: QueueEdit::SwapActive { index: 0 },
    }));
}

#[test]
fn core_families_preserve_blocking_priority() {
    let mut sim = simulator(Ruleset::stock());
    let actor = sim.game.active_player;
    let rival = sim.game.players.ids().find(|&id| id != actor).unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("code_of_laws".into());
    let policy = assert_core_parity(&sim.player_view().unwrap());
    assert!(policy.obligations.contains(&Obligation::PolicyLoadout));
    assert!(policy.contains(&Command::SetPolicies {
        policies: vec!["discipline".into(), "god_king".into()],
    }));
    let plot = sim
        .player_view()
        .unwrap()
        .owned_units()
        .next()
        .unwrap()
        .1
        .plot;
    let city = crate::lifecycle::insert_city(
        &mut sim.game,
        crate::model::City {
            owner: actor,
            founder: rival,
            plot,
            population: 2,
            ..Default::default()
        },
    );
    sim.game.systems.pending_captures.insert(
        city,
        PendingCapture {
            captor: actor,
            previous_owner: rival,
        },
    );
    let blocked = assert_core_parity(&sim.player_view().unwrap());
    assert_eq!(blocked.obligations[0], Obligation::CapturedCity(city));
    assert!(blocked.representative_commands().iter().any(|command| {
        matches!(
            command,
            Command::System(SystemCommand::ResolveCapturedCity { city: id, .. }) if *id == city
        )
    }));
}

#[test]
fn core_families_preserve_disclosed_attack_modes_and_targets() {
    let mut sim = simulator(Ruleset::stock());
    sim.game.board = Board::new(5, 3, false, Plot::default());
    sim.game.systems.geography = Default::default();
    sim.game.units = Default::default();
    let actor = sim.game.active_player;
    let rival = PlayerId(1);
    for (_, player) in sim.game.players.iter_mut() {
        player.units.clear();
        player.visible.clear();
        player.known_plots.clear();
        player.discovered.clear();
    }
    let unit = |owner, plot, kind: &str| Unit {
        owner,
        plot: PlotId(plot),
        kind: kind.into(),
        hp: 100,
        movement: crate::MovementPoints::ONE,
        attacks_remaining: 1,
        ..Unit::default()
    };
    let attacker = crate::lifecycle::insert_unit(&mut sim.game, unit(actor, 6, "archer"));
    let target = crate::lifecycle::insert_unit(&mut sim.game, unit(rival, 7, "warrior"));
    sim.game.diplomacy.relation_mut(actor, rival).at_war = true;
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let actual = assert_core_parity(&sim.player_view().unwrap());
    assert!(actual.contains(&Command::Attack {
        attacker,
        mode: AttackMode::Ranged,
        target: AttackTarget::Unit(target),
    }));
}
