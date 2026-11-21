use c6_sim::{
    Command, MovementPoints, Simulator,
    action_space::{self, Availability},
    content::stock_ruleset,
    engine::MovementResult,
    ids::{PlayerId, PlotId, UnitId},
    model::{Plot, Terrain, Unit},
    setup::{GameConfig, new_game},
    tactics,
    visibility::{self, Observation},
};

const ACTOR: PlayerId = PlayerId(0);
const OWNER: PlayerId = PlayerId(1);
const FROM: PlotId = PlotId(0);
const TO: PlotId = PlotId(1);

fn fixture() -> (Simulator, UnitId) {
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
    game.cities = Default::default();
    game.systems.geography = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.met.clear();
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
    for tile in &mut game.board.plots {
        *tile = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    game.board.river_edges.clear();
    game.board.cliff_edges.clear();
    game.board.get_mut(TO).unwrap().owner = Some(OWNER);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .civics
        .insert("early_empire".into());
    let unit = game.units.insert(Unit {
        owner: ACTOR,
        kind: "trader".into(),
        plot: FROM,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        movement_start: Some(MovementPoints::from_whole(2)),
        ..Default::default()
    });
    game.players.get_mut(ACTOR).unwrap().units.push(unit);
    visibility::refresh_visibility(&rules, &mut game);
    (
        Simulator {
            rules: rules.into(),
            game,
        },
        unit,
    )
}

fn observe(sim: &Simulator) -> Observation {
    visibility::observe_with_rules(&sim.rules, &sim.game, ACTOR).unwrap()
}

fn command(unit: UnitId) -> Command {
    Command::MoveUnit { unit, to: TO }
}

#[test]
fn visible_unmet_owner_closed_border_is_absent_from_movement_choices() {
    let (mut sim, unit) = fixture();
    let observation = observe(&sim);
    assert!(observation.visible.contains(&TO));
    assert!(!observation.player.met.contains(&OWNER));
    assert!(!observation.known_players[&OWNER].open_borders);
    assert!(!action_space::from_observation(&sim.rules, &observation).contains(&command(unit)));
    assert!(
        !sim.decision_frame()
            .unwrap()
            .action_space()
            .contains(&command(unit))
    );
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ACTOR, command(unit)).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn visible_unmet_owner_grants_and_war_match_step_execution() {
    for war in [false, true] {
        let (mut sim, unit) = fixture();
        if war {
            sim.game.diplomacy.relation_mut(ACTOR, OWNER).at_war = true;
        } else {
            sim.game
                .players
                .get_mut(OWNER)
                .unwrap()
                .civics
                .remove("early_empire");
        }
        let observation = observe(&sim);
        assert_eq!(observation.known_players[&OWNER].at_war, war);
        assert_eq!(observation.known_players[&OWNER].open_borders, !war);
        assert!(action_space::from_observation(&sim.rules, &observation).contains(&command(unit)));
        assert!(
            sim.decision_frame()
                .unwrap()
                .action_space()
                .contains(&command(unit))
        );
        assert_eq!(
            sim.execute(ACTOR, command(unit))
                .unwrap()
                .movement
                .unwrap()
                .result,
            MovementResult::Moved { to: TO }
        );
    }
}

#[test]
fn hidden_border_grants_do_not_change_actor_choices_and_obstruction_stops() {
    let (mut closed, unit) = fixture();
    closed
        .game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .remove(&TO);
    let mut open = Simulator {
        rules: closed.rules.clone(),
        game: closed.game.clone(),
    };
    open.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .civics
        .remove("early_empire");
    let closed_view = observe(&closed);
    let open_view = observe(&open);
    assert!(!closed_view.known_players.contains_key(&OWNER));
    assert_eq!(
        serde_json::to_value(&closed_view).unwrap(),
        serde_json::to_value(&open_view).unwrap()
    );
    assert!(action_space::from_observation(&closed.rules, &closed_view).contains(&command(unit)));
    assert_eq!(
        closed
            .execute(ACTOR, command(unit))
            .unwrap()
            .movement
            .unwrap()
            .result,
        MovementResult::Stopped
    );
    assert_eq!(
        closed.game.units.get(unit).unwrap().activity,
        c6_sim::model::UnitActivity::Active
    );
    assert_eq!(
        open.execute(ACTOR, command(unit))
            .unwrap()
            .movement
            .unwrap()
            .result,
        MovementResult::Moved { to: TO }
    );
}

#[test]
fn wrapped_escort_uses_only_disclosed_destination_occupants() {
    let (mut sim, civilian) = fixture();
    sim.game.board.wrap_x = true;
    let to = PlotId(sim.game.board.width - 1);
    let template = sim.game.units.get_mut(civilian).unwrap();
    template.kind = "builder".into();
    let warrior = Unit {
        kind: "warrior".into(),
        ..template.clone()
    };
    let escort = sim.game.units.insert(warrior.clone());
    let blocker = sim.game.units.insert(Unit {
        plot: to,
        ..warrior
    });
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .units
        .extend([escort, blocker]);
    tactics::apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        tactics::Command::LinkEscort {
            military: escort,
            civilian,
        },
    );
    visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let step = Command::MoveUnit { unit: civilian, to };
    let mut observation = observe(&sim);
    observation.units.reverse();
    assert!(observation.visible.contains(&to));
    assert!(!action_space::from_observation(&sim.rules, &observation).contains(&step));

    let mut missing_escort = observation.clone();
    missing_escort.units.retain(|(id, _)| *id != escort);
    assert!(matches!(
        action_space::from_observation(&sim.rules, &missing_escort).availability(&step),
        Some(Availability::Conditional { .. })
    ));

    observation.visible.remove(&to);
    assert!(matches!(
        action_space::from_observation(&sim.rules, &observation).availability(&step),
        Some(Availability::Conditional { .. })
    ));
}
