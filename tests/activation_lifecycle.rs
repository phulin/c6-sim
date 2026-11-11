use c6_sim::{
    engine::{AttackTarget, Command, ResolutionPhase, Simulator},
    ids::{PlayerId, PlotId, UnitId},
    model::{PlayerKind, Terrain, Unit},
    ordinary_content::{PendingUnitGrant, pending_unit_grants},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture(major_players: u32, city_states: u32) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            major_players,
            city_states,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn select_research(sim: &mut Simulator, actor: PlayerId) {
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
}

fn add_ship(sim: &mut Simulator, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(sim.rules.units[kind].movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

#[test]
fn naval_raider_stays_visible_to_opponent_until_its_next_activation() {
    let mut sim = fixture(2, 0);
    let (actor, other) = (PlayerId(0), PlayerId(1));
    let (raider_plot, target_plot) = (PlotId(0), PlotId(2));
    assert_eq!(sim.game.board.distance(raider_plot, target_plot), Some(2));
    for plot in [raider_plot, PlotId(1), target_plot] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Coast;
        tile.feature = None;
        tile.hills = false;
    }
    let raider = add_ship(&mut sim, actor, "privateer", raider_plot);
    let frigate = add_ship(&mut sim, other, "frigate", target_plot);
    sim.game.diplomacy.relation_mut(actor, other).at_war = true;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(
        sim.game
            .players
            .get(other)
            .unwrap()
            .visible
            .contains(&raider_plot)
    );
    assert!(!visibility::unit_visible(
        &sim.rules, &sim.game, other, raider
    ));

    select_research(&mut sim, actor);
    sim.execute(
        actor,
        Command::Attack {
            attacker: raider,
            target: AttackTarget::Unit(frigate),
        },
    )
    .unwrap();
    let spent_movement = sim.game.units.get(raider).unwrap().movement;
    assert_eq!(sim.game.units.get(raider).unwrap().attacks_remaining, 0);
    let report = sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (1, Some(other)));
    assert_eq!(sim.game.units.get(raider).unwrap().movement, spent_movement);
    assert_eq!(sim.game.units.get(raider).unwrap().attacks_remaining, 0);

    let frame = sim.decision_frame().unwrap();
    assert!(
        frame
            .observation()
            .units
            .iter()
            .any(|(id, _)| *id == raider)
    );
    let counterattack = Command::Attack {
        attacker: frigate,
        target: AttackTarget::Unit(raider),
    };
    assert!(frame.action_space().contains(&counterattack));
    assert!(sim.validate(other, &counterattack).is_ok());

    select_research(&mut sim, other);
    let report = sim.execute(other, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (2, Some(actor)));
    let ready = sim.game.units.get(raider).unwrap();
    assert_eq!(ready.attacks_remaining, 1);
    assert_eq!(
        ready.movement,
        c6_sim::MovementPoints::from_whole(sim.rules.units["privateer"].movement)
    );
    let view = visibility::observe_with_rules(&sim.rules, &sim.game, other).unwrap();
    assert!(view.visible.contains(&raider_plot));
    assert!(!view.units.iter().any(|(id, _)| *id == raider));
}

#[test]
fn first_and_subsequent_npc_activations_reset_only_incoming_readiness() {
    let mut sim = fixture(1, 1);
    let (actor, city_state) = (PlayerId(0), PlayerId(1));
    let major_units = sim.game.players.get(actor).unwrap().units.clone();
    let rested = major_units[0];
    let moved = major_units[1];
    let npc = sim.game.players.get(city_state).unwrap();
    let npc_unit = npc.units[0];
    let npc_city = npc.cities[0];
    assert_eq!(npc.kind, PlayerKind::CityState);
    let first = sim.decision_frame().unwrap();
    assert_eq!((first.turn(), first.player()), (1, actor));
    assert!(major_units.iter().all(|&id| {
        let unit = sim.game.units.get(id).unwrap();
        !unit.movement.is_empty() && unit.attacks_remaining == 1
    }));
    assert_eq!(sim.game.flow.phase, ResolutionPhase::Decisions);
    assert!(sim.game.flow.pending_events.is_empty());
    assert_eq!(sim.game.players.get(actor).unwrap().diplomatic_favor, 0);

    for id in [rested, moved, npc_unit] {
        sim.game.units.get_mut(id).unwrap().hp = 70;
    }
    sim.game.units.get_mut(npc_unit).unwrap().movement = c6_sim::MovementPoints::from_whole(0);
    sim.game.units.get_mut(npc_unit).unwrap().attacks_remaining = 0;
    sim.game
        .systems
        .ordinary_content
        .pending_units
        .push(PendingUnitGrant {
            actor: city_state,
            city: npc_city,
            kind: "builder".into(),
            remaining: 1,
        });
    select_research(&mut sim, actor);
    assert_eq!(pending_unit_grants(&sim.game, city_state).len(), 1);
    sim.execute(actor, Command::SkipUnit { unit: moved })
        .unwrap();
    let report = sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (1, Some(city_state)));
    let npc_frame = sim.decision_frame().unwrap();
    assert_eq!(npc_frame.player(), city_state);
    assert!(pending_unit_grants(&sim.game, city_state).is_empty());
    assert!(
        npc_frame
            .observation()
            .units
            .iter()
            .any(|(_, unit)| { unit.owner == city_state && unit.kind == "builder" })
    );
    let npc_unit_state = sim.game.units.get(npc_unit).unwrap();
    assert_eq!(npc_unit_state.hp, 70);
    assert_eq!(
        npc_unit_state.movement,
        c6_sim::MovementPoints::from_whole(sim.rules.units["warrior"].movement)
    );
    assert_eq!(npc_unit_state.attacks_remaining, 1);
    assert_eq!(sim.game.units.get(rested).unwrap().hp, 70);
    assert_eq!(
        sim.game.units.get(moved).unwrap().movement,
        c6_sim::MovementPoints::from_whole(0)
    );

    sim.game.systems.tactics.city_attacks.insert(npc_city);
    sim.game
        .systems
        .tactics
        .city_attack_counts
        .insert(npc_city, 1);
    sim.execute(city_state, Command::SkipUnit { unit: npc_unit })
        .unwrap();
    let report = sim.execute(city_state, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (2, Some(actor)));
    assert!(sim.game.systems.tactics.city_attacks.contains(&npc_city));
    assert_eq!(
        sim.game.units.get(npc_unit).unwrap().movement,
        c6_sim::MovementPoints::from_whole(0)
    );
    assert!(sim.game.units.get(rested).unwrap().hp > 70);
    assert_eq!(sim.game.units.get(moved).unwrap().hp, 70);
    assert!(!sim.game.units.get(moved).unwrap().movement.is_empty());

    let report = sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (2, Some(city_state)));
    assert!(!sim.game.systems.tactics.city_attacks.contains(&npc_city));
    assert!(
        !sim.game
            .systems
            .tactics
            .city_attack_counts
            .contains_key(&npc_city)
    );
    assert_eq!(sim.game.units.get(npc_unit).unwrap().hp, 70);
    assert!(!sim.game.units.get(npc_unit).unwrap().movement.is_empty());
}
