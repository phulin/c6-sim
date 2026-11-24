//! Unit attention and route orders.
#[path = "support/fortified_sites.rs"]
mod fortified_sites;

use c6_sim::{
    MovementPoints,
    air::{self, Base},
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::{PlayerId, PlotId, UnitId},
    model::{
        CitizenFocus, Improvement, Player, PlayerKind, Production, StandingOrder, Terrain, Unit,
        UnitActivity, VictoryConditions, VictoryKind, WaitingActivity, WaitingOperation,
    },
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
};
use std::sync::Arc;
const OWNER: PlayerId = PlayerId(0);

fn operating(operation: WaitingOperation) -> StandingOrder {
    StandingOrder::Waiting {
        activity: WaitingActivity::Operation,
        operation: Some(operation),
    }
}
fn fixture() -> Simulator {
    fixture_with_majors(2)
}
fn fixture_with_majors(major_players: u32) -> Simulator {
    fixture_with_rules(Ruleset::stock(), major_players)
}
fn fixture_with_rules(rules: Ruleset, major_players: u32) -> Simulator {
    let rules = Arc::new(rules);
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator { rules, game };
    for owner in (0..major_players).map(PlayerId) {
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

fn end_free_cities_turn(sim: &mut Simulator) {
    let free_cities = sim.game.active_player;
    assert_eq!(
        sim.game.players.get(free_cities).unwrap().kind,
        PlayerKind::FreeCities
    );
    sim.execute(free_cities, Command::EndTurn).unwrap();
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
        let kind = if order == StandingOrder::Sleep {
            "builder"
        } else {
            "warrior"
        };
        let id = add(&mut sim, OWNER, kind, plot);
        sim.game.units.get_mut(id).unwrap().hp = 50;
        let cmd = match order {
            StandingOrder::Sleep => Command::SleepUnit { unit: id },
            StandingOrder::Alert => Command::AlertUnit { unit: id },
            _ => Command::FortifyUnit { unit: id },
        };
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&cmd)
        );
        let movement = sim.game.units.get(id).unwrap().movement;
        sim.execute(OWNER, cmd).unwrap();
        assert_eq!(sim.game.units.get(id).unwrap().movement, movement);
        assert_eq!(sim.game.units.get(id).unwrap().activity, UnitActivity::Idle);
        let snapshot = sim.snapshot_json().unwrap();
        sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        activate(&mut sim);
        activate(&mut sim);
        let unit = sim.game.units.get(id).unwrap();
        let expected = match order {
            StandingOrder::Alert => StandingOrder::Waiting {
                activity: WaitingActivity::Sentry,
                operation: Some(WaitingOperation::Alert),
            },
            StandingOrder::Fortify => StandingOrder::Waiting {
                activity: WaitingActivity::Sentry,
                operation: None,
            },
            _ => order,
        };
        assert_eq!(unit.standing_order, expected);
        assert!(unit.hp > 50);
        assert!(!unit.movement.is_empty());
        assert!(!unit.needs_orders());
        if order != StandingOrder::Sleep {
            assert_eq!(unit.fortified_turns, 2);
        }
        let skip = Command::SkipUnit { unit: id };
        assert!(
            !sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&skip)
        );
        assert!(sim.validate(OWNER, &skip).is_err());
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
    }
}

#[test]
fn authored_order_choices_track_budget_without_erasing_fortification() {
    let mut sim = fixture_with_rules(
        Ruleset {
            id: "authored-waiting-orders".into(),
            ..Ruleset::stock()
        },
        2,
    );
    let plot = center(&sim);
    let unit = add(&mut sim, OWNER, "warrior", plot);
    let skip = Command::SkipUnit { unit };
    let fortify = Command::FortifyUnit { unit };
    let heal = Command::FortifyUntilHealed { unit };
    let rest = Command::RestAndRepair { unit };
    let sleep = Command::SleepUnit { unit };
    let alert = Command::AlertUnit { unit };
    let wake = Command::WakeUnit { unit };
    let disband = Command::DisbandUnit { unit };
    let explore = Command::AutomateExploration { unit };
    let candidates = [
        &skip, &fortify, &heal, &rest, &sleep, &alert, &wake, &disband, &explore,
    ];
    let check = |sim: &Simulator, expected: &[&Command]| {
        let commands = sim
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .representative_commands();
        let choices: Vec<_> = commands
            .iter()
            .filter(|command| candidates.contains(command))
            .collect();
        assert_eq!(choices, expected);
        for command in candidates {
            assert_eq!(
                sim.validate(OWNER, command).is_ok(),
                expected.contains(&command),
                "{command:?}"
            );
        }
    };
    check(&sim, &[&skip, &fortify, &sleep, &alert, &disband, &explore]);
    sim.execute(OWNER, fortify.clone()).unwrap();
    check(&sim, &[&skip, &wake, &disband, &explore]);

    let fortified = sim.game.units.get(unit).unwrap().clone();
    assert!(fortified.fortified);
    assert_eq!(fortified.fortified_turns, 0);
    let round = sim.game.turn;
    let report = sim.execute(OWNER, skip.clone()).unwrap();
    let skipped = sim.game.units.get(unit).unwrap();
    assert_eq!(skipped.standing_order, StandingOrder::Hold);
    assert!(!skipped.needs_orders());
    assert_eq!(skipped.movement, fortified.movement);
    assert_eq!(skipped.movement_start, fortified.movement_start);
    assert_eq!(skipped.attacks_remaining, fortified.attacks_remaining);
    assert_eq!(skipped.activity, fortified.activity);
    assert_eq!(skipped.recovery_eligible, fortified.recovery_eligible);
    assert_eq!(skipped.fortified, fortified.fortified);
    assert_eq!(skipped.fortified_turns, fortified.fortified_turns);
    assert_eq!(report.round, round);
    assert_eq!(report.next_player, Some(OWNER));
    check(&sim, &[&wake, &disband, &explore]);

    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    check(&replay, &[&wake, &disband, &explore]);
    sim.execute(OWNER, wake).unwrap();
    let awake = sim.game.units.get(unit).unwrap();
    assert!(awake.needs_orders());
    assert_eq!(awake.movement, fortified.movement);
    assert_eq!(awake.attacks_remaining, fortified.attacks_remaining);
    assert_eq!(awake.activity, fortified.activity);
    assert_eq!(awake.fortified_turns, fortified.fortified_turns);

    replay.execute(OWNER, Command::EndTurn).unwrap();
    assert_eq!(replay.game.active_player, PlayerId(1));
    let ended = replay.game.units.get(unit).unwrap();
    assert_eq!(ended.standing_order, StandingOrder::None);
    assert_eq!(ended.movement, fortified.movement);
}

#[test]
fn stock_waiting_orders_are_available_without_movement() {
    for (kind, operation) in [
        ("builder", None),
        ("warrior", Some(WaitingOperation::Alert)),
        ("warrior", Some(WaitingOperation::Fortify)),
        ("warrior", Some(WaitingOperation::FortifyUntilHealed)),
        ("galley", Some(WaitingOperation::RestAndRepair)),
    ] {
        let mut sim = fixture();
        let plot = center(&sim);
        let unit = add(&mut sim, OWNER, kind, plot);
        let state = sim.game.units.get_mut(unit).unwrap();
        state.hp = 55;
        state.movement_start = Some(state.movement);
        state.movement = MovementPoints::ZERO;
        let command = match operation {
            None => Command::SleepUnit { unit },
            Some(WaitingOperation::Alert) => Command::AlertUnit { unit },
            Some(WaitingOperation::Fortify) => Command::FortifyUnit { unit },
            Some(WaitingOperation::FortifyUntilHealed) => Command::FortifyUntilHealed { unit },
            Some(WaitingOperation::RestAndRepair) => Command::RestAndRepair { unit },
        };
        let view = sim.player_view().unwrap();
        assert!(view.allows(&command).unwrap());
        assert!(
            view.unit_order_options(unit)
                .any(|candidate| candidate == command)
        );
        sim.execute(OWNER, command).unwrap();

        let state = sim.game.units.get(unit).unwrap();
        assert_eq!(state.movement, MovementPoints::ZERO);
        assert_eq!(state.fortified_turns, 0);
        assert_eq!(
            state.standing_order,
            operation.map_or(StandingOrder::Sleep, |operation| {
                StandingOrder::Waiting {
                    activity: WaitingActivity::Hold,
                    operation: Some(operation),
                }
            })
        );
        let snapshot = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        assert_eq!(standing_order(&restored, unit), state.standing_order);
    }
}

#[test]
fn stock_fortify_and_alert_use_distinct_movement_and_completion_checks() {
    for operation in [WaitingOperation::Fortify, WaitingOperation::Alert] {
        let mut sim = fixture();
        let plot = center(&sim);
        let unit = add(&mut sim, OWNER, "warrior", plot);
        let state = sim.game.units.get_mut(unit).unwrap();
        state.movement_start = Some(state.movement);
        state.movement = MovementPoints::ONE;
        let is_alert = operation == WaitingOperation::Alert;
        let command = if is_alert {
            Command::AlertUnit { unit }
        } else {
            Command::FortifyUnit { unit }
        };
        sim.execute(OWNER, command).unwrap();
        let state = sim.game.units.get(unit).unwrap();
        assert_eq!(state.movement, MovementPoints::ONE);
        assert_eq!(state.fortified_turns, u8::from(is_alert));
        assert_eq!(state.standing_order, operating(operation));

        activate(&mut sim);
        let state = sim.game.units.get(unit).unwrap();
        assert_eq!(state.fortified_turns, if is_alert { 2 } else { 0 });
        assert_eq!(state.standing_order, operating(operation));

        activate(&mut sim);
        let state = sim.game.units.get(unit).unwrap();
        if is_alert {
            assert_eq!(state.fortified_turns, 2);
            assert_eq!(
                state.standing_order,
                StandingOrder::Waiting {
                    activity: WaitingActivity::Sentry,
                    operation: Some(operation),
                }
            );
        } else {
            assert_eq!(state.fortified_turns, 1);
            assert_eq!(state.standing_order, operating(operation));
        }
    }
}

#[test]
fn zero_move_fortify_keeps_its_queue_through_the_next_activation() {
    let mut sim = fixture();
    let plot = center(&sim);
    let unit = add(&mut sim, OWNER, "warrior", plot);
    let state = sim.game.units.get_mut(unit).unwrap();
    state.movement_start = Some(state.movement);
    state.movement = MovementPoints::ZERO;
    sim.execute(OWNER, Command::FortifyUnit { unit }).unwrap();
    let wake = Command::WakeUnit { unit };
    assert!(sim.player_view().unwrap().allows(&wake).unwrap());

    let awake_with_queue = StandingOrder::Waiting {
        activity: WaitingActivity::Awake,
        operation: Some(WaitingOperation::Fortify),
    };
    sim.execute(OWNER, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, PlayerId(1));
    assert_eq!(
        standing_order(&sim, unit),
        StandingOrder::Waiting {
            activity: WaitingActivity::Hold,
            operation: Some(WaitingOperation::Fortify),
        }
    );
    sim.execute(PlayerId(1), Command::EndTurn).unwrap();
    end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.active_player, OWNER);
    assert_eq!(standing_order(&sim, unit), awake_with_queue);
    assert!(!sim.game.units.get(unit).unwrap().movement.is_empty());
    assert!(sim.validate(OWNER, &wake).is_err());

    sim.execute(OWNER, Command::EndTurn).unwrap();
    let state = sim.game.units.get(unit).unwrap();
    assert_eq!(state.standing_order, operating(WaitingOperation::Fortify));
    assert_eq!(state.fortified_turns, 1);
}

#[test]
fn fortification_checks_stacking_only_before_the_first_level_and_requires_waking_sentry() {
    let mut sim = fixture();
    let plot = center(&sim);
    let unit = add(&mut sim, OWNER, "warrior", plot);
    add(&mut sim, OWNER, "warrior", plot);
    sim.game.units.get_mut(unit).unwrap().hp = 90;
    let fortify = Command::FortifyUnit { unit };
    let heal = Command::FortifyUntilHealed { unit };
    for command in [&fortify, &heal] {
        assert!(!sim.player_view().unwrap().allows(command).unwrap());
        assert!(sim.validate(OWNER, command).is_err());
    }
    sim.game.units.get_mut(unit).unwrap().fortified_turns = 1;
    for command in [&fortify, &heal] {
        assert!(sim.player_view().unwrap().allows(command).unwrap());
        sim.validate(OWNER, command).unwrap();
    }
    sim.execute(OWNER, fortify.clone()).unwrap();
    assert!(sim.validate(OWNER, &fortify).is_err());
    sim.execute(OWNER, Command::WakeUnit { unit }).unwrap();
    sim.validate(OWNER, &fortify).unwrap();
}

#[test]
fn skip_turn_is_a_legal_observed_order_after_spending_all_movement() {
    let (mut sim, line) = move_to_fixture();
    let unit = add(&mut sim, OWNER, "warrior", line[0]);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ONE;
    sim.execute(OWNER, Command::MoveUnit { unit, to: line[1] })
        .unwrap();
    assert!(sim.game.units.get(unit).unwrap().movement.is_empty());

    let skip = Command::SkipUnit { unit };
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&skip)
    );
    sim.execute(OWNER, skip).unwrap();
    let held = sim.game.units.get(unit).unwrap();
    assert_eq!(held.standing_order, StandingOrder::Hold);
    assert_eq!(held.movement, MovementPoints::ZERO);
    assert_eq!(held.activity, UnitActivity::Active);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&Command::WakeUnit { unit })
    );
}

#[test]
fn skip_turn_releases_at_round_close_even_before_the_owner_activates() {
    let mut sim = fixture_with_majors(3);
    let owner = PlayerId(1);
    let city = sim.game.players.get(owner).unwrap().cities[0];
    let plot = sim.game.cities.get(city).unwrap().plot;
    let unit = add(&mut sim, owner, "warrior", plot);
    sim.execute(OWNER, Command::EndTurn).unwrap();
    sim.execute(owner, Command::SkipUnit { unit }).unwrap();
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ZERO;

    sim.execute(owner, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, PlayerId(2));
    assert_eq!(standing_order(&sim, unit), StandingOrder::Hold);
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    sim.execute(PlayerId(2), Command::EndTurn).unwrap();
    end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.active_player, OWNER);
    assert_eq!(standing_order(&sim, unit), StandingOrder::None);
    assert!(sim.game.units.get(unit).unwrap().movement.is_empty());
}

#[test]
fn stock_round_close_preserves_barbarian_hold_and_fortified_city_state_hold() {
    for (kind, unfortified_order) in [
        (PlayerKind::Barbarian, StandingOrder::Hold),
        (PlayerKind::CityState, StandingOrder::None),
    ] {
        let mut sim = fixture();
        let owner = sim.game.players.insert(Player {
            kind,
            alive: true,
            ..Default::default()
        });
        let home = center(&sim);
        let plots = sim.game.board.neighbors(home);
        let fortified = add(&mut sim, owner, "warrior", plots[0]);
        let unfortified = add(&mut sim, owner, "warrior", plots[1]);
        sim.game.active_player = owner;
        let state = sim.game.units.get_mut(fortified).unwrap();
        state.fortified = true;
        state.fortified_turns = 1;
        for unit in [fortified, unfortified] {
            sim.execute(owner, Command::SkipUnit { unit }).unwrap();
        }

        sim.execute(owner, Command::EndTurn).unwrap();
        assert_eq!(sim.game.active_player, OWNER);
        assert_eq!(standing_order(&sim, fortified), StandingOrder::Hold);
        assert_eq!(standing_order(&sim, unfortified), unfortified_order);
    }
}

fn assert_skip_available(sim: &Simulator, unit: UnitId, available: bool) {
    let command = Command::SkipUnit { unit };
    let actions = sim.player_view().unwrap().action_space().unwrap();
    let kind = &sim.game.units.get(unit).unwrap().kind;
    assert_eq!(
        actions.representative_commands().contains(&command),
        available,
        "{kind}"
    );
    assert_eq!(actions.contains(&command), available, "{kind}");
    let validation = sim.validate(OWNER, &command);
    if available {
        validation.unwrap();
    } else {
        assert!(
            validation.unwrap_err().to_string().contains("overstacked"),
            "{kind}"
        );
    }
}

#[test]
fn skip_turn_matches_same_owner_formation_classes() {
    for (subject, candidate, available) in [
        ("warrior", "archer", false),
        ("warrior_monk", "warrior", false),
        ("giant_death_robot", "warrior", false),
        ("warrior", "builder", true),
        ("builder", "military_engineer", true),
        ("builder", "rock_band", false),
        ("siege_tower", "military_engineer", false),
        ("galley", "aircraft_carrier", false),
        ("galley", "warrior", true),
        ("fighter", "bomber", true),
        ("apostle", "missionary", false),
    ] {
        let mut sim = fixture();
        let plot = center(&sim);
        let unit = add(&mut sim, OWNER, subject, plot);
        add(&mut sim, OWNER, candidate, plot);
        assert_skip_available(&sim, unit, available);
    }

    let mut sim = fixture();
    let plot = center(&sim);
    let warrior = add(&mut sim, OWNER, "warrior", plot);
    add(&mut sim, OWNER, "archer", plot);
    let archer = Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("archer")
        .unwrap();
    archer.formation_class = Some(c6_sim::rules::FormationClass::Support);
    assert_skip_available(&sim, warrior, true);
    let archer = Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("archer")
        .unwrap();
    archer.formation_class = Some(c6_sim::rules::FormationClass::LandCombat);
    archer.can_trade = true;
    assert_skip_available(&sim, warrior, true);
}

#[test]
fn skip_turn_counts_other_owners_regardless_of_domain_or_class_at_peace() {
    let rival = PlayerId(1);
    let mut sim = fixture_with_majors(3);
    let plot = center(&sim);
    let warrior = add(&mut sim, OWNER, "warrior", plot);
    let fighter = add(&mut sim, OWNER, "fighter", plot);
    add(&mut sim, rival, "builder", plot);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_skip_available(&sim, warrior, false);
    // Aircraft do not count themselves, so one foreign candidate is insufficient.
    assert_skip_available(&sim, fighter, true);
    add(&mut sim, PlayerId(2), "galley", plot);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_skip_available(&sim, fighter, false);
    sim.game.diplomacy.relation_mut(OWNER, PlayerId(2)).at_war = true;
    assert_skip_available(&sim, fighter, true);
    sim.game.diplomacy.relation_mut(OWNER, rival).at_war = true;
    assert_skip_available(&sim, warrior, true);
}

#[test]
fn skip_turn_separates_native_layers_even_after_embarking() {
    let (mut sim, line) = move_to_fixture();
    let plot = line[0];
    sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    let warrior = add(&mut sim, OWNER, "warrior", plot);
    let rival = PlayerId(1);
    let apostle = add(&mut sim, rival, "apostle", plot);
    add(&mut sim, rival, "trader", plot);
    add(&mut sim, rival, "spy", plot);
    for id in [warrior, apostle] {
        sim.game.units.get_mut(id).unwrap().embarked = true;
    }
    assert_skip_available(&sim, warrior, true);

    // A land unit keeps its definition Domain even while embarked.
    add(&mut sim, OWNER, "galley", plot);
    assert_skip_available(&sim, warrior, true);
    let archer = add(&mut sim, OWNER, "archer", plot);
    sim.game.units.get_mut(archer).unwrap().embarked = true;
    assert_skip_available(&sim, warrior, false);
}

#[test]
fn skip_turn_ignores_rival_theological_units_and_counts_teammates() {
    let mut sim = fixture();
    let plot = center(&sim);
    let rival = PlayerId(1);
    let apostle = add(&mut sim, OWNER, "apostle", plot);
    let missionary = add(&mut sim, rival, "missionary", plot);
    let first_religion = sim.game.world.religions.insert(Default::default());
    let second_religion = sim.game.world.religions.insert(Default::default());
    for (id, religion) in [(apostle, first_religion), (missionary, second_religion)] {
        let unit = sim.game.units.get_mut(id).unwrap();
        unit.religion = Some(religion);
        unit.religious_strength = 100;
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_skip_available(&sim, apostle, true);

    for player in [OWNER, rival] {
        sim.game.players.get_mut(player).unwrap().team = Some(1);
    }
    assert_skip_available(&sim, apostle, false);
    sim.game.players.get_mut(rival).unwrap().team = Some(2);
    assert_skip_available(&sim, apostle, true);
    sim.game.units.get_mut(missionary).unwrap().religion = Some(first_religion);
    assert_skip_available(&sim, apostle, false);
    let other = sim.game.units.get_mut(missionary).unwrap();
    other.religion = Some(second_religion);
    other.religious_strength = 0;
    assert_skip_available(&sim, apostle, false);
}

#[test]
fn skip_turn_uses_the_great_persons_definition_domain_and_counts_linked_prophets_once() {
    use c6_sim::culture::{self, Class, Person, PersonLocation};

    let (mut sim, line) = move_to_fixture();
    let plot = line[0];
    sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    let builder = add(&mut sim, OWNER, "builder", plot);
    sim.game.units.get_mut(builder).unwrap().embarked = true;
    let general = culture::roster()
        .iter()
        .find(|person| person.class == Class::General)
        .unwrap();
    let admiral = culture::roster()
        .iter()
        .find(|person| person.class == Class::Admiral)
        .unwrap();
    let person = Person {
        definition: general.id.as_str().into(),
        owner: OWNER,
        charges: 1,
        location: PersonLocation::OnMap {
            plot,
            embarked: true,
            movement: MovementPoints::ONE,
        },
        activations: 0,
        charge_grants: Default::default(),
    };
    sim.game.systems.culture.people.push(person);
    assert_skip_available(&sim, builder, false);
    let person = &mut sim.game.systems.culture.people[0];
    person.definition = admiral.id.as_str().into();
    person.location = PersonLocation::OnMap {
        plot,
        embarked: false,
        movement: MovementPoints::ONE,
    };
    assert_skip_available(&sim, builder, true);

    let prophet = add(&mut sim, OWNER, "great_prophet", line[1]);
    let person = &mut sim.game.systems.culture.people[0];
    person.definition = culture::roster()
        .iter()
        .find(|person| person.class == Class::Prophet)
        .unwrap()
        .id
        .as_str()
        .into();
    person.location = PersonLocation::Unit(prophet);
    assert_skip_available(&sim, prophet, true);
}

#[test]
fn skip_turn_checks_each_reciprocal_escort_members_actual_plot() {
    let (mut sim, line) = move_to_fixture();
    let military = add(&mut sim, OWNER, "warrior", line[0]);
    let civilian = add(&mut sim, OWNER, "builder", line[0]);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        OWNER,
        Command::System(SystemCommand::Tactics(
            c6_sim::tactics::Command::LinkEscort { military, civilian },
        )),
    )
    .unwrap();
    sim.game.units.get_mut(civilian).unwrap().plot = line[1];
    let settler = add(&mut sim, OWNER, "settler", line[1]);
    assert_skip_available(&sim, military, false);
    assert_skip_available(&sim, civilian, false);
    let command = Command::SkipUnit { unit: military };
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(OWNER, command.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);

    sim.game.units.get_mut(settler).unwrap().plot = line[2];
    assert_skip_available(&sim, military, true);
    assert_skip_available(&sim, civilian, true);
    sim.execute(OWNER, command).unwrap();
    assert_eq!(
        sim.game.units.get(military).unwrap().standing_order,
        StandingOrder::Hold
    );
    assert!(sim.game.units.get(civilian).unwrap().needs_orders());
}

#[test]
fn skip_turn_holds_one_escort_member_and_pauses_automatic_attention() {
    use c6_sim::{
        policy::{NpcPolicy, Policy},
        tactics,
    };

    for hold_companion in [false, true] {
        let (mut sim, line) = move_to_fixture();
        let military = add(&mut sim, OWNER, "warrior", line[0]);
        let civilian = add(&mut sim, OWNER, "builder", line[0]);
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        sim.execute(
            OWNER,
            Command::System(SystemCommand::Tactics(tactics::Command::LinkEscort {
                military,
                civilian,
            })),
        )
        .unwrap();
        let (held, peer) = if hold_companion {
            (civilian, military)
        } else {
            (military, civilian)
        };
        let skip_peer = Command::SkipUnit { unit: peer };
        let choose_attention = |sim: &Simulator| {
            NpcPolicy::new(1)
                .choose_view(&sim.player_view().unwrap())
                .unwrap()
        };
        let group_order = |command| {
            matches!(
                command,
                Some(Command::MoveUnit { unit, .. } | Command::SkipUnit { unit })
                    if [held, peer].contains(&unit)
            )
        };
        assert!(group_order(choose_attention(&sim)));
        let remaining = sim.game.units.get(held).unwrap().movement;
        sim.game.units.get_mut(held).unwrap().movement = MovementPoints::ZERO;
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&skip_peer)
        );
        assert!(!group_order(choose_attention(&sim)));
        sim.game.units.get_mut(held).unwrap().movement = remaining;

        sim.execute(OWNER, Command::SkipUnit { unit: held })
            .unwrap();
        assert_eq!(
            sim.game.units.get(held).unwrap().standing_order,
            StandingOrder::Hold
        );
        assert!(sim.game.units.get(peer).unwrap().needs_orders());
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&skip_peer)
        );
        assert!(!group_order(choose_attention(&sim)));

        let movement = Command::MoveUnit {
            unit: held,
            to: line[1],
        };
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&movement)
        );
        sim.execute(OWNER, movement).unwrap();
        for id in [held, peer] {
            let member = sim.game.units.get(id).unwrap();
            assert_eq!(member.plot, line[1]);
            assert_eq!(member.activity, UnitActivity::Active);
            assert!(member.needs_orders());
        }
    }
}

#[test]
fn fortify_until_healed_uses_ordinary_recovery_and_wakes_at_full_health() {
    let mut sim = fixture();
    let plot = center(&sim);
    let unit = add(&mut sim, OWNER, "warrior", plot);
    sim.game.units.get_mut(unit).unwrap().hp = 55;
    let order = Command::FortifyUntilHealed { unit };
    let movement = sim.game.units.get(unit).unwrap().movement;
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&order)
    );
    sim.execute(OWNER, order.clone()).unwrap();

    let state = sim.game.units.get(unit).unwrap();
    assert_eq!(
        state.standing_order,
        operating(WaitingOperation::FortifyUntilHealed)
    );
    assert!(state.fortified);
    assert_eq!(state.hp, 55);
    assert_eq!(state.activity, UnitActivity::Idle);
    assert_eq!(state.movement, movement);
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();

    for hp in [75, 95] {
        activate(&mut sim);
        let state = sim.game.units.get(unit).unwrap();
        assert_eq!(state.hp, hp);
        assert_eq!(state.fortified_turns, 2);
        assert_eq!(
            state.standing_order,
            operating(WaitingOperation::FortifyUntilHealed)
        );
        assert!(!state.needs_orders());
        assert!(!state.movement.is_empty());
        assert!(
            !sim.player_view()
                .unwrap()
                .allows(&Command::WakeUnit { unit })
                .unwrap()
        );
    }

    activate(&mut sim);
    let state = sim.game.units.get(unit).unwrap();
    assert_eq!(state.hp, 100);
    assert_eq!(state.fortified_turns, 2);
    assert!(state.needs_orders());
    assert!(!state.movement.is_empty());
    let choices = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    assert!(choices.contains(&Command::FortifyUnit { unit }));
    assert!(!choices.contains(&Command::WakeUnit { unit }));
    assert!(!choices.contains(&order));
    assert!(sim.execute(OWNER, order).is_err());
}

#[test]
fn recovery_orders_require_damage_and_the_corresponding_unit_ability() {
    let mut sim = fixture();
    let plot = center(&sim);
    let warrior = add(&mut sim, OWNER, "warrior", plot);
    let ship = add(&mut sim, OWNER, "galley", plot);
    let builder = add(&mut sim, OWNER, "builder", plot);
    let fighter = add(&mut sim, OWNER, "fighter", plot);
    let enemy = add(&mut sim, PlayerId(1), "warrior", plot);
    for unit in [builder, fighter, enemy] {
        sim.game.units.get_mut(unit).unwrap().hp = 75;
    }

    let choices = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    let snapshot = sim.snapshot_json().unwrap();
    for rejected in [
        Command::FortifyUntilHealed { unit: warrior },
        Command::RestAndRepair { unit: ship },
        Command::FortifyUntilHealed { unit: builder },
        Command::FortifyUntilHealed { unit: fighter },
        Command::FortifyUntilHealed { unit: enemy },
    ] {
        assert!(!choices.contains(&rejected));
        assert!(sim.execute(OWNER, rejected).is_err());
    }
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .resources
        .insert("aluminum".into(), 1);
    for unit in [builder, fighter] {
        let rest = Command::RestAndRepair { unit };
        assert!(sim.player_view().unwrap().allows(&rest).unwrap());
        sim.validate(OWNER, &rest).unwrap();
    }

    sim.game.units.get_mut(warrior).unwrap().hp = 75;
    sim.game.units.get_mut(ship).unwrap().hp = 75;
    sim.game.units.get_mut(warrior).unwrap().embarked = true;
    let choices = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    for rejected in [
        Command::FortifyUntilHealed { unit: ship },
        Command::FortifyUntilHealed { unit: warrior },
    ] {
        assert!(!choices.contains(&rejected));
        assert!(sim.execute(OWNER, rejected).is_err());
    }
    let rest = Command::RestAndRepair { unit: warrior };
    assert!(choices.contains(&rest));
    sim.validate(OWNER, &rest).unwrap();
}

#[test]
fn naval_rest_and_repair_waits_when_recovery_is_blocked() {
    let mut sim = fixture();
    let home = center(&sim);
    let plot = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.owner.is_none()
                && tile.terrain == Terrain::Coast
                && sim.game.board.distance(home, plot).unwrap() > 3
        })
        .unwrap();
    let unit = add(&mut sim, OWNER, "galley", plot);
    sim.game.units.get_mut(unit).unwrap().hp = 85;
    let order = Command::RestAndRepair { unit };
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&order)
    );
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(OWNER, order.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.game.board.get_mut(plot).unwrap().owner = Some(OWNER);
    sim.execute(OWNER, order.clone()).unwrap();
    let state = sim.game.units.get(unit).unwrap();
    assert_eq!(state.hp, 85);
    assert!(state.movement.is_empty());
    assert!(!state.fortified);

    sim.game.board.get_mut(plot).unwrap().owner = None;
    activate(&mut sim);
    let state = sim.game.units.get(unit).unwrap();
    assert_eq!(state.hp, 85);
    assert_eq!(
        state.standing_order,
        operating(WaitingOperation::RestAndRepair)
    );
    let movement = state.movement;
    assert!(!movement.is_empty());
    assert!(sim.validate(OWNER, &Command::WakeUnit { unit }).is_err());
    sim.execute(OWNER, Command::SleepUnit { unit }).unwrap();
    sim.execute(OWNER, Command::WakeUnit { unit }).unwrap();
    let state = sim.game.units.get(unit).unwrap();
    assert_eq!(state.hp, 85);
    assert_eq!(state.movement, movement);
    assert!(state.needs_orders());

    sim.game.board.get_mut(plot).unwrap().owner = Some(OWNER);
    sim.execute(OWNER, order).unwrap();
    activate(&mut sim);
    let state = sim.game.units.get(unit).unwrap();
    assert_eq!(state.hp, 100);
    assert!(state.needs_orders());
    assert!(!state.fortified);
    assert_eq!(state.fortified_turns, 0);
}

#[test]
fn embarked_nonmajor_rest_and_repair_requires_recoverable_territory() {
    let mut sim = fixture();
    let owner = sim.game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        ..Default::default()
    });
    let home = center(&sim);
    let plot = sim.game.board.neighbors(home)[0];
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Coast;
    tile.owner = Some(OWNER);
    let unit = add(&mut sim, owner, "warrior", plot);
    let state = sim.game.units.get_mut(unit).unwrap();
    state.embarked = true;
    state.hp = 60;
    state.movement = MovementPoints::ZERO;
    state.attacks_remaining = 0;
    state.activity = UnitActivity::Attacked;
    state.recovery_eligible = Some(false);
    sim.game.active_player = owner;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let order = Command::RestAndRepair { unit };
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&order).unwrap());
    assert!(
        !view
            .unit_order_options(unit)
            .any(|candidate| candidate == order)
    );
    assert!(sim.validate(owner, &order).is_err());

    sim.game.board.get_mut(plot).unwrap().owner = Some(owner);
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    assert!(sim.validate(owner, &order).is_ok());
}

#[test]
fn healing_completes_fortify_at_round_close_and_rest_and_repair_at_owner_start() {
    let mut sim = fixture_with_majors(3);
    let owner = PlayerId(1);
    let city = sim.game.players.get(owner).unwrap().cities[0];
    let plot = sim.game.cities.get(city).unwrap().plot;
    let warrior = add(&mut sim, owner, "warrior", plot);
    let galley = add(&mut sim, owner, "galley", plot);
    sim.execute(OWNER, Command::EndTurn).unwrap();
    for unit in [warrior, galley] {
        sim.game.units.get_mut(unit).unwrap().hp = 90;
    }
    sim.execute(owner, Command::FortifyUntilHealed { unit: warrior })
        .unwrap();
    sim.execute(owner, Command::RestAndRepair { unit: galley })
        .unwrap();
    sim.execute(owner, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, PlayerId(2));
    for unit in [warrior, galley] {
        assert_eq!(sim.game.units.get(unit).unwrap().hp, 90);
    }

    sim.execute(PlayerId(2), Command::EndTurn).unwrap();
    end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.active_player, OWNER);
    let healed = sim.game.units.get(warrior).unwrap();
    assert_eq!(healed.hp, 100);
    assert!(healed.needs_orders());
    assert_eq!(healed.fortified_turns, 2);
    let repaired = sim.game.units.get(galley).unwrap();
    assert_eq!(repaired.hp, 100);
    assert_eq!(
        repaired.standing_order,
        operating(WaitingOperation::RestAndRepair)
    );
    assert!(repaired.movement.is_empty());

    sim.execute(OWNER, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, owner);
    let repaired = sim.game.units.get(galley).unwrap();
    assert!(repaired.needs_orders());
    assert!(!repaired.movement.is_empty());
    assert_eq!(repaired.attacks_remaining, 1);
}

#[test]
fn rest_and_repair_checks_strategic_access_before_starting_only() {
    let mut sim = fixture();
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("galley")
        .unwrap()
        .resource_cost = Some(c6_sim::unit_economy::UnitResourceCost {
        resource: "iron".into(),
        acquisition: 1,
        upkeep: 0,
    });
    let plot = center(&sim);
    let unit = add(&mut sim, OWNER, "galley", plot);
    sim.game.units.get_mut(unit).unwrap().hp = 55;
    let rest = Command::RestAndRepair { unit };
    assert!(!sim.player_view().unwrap().allows(&rest).unwrap());
    assert!(sim.validate(OWNER, &rest).is_err());
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .resources
        .insert("iron".into(), 1);
    assert!(sim.player_view().unwrap().allows(&rest).unwrap());
    sim.execute(OWNER, rest).unwrap();
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .resources
        .remove("iron");
    activate(&mut sim);
    assert_eq!(
        standing_order(&sim, unit),
        operating(WaitingOperation::RestAndRepair)
    );
    assert_eq!(sim.game.units.get(unit).unwrap().hp, 55);
}

#[test]
fn stock_religious_rest_and_repair_uses_raw_district_and_building_faith() {
    use c6_sim::model::Era;

    let mut sim = fixture();
    let home = center(&sim);
    let plot = sim.game.board.neighbors(home)[0];
    let city = sim.game.players.get(OWNER).unwrap().cities[0];
    let rules = Arc::make_mut(&mut sim.rules);
    let holy_site = rules.districts.get_mut("holy_site").unwrap();
    holy_site.base_yields.faith = 0;
    holy_site.adjacency.faith = 0;
    rules.buildings.get_mut("dar_e_mehr").unwrap().yields.faith = 0;
    let site = fortified_sites::district(&sim.rules, &mut sim.game, city, "holy_site", plot, true);
    sim.game
        .districts
        .get_mut(site)
        .unwrap()
        .buildings
        .install("dar_e_mehr".into());
    sim.game.world.era = Era::Renaissance;
    sim.game
        .systems
        .religion
        .dar_e_mehr_since
        .insert(city, Era::Ancient);
    let missionary = add(&mut sim, OWNER, "missionary", home);
    let state = sim.game.units.get_mut(missionary).unwrap();
    state.religious_strength = 100;
    state.hp = 50;

    let rest = Command::RestAndRepair { unit: missionary };
    assert!(!sim.player_view().unwrap().allows(&rest).unwrap());
    assert!(sim.validate(OWNER, &rest).is_err());
    activate(&mut sim);
    assert_eq!(sim.game.units.get(missionary).unwrap().hp, 50);

    Arc::make_mut(&mut sim.rules).id = "authored-religious-recovery".into();
    sim.game.ruleset_id = sim.rules.id.clone();
    sim.game.world.era = Era::Renaissance;
    c6_sim::religion::on_unit_turn(&sim.rules, &mut sim.game, missionary);
    assert!(sim.game.units.get(missionary).unwrap().hp > 50);
}

#[test]
fn religious_rest_and_repair_checks_full_health_during_automation() {
    let mut sim = fixture();
    let plot = center(&sim);
    let city = sim.game.players.get(OWNER).unwrap().cities[0];
    let site = sim.game.board.neighbors(plot)[0];
    let site = fortified_sites::district(&sim.rules, &mut sim.game, city, "holy_site", site, true);
    sim.game
        .districts
        .get_mut(site)
        .unwrap()
        .buildings
        .install("shrine".into());
    let religion = sim.game.world.religions.insert(c6_sim::model::Religion {
        founder: OWNER,
        name: "Test Faith".into(),
        ..Default::default()
    });
    let guru = add(&mut sim, OWNER, "guru", plot);
    let apostle = add(&mut sim, OWNER, "apostle", plot);
    let missionary = add(&mut sim, OWNER, "missionary", plot);
    for (id, hp) in [(guru, 100), (apostle, 60), (missionary, 50)] {
        let unit = sim.game.units.get_mut(id).unwrap();
        unit.religion = Some(religion);
        unit.religious_strength = 100;
        unit.hp = hp;
        unit.charges = 2;
        sim.game.systems.religion.initialized_units.insert(id);
    }

    for unit in [apostle, missionary] {
        let order = Command::RestAndRepair { unit };
        let choices = sim
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .representative_commands();
        assert!(choices.contains(&order));
        assert!(!choices.contains(&Command::FortifyUntilHealed { unit }));
        sim.execute(OWNER, order).unwrap();
    }
    let turn = sim.game.turn;
    sim.execute(
        OWNER,
        Command::System(SystemCommand::Religion(c6_sim::religion::Command::Heal {
            guru,
        })),
    )
    .unwrap();
    assert_eq!(sim.game.turn, turn);
    let choices = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    for (id, hp) in [(apostle, 100), (missionary, 90)] {
        let state = sim.game.units.get(id).unwrap();
        assert_eq!(state.hp, hp);
        assert!(!state.needs_orders());
        assert!(!choices.contains(&Command::WakeUnit { unit: id }));
        assert!(state.movement.is_empty());
        assert!(!state.fortified);
    }
    sim.execute(OWNER, Command::EndTurn).unwrap();
    assert!(sim.game.units.get(apostle).unwrap().needs_orders());
    assert!(!sim.game.units.get(missionary).unwrap().needs_orders());
}

#[test]
fn direct_move_overrides_waiting_and_invalid_disband_is_atomic() {
    let mut sim = fixture();
    let plot = center(&sim);
    let id = add(&mut sim, OWNER, "builder", plot);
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
    let gold = sim.game.players.get(OWNER).unwrap().gold.cents();
    sim.execute(OWNER, Command::DisbandUnit { unit: id })
        .unwrap();
    assert!(sim.game.units.get(id).is_none());
    assert!(!sim.game.players.get(OWNER).unwrap().units.contains(&id));
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold.cents(), gold);
}

#[test]
fn defending_wakes_sentry_and_preserves_fortification() {
    use c6_sim::engine::{AttackMode, AttackTarget};

    for (kind, mode) in [
        ("warrior", AttackMode::Melee),
        ("archer", AttackMode::Ranged),
    ] {
        let (mut sim, line) = move_to_fixture();
        let attacker = add(&mut sim, OWNER, kind, line[0]);
        let defender = add(&mut sim, PlayerId(1), "warrior", line[1]);
        let sentry = sim.game.units.get_mut(defender).unwrap();
        sentry.standing_order = StandingOrder::Waiting {
            activity: WaitingActivity::Sentry,
            operation: None,
        };
        sentry.fortified_turns = 2;
        sim.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = true;
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        assert_eq!(
            c6_sim::tactics::fortification_bonus(&sim.rules, &sim.game, defender),
            6
        );

        sim.execute(
            OWNER,
            Command::Attack {
                attacker,
                target: AttackTarget::Unit(defender),
                mode,
            },
        )
        .unwrap();

        let unit = sim.game.units.get(defender).unwrap();
        assert!(unit.hp < 100);
        assert!(unit.needs_orders());
        assert_eq!(unit.fortified_turns, 2);
        assert_eq!(
            c6_sim::tactics::fortification_bonus(&sim.rules, &sim.game, defender),
            6
        );
    }
}

#[test]
fn city_and_encampment_shots_wake_sentry_without_removing_its_bonus() {
    use c6_sim::tactics;

    let city_owner = PlayerId(1);
    for city_attack in [true, false] {
        let (mut sim, _, city, district, _) = fortified_sites::fixture();
        fortified_sites::walls(&mut sim.game, city, 1);
        fortified_sites::unit(&mut sim, city_owner.0, "archer", PlotId(39));
        let target = fortified_sites::unit(&mut sim, OWNER.0, "warrior", PlotId(54));
        fortified_sites::activate(&mut sim, city_owner);
        let unit = sim.game.units.get_mut(target).unwrap();
        unit.standing_order = StandingOrder::Waiting {
            activity: WaitingActivity::Sentry,
            operation: None,
        };
        unit.fortified_turns = 2;
        let command = if city_attack {
            tactics::Command::CityRangedAttack { city, target }
        } else {
            tactics::Command::DistrictRangedAttack { district, target }
        };
        sim.execute(city_owner, Command::System(SystemCommand::Tactics(command)))
            .unwrap();
        let unit = sim.game.units.get(target).unwrap();
        assert!(unit.hp < 100);
        assert!(unit.needs_orders());
        assert_eq!(
            tactics::fortification_bonus(&sim.rules, &sim.game, target),
            6
        );
    }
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
    activate(&mut sim);
    assert!(!sim.game.units.get(id).unwrap().needs_orders());
    sim.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = false;
    let near = sim.game.board.neighbors(home)[0];
    sim.game.units.get_mut(enemy).unwrap().plot = near;
    activate(&mut sim);
    assert!(!sim.game.units.get(id).unwrap().needs_orders());
    // Query's war state is authoritative, not mere foreign presence.
    sim.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = true;
    assert!(!sim.game.units.get(id).unwrap().needs_orders());
    activate(&mut sim);
    assert!(sim.game.units.get(id).unwrap().needs_orders());
    let alert = Command::AlertUnit { unit: id };
    assert!(!sim.player_view().unwrap().allows(&alert).unwrap());
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&alert)
    );
    let before = sim.snapshot_json().unwrap();
    let error = sim.execute(OWNER, alert).unwrap_err();
    assert!(error.to_string().contains("sees a hostile unit"));
    assert_eq!(sim.snapshot_json().unwrap(), before);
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
                .as_str()
                .into();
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
        let effects = &mut sim.game.systems.culture.people_effects;
        if kind == "warrior" {
            effects.unit_movement.insert(id, 2);
            effects.unit_experience_percent.insert(id, 25);
        }
        let gold = sim.game.players.get(OWNER).unwrap().gold.cents();
        let faith = sim.game.players.get(OWNER).unwrap().faith.hundredths();
        let rng = serde_json::to_string(&sim.game.rng).unwrap();
        sim.execute(OWNER, Command::DisbandUnit { unit: id })
            .unwrap();
        assert!(sim.game.units.get(id).is_none());
        let effects = &sim.game.systems.culture.people_effects;
        assert!(!effects.unit_movement.contains_key(&id));
        assert!(!effects.unit_experience_percent.contains_key(&id));
        if kind == "great_prophet" {
            let person = sim.game.systems.culture.people.last().unwrap();
            assert_eq!(person.location, c6_sim::culture::PersonLocation::Retired);
            assert_eq!(person.activations, 0);
        }
        assert_eq!(
            (gold, faith),
            (
                sim.game.players.get(OWNER).unwrap().gold.cents(),
                sim.game.players.get(OWNER).unwrap().faith.hundredths()
            )
        );
        assert!(
            sim.game
                .systems
                .research_boosts
                .players
                .values()
                .all(|history| {
                    history.kills_by_unit.is_empty() && history.victims_by_unit.is_empty()
                })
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
fn condemning_an_apostle_immediately_clears_its_religious_records_and_replays() {
    use c6_sim::religion::{self, Command as ReligionCommand};

    let mut sim = fixture();
    let rival = PlayerId(1);
    let plot = center(&sim);
    let military = add(&mut sim, OWNER, "warrior", plot);
    let apostle = add(&mut sim, rival, "apostle", plot);
    let city = sim.game.players.get(rival).unwrap().cities[0];
    let city_plot = sim.game.cities.get(city).unwrap().plot;
    let survivor = add(&mut sim, rival, "apostle", city_plot);
    sim.game.diplomacy.relation_mut(OWNER, rival).at_war = true;
    for id in [apostle, survivor] {
        religion::unit_created(&sim.rules, &mut sim.game, id, city);
        sim.game
            .systems
            .religion
            .indulgence_cities
            .insert((id, city));
    }
    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let command = ReligionCommand::Condemn {
        military,
        religious: apostle,
    };
    for run in [&mut sim, &mut replay] {
        // The checked domain command returns before the engine reconciliation pass.
        let events = religion::apply(&run.rules, &mut run.game, OWNER, command.clone());
        assert_eq!(events, ["religion command completed"]);
        assert!(!run.game.units.contains(apostle));
        let state = &run.game.systems.religion;
        assert!(!state.promotion_choices.contains_key(&apostle));
        assert!(!state.extra_promotions.contains_key(&apostle));
        assert!(!state.initialized_units.contains(&apostle));
        assert!(!state.indulgence_cities.contains(&(apostle, city)));
        assert!(state.promotion_choices.contains_key(&survivor));
        assert!(state.extra_promotions.contains_key(&survivor));
        assert!(state.initialized_units.contains(&survivor));
        assert!(state.indulgence_cities.contains(&(survivor, city)));
    }
    let after = sim.snapshot_json().unwrap();
    assert_eq!(after, replay.snapshot_json().unwrap());
    Simulator::from_snapshot_json(sim.rules.clone(), &after).unwrap();
}

#[test]
fn condemn_heretic_requires_an_explicit_action_on_the_same_tile() {
    use c6_sim::{
        action_space::Availability,
        engine::Error,
        religion::{self, Command as ReligionCommand},
    };

    let (mut sim, line) = move_to_fixture();
    let rival = PlayerId(1);
    let military = add(&mut sim, OWNER, "warrior", line[0]);
    let religious = add(&mut sim, rival, "missionary", line[1]);
    sim.game.players.get_mut(OWNER).unwrap().met.insert(rival);
    sim.game.diplomacy.relation_mut(OWNER, rival).at_war = true;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let command = ReligionCommand::Condemn {
        military,
        religious,
    };
    let condemn = Command::System(SystemCommand::Religion(command.clone()));
    let step = Command::MoveUnit {
        unit: military,
        to: line[1],
    };
    let view = sim.player_view().unwrap();
    assert!(
        view.entity_knowledge()
            .unwrap()
            .units
            .current(religious)
            .is_some()
    );
    assert!(!view.allows(&condemn).unwrap());
    assert!(view.allows(&step).unwrap());
    let before = sim.snapshot_json().unwrap();
    let error = religion::validate(&sim.rules, &sim.game, OWNER, &command).unwrap_err();
    assert_eq!(
        sim.validate(OWNER, &condemn),
        Err(Error::Invalid(error.clone()))
    );
    assert_eq!(
        religion::apply(&sim.rules, &mut sim.game, OWNER, command.clone()),
        [format!("rejected religion command: {error}")]
    );
    assert_eq!(
        sim.execute(OWNER, condemn.clone()).unwrap_err(),
        Error::Invalid(error)
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);

    sim.execute(OWNER, step).unwrap();
    assert_eq!(sim.game.units.get(military).unwrap().plot, line[1]);
    assert_eq!(sim.game.units.get(religious).unwrap().plot, line[1]);
    let families = sim.player_view().unwrap().religion_unit_options(military);
    let family = families
        .iter()
        .find(|family| family.choices.contains(&condemn))
        .unwrap();
    assert!(matches!(family.availability, Availability::Known));
    let rng = sim.game.rng.clone();
    let report = sim.execute(OWNER, condemn).unwrap();
    assert_eq!(report.events, ["religion command completed"]);
    assert!(report.movement.is_none());
    assert_eq!(sim.game.rng, rng);
    assert!(!sim.game.units.contains(religious));
    let attacker = sim.game.units.get(military).unwrap();
    assert!(attacker.movement.is_empty());
    assert_eq!(attacker.attacks_remaining, 0);
    assert_eq!(attacker.activity, UnitActivity::Attacked);
}

#[test]
fn religious_units_can_move_onto_foreign_surface_combat_units() {
    for at_war in [false, true] {
        let (mut sim, line) = move_to_fixture();
        let rival = PlayerId(1);
        let religious = add(&mut sim, OWNER, "missionary", line[0]);
        let military = add(&mut sim, rival, "warrior", line[1]);
        sim.game.players.get_mut(OWNER).unwrap().met.insert(rival);
        sim.game.diplomacy.relation_mut(OWNER, rival).at_war = at_war;
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let step = Command::MoveUnit {
            unit: religious,
            to: line[1],
        };
        assert!(sim.player_view().unwrap().allows(&step).unwrap());
        sim.execute(OWNER, step).unwrap();
        assert_eq!(sim.game.units.get(religious).unwrap().plot, line[1]);
        assert_eq!(sim.game.units.get(military).unwrap().plot, line[1]);
    }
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
            stock_turns_remaining: None,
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
        operating(WaitingOperation::Alert)
    );
    let support = add(&mut sim, OWNER, "mobile_sam", plot);
    assert!(
        sim.execute(OWNER, Command::AlertUnit { unit: support })
            .is_err()
    );
    sim.execute(OWNER, Command::SleepUnit { unit: support })
        .unwrap();
}

fn isolated_air_alert_line(sim: &mut Simulator, terrain: Terrain) -> [PlotId; 7] {
    let board = &sim.game.board;
    let line = (0..board.height)
        .flat_map(|row| (0..=board.width - 7).map(move |col| row * board.width + col))
        .map(|start| std::array::from_fn(|offset| PlotId(start + offset as u32)))
        .find(|line: &[PlotId; 7]| {
            line.iter().all(|&plot| {
                board.get(plot).unwrap().owner.is_none()
                    && sim
                        .game
                        .cities
                        .iter()
                        .all(|(_, city)| board.distance(city.plot, plot).unwrap() > 3)
            })
        })
        .unwrap();
    for plot in line {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = terrain;
        tile.hills = false;
        tile.feature = None;
    }
    line
}

fn airstrip_fighter(sim: &mut Simulator, home: PlotId) -> UnitId {
    sim.game.board.get_mut(home).unwrap().improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    let fighter = add(sim, OWNER, "fighter", home);
    sim.game.systems.air.aircraft.insert(
        fighter,
        air::Aircraft {
            base: Base::Airstrip(home),
            patrol: None,
        },
    );
    fighter
}

fn standing_order(sim: &Simulator, unit: UnitId) -> StandingOrder {
    sim.game.units.get(unit).unwrap().standing_order
}

fn enemy_disclosed(sim: &Simulator, enemy: UnitId) -> bool {
    visibility::unit_visible(&sim.rules, &sim.game, OWNER, enemy)
}

fn publish_after_air_alert_fixture_change(sim: &mut Simulator) {
    let city = sim.game.players.get(OWNER).unwrap().cities[0];
    let focus = if sim.game.cities.get(city).unwrap().focus == CitizenFocus::Food {
        CitizenFocus::Production
    } else {
        CitizenFocus::Food
    };
    sim.execute(OWNER, Command::SetCitizenFocus { city, focus })
        .unwrap();
}

#[test]
fn grounded_fighter_alert_requires_both_local_and_disclosed_sight() {
    let mut sim = fixture();
    let [home, blocker, _, mid, target, adjacent, _] =
        isolated_air_alert_line(&mut sim, Terrain::Grassland);
    let fighter = airstrip_fighter(&mut sim, home);
    let base = Base::Airstrip(home);
    let rival = PlayerId(1);
    let enemy = add(&mut sim, rival, "warrior", target);
    sim.game.diplomacy.relation_mut(OWNER, rival).at_war = true;
    let alert = Command::AlertUnit { unit: fighter };
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&alert)
    );
    sim.execute(OWNER, alert.clone()).unwrap();

    let owner = sim.game.players.get(OWNER).unwrap();
    assert!(!owner.visible.contains(&target));
    assert!(!owner.met.contains(&rival));
    assert_eq!(
        standing_order(&sim, fighter),
        operating(WaitingOperation::Alert)
    );

    // A concealed adjacent target can satisfy local Alert geometry without being disclosed.
    sim.game
        .units
        .get_mut(enemy)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    sim.game.units.get_mut(enemy).unwrap().plot = blocker;
    let watcher = add(&mut sim, OWNER, "warrior", mid);
    publish_after_air_alert_fixture_change(&mut sim);
    assert!(
        sim.game
            .players
            .get(OWNER)
            .unwrap()
            .visible
            .contains(&blocker)
    );
    assert!(!enemy_disclosed(&sim, enemy));
    assert_eq!(
        standing_order(&sim, fighter),
        operating(WaitingOperation::Alert)
    );

    // An adjacent watcher discloses the unit within the fighter's Alert sight.
    sim.game.units.get_mut(enemy).unwrap().plot = target;
    sim.game.units.get_mut(watcher).unwrap().plot = adjacent;
    publish_after_air_alert_fixture_change(&mut sim);
    assert!(enemy_disclosed(&sim, enemy));
    assert_eq!(
        standing_order(&sim, fighter),
        operating(WaitingOperation::Alert)
    );

    sim.game.units.get_mut(enemy).unwrap().promotions.clear();
    sim.game.board.get_mut(blocker).unwrap().terrain = Terrain::Mountain;
    publish_after_air_alert_fixture_change(&mut sim);
    assert!(enemy_disclosed(&sim, enemy));
    assert_eq!(
        standing_order(&sim, fighter),
        operating(WaitingOperation::Alert)
    );

    sim.game.board.get_mut(blocker).unwrap().terrain = Terrain::Grassland;
    publish_after_air_alert_fixture_change(&mut sim);
    assert_eq!(
        standing_order(&sim, fighter),
        operating(WaitingOperation::Alert)
    );
    activate(&mut sim);
    assert_eq!(standing_order(&sim, fighter), StandingOrder::None);
    assert!(!visibility::unit_spots(
        &sim.rules, &sim.game, fighter, enemy
    ));

    let attacks = sim.game.units.get(fighter).unwrap().attacks_remaining;
    let movement = sim.game.units.get(fighter).unwrap().movement;
    assert!(!sim.player_view().unwrap().allows(&alert).unwrap());
    assert!(sim.execute(OWNER, alert).is_err());
    let unit = sim.game.units.get(fighter).unwrap();
    assert_eq!(unit.standing_order, StandingOrder::None);
    assert_eq!(unit.activity, UnitActivity::Idle);
    assert_eq!(unit.movement, movement);
    assert_eq!(unit.attacks_remaining, attacks);
    assert_eq!(
        sim.game.systems.air.aircraft[&fighter],
        air::Aircraft { base, patrol: None }
    );
}

#[test]
fn carried_fighter_alert_follows_the_carrier_and_bombers_cannot_alert() {
    let mut sim = fixture();
    let [home, next, _, _, _, target, _] = isolated_air_alert_line(&mut sim, Terrain::Coast);
    let carrier = add(&mut sim, OWNER, "aircraft_carrier", home);
    let fighter = add(&mut sim, OWNER, "fighter", home);
    let bomber = add(&mut sim, OWNER, "bomber", home);
    let base = Base::Carrier(carrier);
    for unit in [fighter, bomber] {
        sim.game
            .systems
            .air
            .aircraft
            .insert(unit, air::Aircraft { base, patrol: None });
    }
    let enemy = add(&mut sim, PlayerId(1), "galley", target);
    sim.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = true;

    let bomber_alert = Command::AlertUnit { unit: bomber };
    let before = sim.snapshot_json().unwrap();
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&bomber_alert)
    );
    assert!(sim.execute(OWNER, bomber_alert).is_err());
    assert_eq!(before, sim.snapshot_json().unwrap());

    sim.execute(OWNER, Command::AlertUnit { unit: fighter })
        .unwrap();
    assert_eq!(
        standing_order(&sim, fighter),
        operating(WaitingOperation::Alert)
    );
    assert!(!enemy_disclosed(&sim, enemy));
    sim.execute(
        OWNER,
        Command::MoveUnit {
            unit: carrier,
            to: next,
        },
    )
    .unwrap();
    assert!(enemy_disclosed(&sim, enemy));
    assert!(!visibility::unit_spots(
        &sim.rules, &sim.game, fighter, enemy
    ));
    let unit = sim.game.units.get(fighter).unwrap();
    assert_eq!(unit.plot, next);
    assert_eq!(unit.standing_order, operating(WaitingOperation::Alert));
    assert_eq!(unit.activity, UnitActivity::Idle);
    assert_eq!(
        sim.game.systems.air.aircraft[&fighter],
        air::Aircraft { base, patrol: None }
    );
    activate(&mut sim);
    assert_eq!(standing_order(&sim, fighter), StandingOrder::None);
}

#[test]
fn air_strike_and_patrol_override_grounded_fighter_alert() {
    let mut sim = fixture();
    let [home, patrol, _, _, _, target, watcher] =
        isolated_air_alert_line(&mut sim, Terrain::Grassland);
    add(&mut sim, OWNER, "warrior", patrol);
    add(&mut sim, OWNER, "warrior", watcher);
    let fighter = airstrip_fighter(&mut sim, home);
    let movement = sim.game.units.get(fighter).unwrap().movement;
    let base = Base::Airstrip(home);
    let enemy = add(&mut sim, PlayerId(1), "warrior", target);
    sim.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = true;
    let alert = Command::AlertUnit { unit: fighter };
    sim.execute(OWNER, alert.clone()).unwrap();
    assert_eq!(
        standing_order(&sim, fighter),
        operating(WaitingOperation::Alert)
    );
    assert!(
        sim.validate(OWNER, &Command::WakeUnit { unit: fighter })
            .is_err()
    );
    sim.execute(OWNER, Command::SleepUnit { unit: fighter })
        .unwrap();
    sim.execute(OWNER, Command::WakeUnit { unit: fighter })
        .unwrap();
    let unit = sim.game.units.get(fighter).unwrap();
    assert_eq!(unit.standing_order, StandingOrder::None);
    assert_eq!(unit.movement, movement);
    assert_eq!(unit.attacks_remaining, 1);
    assert_eq!(unit.activity, UnitActivity::Idle);

    for (order, activity, patrol) in [
        (
            air::Command::Strike {
                unit: fighter,
                target: air::Target::Unit(enemy),
            },
            UnitActivity::Attacked,
            None,
        ),
        (
            air::Command::Patrol {
                unit: fighter,
                plot: patrol,
            },
            UnitActivity::Active,
            Some(patrol),
        ),
    ] {
        activate(&mut sim);
        sim.execute(OWNER, alert.clone()).unwrap();
        activate(&mut sim);
        assert_eq!(
            standing_order(&sim, fighter),
            operating(WaitingOperation::Alert)
        );
        sim.execute(OWNER, Command::System(SystemCommand::Air(order)))
            .unwrap();
        let unit = sim.game.units.get(fighter).unwrap();
        assert_eq!(unit.standing_order, StandingOrder::None);
        assert_eq!(unit.activity, activity);
        assert_eq!(
            sim.game.systems.air.aircraft[&fighter],
            air::Aircraft { base, patrol }
        );
    }
    assert!(
        sim.execute(OWNER, Command::WakeUnit { unit: fighter })
            .is_err()
    );
    assert_eq!(sim.game.systems.air.aircraft[&fighter].patrol, Some(patrol));
    let skip = Command::SkipUnit { unit: fighter };
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&skip)
    );
    assert!(sim.validate(OWNER, &skip).is_err());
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
                victory_conditions: VictoryConditions::from_enabled(
                    VictoryKind::ALL
                        .into_iter()
                        .filter(|&kind| kind != VictoryKind::Domination),
                ),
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
        let gold = game.players.get(owner).unwrap().gold.cents();
        let research = serde_json::to_string(&game.players.get(owner).unwrap().research).unwrap();
        let mut sim = Simulator { rules, game };
        let report = sim
            .execute(owner, Command::DisbandUnit { unit: settler })
            .unwrap();
        assert!(!sim.game.players.get(owner).unwrap().alive);
        assert_ne!(sim.game.active_player, owner);
        assert_eq!(report.next_player, Some(sim.game.active_player));
        assert_eq!(gold, sim.game.players.get(owner).unwrap().gold.cents());
        assert_eq!(
            research,
            serde_json::to_string(&sim.game.players.get(owner).unwrap().research).unwrap()
        );
        assert!(
            !sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .representative_commands()
                .is_empty()
        );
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
fn alert_uses_shared_detection_within_its_own_sight_when_automation_runs() {
    let mut sim = fixture();
    let home = center(&sim);
    let far = sim
        .game
        .board
        .ids()
        .find(|&plot| sim.game.board.distance(home, plot) == Some(2))
        .unwrap();
    let plots: Vec<_> = sim.game.board.ids().collect();
    for plot in plots {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.feature = None;
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
    }
    let observer = add(&mut sim, OWNER, "warrior", home);
    let rival = PlayerId(1);
    sim.game.diplomacy.relation_mut(OWNER, rival).at_war = true;
    sim.execute(OWNER, Command::AlertUnit { unit: observer })
        .unwrap();

    let enemy = add(&mut sim, rival, "warrior", far);
    sim.game
        .units
        .get_mut(enemy)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let alert = Command::AlertUnit { unit: observer };
    assert!(!enemy_disclosed(&sim, enemy));
    assert!(sim.player_view().unwrap().allows(&alert).unwrap());
    let adjacent = sim.game.board.neighbors(far)[0];
    add(&mut sim, OWNER, "scout", adjacent);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(enemy_disclosed(&sim, enemy));
    assert!(!visibility::unit_spots(
        &sim.rules, &sim.game, observer, enemy
    ));
    assert_eq!(
        standing_order(&sim, observer),
        operating(WaitingOperation::Alert)
    );
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&alert).unwrap());
    assert!(
        !view
            .unit_order_options(observer)
            .any(|candidate| candidate == alert)
    );

    sim.execute(OWNER, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, rival);
    assert_eq!(standing_order(&sim, observer), StandingOrder::None);
}

#[test]
fn alert_start_uses_current_surface_sight_before_decisions_are_published() {
    let mut sim = fixture();
    let [home, blocker, target, adjacent, ..] =
        isolated_air_alert_line(&mut sim, Terrain::Grassland);
    let rival = PlayerId(1);
    sim.game.board.get_mut(blocker).unwrap().terrain = Terrain::Mountain;
    let observer = add(&mut sim, OWNER, "warrior", home);
    let enemy = add(&mut sim, rival, "warrior", target);
    sim.game
        .units
        .get_mut(enemy)
        .unwrap()
        .promotions
        .insert("camouflage".into());
    sim.game.diplomacy.relation_mut(OWNER, rival).at_war = true;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!enemy_disclosed(&sim, enemy));
    let alert = Command::AlertUnit { unit: observer };
    sim.execute(OWNER, alert.clone()).unwrap();
    sim.execute(OWNER, Command::EndTurn).unwrap();
    assert_eq!(
        standing_order(&sim, observer),
        operating(WaitingOperation::Alert)
    );

    sim.game.board.get_mut(blocker).unwrap().terrain = Terrain::Grassland;
    add(&mut sim, OWNER, "scout", adjacent);
    assert!(!enemy_disclosed(&sim, enemy));
    sim.execute(rival, Command::EndTurn).unwrap();
    end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.active_player, OWNER);
    assert!(enemy_disclosed(&sim, enemy));
    assert_eq!(standing_order(&sim, observer), StandingOrder::None);
    assert!(!sim.player_view().unwrap().allows(&alert).unwrap());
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
    let wake = Command::WakeUnit { unit: id };
    let disband = Command::DisbandUnit { unit: id };
    let view = sim.player_view().unwrap();
    assert!(view.allows(&wake).unwrap());
    assert!(view.allows(&disband).unwrap());
    let chosen = NpcPolicy::new(9).choose_view(&view).unwrap().unwrap();
    assert!(view.allows(&chosen).unwrap());
    assert!(!view.unit_order_options(id).any(|order| order == chosen));
    assert!(!matches!(chosen, Command::MoveUnit { unit, .. } if unit == id));

    sim.execute(OWNER, wake).unwrap();
    let view = sim.player_view().unwrap();
    assert!(view.allows(&disband).unwrap());
    assert_ne!(NpcPolicy::new(9).choose_view(&view).unwrap(), Some(disband));
}

#[test]
fn active_trader_and_unit_with_pending_apostle_choice_cannot_be_disbanded() {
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
        started_turn: None,
    });
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.execute(OWNER, Command::DisbandUnit { unit: id })
            .is_err()
    );
    assert_eq!(before, sim.snapshot_json().unwrap());
    sim.game.trade_routes = Default::default();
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
fn alert_checks_hostile_movement_at_the_owners_next_activation() {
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
    assert!(!sim.game.units.get(observer).unwrap().needs_orders());
    assert_eq!(sim.game.units.get(observer).unwrap().plot, home);
    assert_eq!(sim.game.units.get(observer).unwrap().hp, 100);
    assert_eq!(sim.game.active_player, PlayerId(1));
    assert_eq!(report.next_player, Some(PlayerId(1)));
    sim.execute(PlayerId(1), Command::EndTurn).unwrap();
    end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.active_player, OWNER);
    assert!(sim.game.units.get(observer).unwrap().needs_orders());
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
        activate(&mut sim);
        sim.game.board.get_mut(plot).unwrap().improvement = Some(c6_sim::model::Improvement {
            kind: "farm".into(),
            pillaged: true,
        });
        let unit = sim.game.units.get(id).unwrap();
        assert_eq!(
            unit.standing_order,
            StandingOrder::Waiting {
                activity: WaitingActivity::Sentry,
                operation: None,
            }
        );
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
    let c6_sim::espionage::MissionState::Traveling { city, due, .. } =
        sim.game.systems.espionage.spies[&spy].status
    else {
        panic!("spy should be traveling");
    };
    assert_eq!(city, target);
    let skip = Command::SkipUnit { unit: spy };
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&skip)
    );
    assert!(sim.validate(OWNER, &skip).is_err());

    sim.game.turn = due;
    c6_sim::espionage::on_player_turn(&sim.rules, &mut sim.game, OWNER);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&skip)
    );
    assert!(sim.validate(OWNER, &skip).is_ok());
    sim.execute(
        OWNER,
        Command::System(SystemCommand::Espionage(
            c6_sim::espionage::Command::Start {
                spy,
                mission: c6_sim::espionage::Mission::GainSources,
                district: None,
            },
        )),
    )
    .unwrap();
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&skip)
    );
    assert!(sim.validate(OWNER, &skip).is_err());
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
                        p.faith.hundredths(),
                        serde_json::to_string(&p.research).unwrap(),
                        serde_json::to_string(&p.civic_research).unwrap(),
                    )
                })
                .collect();
            let history = serde_json::to_string(&sim.game.systems.research_boosts).unwrap();
            let religion = serde_json::to_string(&sim.game.world.religions).unwrap();
            let command = Command::DisbandUnit { unit: carrier };
            let view = sim.player_view().unwrap();
            assert!(
                view.unit_order_options(carrier)
                    .any(|order| order == command)
            );
            assert!(
                sim.player_view()
                    .unwrap()
                    .action_space()
                    .unwrap()
                    .contains(&command)
            );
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
                        p.faith.hundredths(),
                        serde_json::to_string(&p.research).unwrap(),
                        serde_json::to_string(&p.civic_research).unwrap()
                    ))
                    .collect::<Vec<_>>()
            );
            let view = sim.player_view().unwrap();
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
                assert!(view.owned_unit(*id).is_none());
                assert!(
                    !sim.player_view()
                        .unwrap()
                        .action_space()
                        .unwrap()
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
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command)
    );
    assert!(sim.validate(OWNER, &command).is_err());
    assert!(sim.execute(OWNER, command).is_err());
    assert_eq!(before, sim.snapshot_json().unwrap());
}

#[test]
fn disbanding_a_cityless_owners_last_carrier_removes_cargo() {
    let mut sim = fixture();
    sim.game.world.victory_conditions = VictoryConditions::from_enabled([VictoryKind::Science]);
    let (carrier, cargo) = load_carrier(&mut sim, 2, true);
    let cities = sim.game.players.get(OWNER).unwrap().cities.clone();
    for city in cities {
        c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(1)).unwrap();
    }
    let report = sim
        .execute(OWNER, Command::DisbandUnit { unit: carrier })
        .unwrap();
    assert!(sim.game.players.get(OWNER).unwrap().alive);
    assert!(sim.game.players.get(OWNER).unwrap().units.is_empty());
    assert!(cargo.iter().all(|id| !sim.game.units.contains(*id)));
    assert_eq!(sim.game.active_player, OWNER);
    assert_eq!(report.next_player, Some(OWNER));
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

fn move_to_fixture() -> (Simulator, [PlotId; 7]) {
    move_to_fixture_with_majors(2)
}

fn move_to_fixture_with_majors(majors: u32) -> (Simulator, [PlotId; 7]) {
    let mut sim = fixture_with_majors(majors);
    sim.game.board.cliff_edges.clear();
    sim.game.board.clear_rivers();
    sim.game.systems.geography.river_names.clear();
    for (_, player) in sim.game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for plot in &mut sim.game.board.plots {
        plot.terrain = Terrain::Grassland;
        plot.feature = None;
        plot.hills = false;
        plot.road = c6_sim::RouteTier::None;
        plot.river = false;
        plot.original_vegetation = Default::default();
    }
    let width = sim.game.board.width;
    let line = (0..sim.game.board.height)
        .map(|row| std::array::from_fn(|i| PlotId(row * width + 4 + i as u32)))
        .find(|line| {
            line.iter().all(|&p| {
                sim.game
                    .board
                    .get(p)
                    .is_some_and(|tile| tile.owner.is_none() && tile.city.is_none())
            })
        })
        .unwrap();
    for plot in line {
        let tile = sim.game.board.get(plot).unwrap().clone();
        sim.game
            .players
            .get_mut(OWNER)
            .unwrap()
            .known_plots
            .insert(plot, tile);
    }
    (sim, line)
}

fn assert_foreign_unit_disclosure(sim: &Simulator, id: UnitId) {
    let mut foreign = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    let rival = PlayerId(1);
    foreign.game.active_player = rival;
    let unit = sim.game.units.get(id).unwrap();
    add(&mut foreign, rival, "warrior", unit.plot);
    visibility::refresh_visibility(&foreign.rules, &mut foreign.game);

    let view = foreign.player_view().unwrap();
    let seen = view.entity_knowledge().unwrap().units.current(id).unwrap();
    assert_eq!((seen.owner, seen.plot), (unit.owner, unit.plot));
    assert!(view.owned_unit(id).is_none());
}

#[test]
fn move_to_uses_checked_melee_on_its_first_reachable_final_step() {
    for (distance, fractional_start, zone_of_control) in [
        (1, false, false),
        (1, true, false),
        (1, false, true),
        (2, false, false),
    ] {
        let (mut sim, line) = move_to_fixture();
        let unit = add(&mut sim, OWNER, "warrior", line[0]);
        if fractional_start {
            let mover = sim.game.units.get_mut(unit).unwrap();
            mover.movement = MovementPoints::from_quarters(1);
            mover.movement_start = Some(mover.movement);
        }
        if zone_of_control {
            sim.game
                .systems
                .tactics
                .units
                .entry(unit)
                .or_default()
                .moved_into_zone_of_control = true;
        }
        let rival = PlayerId(1);
        let destination = line[distance];
        let defender_kind = if distance == 1 { "warrior" } else { "archer" };
        let target = add(&mut sim, rival, defender_kind, destination);
        sim.game.diplomacy.relation_mut(OWNER, rival).at_war = true;
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        assert_eq!(
            sim.player_view().unwrap().plan_move_to(unit, destination),
            Some(line[1..=distance].to_vec())
        );
        let mut manual = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        if distance == 2 {
            manual
                .execute(OWNER, Command::MoveUnit { unit, to: line[1] })
                .unwrap();
        }
        manual
            .execute(
                OWNER,
                Command::Attack {
                    attacker: unit,
                    target: AttackTarget::Unit(target),
                    mode: AttackMode::Melee,
                },
            )
            .unwrap();
        sim.decision_session()
            .execute(OWNER, Command::MoveTo { unit, destination })
            .unwrap();
        assert!(sim.game.units.get(target).unwrap().hp < 100);
        assert_eq!(
            sim.game.units.get(unit).unwrap().standing_order,
            StandingOrder::None
        );
        assert_eq!(
            sim.snapshot_json().unwrap(),
            manual.snapshot_json().unwrap()
        );
    }
}

#[test]
fn move_to_keeps_its_start_visibility_permission_through_save_and_activation() {
    for visible_at_start in [true, false] {
        let (mut sim, line) = move_to_fixture();
        let unit = add(&mut sim, OWNER, "warrior", line[0]);
        let rival = PlayerId(1);
        let destination = line[1];
        let target = add(&mut sim, rival, "warrior", destination);
        sim.game.diplomacy.relation_mut(OWNER, rival).at_war = true;
        sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ZERO;
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        if !visible_at_start {
            sim.game
                .players
                .get_mut(OWNER)
                .unwrap()
                .visible
                .remove(&destination);
        }
        sim.execute(OWNER, Command::MoveTo { unit, destination })
            .unwrap();
        assert_eq!(
            sim.game.units.get(unit).unwrap().standing_order,
            StandingOrder::MoveTo {
                destination,
                allow_attack: visible_at_start
            },
        );
        let mut replay =
            Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap())
                .unwrap();
        activate(&mut sim);
        activate(&mut replay);
        assert_eq!(
            sim.snapshot_json().unwrap(),
            replay.snapshot_json().unwrap()
        );
        assert!(sim.player_view().unwrap().is_visible(destination));
        assert_eq!(
            sim.game.units.get(target).unwrap().hp < 100,
            visible_at_start
        );
        let mover = sim.game.units.get(unit).unwrap();
        assert_eq!(mover.standing_order, StandingOrder::None);
        if !visible_at_start {
            assert_eq!(mover.plot, line[0]);
            assert_eq!(mover.movement, MovementPoints::from_whole(2));
        }
    }
}

#[test]
fn move_to_stops_when_travel_reveals_a_hostile_destination() {
    let (mut sim, line) = move_to_fixture();
    let unit = add(&mut sim, OWNER, "horseman", line[0]);
    let rival = PlayerId(1);
    let destination = line[3];
    let target = add(&mut sim, rival, "archer", destination);
    sim.game.diplomacy.relation_mut(OWNER, rival).at_war = true;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!sim.player_view().unwrap().is_visible(destination));
    let before = sim.game.rng.gameplay.clone();
    sim.execute(OWNER, Command::MoveTo { unit, destination })
        .unwrap();
    assert!(sim.player_view().unwrap().is_visible(destination));
    assert_eq!(sim.game.units.get(target).unwrap().hp, 100);
    let mover = sim.game.units.get(unit).unwrap();
    assert_eq!(mover.plot, line[1]);
    assert_eq!(mover.standing_order, StandingOrder::None);
    assert_eq!(sim.game.rng.gameplay, before);
}

#[test]
fn move_to_does_not_fight_a_blocker_or_start_war() {
    for (at_war, attack_available, final_plot) in [
        (false, true, true),
        (true, false, true),
        (true, true, false),
    ] {
        let (mut sim, line) = move_to_fixture();
        let unit = add(&mut sim, OWNER, "warrior", line[0]);
        let rival = PlayerId(1);
        let target = add(&mut sim, rival, "warrior", line[1]);
        let destination = line[if final_plot { 1 } else { 2 }];
        sim.game.diplomacy.relation_mut(OWNER, rival).at_war = at_war;
        if !attack_available {
            let mover = sim.game.units.get_mut(unit).unwrap();
            mover.promotions.insert("elite_guard".into());
            mover.attacks_remaining = 0;
            sim.game
                .systems
                .tactics
                .units
                .entry(unit)
                .or_default()
                .moved_into_zone_of_control = true;
        }
        if !final_plot {
            // Make the blocking unit's plot the only possible route to the endpoint.
            for plot in sim.game.board.neighbors(line[0]) {
                if plot != line[1] {
                    sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
                }
            }
        }
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let before = sim.game.rng.gameplay.clone();
        sim.execute(OWNER, Command::MoveTo { unit, destination })
            .unwrap();
        let mover = sim.game.units.get(unit).unwrap();
        assert_eq!(mover.standing_order, StandingOrder::None);
        assert_eq!(mover.plot, line[0]);
        assert_eq!(mover.movement, MovementPoints::from_whole(2));
        assert_eq!(sim.game.units.get(target).unwrap().hp, 100);
        assert_eq!(sim.game.rng.gameplay, before);
        assert_eq!(query::at_war(&sim.game, OWNER, rival), at_war);
    }
}

#[test]
fn move_to_escort_plans_with_its_members_and_attacks_with_its_issuer() {
    for military_issued in [false, true] {
        let (mut sim, line) = move_to_fixture();
        let military = add(&mut sim, OWNER, "warrior", line[0]);
        let civilian = add(&mut sim, OWNER, "builder", line[0]);
        let rival = PlayerId(1);
        let destination = line[2];
        let target = add(&mut sim, rival, "archer", destination);
        sim.game.diplomacy.relation_mut(OWNER, rival).at_war = true;
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        sim.execute(
            OWNER,
            Command::System(SystemCommand::Tactics(
                c6_sim::tactics::Command::LinkEscort { military, civilian },
            )),
        )
        .unwrap();
        let unit = if military_issued { military } else { civilian };
        assert_eq!(
            sim.player_view().unwrap().plan_move_to(unit, destination),
            military_issued.then(|| line[1..=2].to_vec())
        );
        sim.execute(OWNER, Command::MoveTo { unit, destination })
            .unwrap();
        assert_eq!(
            sim.game.units.get(target).unwrap().hp < 100,
            military_issued
        );
        for member in [military, civilian] {
            let member = sim.game.units.get(member).unwrap();
            assert_eq!(member.plot, line[1]);
            assert_eq!(member.standing_order, StandingOrder::None);
            if !military_issued {
                assert_eq!(member.movement, MovementPoints::ONE);
            }
        }
    }
}

#[test]
fn attack_enabled_move_to_uses_the_plot_order_for_an_exposed_great_person() {
    use c6_sim::culture::{Person, PersonLocation};

    for other_kind in ["medic", "builder"] {
        let (mut sim, line) = move_to_fixture();
        let rival = PlayerId(1);
        let [origin, destination, ..] = line;
        let unit = add(&mut sim, OWNER, "warrior", origin);
        sim.game.systems.culture.people.push(Person {
            definition: "timur".into(),
            owner: rival,
            location: PersonLocation::OnMap {
                plot: destination,
                movement: MovementPoints::ONE,
                embarked: false,
            },
            charges: 1,
            activations: 0,
            charge_grants: Default::default(),
        });
        let other = add(&mut sim, rival, other_kind, destination);
        sim.game.diplomacy.relation_mut(OWNER, rival).at_war = true;
        visibility::refresh_visibility(&sim.rules, &mut sim.game);

        sim.execute(OWNER, Command::MoveTo { unit, destination })
            .unwrap();

        assert_eq!(sim.game.units.get(unit).unwrap().plot, origin);
        assert_eq!(sim.game.units.get(other).unwrap().plot, destination);
        assert!(
            !sim.game.systems.culture.people[0]
                .on_map()
                .is_some_and(|(plot, _)| plot == destination)
        );
    }
}

#[test]
fn move_to_prioritizes_the_defensive_site_over_its_unit() {
    for center in [true, false] {
        let (mut sim, _, city, district, _) = fortified_sites::fixture();
        let (plot, target) = if center {
            (
                sim.game.cities.get(city).unwrap().plot,
                AttackTarget::City(city),
            )
        } else {
            (
                sim.game.districts.get(district).unwrap().plot,
                AttackTarget::District(district),
            )
        };
        let origin = sim
            .game
            .board
            .neighbors(plot)
            .into_iter()
            .find(|&plot| sim.game.board.get(plot).unwrap().owner.is_none())
            .unwrap();
        let unit = add(&mut sim, OWNER, "warrior", origin);
        let guard = add(&mut sim, PlayerId(1), "warrior", plot);
        fortified_sites::activate(&mut sim, OWNER);
        let mut manual = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        manual
            .execute(
                OWNER,
                fortified_sites::attack(unit, target, AttackMode::Melee),
            )
            .unwrap();
        sim.execute(
            OWNER,
            Command::MoveTo {
                unit,
                destination: plot,
            },
        )
        .unwrap();
        assert_eq!(sim.game.units.get(guard).unwrap().hp, 100);
        assert_eq!(
            sim.snapshot_json().unwrap(),
            manual.snapshot_json().unwrap()
        );
    }
}

#[test]
fn move_to_uses_raw_defender_strength_and_breaks_ties_by_plot_entry() {
    let (mut sim, line) = move_to_fixture();
    let attacker = add(&mut sim, OWNER, "warrior", line[0]);
    let rival = PlayerId(1);
    let destination = line[1];
    let weaker = add(&mut sim, rival, "warrior", destination);
    let second_strong = add(&mut sim, rival, "swordsman", line[2]);
    let first_strong = add(&mut sim, rival, "swordsman", destination);
    c6_sim::tactics::move_escort(
        &sim.rules,
        &mut sim.game,
        second_strong,
        destination,
        MovementPoints::ONE,
    );
    // Wounds change combat resolution but not defender selection.
    sim.game.units.get_mut(first_strong).unwrap().hp = 40;
    sim.game.diplomacy.relation_mut(OWNER, rival).at_war = true;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        OWNER,
        Command::MoveTo {
            unit: attacker,
            destination,
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(weaker).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(second_strong).unwrap().hp, 100);
    assert!(
        sim.game
            .units
            .get(first_strong)
            .is_none_or(|unit| unit.hp < 40)
    );
}

#[test]
fn move_to_follows_the_policy_destination_across_activations_and_snapshot_replay() {
    let (mut sim, line) = move_to_fixture();
    let unit = add(&mut sim, OWNER, "warrior", line[0]);
    let destination = line[6];
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    assert!(
        view.allows(&Command::MoveTo {
            unit,
            destination: line[2]
        })
        .unwrap()
    );
    assert_eq!(
        view.plan_move_to(unit, destination),
        Some(line[1..].to_vec())
    );
    let rng = sim.game.rng.clone();
    let report = sim
        .execute(OWNER, Command::MoveTo { unit, destination })
        .unwrap();
    assert_eq!(sim.game.rng, rng);
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| e.contains("moved to"))
            .count(),
        2
    );
    let route = StandingOrder::MoveTo {
        destination,
        allow_attack: false,
    };
    let warrior = sim.game.units.get(unit).unwrap();
    assert_eq!(warrior.plot, line[2]);
    assert_eq!(warrior.standing_order, route);
    assert!(!warrior.needs_orders());
    assert_foreign_unit_disclosure(&sim, unit);
    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for next in [line[4], destination] {
        activate(&mut sim);
        activate(&mut replay);
        assert_eq!(
            sim.snapshot_json().unwrap(),
            replay.snapshot_json().unwrap()
        );
        assert_eq!(sim.game.units.get(unit).unwrap().plot, next);
    }
    assert!(sim.game.units.get(unit).unwrap().needs_orders());
}

#[test]
fn move_to_keeps_sorted_suggestions_and_route_ties_on_a_narrow_wrapped_map() {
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
    let tile = c6_sim::model::Plot {
        terrain: Terrain::Grassland,
        ..Default::default()
    };
    game.board = c6_sim::hex::Board::new(2, 4, true, tile.clone());
    game.units = Default::default();
    game.systems.geography = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible = game.board.ids().collect();
        player.known_plots = game.board.ids().map(|plot| (plot, tile.clone())).collect();
        player.known_cliff_edges.clear();
    }
    let mut sim = Simulator { rules, game };
    let unit = add(&mut sim, OWNER, "warrior", PlotId(0));
    let view = sim.player_view().unwrap();
    assert_eq!(view.move_to_suggestions(unit), [1, 2, 3, 4, 5].map(PlotId));
    assert_eq!(
        view.plan_move_to(unit, PlotId(4)),
        Some(vec![PlotId(3), PlotId(4)])
    );

    let player = sim.game.players.get_mut(OWNER).unwrap();
    player.visible.remove(&PlotId(1));
    player.known_plots.remove(&PlotId(3));
    let view = sim.player_view().unwrap();
    assert_eq!(view.move_to_suggestions(unit), [2, 4, 5].map(PlotId));
}

fn equal_move_to_routes(watch_destination: bool) -> (Simulator, UnitId, [PlotId; 4]) {
    use c6_sim::hex::Hex;

    let (mut sim, _) = move_to_fixture();
    let board = &mut sim.game.board;
    let (origin, stem, northwest, west, destination) = board
        .ids()
        .filter_map(|origin| {
            let Hex { q, r } = board.hex(origin)?;
            let stem = board.id_at(Hex { q, r: r - 1 })?;
            let northwest = board.id_at(Hex { q, r: r - 2 })?;
            let west = board.id_at(Hex { q: q - 1, r: r - 1 })?;
            let destination = board.id_at(Hex { q: q - 1, r: r - 2 })?;
            [origin, stem, northwest, west, destination]
                .into_iter()
                .flat_map(|plot| std::iter::once(plot).chain(board.neighbors(plot)))
                .all(|plot| board.get(plot).is_some_and(|tile| tile.owner.is_none()))
                .then_some((origin, stem, northwest, west, destination))
        })
        .next()
        .unwrap();
    let corridor = [origin, stem, northwest, west, destination];
    for plot in corridor {
        for neighbor in board.neighbors(plot) {
            if !corridor.contains(&neighbor) {
                board.get_mut(neighbor).unwrap().terrain = Terrain::Mountain;
            }
        }
    }
    let viewer = sim.game.players.get_mut(OWNER).unwrap();
    for plot in corridor {
        viewer
            .known_plots
            .insert(plot, board.get(plot).unwrap().clone());
    }
    let unit = add(&mut sim, OWNER, "warrior", origin);
    if watch_destination {
        add(&mut sim, OWNER, "builder", destination);
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, unit, [stem, northwest, west, destination])
}

#[test]
fn move_to_retains_an_equal_cost_route_until_the_destination_is_revealed() {
    for watch_destination in [true, false] {
        let (mut sim, unit, [stem, northwest, west, destination]) =
            equal_move_to_routes(watch_destination);
        let view = sim.player_view().unwrap();
        assert_eq!(view.is_visible(destination), watch_destination);
        assert_eq!(
            view.plan_move_to(unit, destination),
            Some(vec![stem, northwest, destination]),
        );

        let mut replanned = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        replanned
            .execute(OWNER, Command::MoveUnit { unit, to: stem })
            .unwrap();
        let view = replanned.player_view().unwrap();
        assert!(view.is_visible(destination));
        assert_eq!(
            view.plan_move_to(unit, destination),
            Some(vec![west, destination]),
        );

        let report = sim
            .execute(OWNER, Command::MoveTo { unit, destination })
            .unwrap();
        let moves: Vec<_> = report
            .events
            .iter()
            .filter(|event| event.contains("moved to"))
            .cloned()
            .collect();
        let branch = if watch_destination { northwest } else { west };
        assert_eq!(
            moves,
            [stem, branch].map(|plot| format!("Unit {} moved to {}", unit.0, plot.0))
        );
        assert_eq!(
            sim.game.units.get(unit).unwrap().standing_order,
            StandingOrder::MoveTo {
                destination,
                allow_attack: watch_destination
            }
        );

        let mut replay =
            Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap())
                .unwrap();
        activate(&mut sim);
        activate(&mut replay);
        assert_eq!(sim.game.units.get(unit).unwrap().plot, destination);
        assert_eq!(
            sim.snapshot_json().unwrap(),
            replay.snapshot_json().unwrap()
        );
    }
}

#[test]
fn move_to_renews_movement_without_reading_a_hidden_terrain_modifier() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};

    let (mut sim, unit, [stem, _, west, destination]) = equal_move_to_routes(false);
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ONE;
    let plan = |sim: &Simulator| sim.player_view().unwrap().plan_move_to(unit, destination);
    assert_eq!(plan(&sim), Some(vec![stem, west, destination]));

    let player = sim.game.players.get_mut(OWNER).unwrap();
    player.visible.remove(&west);
    assert_eq!(player.known_plots[&west].terrain, Terrain::Grassland);
    player.modifiers.push(Modifier {
        target: Target::Unit,
        condition: Condition::Terrain(Terrain::Plains),
        effect: Effect::Movement(-1),
    });
    assert_eq!(plan(&sim), Some(vec![stem, west, destination]));

    // Keep the remembered tile unchanged so only the modifier's context changes.
    sim.game.board.get_mut(west).unwrap().terrain = Terrain::Plains;
    assert_eq!(plan(&sim), Some(vec![stem, west, destination]));
}

#[test]
fn move_to_can_queue_at_zero_movement_and_wake_or_move_can_override_it() {
    let (mut sim, line) = move_to_fixture();
    let unit = add(&mut sim, OWNER, "warrior", line[0]);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let command = Command::MoveTo {
        unit,
        destination: line[2],
    };
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ZERO;
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command)
    );
    sim.execute(OWNER, command.clone()).unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[0]);
    sim.execute(OWNER, Command::WakeUnit { unit }).unwrap();
    activate(&mut sim);
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[0]);
    sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::ONE;
    sim.execute(OWNER, command).unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[1]);
    assert!(!sim.game.units.get(unit).unwrap().needs_orders());
    sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::ONE;
    sim.execute(OWNER, Command::MoveUnit { unit, to: line[0] })
        .unwrap();
    assert!(sim.game.units.get(unit).unwrap().needs_orders());
    activate(&mut sim);
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[0]);
    let before = sim.snapshot_json().unwrap();
    for destination in [line[0], PlotId(u32::MAX)] {
        assert!(
            sim.execute(OWNER, Command::MoveTo { unit, destination })
                .is_err()
        );
    }
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn move_to_uses_weighted_terrain_and_stops_when_a_remembered_route_is_disconnected() {
    let (mut sim, line) = move_to_fixture();
    let unit = add(&mut sim, OWNER, "warrior", line[0]);
    let tile = sim.game.board.get_mut(line[1]).unwrap();
    tile.hills = true;
    tile.feature = Some(c6_sim::model::Feature::Woods);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let stock = sim
        .player_view()
        .unwrap()
        .plan_move_to(unit, line[2])
        .unwrap();
    assert_eq!(stock, [line[1], line[2]]);
    let mut authored = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    Arc::make_mut(&mut authored.rules).id = "authored-move-to-cost".into();
    authored.game.ruleset_id = authored.rules.id.clone();
    let route = authored
        .player_view()
        .unwrap()
        .plan_move_to(unit, line[2])
        .unwrap();
    assert_eq!(route.len(), 3);
    assert!(!route.contains(&line[1]));

    let destination = line[6];
    for neighbor in sim.game.board.neighbors(destination) {
        let tile = sim.game.board.get_mut(neighbor).unwrap();
        tile.terrain = Terrain::Mountain;
        tile.hills = false;
        tile.feature = None;
        let tile = tile.clone();
        sim.game
            .players
            .get_mut(OWNER)
            .unwrap()
            .known_plots
            .insert(neighbor, tile);
    }
    let report = sim
        .execute(OWNER, Command::MoveTo { unit, destination })
        .unwrap();
    let warrior = sim.game.units.get(unit).unwrap();
    assert_eq!(warrior.plot, line[0]);
    assert_eq!(warrior.movement, c6_sim::MovementPoints::from_whole(2));
    assert!(warrior.needs_orders());
    assert!(
        report
            .events
            .iter()
            .any(|event| event.contains("needs new orders"))
    );
}

#[test]
fn move_to_commits_the_same_hidden_stop_and_escort_budgets_as_an_ordinary_step() {
    let (mut clear, line) = move_to_fixture();
    let unit = add(&mut clear, OWNER, "warrior", line[0]);
    let civilian = add(&mut clear, OWNER, "builder", line[0]);
    clear
        .execute(
            OWNER,
            Command::System(c6_sim::systems::SystemCommand::Tactics(
                c6_sim::tactics::Command::LinkEscort {
                    military: unit,
                    civilian,
                },
            )),
        )
        .unwrap();
    let destination = line[1];
    clear.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = true;
    clear
        .game
        .players
        .get_mut(OWNER)
        .unwrap()
        .visible
        .remove(&destination);
    let mut blocked = Simulator {
        rules: clear.rules.clone(),
        game: clear.game.clone(),
    };
    add(&mut blocked, PlayerId(1), "warrior", destination);
    let clear_view = clear.player_view().unwrap();
    let blocked_view = blocked.player_view().unwrap();
    assert_eq!(
        clear_view.entity_knowledge(),
        blocked_view.entity_knowledge()
    );
    assert!(clear_view.known_plots().eq(blocked_view.known_plots()));
    assert!(!blocked_view.is_visible(destination));
    assert_eq!(
        clear_view.move_unit_destinations(unit),
        blocked_view.move_unit_destinations(unit)
    );
    assert_eq!(
        clear_view.move_to_suggestions(unit),
        blocked_view.move_to_suggestions(unit)
    );
    assert_eq!(
        clear_view.plan_move_to(unit, destination),
        blocked_view.plan_move_to(unit, destination)
    );
    let command = Command::MoveTo { unit, destination };
    assert!(clear_view.allows(&command).unwrap());
    assert!(blocked_view.allows(&command).unwrap());
    let rng = blocked.game.rng.clone();
    clear.execute(OWNER, command.clone()).unwrap();
    blocked.execute(OWNER, command).unwrap();
    for id in [unit, civilian] {
        assert_eq!(clear.game.units.get(id).unwrap().plot, destination);
        let member = blocked.game.units.get(id).unwrap();
        assert_eq!(member.plot, line[0]);
        assert_eq!(member.movement, c6_sim::MovementPoints::from_whole(2));
        assert!(member.needs_orders());
        assert_eq!(member.activity, UnitActivity::Idle);
    }
    assert_eq!(blocked.game.rng, rng);
}

#[test]
fn move_to_continues_after_capturing_a_civilian() {
    let (mut sim, line) = move_to_fixture_with_majors(3);
    let unit = add(&mut sim, OWNER, "warrior", line[0]);
    let previous_owner = PlayerId(1);
    let civilian = add(&mut sim, previous_owner, "builder", line[1]);
    sim.game
        .systems
        .tactics
        .civilian_origins
        .insert(civilian, PlayerId(2));
    sim.game
        .diplomacy
        .relation_mut(OWNER, previous_owner)
        .at_war = true;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let destination = line[3];
    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for sim in [&mut sim, &mut replay] {
        sim.execute(OWNER, Command::MoveTo { unit, destination })
            .unwrap();
        let warrior = sim.game.units.get(unit).unwrap();
        assert_eq!(warrior.plot, line[2]);
        assert!(warrior.movement.is_empty());
        assert_eq!(
            warrior.standing_order,
            StandingOrder::MoveTo {
                destination,
                allow_attack: false
            }
        );
        assert!(!sim.game.units.contains(civilian));
        let (replacement, builder) = sim
            .game
            .units
            .iter()
            .find(|(_, unit)| unit.owner == OWNER && unit.kind == "builder" && unit.plot == line[1])
            .unwrap();
        assert!(builder.movement.is_empty());
        assert_eq!(
            sim.game.systems.tactics.civilian_origins[&replacement],
            previous_owner
        );
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

#[test]
fn move_to_follows_naval_routes_and_preserves_embarkation_transitions() {
    let (mut naval, line) = move_to_fixture();
    for plot in line[..5].iter().copied() {
        let tile = naval.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Coast;
        naval
            .game
            .players
            .get_mut(OWNER)
            .unwrap()
            .known_plots
            .insert(plot, tile.clone());
    }
    let galley = add(&mut naval, OWNER, "galley", line[0]);
    c6_sim::visibility::refresh_visibility(&naval.rules, &mut naval.game);
    let destination = line[4];
    naval
        .execute(
            OWNER,
            Command::MoveTo {
                unit: galley,
                destination,
            },
        )
        .unwrap();
    assert_eq!(naval.game.units.get(galley).unwrap().plot, line[3]);
    activate(&mut naval);
    let ship = naval.game.units.get(galley).unwrap();
    assert_eq!(ship.plot, destination);
    assert!(!ship.embarked);
    assert!(ship.needs_orders());

    let (mut land, line) = move_to_fixture();
    let warrior = add(&mut land, OWNER, "warrior", line[0]);
    for coast in [line[1], line[2]] {
        land.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    }
    land.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    c6_sim::visibility::refresh_visibility(&land.rules, &mut land.game);
    land.execute(
        OWNER,
        Command::MoveTo {
            unit: warrior,
            destination: line[2],
        },
    )
    .unwrap();
    let unit = land.game.units.get(warrior).unwrap();
    assert_eq!(unit.plot, line[1]);
    assert!(unit.embarked);
    assert!(unit.movement.is_empty());
    activate(&mut land);
    let unit = land.game.units.get(warrior).unwrap();
    assert_eq!(unit.plot, line[2]);
    assert!(unit.embarked);
    land.execute(
        OWNER,
        Command::MoveTo {
            unit: warrior,
            destination: line[3],
        },
    )
    .unwrap();
    let unit = land.game.units.get(warrior).unwrap();
    assert_eq!(unit.plot, line[2]);
    assert_eq!(unit.movement, c6_sim::MovementPoints::ONE);
    assert_eq!(
        unit.standing_order,
        StandingOrder::MoveTo {
            destination: line[3],
            allow_attack: true
        }
    );
    activate(&mut land);
    let unit = land.game.units.get(warrior).unwrap();
    assert_eq!(unit.plot, line[3]);
    assert!(!unit.embarked);
}

#[test]
fn move_to_takes_a_known_tunnel_and_settles_the_ordinary_step_cost() {
    let (mut sim, line) = move_to_fixture();
    let unit = add(&mut sim, OWNER, "warrior", line[0]);
    for (i, plot) in line.iter().copied().enumerate().take(5).skip(1) {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Mountain;
        if i == 1 || i == 4 {
            tile.improvement = Some(c6_sim::model::Improvement {
                kind: "mountain_tunnel".into(),
                pillaged: false,
            });
        }
        sim.game
            .players
            .get_mut(OWNER)
            .unwrap()
            .known_plots
            .insert(plot, tile.clone());
    }
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let destination = line[5];
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(unit, destination),
        Some(vec![destination])
    );
    sim.execute(OWNER, Command::MoveTo { unit, destination })
        .unwrap();
    let warrior = sim.game.units.get(unit).unwrap();
    assert_eq!(warrior.plot, destination);
    assert!(warrior.movement.is_empty());
    assert!(warrior.needs_orders());
}

fn exploration_corridor(corridor: Terrain, wall: Terrain) -> (Simulator, [PlotId; 7]) {
    let (mut sim, line) = move_to_fixture();
    for (i, plot) in sim.game.board.plots.iter_mut().enumerate() {
        let id = PlotId(i as u32);
        if line.contains(&id) {
            plot.terrain = corridor;
        } else if plot.city.is_none() {
            plot.terrain = wall;
        }
    }
    let player = sim.game.players.get_mut(OWNER).unwrap();
    player.known_plots = sim
        .game
        .board
        .plots
        .iter()
        .enumerate()
        .map(|(i, tile)| (PlotId(i as u32), tile.clone()))
        .filter(|(id, _)| *id != line[6])
        .collect();
    player.discovered = player.known_plots.keys().copied().collect();
    (sim, line)
}

#[test]
fn automate_exploration_persists_for_land_and_naval_units_until_the_map_is_charted() {
    for (kind, terrain, wall, steps) in [
        ("warrior", Terrain::Grassland, Terrain::Mountain, 2),
        ("galley", Terrain::Coast, Terrain::Grassland, 3),
    ] {
        let (mut sim, line) = exploration_corridor(terrain, wall);
        let unit = add(&mut sim, OWNER, kind, line[0]);
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        assert!(
            !sim.game
                .players
                .get(OWNER)
                .unwrap()
                .known_plots
                .contains_key(&line[6])
        );

        let command = Command::AutomateExploration { unit };
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&command)
        );
        let rng = sim.game.rng.clone();
        let report = sim.execute(OWNER, command).unwrap();
        assert_eq!(sim.game.rng, rng);
        assert!(report.movement.is_none());
        let explorer = sim.game.units.get(unit).unwrap();
        assert_eq!(explorer.plot, line[steps]);
        assert_eq!(explorer.standing_order, StandingOrder::AutomateExploration);
        assert!(!explorer.needs_orders());
        assert_foreign_unit_disclosure(&sim, unit);

        let mut replay =
            Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap())
                .unwrap();
        activate(&mut sim);
        activate(&mut replay);
        assert_eq!(
            sim.snapshot_json().unwrap(),
            replay.snapshot_json().unwrap()
        );
        assert_eq!(sim.game.units.get(unit).unwrap().plot, line[4]);
        assert!(sim.game.units.get(unit).unwrap().needs_orders());
        assert!(
            sim.game
                .players
                .get(OWNER)
                .unwrap()
                .known_plots
                .contains_key(&line[6])
        );
    }
}

#[test]
fn automate_exploration_queues_and_can_be_replaced_or_woken() {
    let (mut sim, line) = exploration_corridor(Terrain::Grassland, Terrain::Mountain);
    let unit = add(&mut sim, OWNER, "warrior", line[0]);
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ZERO;
    sim.execute(OWNER, Command::AutomateExploration { unit })
        .unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[0]);
    assert_eq!(
        sim.game.units.get(unit).unwrap().standing_order,
        StandingOrder::AutomateExploration
    );
    sim.execute(OWNER, Command::WakeUnit { unit }).unwrap();
    activate(&mut sim);
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[0]);

    sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::ONE;
    sim.execute(OWNER, Command::AutomateExploration { unit })
        .unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[1]);
    sim.execute(
        OWNER,
        Command::MoveTo {
            unit,
            destination: line[0],
        },
    )
    .unwrap();
    activate(&mut sim);
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[0]);
    assert!(sim.game.units.get(unit).unwrap().needs_orders());
}

#[test]
fn automate_exploration_stops_after_dedicated_sight_reveals_a_concealed_naval_unit() {
    let (mut sim, line) = exploration_corridor(Terrain::Coast, Terrain::Grassland);
    let unit = add(&mut sim, OWNER, "galley", line[0]);
    let enemy = add(&mut sim, PlayerId(1), "privateer", line[3]);
    sim.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = true;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!c6_sim::visibility::unit_visible(
        &sim.rules, &sim.game, OWNER, enemy
    ));
    let report = sim
        .execute(OWNER, Command::AutomateExploration { unit })
        .unwrap();
    let explorer = sim.game.units.get(unit).unwrap();
    assert_eq!(explorer.plot, line[2]);
    assert_eq!(explorer.movement, MovementPoints::ONE);
    assert!(
        sim.validate(OWNER, &Command::MoveUnit { unit, to: line[1] })
            .is_err()
    );
    assert!(explorer.needs_orders());
    assert_eq!(explorer.attacks_remaining, 1);
    assert_eq!(sim.game.units.get(enemy).unwrap().hp, 100);
    assert!(
        report
            .events
            .iter()
            .any(|event| event.contains("a hostile unit is in sight"))
    );
}

#[test]
fn automate_exploration_ignores_shared_sight_for_the_local_danger_stop() {
    let (mut sim, line) = exploration_corridor(Terrain::Grassland, Terrain::Mountain);
    let unit = add(&mut sim, OWNER, "warrior", line[0]);
    let city = center(&sim);
    let enemy_plot = sim
        .game
        .board
        .neighbors(city)
        .into_iter()
        .find(|&plot| {
            !line.contains(&plot)
                && line[..=2]
                    .iter()
                    .all(|&p| sim.game.board.distance(p, plot).unwrap() > 2)
                && sim.game.board.get(plot).unwrap().city.is_none()
        })
        .unwrap();
    sim.game.board.get_mut(enemy_plot).unwrap().terrain = Terrain::Grassland;
    let enemy = add(&mut sim, PlayerId(1), "warrior", enemy_plot);
    sim.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = true;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(c6_sim::visibility::unit_visible(
        &sim.rules, &sim.game, OWNER, enemy
    ));
    assert!(!c6_sim::visibility::unit_spots(
        &sim.rules, &sim.game, unit, enemy
    ));

    sim.execute(OWNER, Command::AutomateExploration { unit })
        .unwrap();
    let explorer = sim.game.units.get(unit).unwrap();
    assert_eq!(explorer.plot, line[2]);
    assert_eq!(explorer.standing_order, StandingOrder::AutomateExploration);
}

#[test]
fn automate_exploration_commits_a_hidden_stop_before_civilian_capture() {
    let (mut clear, line) = exploration_corridor(Terrain::Grassland, Terrain::Mountain);
    let unit = add(&mut clear, OWNER, "warrior", line[0]);
    for (index, plot) in line[1..5].iter().copied().enumerate() {
        let tile = clear.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Mountain;
        if index == 0 || index == 3 {
            tile.improvement = Some(c6_sim::model::Improvement {
                kind: "mountain_tunnel".into(),
                pillaged: false,
            });
        }
        clear
            .game
            .players
            .get_mut(OWNER)
            .unwrap()
            .known_plots
            .insert(plot, tile.clone());
    }
    clear.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = true;
    c6_sim::visibility::refresh_visibility(&clear.rules, &mut clear.game);
    let mut blocked = Simulator {
        rules: clear.rules.clone(),
        game: clear.game.clone(),
    };
    let civilian = add(&mut blocked, PlayerId(1), "builder", line[5]);
    let clear_view = clear.player_view().unwrap();
    let blocked_view = blocked.player_view().unwrap();
    assert_eq!(
        clear_view.entity_knowledge(),
        blocked_view.entity_knowledge()
    );
    assert!(clear_view.known_plots().eq(blocked_view.known_plots()));
    assert!(!blocked_view.is_visible(line[5]));
    assert!(
        clear_view
            .unit_order_options(unit)
            .eq(blocked_view.unit_order_options(unit))
    );
    let rng = blocked.game.rng.clone();
    let command = Command::AutomateExploration { unit };
    assert!(clear_view.allows(&command).unwrap());
    assert!(blocked_view.allows(&command).unwrap());
    clear.execute(OWNER, command.clone()).unwrap();
    let report = blocked.execute(OWNER, command).unwrap();
    assert_eq!(clear.game.units.get(unit).unwrap().plot, line[5]);
    let explorer = blocked.game.units.get(unit).unwrap();
    assert_eq!(explorer.plot, line[0]);
    assert_eq!(explorer.movement, c6_sim::MovementPoints::from_whole(2));
    assert!(explorer.needs_orders());
    assert_eq!(blocked.game.units.get(civilian).unwrap().owner, PlayerId(1));
    assert_eq!(blocked.game.rng, rng);
    assert!(
        report
            .events
            .iter()
            .any(|event| event == &format!("Unit {} movement stopped at {}", unit.0, line[5].0))
    );
}

#[test]
fn automate_exploration_stops_with_no_reachable_frontier_and_rejects_unsupported_units() {
    let (mut sim, line) = exploration_corridor(Terrain::Grassland, Terrain::Mountain);
    let unit = add(&mut sim, OWNER, "warrior", line[0]);
    let spy = add(&mut sim, OWNER, "spy", line[0]);
    let foreign = add(&mut sim, PlayerId(1), "warrior", line[6]);
    let wall = sim.game.board.get_mut(line[3]).unwrap();
    wall.terrain = Terrain::Mountain;
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .known_plots
        .insert(line[3], wall.clone());
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let before = sim.snapshot_json().unwrap();
    for id in [spy, foreign] {
        let command = Command::AutomateExploration { unit: id };
        assert!(
            !sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&command)
        );
        assert!(sim.execute(OWNER, command).is_err());
    }
    assert_eq!(sim.snapshot_json().unwrap(), before);

    let report = sim
        .execute(OWNER, Command::AutomateExploration { unit })
        .unwrap();
    let explorer = sim.game.units.get(unit).unwrap();
    assert_eq!(explorer.plot, line[0]);
    assert_eq!(explorer.movement, c6_sim::MovementPoints::from_whole(2));
    assert!(explorer.needs_orders());
    assert!(
        report
            .events
            .iter()
            .any(|event| event.contains("no reachable frontier"))
    );
}

#[test]
fn move_to_is_advertised_and_executes_with_a_stock_city_disposition_pending() {
    use c6_sim::{
        engine::{Error, Obligation},
        systems::{CaptureDisposition, PendingCapture},
    };

    let (mut sim, line) = move_to_fixture();
    let unit = add(&mut sim, OWNER, "warrior", line[0]);
    let city = sim.game.players.get(OWNER).unwrap().cities[0];
    sim.game.systems.pending_captures.insert(
        city,
        PendingCapture {
            captor: OWNER,
            previous_owner: PlayerId(1),
        },
    );
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let order = Command::MoveTo {
        unit,
        destination: line[2],
    };
    let keep = Command::System(SystemCommand::ResolveCapturedCity {
        city,
        disposition: CaptureDisposition::Keep,
    });
    let view = sim.player_view().unwrap();
    assert_eq!(view.obligations(), &[Obligation::CapturedCity(city)]);
    assert!(view.allows(&order).unwrap());
    assert!(!view.allows(&Command::EndTurn).unwrap());
    let actions = view.action_space().unwrap();
    assert!(actions.contains(&order));
    assert!(actions.contains(&keep));
    assert!(!actions.contains(&Command::EndTurn));
    assert_eq!(
        actions.sample(&mut c6_sim::rng::Rng::new(0)),
        Some(keep.clone())
    );
    assert!(sim.validate(OWNER, &order).is_ok());

    sim.execute(OWNER, order).unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[2]);
    let before = sim.snapshot_json().unwrap();
    let blocked = Error::Invalid("resolve captured city disposition before End Turn".into());
    assert_eq!(sim.validate(OWNER, &Command::EndTurn), Err(blocked.clone()));
    assert_eq!(sim.execute(OWNER, Command::EndTurn).unwrap_err(), blocked);
    assert_eq!(sim.snapshot_json().unwrap(), before);

    sim.execute(OWNER, keep).unwrap();
    assert!(sim.player_view().unwrap().obligations().is_empty());
    sim.execute(OWNER, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, PlayerId(1));
}

#[test]
fn automate_exploration_waits_for_authored_but_not_stock_city_dispositions() {
    use c6_sim::{
        engine::Obligation,
        systems::{CaptureDisposition, PendingCapture},
    };

    for stock in [false, true] {
        let (mut sim, line) = exploration_corridor(Terrain::Grassland, Terrain::Mountain);
        if !stock {
            Arc::make_mut(&mut sim.rules).id = "authored_capture_gate".into();
        }
        let unit = add(&mut sim, OWNER, "warrior", line[0]);
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ZERO;
        sim.execute(OWNER, Command::AutomateExploration { unit })
            .unwrap();

        let city = sim.game.players.get(OWNER).unwrap().cities[0];
        sim.game.systems.pending_captures.insert(
            city,
            PendingCapture {
                captor: OWNER,
                previous_owner: PlayerId(1),
            },
        );
        sim.game.active_player = PlayerId(1);
        activate(&mut sim);
        assert!(
            sim.player_view()
                .unwrap()
                .obligations()
                .contains(&Obligation::CapturedCity(city))
        );
        let explorer = sim.game.units.get(unit).unwrap();
        assert_eq!(explorer.plot, if stock { line[2] } else { line[0] });
        assert_eq!(explorer.standing_order, StandingOrder::AutomateExploration);
        let wait = Command::SkipUnit { unit };
        let view = sim.player_view().unwrap();
        assert_eq!(view.allows(&wait).unwrap(), stock);
        assert_eq!(view.action_space().unwrap().contains(&wait), stock);
        assert_eq!(sim.validate(OWNER, &wait).is_ok(), stock);

        sim.execute(
            OWNER,
            Command::System(SystemCommand::ResolveCapturedCity {
                city,
                disposition: CaptureDisposition::Keep,
            }),
        )
        .unwrap();
        assert_eq!(sim.game.units.get(unit).unwrap().plot, line[2]);
    }
}

#[test]
fn automate_exploration_leaves_visible_and_newly_spotted_tribal_villages_for_manual_entry() {
    for (village_index, stopped_index) in [(1, 0), (3, 1)] {
        let (mut sim, line) = exploration_corridor(Terrain::Grassland, Terrain::Mountain);
        let village = line[village_index];
        sim.game.board.get_mut(village).unwrap().resource = None;
        c6_sim::npc::place_village(&mut sim.game, village).unwrap();
        let unit = add(&mut sim, OWNER, "warrior", line[0]);
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        assert_eq!(
            sim.player_view().unwrap().visible_tribal_village(village),
            village_index == 1
        );
        let rng = sim.game.rng.clone();
        let report = sim
            .execute(OWNER, Command::AutomateExploration { unit })
            .unwrap();
        assert!(
            report
                .events
                .iter()
                .any(|event| event.contains("a Tribal Village"))
        );
        assert_eq!(sim.game.rng, rng);
        let explorer = sim.game.units.get(unit).unwrap();
        assert_eq!(explorer.plot, line[stopped_index]);
        assert_eq!(
            explorer.movement,
            c6_sim::MovementPoints::from_whole(2 - stopped_index as i32)
        );
        assert!(explorer.needs_orders());
        assert!(sim.player_view().unwrap().visible_tribal_village(village));

        if village_index == 1 {
            let report = sim
                .execute(OWNER, Command::MoveUnit { unit, to: village })
                .unwrap();
            assert!(
                report
                    .events
                    .iter()
                    .any(|event| event.contains("Tribal village reward"))
            );
            assert!(!sim.game.systems.npc.villages.contains(&village));
        }
    }
}

#[test]
fn automate_exploration_discloses_a_blind_tribal_village_attempt_without_claiming_it() {
    let (mut sim, line) = exploration_corridor(Terrain::Grassland, Terrain::Mountain);
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("warrior")
        .unwrap()
        .sight = 0;
    let unit = add(&mut sim, OWNER, "warrior", line[0]);
    let village = line[1];
    let player = sim.game.players.get_mut(OWNER).unwrap();
    player.known_plots.remove(&village);
    player.discovered.remove(&village);
    sim.game.board.get_mut(village).unwrap().resource = None;
    c6_sim::npc::place_village(&mut sim.game, village).unwrap();
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(
        !sim.game
            .players
            .get(OWNER)
            .unwrap()
            .known_plots
            .contains_key(&village)
    );

    let rng = sim.game.rng.clone();
    let report = sim
        .execute(OWNER, Command::AutomateExploration { unit })
        .unwrap();
    let explorer = sim.game.units.get(unit).unwrap();
    assert_eq!(explorer.plot, line[0]);
    assert_eq!(explorer.movement, MovementPoints::from_whole(2));
    assert!(explorer.needs_orders());
    assert_eq!(sim.game.rng, rng);
    assert!(
        sim.game
            .players
            .get(OWNER)
            .unwrap()
            .known_plots
            .contains_key(&village)
    );
    assert!(report.events.iter().any(|event| event.contains(&format!(
        "discovered a Tribal Village at plot {}",
        village.0
    ))));
    assert!(sim.game.systems.npc.villages.contains(&village));

    activate(&mut sim);
    sim.execute(OWNER, Command::MoveUnit { unit, to: village })
        .unwrap();
    assert!(!sim.game.systems.npc.villages.contains(&village));
}

#[test]
fn move_to_stops_on_zone_of_control_before_the_next_queued_edge() {
    let (mut full, line) = move_to_fixture();
    let unit = add(&mut full, OWNER, "warrior", line[0]);
    let danger = full
        .game
        .board
        .neighbors(line[1])
        .into_iter()
        .find(|&plot| !line.contains(&plot) && full.game.board.get(plot).unwrap().city.is_none())
        .unwrap();
    add(&mut full, PlayerId(1), "warrior", danger);
    full.game.diplomacy.relation_mut(OWNER, PlayerId(1)).at_war = true;
    for &plot in &line[..=2] {
        full.game.board.get_mut(plot).unwrap().road = c6_sim::RouteTier::Railroad;
    }
    visibility::refresh_visibility(&full.rules, &mut full.game);
    let destination = line[2];
    let command = Command::MoveTo { unit, destination };
    let mut incremental = Simulator::new(full.rules.clone(), full.game.clone()).unwrap();
    let hold = Command::SkipUnit { unit };
    full.execute(OWNER, hold.clone()).unwrap();
    let expected = full.execute(OWNER, command.clone()).unwrap();
    {
        let mut session = incremental.decision_session();
        session.execute(OWNER, hold).unwrap();
        let actual = session.execute(OWNER, command).unwrap();
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }
    assert_eq!(
        incremental.snapshot_json().unwrap(),
        full.snapshot_json().unwrap()
    );
    let soldier = full.game.units.get(unit).unwrap();
    assert_eq!(soldier.plot, line[1]);
    assert_eq!(soldier.movement, MovementPoints::from_quarters(7));
    assert_eq!(
        soldier.standing_order,
        StandingOrder::MoveTo {
            destination,
            allow_attack: true
        }
    );
    activate(&mut full);
    assert_eq!(full.game.units.get(unit).unwrap().plot, destination);
}
