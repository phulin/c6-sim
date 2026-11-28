use super::*;
use crate::{
    MovementPoints, Simulator,
    model::{MapSize, PlayerKind, StandingOrder},
    npc::{
        city_state_assault::{AssaultTeam, register, replace_members, set_stage},
        city_state_assault_approach::{ApproachTeam, evaluate},
        city_state_assault_evaluation::{AssaultCandidate, AssaultDefinition},
    },
    setup::{GameConfig, MapProfile, StartEra, new_game},
};
use std::sync::Arc;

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
