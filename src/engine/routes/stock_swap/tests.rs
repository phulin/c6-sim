use super::*;
use crate::model::UnitKind;
use crate::{
    MovementPoints, RouteTier,
    action_space::Availability,
    content::stock_ruleset,
    engine::{Command, Simulator, routes},
    model::{Feature, Plot, StandingOrder, Unit},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
};

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const FROM: PlotId = PlotId(0);
const TO: PlotId = PlotId(1);
const DISTANT: PlotId = PlotId(3);

fn fixture() -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.known_cliff_edges.clear();
    }
    game.systems.geography = Default::default();
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    game.board.plots.fill(Plot::default());
    Simulator {
        rules: rules.into(),
        game,
    }
}

fn add(sim: &mut Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    crate::lifecycle::insert_unit(
        &mut sim.game,
        Unit {
            owner,
            kind,
            plot,
            hp: 100,
            movement: MovementPoints::from_whole(2),
            movement_start: Some(MovementPoints::from_whole(2)),
            attacks_remaining: 1,
            ..Default::default()
        },
    )
}

fn pair(sim: &mut Simulator) -> (UnitId, UnitId) {
    let archer = add(sim, ACTOR, UnitKind::Archer, FROM);
    let warrior = add(sim, ACTOR, UnitKind::Warrior, TO);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (archer, warrior)
}

fn order(unit: UnitId) -> Command {
    Command::SwapUnits { unit, to: TO }
}

fn assert_rejected(sim: &mut Simulator, command: Command, reason: &str) {
    let before = serde_json::to_value(&sim.game).unwrap();
    let invalid = sim.validate(ACTOR, &command).unwrap_err();
    assert!(format!("{invalid:?}").contains(reason), "{invalid:?}");
    assert_eq!(sim.execute(ACTOR, command).unwrap_err(), invalid);
    assert_eq!(serde_json::to_value(&sim.game).unwrap(), before);
}

#[test]
fn checked_swap_publishes_both_flat_legs_and_wakes_restored_orders() {
    let mut sim = fixture();
    let (archer, warrior) = pair(&mut sim);
    sim.game.units.get_mut(archer).unwrap().standing_order = StandingOrder::MoveTo {
        destination: DISTANT,
        allow_attack: false,
    };
    sim.game.units.get_mut(warrior).unwrap().standing_order = StandingOrder::Hold;
    sim.game = serde_json::from_value(serde_json::to_value(&sim.game).unwrap()).unwrap();
    let command = order(archer);
    assert!(sim.player_view().unwrap().allows(&command).unwrap());
    assert_eq!(
        sim.player_view().unwrap().swap_unit_destinations(archer),
        [TO]
    );
    assert!(matches!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&command),
        Some(Availability::Conditional { .. })
    ));
    sim.validate(ACTOR, &command).unwrap();

    let mut session = sim.decision_session();
    let report = session.execute(ACTOR, command).unwrap();
    let (scoped, full) = session.publication_counts();
    assert_eq!(scoped + full, 2);
    let game = session.game();
    assert_eq!(game.flow.phase, crate::engine::ResolutionPhase::Decisions);
    assert!(game.flow.pending_events.is_empty());
    for (unit, dest) in [(archer, TO), (warrior, FROM)] {
        let state = game.units.get(unit).unwrap();
        assert_eq!(state.plot, dest);
        assert_eq!(state.movement, MovementPoints::ONE);
        assert_eq!(state.attacks_remaining, 1);
        assert_eq!(state.standing_order, StandingOrder::None);
    }
    let moves: Vec<_> = report
        .events
        .iter()
        .filter(|event| event.contains(" moved to "))
        .collect();
    assert_eq!(
        moves,
        [
            &format!("Unit {} moved to {}", archer.0, TO.0),
            &format!("Unit {} moved to {}", warrior.0, FROM.0)
        ]
    );
    assert!(game.units.plot_entry_order(archer) < game.units.plot_entry_order(warrior));
}

#[test]
fn swap_charges_different_leg_costs_and_respects_the_targets_raw_return_price() {
    let mut sim = fixture();
    let (archer, warrior) = pair(&mut sim);
    sim.game.board.get_mut(FROM).unwrap().hills = true;
    sim.game.board.get_mut(TO).unwrap().feature = Some(Feature::Marsh);
    sim.game.board.get_mut(FROM).unwrap().road = RouteTier::Modern;
    sim.game.board.get_mut(TO).unwrap().road = RouteTier::Modern;
    sim.game.units.get_mut(warrior).unwrap().movement = MovementPoints::ONE;
    assert_rejected(&mut sim, order(archer), "source terrain");

    sim.game.units.get_mut(warrior).unwrap().movement = MovementPoints::from_whole(2);
    sim.execute(ACTOR, order(archer)).unwrap();
    for unit in [archer, warrior] {
        assert_eq!(
            sim.game.units.get(unit).unwrap().movement,
            MovementPoints::from_quarters(6)
        );
    }

    let mut sim = fixture();
    let (archer, warrior) = pair(&mut sim);
    sim.game.board.get_mut(FROM).unwrap().hills = true;
    sim.execute(ACTOR, order(archer)).unwrap();
    assert_eq!(
        sim.game.units.get(archer).unwrap().movement,
        MovementPoints::ONE
    );
    assert_eq!(
        sim.game.units.get(warrior).unwrap().movement,
        MovementPoints::ZERO
    );
}

#[test]
fn spent_target_can_enter_a_hill_city_center_for_one() {
    let mut sim = fixture();
    sim.game.board.get_mut(FROM).unwrap().hills = true;
    let settler = add(&mut sim, ACTOR, UnitKind::Settler, FROM);
    sim.execute(
        ACTOR,
        Command::FoundCity {
            settler,
            name: "Hill City".into(),
        },
    )
    .unwrap();
    let (archer, warrior) = pair(&mut sim);
    sim.game.units.get_mut(warrior).unwrap().movement = MovementPoints::ONE;
    sim.execute(ACTOR, order(archer)).unwrap();
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, FROM);
    assert_eq!(
        sim.game.units.get(warrior).unwrap().movement,
        MovementPoints::ZERO
    );
}

#[test]
fn ordinary_river_cost_applies_after_swap_readiness() {
    let mut sim = fixture();
    let (archer, warrior) = pair(&mut sim);
    assert!(sim.game.board.set_river(FROM, TO, true));
    sim.game.units.get_mut(archer).unwrap().movement = MovementPoints::ONE;
    assert_rejected(&mut sim, order(archer), "insufficient movement for terrain");
    sim.game.units.get_mut(archer).unwrap().movement = MovementPoints::from_whole(2);
    sim.execute(ACTOR, order(archer)).unwrap();
    assert_eq!(
        sim.game.units.get(archer).unwrap().movement,
        MovementPoints::ZERO
    );
    assert_eq!(
        sim.game.units.get(warrior).unwrap().movement,
        MovementPoints::ZERO
    );
}

#[test]
fn swap_targets_the_first_matching_raw_resident_in_entry_order() {
    let mut sim = fixture();
    let initiator = add(&mut sim, ACTOR, UnitKind::Builder, FROM);
    let religious = add(&mut sim, ACTOR, UnitKind::Missionary, TO);
    let foreign = add(&mut sim, RIVAL, UnitKind::Builder, TO);
    let first = add(&mut sim, ACTOR, UnitKind::Settler, TO);
    let second = add(&mut sim, ACTOR, UnitKind::Builder, TO);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .units
        .retain(|&id| id != first);
    let target = |sim: &Simulator| {
        select_target(
            &sim.rules,
            &sim.game,
            ACTOR,
            TO,
            StockUnitLocationLayer::Main,
            FormationClass::Civilian,
        )
        .unwrap()
    };
    assert_ne!(first, religious);
    assert_ne!(first, foreign);
    assert_eq!(target(&sim), first);
    sim.game.units.relocate(first, DISTANT).unwrap();
    sim.game.units.relocate(first, TO).unwrap();
    assert_eq!(target(&sim), second);
    // Excluding the selected unit does not bypass the other equally-classed unit.
    assert_rejected(&mut sim, order(initiator), "occupied");
}

#[test]
fn checked_rejection_leaves_orders_and_movements_intact() {
    let mut sim = fixture();
    let (archer, warrior) = pair(&mut sim);
    sim.game.units.get_mut(archer).unwrap().standing_order = StandingOrder::Sleep;
    sim.game.units.get_mut(warrior).unwrap().standing_order = StandingOrder::Hold;
    assert_rejected(
        &mut sim,
        Command::SwapUnits {
            unit: archer,
            to: DISTANT,
        },
        "adjacent",
    );
    sim.game.units.get_mut(warrior).unwrap().movement = MovementPoints::ZERO;
    assert_rejected(&mut sim, order(archer), "remaining movement");
    sim.game.units.get_mut(warrior).unwrap().movement = MovementPoints::ONE;
    sim.game.units.get_mut(warrior).unwrap().attacks_remaining = 0;
    assert_rejected(&mut sim, order(archer), "no usable movement");
    sim.game.units.get_mut(warrior).unwrap().attacks_remaining = 1;
    tactics::set_zone_of_control_stop(&mut sim.game, warrior, true);
    assert_rejected(&mut sim, order(archer), "Zone of Control");
    tactics::set_zone_of_control_stop(&mut sim.game, warrior, false);
    sim.game.units.get_mut(warrior).unwrap().kind = UnitKind::Builder.into();
    assert_rejected(&mut sim, order(archer), "formation class");
    sim.game.units.get_mut(warrior).unwrap().kind = UnitKind::Warrior.into();
    sim.game.units.get_mut(warrior).unwrap().owner = RIVAL;
    assert_rejected(&mut sim, order(archer), "same-owner");
}

#[test]
fn concealed_enemy_preserves_discovery_and_blocks_checked_execution() {
    let mut sim = fixture();
    let (archer, _) = pair(&mut sim);
    let rival = add(&mut sim, RIVAL, UnitKind::Warrior, TO);
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    let command = order(archer);
    assert!(visibility::unit_visible(
        &sim.rules, &sim.game, ACTOR, rival
    ));
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
    sim.game.players.get_mut(ACTOR).unwrap().visible.remove(&TO);
    assert!(!visibility::unit_visible(
        &sim.rules, &sim.game, ACTOR, rival
    ));
    assert!(sim.player_view().unwrap().allows(&command).unwrap());
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&command)
            .is_some()
    );
    assert_rejected(&mut sim, command.clone(), "occupied");

    add(&mut sim, ACTOR, UnitKind::Scout, TO);
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .availability(&command)
            .is_none()
    );
}

#[test]
fn swap_moves_both_linked_formations_and_clears_the_companions_orders() {
    let mut sim = fixture();
    let (archer, warrior) = pair(&mut sim);
    let settler = add(&mut sim, ACTOR, UnitKind::Settler, FROM);
    let builder = add(&mut sim, ACTOR, UnitKind::Builder, TO);
    for (military, civilian) in [(archer, settler), (warrior, builder)] {
        sim.execute(
            ACTOR,
            Command::System(SystemCommand::Tactics(tactics::Command::LinkEscort {
                military,
                civilian,
            })),
        )
        .unwrap();
        sim.game.units.get_mut(civilian).unwrap().standing_order = StandingOrder::Sleep;
    }
    sim.execute(ACTOR, order(archer)).unwrap();
    for (id, plot) in [
        (archer, TO),
        (settler, TO),
        (warrior, FROM),
        (builder, FROM),
    ] {
        let unit = sim.game.units.get(id).unwrap();
        assert_eq!(unit.plot, plot);
        assert_eq!(unit.movement, MovementPoints::ONE);
        assert_eq!(unit.standing_order, StandingOrder::None);
    }
    assert_eq!(tactics::escort(&sim.game, archer), Some(settler));
    assert_eq!(tactics::escort(&sim.game, warrior), Some(builder));
}

#[test]
fn failed_npc_swap_request_replaces_the_initiators_order_before_admission() {
    let mut sim = fixture();
    let (archer, warrior) = pair(&mut sim);
    sim.game.units.get_mut(archer).unwrap().standing_order = StandingOrder::Sleep;
    sim.game.units.get_mut(warrior).unwrap().standing_order = StandingOrder::Hold;
    sim.game.units.get_mut(warrior).unwrap().movement = MovementPoints::ZERO;
    assert!(!routes::execute_city_defense_order(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        order(archer),
        &mut Vec::new(),
        &mut PublicationState::default(),
    ));
    assert_eq!(
        sim.game.units.get(archer).unwrap().standing_order,
        StandingOrder::None
    );
    assert_eq!(
        sim.game.units.get(warrior).unwrap().standing_order,
        StandingOrder::Hold
    );
}

#[test]
fn apply_attempts_the_return_when_the_first_leg_cannot_enter() {
    let mut sim = fixture();
    let (archer, warrior) = pair(&mut sim);
    let plan = prepare(&sim.rules, &sim.game, ACTOR, archer, TO).unwrap();
    sim.game.units.get_mut(archer).unwrap().movement = MovementPoints::ZERO;
    sim.game.units.get_mut(warrior).unwrap().standing_order = StandingOrder::Sleep;
    let mut events = Vec::new();
    apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        plan,
        &mut events,
        &mut PublicationState::default(),
    );
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|event| event.contains("could not complete its Swap Units move"))
    );
    assert_eq!(sim.game.units.get(archer).unwrap().plot, FROM);
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, TO);
    assert_eq!(
        sim.game.units.get(warrior).unwrap().standing_order,
        StandingOrder::None
    );
}

#[test]
fn apply_preserves_the_first_leg_when_the_return_cannot_enter() {
    let mut sim = fixture();
    let (archer, warrior) = pair(&mut sim);
    let plan = prepare(&sim.rules, &sim.game, ACTOR, archer, TO).unwrap();
    sim.game.units.get_mut(warrior).unwrap().movement = MovementPoints::ZERO;
    let mut events = Vec::new();
    apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        plan,
        &mut events,
        &mut PublicationState::default(),
    );
    assert_eq!(sim.game.units.get(archer).unwrap().plot, TO);
    assert_eq!(
        sim.game.units.get(archer).unwrap().movement,
        MovementPoints::ONE
    );
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, TO);
    assert!(events.contains(&format!("Unit {} moved to {}", archer.0, TO.0)));
}
