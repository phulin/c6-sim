use crate::model::UnitKind;
use super::*;
use crate::model::{DistrictKind, PolicyKind};
use crate::research::{membership::CivicId, membership::TechnologyId};
use crate::{
    engine::{AttackMode, AttackTarget, Obligation, Simulator},
    hex::Board,
    ids::{PlayerId, PlotId},
    model::{Plot, Production},
    production::QueueEdit,
    rules::{BuildingDef, ResearchDef, Ruleset},
    setup::{GameConfig, new_game},
    systems::{CaptureDisposition, PendingCapture, SystemCommand},
};
use std::sync::Arc;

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
        TechnologyId::Archery.into(),
        ResearchDef {
            cost: 100,
            ..ResearchDef::default()
        },
    );
    rules.buildings.insert(
        crate::model::BuildingKind::Granary,
        BuildingDef {
            district: DistrictKind::CityCenter,
            cost: 25,
            ..BuildingDef::default()
        },
    );
    let mut sim = simulator(rules);
    let actor = sim.game.active_player;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civic_research
        .selected = None;
    let opening = sim.player_view().unwrap().action_space().unwrap();
    assert!(opening.obligations.is_empty());
    let research = Command::ChooseResearch {
        technology: TechnologyId::Archery,
    };
    let commands = opening.representative_commands();
    let research_index = commands
        .iter()
        .position(|command| *command == research)
        .unwrap();
    let founder_index = commands
        .iter()
        .position(|command| matches!(command, Command::FoundCity { .. }))
        .unwrap();
    let founder = commands[founder_index].clone();
    assert!(research_index < founder_index);
    assert_eq!(opening.availability(&research), Some(&Availability::Known));
    assert_eq!(opening.availability(&founder), Some(&Availability::Known));
    assert_eq!(
        opening.availability(&Command::EndTurn),
        Some(&Availability::Known)
    );
    sim.execute(actor, founder).unwrap();

    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert(TechnologyId::Writing);
    player.gold.set_cents(100_000);
    let city = player.capital.unwrap();
    let output = sim.player_view().unwrap().action_space().unwrap();
    assert_eq!(
        output.obligations,
        [
            Obligation::Research,
            Obligation::Civic,
            Obligation::Production(city)
        ]
    );
    let item = Production::Building(crate::model::BuildingKind::Granary);
    let select = Command::SetProduction {
        city,
        production: item.clone(),
    };
    let append = Command::EditProductionQueue {
        city,
        edit: QueueEdit::Append { item },
    };
    let family = output
        .families
        .iter()
        .find(|family| family.choices.contains(&select))
        .unwrap();
    let ActionFamily::Base(commands) = &family.choices else {
        panic!("expected a construction family");
    };
    assert_eq!(commands, &[select, append.clone()]);
    assert_eq!(family.availability, Availability::Known);
    assert_eq!(family.resolves, [Obligation::Production(city)]);
    assert!(output.obligations.contains(&Obligation::Production(city)));
    sim.execute(actor, append).unwrap();
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append {
                item: Production::Unit(UnitKind::Warrior.into()),
            },
        },
    )
    .unwrap();
    let session = sim.decision_session();
    let queued = session.player_view().unwrap().action_space().unwrap();
    assert!(!queued.obligations.contains(&Obligation::Production(city)));
    for edit in [
        QueueEdit::RemoveActive,
        QueueEdit::Remove { index: 0 },
        QueueEdit::SwapActive { index: 0 },
    ] {
        assert_eq!(
            queued.availability(&Command::EditProductionQueue { city, edit }),
            Some(&Availability::Known)
        );
    }
    assert_eq!(
        queued.availability(&Command::EditProductionQueue {
            city,
            edit: QueueEdit::SwapActive { index: 1 }
        }),
        None
    );
}

#[test]
fn capture_and_policy_families_coexist_while_sampling_prefers_capture() {
    let mut sim = simulator(Ruleset::stock());
    let actor = sim.game.active_player;
    let rival = sim.game.players.ids().find(|&id| id != actor).unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::CodeOfLaws);
    let policy = sim.player_view().unwrap().action_space().unwrap();
    assert_eq!(policy.obligations[0], Obligation::PolicyLoadout);
    let policies = Command::SetPolicies {
        policies: vec![PolicyKind::Discipline, PolicyKind::GodKing],
    };
    let research = Command::ChooseResearch {
        technology: TechnologyId::Pottery,
    };
    assert_eq!(policy.availability(&policies), Some(&Availability::Known));
    assert_eq!(policy.availability(&research), None);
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
    let blocked = sim.player_view().unwrap().action_space().unwrap();
    assert_eq!(blocked.obligations[0], Obligation::CapturedCity(city));
    let keep = Command::System(SystemCommand::ResolveCapturedCity {
        city,
        disposition: CaptureDisposition::Keep,
    });
    assert_eq!(blocked.obligations[1], Obligation::PolicyLoadout);
    assert_eq!(blocked.availability(&policies), Some(&Availability::Known));
    assert_eq!(blocked.availability(&research), None);
    assert_eq!(blocked.availability(&keep), Some(&Availability::Known));
    for command in [&keep, &policies] {
        assert!(sim.player_view().unwrap().allows(command).unwrap());
        assert!(sim.validate(actor, command).is_ok());
    }
    assert!(blocked.representative_commands().contains(&keep));
    assert!(
        blocked
            .sample(&mut crate::rng::Rng::new(0))
            .is_some_and(|command| Obligation::CapturedCity(city).resolves(&command))
    );

    sim.execute(actor, keep).unwrap();
    assert!(sim.validate(actor, &research).is_err());
    sim.execute(actor, policies).unwrap();
    assert!(sim.validate(actor, &research).is_ok());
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
    let unit = |owner, plot, kind: UnitKind| Unit {
        owner,
        plot: PlotId(plot),
        kind,
        hp: 100,
        movement: crate::MovementPoints::ONE,
        attacks_remaining: 1,
        ..Unit::default()
    };
    let attacker = crate::lifecycle::insert_unit(&mut sim.game, unit(actor, 6, UnitKind::Archer));
    let target = crate::lifecycle::insert_unit(&mut sim.game, unit(rival, 7, UnitKind::Warrior));
    sim.game.diplomacy.relation_mut(actor, rival).at_war = true;
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let actual = sim.player_view().unwrap().action_space().unwrap();
    let attack = |mode, target| Command::Attack {
        attacker,
        mode,
        target,
    };
    let unit_target = AttackTarget::Unit(target);
    let plot_target = AttackTarget::Plot(PlotId(7));
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&attack(AttackMode::Ranged, unit_target))
            .unwrap()
    );
    assert!(matches!(
        actual.availability(&attack(AttackMode::Ranged, plot_target)),
        Some(Availability::Conditional { .. })
    ));
    assert_eq!(
        actual.availability(&attack(AttackMode::Melee, plot_target)),
        None
    );
    assert_eq!(
        actual
            .representative_commands()
            .into_iter()
            .filter(|command| matches!(command, Command::Attack { .. }))
            .collect::<Vec<_>>(),
        [attack(AttackMode::Ranged, plot_target)]
    );
}
