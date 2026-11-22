use c6_sim::{
    Command, MovementPoints, Simulator,
    action_space::{self, Availability},
    content::stock_ruleset,
    culture,
    engine::{Currency, MovementResult},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Plot, Production, Terrain, Unit},
    production, query, religion,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics,
    visibility::{self, Observation},
};

#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/owner_activation.rs"]
mod owner_activation;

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
        kind: "warrior".into(),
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

fn add_friendly_unit(sim: &mut Simulator, kind: &str, plot: PlotId) -> UnitId {
    let unit = sim.game.units.insert(Unit {
        owner: ACTOR,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        movement_start: Some(MovementPoints::from_whole(2)),
        ..Default::default()
    });
    sim.game.players.get_mut(ACTOR).unwrap().units.push(unit);
    unit
}

fn city_with_only_center_deployment() -> (Simulator, CityId) {
    let (mut sim, settler) = fixture();
    sim.game.units.get_mut(settler).unwrap().kind = "settler".into();
    sim.execute(
        ACTOR,
        Command::FoundCity {
            settler,
            name: "Stacking".into(),
        },
    )
    .unwrap();
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    let city = player.cities[0];
    player.technologies.insert("masonry".into());
    player.gold = 100_000;
    for neighbor in sim.game.board.neighbors(FROM) {
        sim.game.board.get_mut(neighbor).unwrap().terrain = Terrain::Mountain;
    }
    add_friendly_unit(&mut sim, "warrior", FROM);
    (sim, city)
}

#[test]
fn friendly_combat_support_and_civilian_share_a_tile() {
    for (moving_kind, resident_kind) in [("battering_ram", "builder"), ("builder", "battering_ram")]
    {
        let (mut sim, moving) = fixture();
        sim.game.board.get_mut(TO).unwrap().owner = Some(ACTOR);
        sim.game.units.get_mut(moving).unwrap().kind = moving_kind.into();
        let resident = add_friendly_unit(&mut sim, resident_kind, TO);
        let military = add_friendly_unit(&mut sim, "warrior", TO);
        visibility::refresh_visibility(&sim.rules, &mut sim.game);

        let step = command(moving);
        assert!(sim.decision_frame().unwrap().action_space().contains(&step));
        assert_eq!(
            sim.execute(ACTOR, step).unwrap().movement.unwrap().result,
            MovementResult::Moved { to: TO }
        );
        for member in [moving, resident, military] {
            assert_eq!(sim.game.units.get(member).unwrap().plot, TO);
        }

        let duplicate = add_friendly_unit(&mut sim, "siege_tower", FROM);
        let blocked = command(duplicate);
        assert!(
            !sim.decision_frame()
                .unwrap()
                .action_space()
                .contains(&blocked)
        );
        let before = sim.snapshot_json().unwrap();
        assert!(sim.execute(ACTOR, blocked).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }
}

#[test]
fn support_recruitment_uses_the_city_center_beside_a_builder() {
    let (mut sim, city) = city_with_only_center_deployment();
    let builder = add_friendly_unit(&mut sim, "builder", FROM);
    {
        let player = sim.game.players.get_mut(ACTOR).unwrap();
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let production = Production::Unit("battering_ram".into());
    let select = Command::SetProduction {
        city,
        production: production.clone(),
    };
    assert!(
        sim.decision_frame()
            .unwrap()
            .action_space()
            .contains(&select)
    );
    sim.execute(ACTOR, select).unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &production).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    owner_activation::next_activation(&mut sim, ACTOR);
    let builder = sim.game.units.get(builder).unwrap();
    assert_eq!(builder.kind, "builder");
    assert_eq!(builder.plot, FROM);
    assert!(sim.game.units.iter().any(|(_, unit)| {
        unit.owner == ACTOR && unit.kind == "battering_ram" && unit.plot == FROM
    }));
}

#[test]
fn builder_purchase_uses_the_city_center_beside_support() {
    let (mut sim, city) = city_with_only_center_deployment();
    add_friendly_unit(&mut sim, "battering_ram", FROM);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let buy = |kind: &str| Command::Purchase {
        city,
        item: Production::Unit(kind.into()),
        currency: Currency::Gold,
    };
    let blocked = buy("battering_ram");
    assert!(
        !sim.decision_frame()
            .unwrap()
            .action_space()
            .contains(&blocked)
    );
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ACTOR, blocked).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert_eq!(
        query::deployment_plot(&sim.rules, &sim.game, city, "missionary"),
        None
    );

    let builder = buy("builder");
    assert!(
        sim.decision_frame()
            .unwrap()
            .action_space()
            .contains(&builder)
    );
    sim.execute(ACTOR, builder).unwrap();
    assert!(
        sim.game.units.iter().any(|(_, unit)| {
            unit.owner == ACTOR && unit.kind == "builder" && unit.plot == FROM
        })
    );
}

#[test]
fn naturalist_purchase_choices_use_the_city_center_beside_support() {
    let (mut sim, city) = city_with_only_center_deployment();
    add_friendly_unit(&mut sim, "battering_ram", FROM);
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.civics.insert("conservation".into());
    player.faith = 100_000;
    configuration_fixture::repair(&mut sim, ACTOR);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let buy = Command::System(SystemCommand::Culture(
        culture::Command::PurchaseNaturalist { city },
    ));
    assert!(sim.decision_frame().unwrap().action_space().contains(&buy));
    sim.execute(ACTOR, buy).unwrap();
    assert!(sim.game.units.iter().any(|(_, unit)| {
        unit.owner == ACTOR && unit.kind == "naturalist" && unit.plot == FROM
    }));
}

#[test]
fn pantheon_reward_can_deploy_a_builder_beside_support() {
    let (mut sim, _) = city_with_only_center_deployment();
    add_friendly_unit(&mut sim, "battering_ram", FROM);
    sim.game.players.get_mut(ACTOR).unwrap().faith = 2_500;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let choose = Command::System(SystemCommand::Religion(religion::Command::SelectPantheon {
        belief: "fertility_rites".into(),
    }));
    let frame = sim.decision_frame().unwrap();
    assert!(frame.action_space().contains(&choose));
    sim.execute(ACTOR, choose).unwrap();
    assert!(
        sim.game.units.iter().any(|(_, unit)| {
            unit.owner == ACTOR && unit.kind == "builder" && unit.plot == FROM
        })
    );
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
