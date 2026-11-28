use c6_sim::{
    Command, MovementPoints, Simulator,
    action_space::ActionFamily,
    content::stock_ruleset,
    culture, diplomacy,
    engine::{Currency, MovementResult},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Feature, Plot, Production, StandingOrder, Terrain, Unit, UnitActivity},
    production,
    query::{self, movement::Affordability},
    religion,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics, visibility,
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
    game.board.clear_rivers();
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
        attacks_remaining: 1,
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
    player.gold.set_cents(100_000);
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
        assert!(sim.player_view().unwrap().allows(&step).unwrap());
        assert_eq!(
            sim.execute(ACTOR, step).unwrap().movement.unwrap().result,
            MovementResult::Moved { to: TO }
        );
        for member in [moving, resident, military] {
            assert_eq!(sim.game.units.get(member).unwrap().plot, TO);
        }

        let duplicate = add_friendly_unit(&mut sim, "siege_tower", FROM);
        let blocked = command(duplicate);
        assert!(!sim.player_view().unwrap().allows(&blocked).unwrap());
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
    assert!(sim.player_view().unwrap().allows(&select).unwrap());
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
    assert!(sim.player_view().unwrap().allows(&blocked).unwrap());
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ACTOR, blocked).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    assert_eq!(
        query::deployment_plot(&sim.rules, &sim.game, city, "missionary"),
        None
    );

    let builder = buy("builder");
    assert!(sim.player_view().unwrap().allows(&builder).unwrap());
    sim.execute(ACTOR, builder).unwrap();
    let (builder, unit) = sim
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == ACTOR && unit.kind == "builder")
        .unwrap();
    assert_eq!(unit.plot, FROM);
    assert_eq!(unit.movement, MovementPoints::ZERO);
    assert!(unit.movement_start.is_some_and(|moves| !moves.is_empty()));
    assert_eq!(unit.attacks_remaining, 1);
    assert_eq!(unit.activity, UnitActivity::Idle);
    assert_eq!(unit.standing_order, StandingOrder::None);

    sim.game.board.get_mut(TO).unwrap().terrain = Terrain::Grassland;
    sim.game.board.get_mut(TO).unwrap().owner = Some(ACTOR);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let step = command(builder);
    assert!(!sim.player_view().unwrap().allows(&step).unwrap());
    assert!(sim.validate(ACTOR, &step).is_err());
    owner_activation::next_activation(&mut sim, ACTOR);
    assert!(sim.player_view().unwrap().allows(&step).unwrap());
    sim.execute(ACTOR, step).unwrap();
}

#[test]
fn stock_builder_purchase_finishes_movement_when_placement_fails() {
    let (mut sim, city) = city_with_only_center_deployment();
    sim.game.board.get_mut(FROM).unwrap().feature = Some(Feature::Ice);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let buy = Command::Purchase {
        city,
        item: Production::Unit("builder".into()),
        currency: Currency::Gold,
    };
    assert!(sim.player_view().unwrap().allows(&buy).unwrap());
    sim.execute(ACTOR, buy).unwrap();
    sim.game.board.get_mut(FROM).unwrap().feature = None;

    let view = sim.player_view().unwrap();
    let (builder, unit) = view.owned_unplaced_units().next().unwrap();
    assert_eq!(unit.kind, "builder");
    assert_eq!(unit.movement, Some(MovementPoints::ZERO));
    assert_eq!(unit.attacks_remaining, Some(1));

    owner_activation::next_activation(&mut sim, ACTOR);
    let view = sim.player_view().unwrap();
    let unit = view.owned_unplaced_unit(builder).unwrap();
    assert!(unit.movement.is_some_and(|moves| !moves.is_empty()));
    assert_eq!(unit.attacks_remaining, Some(1));
}

#[test]
fn naturalist_purchase_choices_use_the_city_center_beside_support() {
    let (mut sim, city) = city_with_only_center_deployment();
    add_friendly_unit(&mut sim, "battering_ram", FROM);
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.civics.insert("conservation".into());
    player.faith = 100_000.into();
    configuration_fixture::repair(&mut sim, ACTOR);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let buy = Command::System(SystemCommand::Culture(
        culture::Command::PurchaseNaturalist { city },
    ));
    assert!(sim.player_view().unwrap().allows(&buy).unwrap());
    sim.execute(ACTOR, buy).unwrap();
    assert!(sim.game.units.iter().any(|(_, unit)| {
        unit.owner == ACTOR && unit.kind == "naturalist" && unit.plot == FROM
    }));
}

#[test]
fn pantheon_reward_can_deploy_a_builder_beside_support() {
    let (mut sim, _) = city_with_only_center_deployment();
    add_friendly_unit(&mut sim, "battering_ram", FROM);
    sim.game.players.get_mut(ACTOR).unwrap().faith = 2_500.into();
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let choose = Command::System(SystemCommand::Religion(religion::Command::SelectPantheon {
        belief: "fertility_rites".into(),
    }));
    assert!(sim.player_view().unwrap().allows(&choose).unwrap());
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
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(TO));
    assert_eq!(view.known_plot(TO).unwrap().owner, Some(OWNER));
    assert!(view.known_player(OWNER).is_none());
    assert!(!view.allows(&command(unit)).unwrap());
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ACTOR, command(unit)).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn stock_permanent_alliance_grants_movement_access_after_early_empire() {
    for (actor_team, owner_team, open) in [
        (Some(0), Some(0), true),
        (Some(0), Some(1), false),
        (None, None, false),
    ] {
        let (mut sim, unit) = fixture();
        for (player, other, team) in [(ACTOR, OWNER, actor_team), (OWNER, ACTOR, owner_team)] {
            let player = sim.game.players.get_mut(player).unwrap();
            player.team = team;
            player.civics.insert("early_empire".into());
            player.met.insert(other);
        }
        configuration_fixture::repair(&mut sim, ACTOR);
        for (owner, visitor) in [(OWNER, ACTOR), (ACTOR, OWNER)] {
            assert_eq!(
                diplomacy::has_open_borders(&sim.rules, &sim.game, owner, visitor),
                open
            );
        }
        let view = sim.player_view().unwrap();
        assert_eq!(view.known_player(OWNER).unwrap().open_borders, open);
        let deal = view
            .diplomatic_peer_options(OWNER)
            .into_iter()
            .find_map(|family| match family.choices {
                ActionFamily::NegotiatedDeal(deal) => Some(deal),
                _ => None,
            })
            .unwrap();
        assert_eq!(deal.give.open_borders, !open);
        assert_eq!(deal.receive.open_borders, !open);
        let offer = diplomacy::Command::Propose {
            target: OWNER,
            give: diplomacy::Terms {
                open_borders: true,
                ..Default::default()
            },
            receive: diplomacy::Terms::default(),
            duration: 30,
        };
        assert_eq!(
            diplomacy::validate(&sim.rules, &sim.game, ACTOR, &offer),
            if open {
                Err("open borders already granted".into())
            } else {
                Ok(())
            }
        );
        let step = command(unit);
        assert_eq!(view.allows(&step).unwrap(), open);
        if open {
            assert_eq!(
                sim.execute(ACTOR, step).unwrap().movement.unwrap().result,
                MovementResult::Moved { to: TO }
            );
        } else {
            let before = sim.snapshot_json().unwrap();
            assert!(sim.execute(ACTOR, step).is_err());
            assert_eq!(sim.snapshot_json().unwrap(), before);
        }
    }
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
        let view = sim.player_view().unwrap();
        assert!(view.is_visible(TO));
        assert!(view.known_player(OWNER).is_none());
        assert_eq!(query::at_war(&sim.game, ACTOR, OWNER), war);
        assert_eq!(
            diplomacy::has_open_borders(&sim.rules, &sim.game, OWNER, ACTOR),
            !war
        );
        assert!(view.allows(&command(unit)).unwrap());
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
    let closed_view = closed.player_view().unwrap();
    let open_view = open.player_view().unwrap();
    assert_eq!(closed_view.known_plot(TO), open_view.known_plot(TO));
    for view in [closed_view, open_view] {
        assert!(!view.is_visible(TO));
        assert!(view.known_player(OWNER).is_none());
        assert_eq!(
            view.move_unit_affordability(unit, TO),
            Affordability::Unresolved
        );
        assert!(view.allows(&command(unit)).unwrap());
    }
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
        c6_sim::model::UnitActivity::Idle
    );
    assert_eq!(
        closed.game.units.get(unit).unwrap().movement,
        MovementPoints::from_whole(2),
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
    sim.game.players.get_mut(ACTOR).unwrap().units.reverse();
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(to));
    assert!(!view.allows(&step).unwrap());

    // The same blocker in a foreign stack only affects the offered step in sight.
    sim.game.units.get_mut(blocker).unwrap().owner = OWNER;
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .units
        .retain(|&unit| unit != blocker);
    sim.game.players.get_mut(OWNER).unwrap().units.push(blocker);
    sim.game.diplomacy.relation_mut(ACTOR, OWNER).at_war = true;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!sim.player_view().unwrap().allows(&step).unwrap());

    sim.game.players.get_mut(ACTOR).unwrap().visible.remove(&to);
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.move_unit_affordability(civilian, to),
        Affordability::Unresolved
    );
    assert!(view.allows(&step).unwrap());

    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!sim.player_view().unwrap().allows(&step).unwrap());
}
