//! Approximate public-documentation unit orders; no native-parity assertion.
use c6_sim::{
    engine::{Command, Simulator},
    ids::{PlayerId, PlotId, UnitId},
    model::{Production, StandingOrder, Terrain, Unit, UnitActivity},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;
const OWNER: PlayerId = PlayerId(0);
fn fixture() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator { rules, game };
    for owner in [OWNER, PlayerId(1)] {
        sim.game.active_player = owner;
        let settler = sim
            .game
            .players
            .get(owner)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|id| sim.game.units.get(*id).unwrap().kind == "settler")
            .unwrap();
        sim.execute(
            owner,
            Command::FoundCity {
                settler,
                name: format!("City {}", owner.0),
            },
        )
        .unwrap();
        let city = sim.game.players.get(owner).unwrap().cities[0];
        sim.execute(
            owner,
            Command::SetProduction {
                city,
                production: Production::Unit("scout".into()),
            },
        )
        .unwrap();
        let player = sim.game.players.get_mut(owner).unwrap();
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
        player.units.clear();
    }
    sim.game.units = Default::default();
    sim.game.systems.environment.hazards.clear();
    sim.game.systems.geography = Default::default();
    sim.game.turn = 2;
    sim.game.active_player = OWNER;
    sim
}
fn add(sim: &mut Simulator, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    let movement = query::unit_stats(&sim.rules, &sim.game, id)
        .unwrap()
        .movement;
    sim.game.units.get_mut(id).unwrap().movement = movement;
    id
}
fn center(sim: &Simulator) -> PlotId {
    sim.game
        .cities
        .get(sim.game.players.get(OWNER).unwrap().cities[0])
        .unwrap()
        .plot
}
fn activate(sim: &mut Simulator) {
    loop {
        let actor = sim.game.active_player;
        sim.execute(actor, Command::EndTurn).unwrap();
        if sim.game.active_player == OWNER {
            break;
        }
    }
}
#[test]
fn persistence_rest_and_wake_are_independent_of_activation_budgets() {
    for order in [
        StandingOrder::Sleep,
        StandingOrder::Alert,
        StandingOrder::Fortify,
    ] {
        let mut sim = fixture();
        let plot = center(&sim);
        let id = add(&mut sim, OWNER, "warrior", plot);
        sim.game.units.get_mut(id).unwrap().hp = 50;
        let cmd = match order {
            StandingOrder::Sleep => Command::SleepUnit { unit: id },
            StandingOrder::Alert => Command::AlertUnit { unit: id },
            _ => Command::FortifyUnit { unit: id },
        };
        assert!(sim.decision().legal_commands.contains(&cmd));
        sim.execute(OWNER, cmd).unwrap();
        assert_eq!(sim.game.units.get(id).unwrap().activity, UnitActivity::Idle);
        let snapshot = sim.snapshot_json().unwrap();
        sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        activate(&mut sim);
        activate(&mut sim);
        let unit = sim.game.units.get(id).unwrap();
        assert_eq!(unit.standing_order, order);
        assert!(unit.hp > 50);
        assert!(!unit.movement.is_empty());
        assert!(!unit.needs_orders());
        if order != StandingOrder::Sleep {
            assert_eq!(unit.fortified_turns, 2);
        }
        let old = (
            unit.movement,
            unit.attacks_remaining,
            unit.activity,
            unit.fortified_turns,
        );
        sim.execute(OWNER, Command::WakeUnit { unit: id }).unwrap();
        let unit = sim.game.units.get(id).unwrap();
        assert!(unit.needs_orders());
        assert_eq!(
            (
                unit.movement,
                unit.attacks_remaining,
                unit.activity,
                unit.fortified_turns
            ),
            old
        );
        sim.execute(OWNER, Command::SleepUnit { unit: id }).unwrap();
        sim.execute(OWNER, Command::WakeUnit { unit: id }).unwrap();
        assert!(sim.game.units.get(id).unwrap().movement.is_empty());
    }
}
#[test]
fn direct_move_overrides_waiting_and_invalid_disband_is_atomic() {
    let mut sim = fixture();
    let plot = center(&sim);
    let id = add(&mut sim, OWNER, "warrior", plot);
    sim.execute(OWNER, Command::SleepUnit { unit: id }).unwrap();
    activate(&mut sim);
    let to = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| sim.game.board.get(*p).unwrap().terrain == Terrain::Grassland)
        .unwrap_or_else(|| sim.game.board.neighbors(plot)[0]);
    let tile = sim.game.board.get_mut(to).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.feature = None;
    assert!(
        sim.execute(OWNER, Command::MoveUnit { unit: id, to })
            .is_ok()
    );
    assert!(sim.game.units.get(id).unwrap().needs_orders());
    sim.game.units.get_mut(id).unwrap().hp = 99;
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.execute(OWNER, Command::DisbandUnit { unit: id })
            .is_err()
    );
    assert_eq!(before, sim.snapshot_json().unwrap());
    sim.game.units.get_mut(id).unwrap().hp = 100;
    let gold = sim.game.players.get(OWNER).unwrap().gold;
    sim.execute(OWNER, Command::DisbandUnit { unit: id })
        .unwrap();
    assert!(sim.game.units.get(id).is_none());
    assert!(!sim.game.players.get(OWNER).unwrap().units.contains(&id));
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold, gold);
}
#[test]
fn alert_uses_local_sight_not_shared_city_sight_and_rechecks_hostility() {
    let mut sim = fixture();
    let home = center(&sim);
    let id = add(&mut sim, OWNER, "warrior", home);
    let far = sim
        .game
        .board
        .ids()
        .find(|p| sim.game.board.distance(home, *p).is_some_and(|d| d == 3))
        .unwrap();
    let enemy = add(&mut sim, PlayerId(1), "warrior", far);
    // The city sees a hostile at radius three, beyond this warrior's own sight.
    let plots: Vec<_> = sim.game.board.ids().collect();
    for plot in plots {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
    }
    sim.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = true;
    sim.execute(OWNER, Command::AlertUnit { unit: id }).unwrap();
    assert!(!sim.game.units.get(id).unwrap().needs_orders());
    assert!(sim.game.players.get(OWNER).unwrap().visible.contains(&far));
    sim.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = false;
    let near = sim.game.board.neighbors(home)[0];
    sim.game.units.get_mut(enemy).unwrap().plot = near;
    sim.execute(OWNER, Command::WakeUnit { unit: id }).unwrap();
    activate(&mut sim);
    sim.execute(OWNER, Command::AlertUnit { unit: id }).unwrap();
    assert!(!sim.game.units.get(id).unwrap().needs_orders());
    // Query's war state is authoritative, not mere foreign presence.
    sim.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = true;
    sim.execute(OWNER, Command::WakeUnit { unit: id }).unwrap();
    activate(&mut sim);
    sim.execute(OWNER, Command::AlertUnit { unit: id }).unwrap();
    assert!(sim.game.units.get(id).unwrap().needs_orders());
}

#[test]
fn disband_cleans_escort_and_idle_civilian_religious_references_without_rewards() {
    for kind in [
        "trader",
        "missionary",
        "great_prophet",
        "warrior",
        "galley",
        "aircraft_carrier",
        "bomber",
        "fighter",
    ] {
        let mut sim = fixture();
        let plot = center(&sim);
        let id = add(&mut sim, OWNER, kind, plot);
        sim.game.units.get_mut(id).unwrap().movement = c6_sim::MovementPoints::ZERO;
        if kind == "great_prophet" {
            let definition = c6_sim::culture::roster()
                .iter()
                .find(|person| person.class == c6_sim::culture::Class::Prophet)
                .unwrap()
                .id
                .clone();
            sim.game
                .systems
                .culture
                .people
                .push(c6_sim::culture::Person {
                    definition,
                    owner: OWNER,
                    charges: 0,
                    location: c6_sim::culture::PersonLocation::Unit(id),
                    activations: 0,
                    charge_grants: Default::default(),
                });
        }
        let gold = sim.game.players.get(OWNER).unwrap().gold;
        let faith = sim.game.players.get(OWNER).unwrap().faith;
        let rng = serde_json::to_string(&sim.game.rng).unwrap();
        sim.execute(OWNER, Command::DisbandUnit { unit: id })
            .unwrap();
        assert!(sim.game.units.get(id).is_none());
        if kind == "great_prophet" {
            let person = sim.game.systems.culture.people.last().unwrap();
            assert_eq!(person.location, c6_sim::culture::PersonLocation::Retired);
            assert_eq!(person.activations, 0);
        }
        assert_eq!(
            (gold, faith),
            (
                sim.game.players.get(OWNER).unwrap().gold,
                sim.game.players.get(OWNER).unwrap().faith
            )
        );
        assert_eq!(rng, serde_json::to_string(&sim.game.rng).unwrap());
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    }
    let mut sim = fixture();
    let plot = center(&sim);
    let military = add(&mut sim, OWNER, "warrior", plot);
    let civilian = add(&mut sim, OWNER, "builder", plot);
    sim.execute(
        OWNER,
        Command::System(c6_sim::systems::SystemCommand::Tactics(
            c6_sim::tactics::Command::LinkEscort { military, civilian },
        )),
    )
    .unwrap();
    sim.execute(OWNER, Command::DisbandUnit { unit: military })
        .unwrap();
    assert!(sim.game.units.contains(civilian));
    assert_eq!(c6_sim::tactics::escort(&sim.game, civilian), None);
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn loaded_levied_carrier_rejects_atomically() {
    let mut sim = fixture();
    let plot = center(&sim);
    let carrier = add(&mut sim, OWNER, "aircraft_carrier", plot);
    let fighter = add(&mut sim, OWNER, "fighter", plot);
    sim.game.systems.air.aircraft.insert(
        fighter,
        c6_sim::air::Aircraft {
            base: c6_sim::air::Base::Carrier(carrier),
            patrol: None,
        },
    );
    sim.game
        .systems
        .diplomacy
        .levies
        .push(c6_sim::diplomacy::ArmyLevy {
            city_state: PlayerId(1),
            controller: OWNER,
            units: vec![carrier],
            expires: sim.game.turn + 30,
            paid: 0,
            returned: false,
        });
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.execute(OWNER, Command::DisbandUnit { unit: carrier })
            .is_err()
    );
    assert_eq!(before, sim.snapshot_json().unwrap());
}

#[test]
fn based_fighter_support_sleep_and_deployed_air_are_distinct() {
    let mut sim = fixture();
    let plot = center(&sim);
    let fighter = add(&mut sim, OWNER, "fighter", plot);
    let city = sim.game.players.get(OWNER).unwrap().cities[0];
    sim.game.systems.air.aircraft.insert(
        fighter,
        c6_sim::air::Aircraft {
            base: c6_sim::air::Base::City(city),
            patrol: Some(plot),
        },
    );
    for cmd in [
        Command::SleepUnit { unit: fighter },
        Command::AlertUnit { unit: fighter },
        Command::DisbandUnit { unit: fighter },
    ] {
        let before = sim.snapshot_json().unwrap();
        assert!(sim.execute(OWNER, cmd).is_err());
        assert_eq!(before, sim.snapshot_json().unwrap());
    }
    sim.game
        .systems
        .air
        .aircraft
        .get_mut(&fighter)
        .unwrap()
        .patrol = None;
    sim.execute(OWNER, Command::SleepUnit { unit: fighter })
        .unwrap();
    assert_eq!(
        sim.game.units.get(fighter).unwrap().standing_order,
        StandingOrder::Sleep
    );
    sim.execute(OWNER, Command::WakeUnit { unit: fighter })
        .unwrap();
    activate(&mut sim);
    sim.execute(OWNER, Command::AlertUnit { unit: fighter })
        .unwrap();
    assert_eq!(
        sim.game.units.get(fighter).unwrap().standing_order,
        StandingOrder::Alert
    );
    let support = add(&mut sim, OWNER, "mobile_sam", plot);
    assert!(
        sim.execute(OWNER, Command::AlertUnit { unit: support })
            .is_err()
    );
    sim.execute(OWNER, Command::SleepUnit { unit: support })
        .unwrap();
}

#[test]
fn last_unfounded_settler_disband_eliminates_without_dead_actor_upkeep() {
    for owner in [OWNER, PlayerId(1)] {
        let rules = Arc::new(Ruleset::stock());
        let mut game = new_game(
            &rules,
            GameConfig {
                width: 24,
                height: 16,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        let settler = game
            .players
            .get(owner)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|id| game.units.get(*id).unwrap().kind == "settler")
            .unwrap();
        let others = game.players.get(owner).unwrap().units.clone();
        for id in others {
            if id != settler {
                game.units.remove(id);
            }
        }
        game.players.get_mut(owner).unwrap().units = vec![settler];
        game.active_player = owner;
        let gold = game.players.get(owner).unwrap().gold;
        let research = serde_json::to_string(&game.players.get(owner).unwrap().research).unwrap();
        let mut sim = Simulator { rules, game };
        let report = sim
            .execute(owner, Command::DisbandUnit { unit: settler })
            .unwrap();
        assert!(!sim.game.players.get(owner).unwrap().alive);
        assert_ne!(sim.game.active_player, owner);
        assert_eq!(report.next_player, Some(sim.game.active_player));
        assert_eq!(gold, sim.game.players.get(owner).unwrap().gold);
        assert_eq!(
            research,
            serde_json::to_string(&sim.game.players.get(owner).unwrap().research).unwrap()
        );
        assert!(!sim.decision().legal_commands.is_empty());
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    }
}

#[test]
fn alert_concealment_detection_belongs_to_observer_not_another_unit() {
    let mut sim = fixture();
    let home = center(&sim);
    let observer = add(&mut sim, OWNER, "warrior", home);
    let far = sim
        .game
        .board
        .ids()
        .find(|p| sim.game.board.distance(home, *p) == Some(2))
        .unwrap();
    for plot in [home, far] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.feature = None;
        tile.terrain = Terrain::Grassland;
    }
    let target = add(&mut sim, PlayerId(1), "warrior", far);
    sim.game
        .units
        .get_mut(target)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    assert!(!c6_sim::visibility::unit_spots(
        &sim.rules, &sim.game, observer, target
    ));
    let scout = add(&mut sim, OWNER, "scout", far);
    assert!(c6_sim::visibility::unit_spots(
        &sim.rules, &sim.game, scout, target
    ));
    assert!(!c6_sim::visibility::unit_spots(
        &sim.rules, &sim.game, observer, target
    ));
    sim.game.units.get_mut(target).unwrap().plot = sim.game.board.neighbors(home)[0];
    assert!(c6_sim::visibility::unit_spots(
        &sim.rules, &sim.game, observer, target
    ));
}

#[test]
fn npc_respects_waiting_even_with_fresh_budgets_and_never_disbands_by_fallback() {
    use c6_sim::policy::{NpcPolicy, Policy};
    let mut sim = fixture();
    let plot = center(&sim);
    let id = add(&mut sim, OWNER, "warrior", plot);
    sim.execute(OWNER, Command::FortifyUnit { unit: id })
        .unwrap();
    activate(&mut sim);
    let observation = c6_sim::visibility::observe_with_rules(&sim.rules, &sim.game, OWNER).unwrap();
    let commands = vec![
        Command::WakeUnit { unit: id },
        Command::FortifyUnit { unit: id },
        Command::SleepUnit { unit: id },
        Command::AlertUnit { unit: id },
        Command::DisbandUnit { unit: id },
        Command::EndTurn,
    ];
    let mut action_space = c6_sim::action_space::ActionSpace::default();
    action_space.extend_finite(commands.clone(), &[]);
    let decision = c6_sim::engine::Decision {
        player: OWNER,
        turn: sim.game.turn,
        mandatory: vec![],
        legal_commands: commands,
        action_space,
    };
    assert_eq!(
        NpcPolicy::new(9).choose(&observation, &decision),
        Some(Command::EndTurn)
    );
    sim.execute(OWNER, Command::WakeUnit { unit: id }).unwrap();
    let observation = c6_sim::visibility::observe_with_rules(&sim.rules, &sim.game, OWNER).unwrap();
    let mut action_space = c6_sim::action_space::ActionSpace::default();
    action_space.extend_finite(
        vec![Command::DisbandUnit { unit: id }, Command::EndTurn],
        &[],
    );
    let decision = c6_sim::engine::Decision {
        action_space,
        ..decision
    };
    assert_eq!(
        NpcPolicy::new(9).choose(&observation, &decision),
        Some(Command::EndTurn)
    );
}

#[test]
fn active_trader_pending_civilian_and_pending_apostle_choice_cannot_be_disbanded() {
    let mut sim = fixture();
    let plot = center(&sim);
    let id = add(&mut sim, OWNER, "trader", plot);
    let origin = sim.game.players.get(OWNER).unwrap().cities[0];
    let destination = sim.game.players.get(PlayerId(1)).unwrap().cities[0];
    sim.game.trade_routes.insert(c6_sim::trade::TradeRoute {
        path_domains: Vec::new(),
        owner: OWNER,
        origin,
        destination,
        trader: id,
        path: vec![plot],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
    });
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.execute(OWNER, Command::DisbandUnit { unit: id })
            .is_err()
    );
    assert_eq!(before, sim.snapshot_json().unwrap());
    sim.game.trade_routes = Default::default();
    sim.game.systems.tactics.liberation.insert(id, PlayerId(1));
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.execute(OWNER, Command::DisbandUnit { unit: id })
            .is_err()
    );
    assert_eq!(before, sim.snapshot_json().unwrap());
    sim.game.systems.tactics.liberation.clear();
    sim.game
        .systems
        .religion
        .promotion_choices
        .insert(id, vec!["proselytizer".into()]);
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.execute(OWNER, Command::DisbandUnit { unit: id })
            .is_err()
    );
    assert_eq!(before, sim.snapshot_json().unwrap());
}

#[test]
fn last_major_disband_finishes_before_activating_npc() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 1,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let settler = game
        .players
        .get(OWNER)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| game.units.get(*id).unwrap().kind == "settler")
        .unwrap();
    let others = game.players.get(OWNER).unwrap().units.clone();
    for id in others {
        if id != settler {
            game.units.remove(id);
        }
    }
    game.players.get_mut(OWNER).unwrap().units = vec![settler];
    let rng = serde_json::to_string(&game.rng).unwrap();
    let turn = game.turn;
    let mut sim = Simulator { rules, game };
    let report = sim
        .execute(OWNER, Command::DisbandUnit { unit: settler })
        .unwrap();
    assert_eq!(sim.game.phase, c6_sim::model::Phase::Finished);
    assert!(sim.game.world.winner.is_none());
    assert_eq!(report.next_player, None);
    assert_eq!(sim.game.active_player, OWNER);
    assert_eq!(sim.game.turn, turn);
    assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
}

#[test]
fn short_random_major_self_play_retains_explicit_terminal_decisions() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            seed: 42,
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 1,
            barbarians: true,
            tribal_villages: false,
            turn_limit: 6,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    c6_sim::policy::run_self_play(&mut sim).unwrap();
    assert!(sim.game.phase == c6_sim::model::Phase::Finished || sim.game.world.winner.is_some());
}

#[test]
fn hostile_movement_wakes_alert_without_choosing_a_response_or_ending_turn() {
    let mut sim = fixture();
    let home = center(&sim);
    let plots: Vec<_> = sim.game.board.ids().collect();
    for plot in plots {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
    }
    let observer = add(&mut sim, OWNER, "warrior", home);
    let far = sim
        .game
        .board
        .ids()
        .find(|p| sim.game.board.distance(home, *p) == Some(3))
        .unwrap();
    let close = sim
        .game
        .board
        .neighbors(far)
        .into_iter()
        .find(|p| sim.game.board.distance(home, *p) == Some(2))
        .unwrap();
    let enemy = add(&mut sim, PlayerId(1), "warrior", far);
    sim.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = true;
    sim.execute(OWNER, Command::AlertUnit { unit: observer })
        .unwrap();
    sim.execute(OWNER, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, PlayerId(1));
    let report = sim
        .execute(
            PlayerId(1),
            Command::MoveUnit {
                unit: enemy,
                to: close,
            },
        )
        .unwrap();
    assert!(sim.game.units.get(observer).unwrap().needs_orders());
    assert_eq!(sim.game.units.get(observer).unwrap().plot, home);
    assert_eq!(sim.game.units.get(observer).unwrap().hp, 100);
    assert_eq!(sim.game.active_player, PlayerId(1));
    assert_eq!(report.next_player, Some(PlayerId(1)));
}

#[test]
fn moving_a_carrier_transports_sleeping_aircraft_without_flying_or_waking_it() {
    let mut sim = fixture();
    let home = center(&sim);
    let carrier = add(&mut sim, OWNER, "aircraft_carrier", home);
    let fighter = add(&mut sim, OWNER, "fighter", home);
    sim.game.systems.air.aircraft.insert(
        fighter,
        c6_sim::air::Aircraft {
            base: c6_sim::air::Base::Carrier(carrier),
            patrol: None,
        },
    );
    sim.execute(OWNER, Command::SleepUnit { unit: fighter })
        .unwrap();
    let to = sim.game.board.neighbors(home)[0];
    sim.game.board.get_mut(to).unwrap().terrain = Terrain::Coast;
    sim.game.units.get_mut(carrier).unwrap().plot = to;
    c6_sim::air::reconcile(&sim.rules, &mut sim.game);
    let aircraft = sim.game.units.get(fighter).unwrap();
    assert_eq!(aircraft.plot, to);
    assert_eq!(aircraft.standing_order, StandingOrder::Sleep);
    assert_eq!(aircraft.activity, UnitActivity::Idle);
}

#[test]
fn explicit_worker_and_tactical_repairs_resume_attention_without_breaking_rest() {
    for tactical in [false, true] {
        let mut sim = fixture();
        let city = sim.game.players.get(OWNER).unwrap().cities[0];
        let home = center(&sim);
        let plot = sim
            .game
            .board
            .neighbors(home)
            .into_iter()
            .find(|p| {
                let tile = sim.game.board.get(*p).unwrap();
                tile.city.is_none() && tile.district.is_none() && tile.wonder.is_none()
            })
            .unwrap();
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.owner = Some(OWNER);
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(plot);
        sim.game
            .players
            .get_mut(OWNER)
            .unwrap()
            .resources
            .insert("iron".into(), 1000);
        let id = add(&mut sim, OWNER, "legion", plot);
        let unit = sim.game.units.get_mut(id).unwrap();
        unit.hp = 30;
        unit.charges = 1;
        sim.execute(OWNER, Command::FortifyUnit { unit: id })
            .unwrap();
        activate(&mut sim);
        sim.execute(OWNER, Command::SleepUnit { unit: id }).unwrap();
        activate(&mut sim);
        sim.game.board.get_mut(plot).unwrap().improvement = Some(c6_sim::model::Improvement {
            kind: "farm".into(),
            pillaged: true,
        });
        let unit = sim.game.units.get(id).unwrap();
        assert_eq!(unit.standing_order, StandingOrder::Sleep);
        let old = (
            unit.activity,
            unit.fortified,
            unit.fortified_turns,
            unit.charges,
            unit.attacks_remaining,
            unit.hp,
        );
        assert_eq!(old.0, UnitActivity::Idle);
        assert_eq!((old.1, old.2), (true, 2));
        let command = if tactical {
            Command::System(c6_sim::systems::SystemCommand::Tactics(
                c6_sim::tactics::Command::Repair {
                    unit: id,
                    target: c6_sim::tactics::PillageTarget::Improvement,
                },
            ))
        } else {
            Command::RepairTile { builder: id }
        };
        sim.execute(OWNER, command).unwrap();
        let unit = sim.game.units.get(id).unwrap();
        assert!(unit.needs_orders());
        assert!(unit.movement.is_empty());
        assert_eq!(
            (
                unit.activity,
                unit.fortified,
                unit.fortified_turns,
                unit.charges,
                unit.attacks_remaining,
                unit.hp
            ),
            old
        );
        assert!(
            !sim.game
                .board
                .get(plot)
                .unwrap()
                .improvement
                .as_ref()
                .unwrap()
                .pillaged
        );
        activate(&mut sim);
        assert!(sim.game.units.get(id).unwrap().hp > old.5);
    }
}

#[test]
fn explicit_spy_travel_resumes_attention_without_changing_activity_or_allowances() {
    let mut sim = fixture();
    let home = center(&sim);
    let spy = add(&mut sim, OWNER, "spy", home);
    let target = sim.game.players.get(PlayerId(1)).unwrap().cities[0];
    let target_plot = sim.game.cities.get(target).unwrap().plot;
    let known = sim.game.board.get(target_plot).unwrap().clone();
    let player = sim.game.players.get_mut(OWNER).unwrap();
    player.met.insert(PlayerId(1));
    player.known_plots.insert(target_plot, known);
    sim.execute(OWNER, Command::SleepUnit { unit: spy })
        .unwrap();
    activate(&mut sim);
    let unit = sim.game.units.get(spy).unwrap();
    assert_eq!(unit.standing_order, StandingOrder::Sleep);
    let old = (
        unit.activity,
        unit.movement,
        unit.attacks_remaining,
        unit.fortified,
        unit.fortified_turns,
    );
    sim.execute(
        OWNER,
        Command::System(c6_sim::systems::SystemCommand::Espionage(
            c6_sim::espionage::Command::Travel { spy, city: target },
        )),
    )
    .unwrap();
    let unit = sim.game.units.get(spy).unwrap();
    assert!(unit.needs_orders());
    assert_eq!(
        (
            unit.activity,
            unit.movement,
            unit.attacks_remaining,
            unit.fortified,
            unit.fortified_turns
        ),
        old
    );
    assert_eq!(unit.activity, UnitActivity::Idle);
    assert!(
        matches!(sim.game.systems.espionage.spies[&spy].status,c6_sim::espionage::MissionState::Traveling {city,..} if city == target)
    );
}

fn load_carrier(sim: &mut Simulator, count: usize, patrol: bool) -> (UnitId, Vec<UnitId>) {
    let plot = center(sim);
    let carrier = add(sim, OWNER, "aircraft_carrier", plot);
    let cargo: Vec<_> = (0..count)
        .map(|i| {
            let kind = if i == 0 { "fighter" } else { "bomber" };
            let id = add(sim, OWNER, kind, plot);
            let deployed = patrol && i == 0;
            let destination = sim.game.board.neighbors(plot)[0];
            if deployed {
                sim.game.units.get_mut(id).unwrap().plot = destination;
            }
            sim.game.systems.air.aircraft.insert(
                id,
                c6_sim::air::Aircraft {
                    base: c6_sim::air::Base::Carrier(carrier),
                    patrol: deployed.then_some(destination),
                },
            );
            id
        })
        .collect();
    (carrier, cargo)
}

#[test]
fn disband_empty_partial_and_full_carriers_removes_only_their_cargo_and_replays() {
    for count in 0..=2 {
        for patrol in [false, true] {
            let mut sim = fixture();
            let (carrier, cargo) = load_carrier(&mut sim, count, patrol);
            let plot = center(&sim);
            // A city slot on the same plot stays available: cargo must not evacuate.
            let survivor = add(&mut sim, OWNER, "fighter", plot);
            let city = sim.game.players.get(OWNER).unwrap().cities[0];
            sim.game.systems.air.aircraft.insert(
                survivor,
                c6_sim::air::Aircraft {
                    base: c6_sim::air::Base::City(city),
                    patrol: None,
                },
            );
            sim.game.units.get_mut(carrier).unwrap().attacks_remaining = 0;
            for id in &cargo {
                let u = sim.game.units.get_mut(*id).unwrap();
                u.hp = 21;
                u.movement = c6_sim::MovementPoints::ZERO;
                u.standing_order = StandingOrder::Sleep;
                sim.game.systems.tactics.promotion_levels.insert(*id, 0);
                sim.game
                    .systems
                    .culture
                    .people_effects
                    .unit_movement
                    .insert(*id, 1);
            }
            // Publish a settled fixture before checking command-specific effects.
            sim.execute(OWNER, Command::SkipUnit { unit: carrier })
                .unwrap();
            let before = sim.snapshot_json().unwrap();
            let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
            let rng = sim.game.rng.clone();
            let rewards: Vec<_> = sim
                .game
                .players
                .iter()
                .map(|(id, p)| {
                    (
                        id,
                        p.gold,
                        p.faith,
                        serde_json::to_string(&p.research).unwrap(),
                        serde_json::to_string(&p.civic_research).unwrap(),
                    )
                })
                .collect();
            let history = serde_json::to_string(&sim.game.systems.research_boosts).unwrap();
            let religion = serde_json::to_string(&sim.game.world.religions).unwrap();
            let command = Command::DisbandUnit { unit: carrier };
            let frame = sim.decision_frame().unwrap();
            assert!(
                frame
                    .observation()
                    .action_choices
                    .as_ref()
                    .unwrap()
                    .contains(&command)
            );
            assert!(sim.decision().legal_commands.contains(&command));
            assert!(sim.validate(OWNER, &command).is_ok());
            assert_eq!(rng, sim.game.rng);
            sim.execute(OWNER, command.clone()).unwrap();
            replay.execute(OWNER, command).unwrap();
            assert_eq!(
                sim.snapshot_json().unwrap(),
                replay.snapshot_json().unwrap()
            );
            assert_eq!(rng, sim.game.rng);
            assert_eq!(
                history,
                serde_json::to_string(&sim.game.systems.research_boosts).unwrap()
            );
            assert_eq!(
                religion,
                serde_json::to_string(&sim.game.world.religions).unwrap()
            );
            assert_eq!(
                rewards,
                sim.game
                    .players
                    .iter()
                    .map(|(id, p)| (
                        id,
                        p.gold,
                        p.faith,
                        serde_json::to_string(&p.research).unwrap(),
                        serde_json::to_string(&p.civic_research).unwrap()
                    ))
                    .collect::<Vec<_>>()
            );
            let view = sim.decision_frame().unwrap();
            for id in std::iter::once(&carrier).chain(cargo.iter()) {
                assert!(!sim.game.units.contains(*id));
                assert!(!sim.game.players.get(OWNER).unwrap().units.contains(id));
                assert!(!sim.game.systems.air.aircraft.contains_key(id));
                assert!(!sim.game.systems.tactics.promotion_levels.contains_key(id));
                assert!(
                    !sim.game
                        .systems
                        .culture
                        .people_effects
                        .unit_movement
                        .contains_key(id)
                );
                assert!(
                    !view
                        .observation()
                        .units
                        .iter()
                        .any(|(known, _)| known == id)
                );
                assert!(
                    !sim.decision()
                        .legal_commands
                        .contains(&Command::DisbandUnit { unit: *id })
                );
            }
            assert!(sim.game.units.contains(survivor));
            assert_eq!(
                sim.game.systems.air.aircraft[&survivor].base,
                c6_sim::air::Base::City(city)
            );
            c6_sim::air::validate_state(&sim.rules, &sim.game).unwrap();
            Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap())
                .unwrap();
        }
    }
}

#[test]
fn damaged_loaded_carrier_stays_illegal_and_atomic_with_patrol() {
    let mut sim = fixture();
    let (carrier, _) = load_carrier(&mut sim, 2, true);
    sim.game.units.get_mut(carrier).unwrap().hp = 99;
    let before = sim.snapshot_json().unwrap();
    let command = Command::DisbandUnit { unit: carrier };
    assert!(!sim.decision().legal_commands.contains(&command));
    assert!(sim.validate(OWNER, &command).is_err());
    assert!(sim.execute(OWNER, command).is_err());
    assert_eq!(before, sim.snapshot_json().unwrap());
}

#[test]
fn last_loaded_carrier_removes_cargo_before_terminal_elimination() {
    let mut sim = fixture();
    let (carrier, cargo) = load_carrier(&mut sim, 2, true);
    let cities = sim.game.players.get(OWNER).unwrap().cities.clone();
    for city in cities {
        c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(1)).unwrap();
    }
    let report = sim
        .execute(OWNER, Command::DisbandUnit { unit: carrier })
        .unwrap();
    assert!(!sim.game.players.get(OWNER).unwrap().alive);
    assert!(sim.game.players.get(OWNER).unwrap().units.is_empty());
    assert!(cargo.iter().all(|id| !sim.game.units.contains(*id)));
    assert_ne!(sim.game.active_player, OWNER);
    assert_ne!(report.next_player, Some(OWNER));
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}
