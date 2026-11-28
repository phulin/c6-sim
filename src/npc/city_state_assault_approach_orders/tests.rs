use super::*;
use crate::{
    MovementPoints, Simulator,
    geography::map_regions::{MapRegionId, Partition},
    hex::Board,
    model::{City, MapSize, PlayerKind, Plot, StandingOrder, Unit},
    npc::{
        city_state_assault::{AssaultTeam, register, replace_members, set_stage},
        city_state_assault_approach::{ApproachTeam, evaluate},
        city_state_assault_evaluation::{AssaultCandidate, AssaultDefinition},
    },
    setup::{GameConfig, MapProfile, StartEra, new_game},
};
use std::sync::Arc;

const TARGET: PlotId = PlotId(10);
const RALLY: PlotId = PlotId(0);
const OLD_DESTINATION: PlotId = PlotId(2);
const OLD_ORDER: StandingOrder = StandingOrder::MoveTo {
    destination: OLD_DESTINATION,
    allow_attack: true,
};

struct Fixture {
    rules: Arc<Ruleset>,
    game: Game,
    owner: PlayerId,
    enemy: PlayerId,
}

impl Fixture {
    fn new() -> Self {
        let rules = Arc::new(Ruleset::stock());
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 1,
                barbarians: false,
                tribal_villages: false,
                ..Default::default()
            },
        )
        .unwrap();
        let owner = game
            .players
            .iter()
            .find_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
            .unwrap();
        let enemy = game.active_player;
        game.turn = 20;
        game.active_player = owner;
        game.board = Board::new(17, 1, false, Plot::default());
        game.units = Default::default();
        game.cities = Default::default();
        game.districts = Default::default();
        game.systems = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.cities.clear();
            player.capital = None;
            player.known_plots.clear();
            player.discovered.clear();
            player.visible.clear();
        }
        let rally_city = add_city(&mut game, owner, RALLY);
        let target_city = add_city(&mut game, enemy, TARGET);
        let player = game.players.get_mut(owner).unwrap();
        for (index, tile) in game.board.plots.iter().enumerate() {
            let plot = PlotId(index as u32);
            player.known_plots.insert(plot, tile.clone());
            player.discovered.insert(plot);
            player.visible.insert(plot);
        }
        game.diplomacy.relation_mut(owner, enemy).at_war = true;
        assert!(register(
            &mut game,
            owner,
            AssaultCandidate {
                definition: AssaultDefinition::WartimeAttackEnemyCity,
                enemy,
                target_city,
                target_plot: TARGET,
                rally_city,
                rally_plot: RALLY,
                odds: 0.5,
                score_q8: 256,
                capture_value_q8: 256,
            },
        ));
        assert!(set_stage(&mut game, owner, AssaultStage::Approach));
        Self {
            rules,
            game,
            owner,
            enemy,
        }
    }

    fn add(&mut self, plot: u32, kind: &str) -> UnitId {
        add_unit(&mut self.game, self.owner, PlotId(plot), kind)
    }

    fn assign(&mut self, units: &[UnitId]) {
        assert!(replace_members(
            &mut self.game,
            self.owner,
            units.to_vec(),
            None
        ));
    }

    fn evaluate(&mut self, eligible: &[UnitId], new_units: &[UnitId]) -> ApproachDecision {
        evaluate(
            &self.rules,
            &mut self.game,
            self.owner,
            &[ApproachTeam {
                slot: AssaultTeam::Land,
                ready: false,
                eligible,
                new_units,
            }],
        )
        .unwrap()
    }

    fn execute(
        &mut self,
        decision: ApproachDecision,
        ready_without_leader_tag: bool,
        reject_first: bool,
    ) -> Vec<(UnitId, PlotId, bool)> {
        let mut attempts = Vec::new();
        execute(
            &self.rules,
            &mut self.game,
            self.owner,
            decision,
            ready_without_leader_tag,
            |game, command| {
                let Command::MoveTo { unit, destination } = command else {
                    panic!("expected Move To");
                };
                let accepted = !(reject_first && attempts.is_empty())
                    && checked_order(&self.rules, game, self.owner, command);
                attempts.push((unit, destination, accepted));
                accepted
            },
        );
        attempts
    }

    fn destination(&self, unit: UnitId, target: PlotId) -> Option<PlotId> {
        move_destination(&self.rules, &self.game, self.owner, unit, target)
    }
}

fn add_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> crate::ids::CityId {
    let city = game.cities.insert(City {
        owner,
        plot,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(city);
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.owner = Some(owner);
    city
}

fn add_unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: &str) -> UnitId {
    crate::lifecycle::insert_unit(
        game,
        Unit {
            owner,
            kind: kind.into(),
            plot,
            hp: 100,
            movement: MovementPoints::from_whole(2),
            movement_start: Some(MovementPoints::from_whole(2)),
            attacks_remaining: 1,
            ..Default::default()
        },
    )
}

fn checked_order(rules: &Arc<Ruleset>, game: &mut Game, owner: PlayerId, order: Command) -> bool {
    let mut sim = Simulator {
        rules: rules.clone(),
        game: game.clone(),
    };
    if sim.execute(owner, order).is_err() {
        return false;
    }
    *game = sim.game;
    true
}

#[test]
fn physical_arrival_clears_old_orders_before_optional_suppression() {
    for suppress in [false, true] {
        let mut fixture = Fixture::new();
        let mover = fixture.add(8, "warrior");
        let tired = fixture.add(4, "warrior");
        fixture.assign(&[mover, tired]);
        for id in [mover, tired] {
            fixture.game.units.get_mut(id).unwrap().standing_order = OLD_ORDER;
        }
        fixture.game.units.get_mut(tired).unwrap().movement = MovementPoints::ZERO;
        let gate = fixture.evaluate(&[mover, tired], &[]);
        assert_eq!(gate.reason, ApproachReason::Actual);
        let orders = fixture.execute(gate, suppress, false);
        let expected = if suppress {
            vec![]
        } else {
            vec![(mover, PlotId(9), true)]
        };
        assert_eq!(orders, expected);
        assert_eq!(
            fixture.game.units.get(mover).unwrap().plot,
            PlotId(if suppress { 8 } else { 9 })
        );
        assert_eq!(
            fixture.game.units.get(tired).unwrap().standing_order,
            StandingOrder::None
        );
        assert_eq!(
            fixture.game.units.get(mover).unwrap().standing_order,
            StandingOrder::None
        );
    }
}

#[test]
fn predicted_arrival_moves_even_when_ready_and_invalid_target_keeps_old_orders() {
    for invalid in [false, true] {
        let mut fixture = Fixture::new();
        let mover = fixture.add(7, "archer");
        fixture.assign(&[mover]);
        fixture.game.units.get_mut(mover).unwrap().standing_order = OLD_ORDER;
        if invalid {
            fixture.game.board.get_mut(TARGET).unwrap().city = None;
        }
        let gate = fixture.evaluate(&[mover], &[]);
        let orders = fixture.execute(gate, true, false);
        let unit = fixture.game.units.get(mover).unwrap();
        if invalid {
            assert_eq!(gate.reason, ApproachReason::InvalidTarget);
            assert!(orders.is_empty());
            assert_eq!(unit.standing_order, OLD_ORDER);
        } else {
            assert_eq!(gate.reason, ApproachReason::Predicted { plot: PlotId(8) });
            assert_eq!(orders, [(mover, PlotId(8), true)]);
            assert_eq!(unit.plot, PlotId(8));
        }
    }
}

#[test]
fn nearest_members_move_first_and_only_actual_movement_changes_next_destination() {
    for reject_first in [false, true] {
        let mut fixture = Fixture::new();
        let farther = fixture.add(5, "warrior");
        let nearer = fixture.add(8, "warrior");
        fixture.assign(&[farther, nearer]);
        let gate = fixture.evaluate(&[farther, nearer], &[]);
        let orders = fixture.execute(gate, false, reject_first);
        assert_eq!(orders[0], (nearer, PlotId(9), !reject_first));
        assert_eq!(orders[1].0, farther);
        assert_eq!(orders[1].1, PlotId(if reject_first { 9 } else { 11 }));
        assert_eq!(
            fixture.game.units.get(nearer).unwrap().plot,
            PlotId(if reject_first { 8 } else { 9 })
        );
    }
}

#[test]
fn deadline_executes_in_roster_tie_order_and_moves_control_held_units() {
    let mut fixture = Fixture::new();
    let ordinary = fixture.add(6, "warrior");
    let held = fixture.add(14, "warrior");
    fixture.assign(&[held, ordinary]);
    let gate = fixture.evaluate(&[ordinary, held], &[held]);
    assert_eq!(gate.reason, ApproachReason::StillApproaching);
    assert_eq!(
        fixture
            .game
            .systems
            .npc
            .city_state_assaults
            .active(fixture.owner)
            .unwrap()
            .approach_holds[&AssaultTeam::Land]
            .units,
        [held]
    );
    fixture.game.turn += 15;
    let gate = fixture.evaluate(&[ordinary, held], &[]);
    assert_eq!(gate.reason, ApproachReason::Deadline);
    assert_eq!(
        fixture.execute(gate, true, false),
        [(held, PlotId(11), true), (ordinary, PlotId(9), true)]
    );
    assert_eq!(fixture.game.units.get(held).unwrap().plot, PlotId(12));
    assert_eq!(fixture.game.units.get(ordinary).unwrap().plot, PlotId(8));
    assert_eq!(
        fixture
            .game
            .systems
            .npc
            .city_state_assaults
            .active(fixture.owner)
            .unwrap()
            .stage,
        AssaultStage::Approach
    );
}

#[test]
fn radius_uses_live_attack_range_for_a_singleton_and_placement_for_land_melee() {
    let mut fixture = Fixture::new();
    let mover = fixture.add(7, "warrior");
    let open = PlotId(8);
    assert_eq!(fixture.destination(mover, open), Some(open));
    assert_eq!(fixture.destination(mover, TARGET), Some(PlotId(9)));

    // The stock current plot is the first cached result at range one.
    let enemy = add_unit(&mut fixture.game, fixture.enemy, open, "builder");
    assert_eq!(fixture.destination(mover, open), None);
    fixture.game.units.get_mut(enemy).unwrap().kind = "missionary".into();
    assert_eq!(fixture.destination(mover, open), Some(open));

    fixture.game.units.get_mut(mover).unwrap().kind = "archer".into();
    assert_eq!(fixture.destination(mover, TARGET), Some(PlotId(8)));
    let companion = fixture.add(7, "builder");
    assert!(checked_order(
        &fixture.rules,
        &mut fixture.game,
        fixture.owner,
        Command::System(crate::systems::SystemCommand::Tactics(
            crate::tactics::Command::LinkEscort {
                military: mover,
                civilian: companion
            }
        ))
    ));
    assert_eq!(fixture.destination(mover, TARGET), Some(PlotId(9)));
    fixture.add(8, "builder");
    assert_eq!(fixture.destination(mover, open), None);
}

#[test]
fn fallback_stays_centered_on_original_target_and_checks_live_placement() {
    let mut fixture = Fixture::new();
    let mover = fixture.add(5, "archer");
    let other = MapRegionId(0);
    let preferred = MapRegionId(1);
    fixture.game.systems.geography.map_regions = Some(Partition {
        plot_regions: [(8, other), (9, preferred), (10, preferred), (12, preferred)]
            .map(|(plot, region)| (PlotId(plot), region))
            .into(),
        ..Default::default()
    });
    // The first reachable range-two plot is in another Region.
    assert_eq!(fixture.destination(mover, TARGET), Some(PlotId(9)));
    fixture.add(9, "builder");
    // Plot twelve lies outside a radius-two scan around that cached plot.
    assert_eq!(fixture.destination(mover, TARGET), Some(PlotId(12)));
    add_unit(&mut fixture.game, fixture.enemy, PlotId(12), "builder");
    fixture
        .game
        .players
        .get_mut(fixture.owner)
        .unwrap()
        .visible
        .remove(&PlotId(12));
    assert_eq!(fixture.destination(mover, TARGET), Some(PlotId(8)));
}

#[test]
fn snapshot_resume_preserves_approach_orders_and_checked_movement() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            start_era: StartEra::Classical,
            seed: 591_945,
            map_seed: Some(917_431),
            width: 44,
            height: 26,
            major_players: 2,
            city_states: 2,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let [owner, enemy]: [PlayerId; 2] = game
        .players
        .iter()
        .filter_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    let rally_city = game.players.get(owner).unwrap().cities[0];
    let target_city = game.players.get(enemy).unwrap().cities[0];
    let rally_plot = game.cities.get(rally_city).unwrap().plot;
    let target_plot = game.cities.get(target_city).unwrap().plot;
    let player = game.players.get_mut(owner).unwrap();
    for plot in game.board.ids() {
        player.discovered.insert(plot);
        player
            .known_plots
            .insert(plot, game.board.get(plot).unwrap().clone());
    }
    let mover = player
        .units
        .iter()
        .copied()
        .find(|&id| crate::tactics::military_kind(&rules, &game.units.get(id).unwrap().kind))
        .unwrap();
    let unit = game.units.get_mut(mover).unwrap();
    let origin = unit.plot;
    unit.movement = MovementPoints::from_whole(2);
    unit.movement_start = Some(unit.movement);
    unit.standing_order = StandingOrder::MoveTo {
        destination: target_plot,
        allow_attack: true,
    };
    game.active_player = owner;
    game.diplomacy.relation_mut(owner, enemy).at_war = true;
    assert!(register(
        &mut game,
        owner,
        AssaultCandidate {
            definition: AssaultDefinition::WartimeAttackEnemyCity,
            enemy,
            target_city,
            target_plot,
            rally_city,
            rally_plot,
            odds: 0.5,
            score_q8: 256,
            capture_value_q8: 256,
        }
    ));
    let naval = game
        .systems
        .npc
        .city_state_assaults
        .active(owner)
        .unwrap()
        .naval_members
        .clone();
    assert!(replace_members(&mut game, owner, vec![mover], naval));
    assert!(set_stage(&mut game, owner, AssaultStage::Approach));
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let saved = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(rules.clone(), &saved).unwrap();

    let apply = |game: &mut Game| {
        let gate = evaluate(
            &rules,
            game,
            owner,
            &[ApproachTeam {
                slot: AssaultTeam::Land,
                ready: false,
                eligible: &[mover],
                new_units: &[],
            }],
        )
        .unwrap();
        let mut orders = Vec::new();
        execute(&rules, game, owner, gate, false, |game, command| {
            let accepted = checked_order(&rules, game, owner, command.clone());
            orders.push((command, accepted));
            accepted
        });
        let unit = game.units.get(mover).unwrap();
        (gate, orders, unit.plot, unit.standing_order, unit.movement)
    };
    let expected = apply(&mut sim.game);
    assert!(
        matches!(expected.1.as_slice(), [(Command::MoveTo { unit, .. }, true)] if *unit == mover)
    );
    assert_ne!(expected.2, origin);
    let actual = apply(&mut resumed.game);
    assert_eq!(actual, expected);
}
