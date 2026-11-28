use super::*;
use crate::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use crate::{
    Simulator, diplomacy,
    engine::Command,
    model::Player,
    policy::{NpcPolicy, Policy},
    rules::Ruleset,
    setup::{DifficultySettings, GameConfig, GameSpeed, new_game},
    visibility::refresh_visibility,
};
use std::sync::Arc;

const FIRST: PlayerId = PlayerId(0);
const SECOND: PlayerId = PlayerId(1);

fn game(rules: &Ruleset, config: GameConfig) -> Game {
    new_game(rules, config).unwrap()
}

fn config() -> GameConfig {
    GameConfig {
        width: 24,
        height: 16,
        major_players: 2,
        city_states: 0,
        barbarians: false,
        tribal_villages: false,
        ..GameConfig::default()
    }
}

fn reset_rolls(game: &mut Game) {
    game.rng.gameplay = Rng::stock_gameplay(2_369_312_128);
    initialize(game);
}

fn contact(rules: &Ruleset, game: &mut Game, owner: PlayerId, subject: PlayerId) {
    game.players.get_mut(owner).unwrap().met.insert(subject);
    diplomacy::on_players_met(rules, game, owner, subject);
}

#[test]
fn native_rolls_overwrite_every_target_for_each_participating_owner() {
    let rules = Ruleset::stock();
    let mut game = game(&rules, config());
    let before = game.rng.clone();
    reset_rolls(&mut game);
    let state = &game.systems.diplomacy.first_impressions;
    let mut expected = Rng::stock_gameplay(2_369_312_128);
    let checkpoints = [
        (0, Some(FIRST), 2_418_142_976, [73, 65, 71, 56]),
        (1, Some(SECOND), 4_218_816_640, [21, 65, 68, 98]),
        (62, Some(PlayerId(2)), 2_503_287_296, [40, 95, 19, 58]),
        (63, None, 593_443_712, [60, 76, 35, 13]),
    ];
    assert_eq!(state.seats.len(), checkpoints.len());
    for (native, player, rng_state, rolls) in checkpoints {
        let seat = &state.seats[&native];
        assert_eq!(seat.player, player);
        assert_eq!(seat.rolls, roll_targets(&mut expected));
        assert_eq!(expected.state, rng_state);
        assert_eq!([0, 1, 62, 63].map(|seat_id| seat.rolls[seat_id]), rolls);
    }
    assert_eq!(game.rng.gameplay, expected);
    assert_eq!(game.rng.map, before.map);
    assert_eq!(game.rng.policy, before.policy);
    assert_eq!(game.players.len(), 3);
}

#[test]
fn setup_maps_seated_city_states_and_reserved_factions() {
    let rules = Arc::new(Ruleset::stock());
    let city_state = PlayerId(2);
    let options = GameConfig {
        city_states: 1,
        city_state_pool: Some(vec!["akkad".into(), "auckland".into()]),
        ..config()
    };
    let disabled = game(&rules, options.clone());
    let enabled = game(
        &rules,
        GameConfig {
            barbarians: true,
            ..options
        },
    );
    for trial in [&disabled, &enabled] {
        let seats = &trial.systems.diplomacy.first_impressions.seats;
        assert_eq!(seats.keys().copied().collect::<Vec<_>>(), [0, 1, 2, 62, 63]);
        assert_eq!(seats[&2].player, Some(city_state));
        assert_eq!(seats[&62].player, Some(PlayerId(3)));
        assert_eq!(
            trial.players.get(city_state).unwrap().kind,
            PlayerKind::CityState
        );
    }
    let enabled_seats = &enabled.systems.diplomacy.first_impressions.seats;
    let disabled_seats = &disabled.systems.diplomacy.first_impressions.seats;
    assert_eq!(enabled_seats[&63].player, Some(PlayerId(4)));
    assert_eq!(disabled_seats[&63].player, None);
    for (&seat, disabled) in disabled_seats {
        assert_eq!(enabled_seats[&seat].rolls, disabled.rolls);
    }
    let mut sim = Simulator::new(Arc::clone(&rules), disabled).unwrap();
    for actor in [FIRST, SECOND] {
        for command in [
            Command::ChooseResearch {
                technology: TechnologyId::Pottery,
            },
            Command::EndTurn,
        ] {
            sim.execute(actor, command).unwrap();
        }
    }
    assert_eq!(sim.game.active_player, city_state);
    let command = NpcPolicy::new(37)
        .choose_view(&sim.player_view().unwrap())
        .unwrap()
        .unwrap();
    assert!(matches!(command, Command::FoundCity { .. }));
    sim.execute(city_state, command).unwrap();
    let mut disabled = sim.game;
    let city = disabled.players.get(city_state).unwrap().capital.unwrap();
    let before = disabled.rng.clone();
    crate::lifecycle::FreeCityTransfer::prepare(&rules, &disabled, city)
        .unwrap()
        .apply(&rules, &mut disabled);
    let seats = &disabled.systems.diplomacy.first_impressions.seats;
    assert_eq!(seats[&62].player, Some(PlayerId(3)));
    let faction = disabled.players.get(PlayerId(3)).unwrap();
    assert_eq!(faction.kind, PlayerKind::FreeCities);
    assert_eq!(faction.cities, [city]);
    assert_eq!(disabled.rng, before);
}

#[test]
fn first_impression_uses_the_owners_roll_and_the_subjects_human_seat() {
    let rules = Ruleset::stock();
    let mut game = game(&rules, config());
    let levels = [
        GameDifficulty::Settler,
        GameDifficulty::Chieftain,
        GameDifficulty::Warlord,
        GameDifficulty::Prince,
        GameDifficulty::King,
        GameDifficulty::Emperor,
        GameDifficulty::Immortal,
        GameDifficulty::Deity,
    ];
    for (level, expected) in levels.into_iter().zip([3, 2, 1, 0, -1, -2, -3, -4]) {
        reset_rolls(&mut game);
        game.world.difficulty = Some(DifficultySettings {
            level,
            human_player: SECOND,
        });
        contact(&rules, &mut game, FIRST, SECOND);
        assert_eq!(first_impression(&game, FIRST, SECOND), Some(expected));
        assert_eq!(first_impression(&game, SECOND, FIRST), None);
        contact(&rules, &mut game, SECOND, FIRST);
        assert_eq!(first_impression(&game, SECOND, FIRST), Some(-2));
        if expected == 0 {
            game.world.difficulty.as_mut().unwrap().level = GameDifficulty::Deity;
            contact(&rules, &mut game, FIRST, SECOND);
            assert_eq!(first_impression(&game, FIRST, SECOND), Some(0));
        }
        contact(&rules, &mut game, FIRST, FIRST);
        assert_eq!(first_impression(&game, FIRST, FIRST), None);
    }
}

#[test]
fn visibility_and_war_register_actual_contact() {
    let rules = Ruleset::stock();
    let mut game = game(&rules, config());
    reset_rolls(&mut game);
    for (_, player) in game.players.iter_mut() {
        player.met.clear();
    }
    let first = game.players.get(FIRST).unwrap().units[0];
    let second = game.players.get(SECOND).unwrap().units[0];
    game.units.get_mut(second).unwrap().plot = game.units.get(first).unwrap().plot;
    refresh_visibility(&rules, &mut game);
    assert_eq!(first_impression(&game, FIRST, SECOND), Some(1));
    assert_eq!(first_impression(&game, SECOND, FIRST), Some(-3));

    reset_rolls(&mut game);
    for (_, player) in game.players.iter_mut() {
        player.met.clear();
    }
    diplomacy::enact_war_obligation(&mut game, FIRST, SECOND).unwrap();
    assert_eq!(first_impression(&game, FIRST, SECOND), Some(1));
    assert_eq!(first_impression(&game, SECOND, FIRST), Some(-3));
}

#[test]
fn decay_uses_owner_activations_and_latches_zero_across_save_restore() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = game(
        &rules,
        GameConfig {
            game_speed: GameSpeed::Marathon,
            ..config()
        },
    );
    reset_rolls(&mut game);
    contact(&rules, &mut game, FIRST, SECOND);
    contact(&rules, &mut game, SECOND, FIRST);
    for (_, player) in game.players.iter_mut() {
        crate::research::ResearchKind::Technology
            .track_mut(player)
            .selected = Some(ResearchKey::Technology(TechnologyId::Mining));
        crate::research::ResearchKind::Civic
            .track_mut(player)
            .selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    let rolls = game.systems.diplomacy.first_impressions.seats.clone();
    let free_cities = rolls[&FREE_CITIES_SEAT].player.unwrap();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    assert_eq!(
        sim.player_view()
            .unwrap()
            .diplomatic_first_impression(SECOND),
        Some(1)
    );
    assert_eq!(
        sim.player_view()
            .unwrap()
            .diplomatic_first_impression(FIRST),
        None
    );
    sim.game.players.get_mut(FIRST).unwrap().met.remove(&SECOND);
    assert_eq!(
        sim.player_view()
            .unwrap()
            .diplomatic_first_impression(SECOND),
        None
    );
    contact(&rules, &mut sim.game, FIRST, SECOND);

    for _ in 0..9 {
        sim.execute(FIRST, Command::EndTurn).unwrap();
        sim.execute(SECOND, Command::EndTurn).unwrap();
        sim.execute(free_cities, Command::EndTurn).unwrap();
    }
    assert_eq!(first_impression(&sim.game, FIRST, SECOND), Some(1));
    sim = Simulator::from_snapshot_json(rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(sim.game.systems.diplomacy.first_impressions.seats, rolls);
    sim.execute(FIRST, Command::EndTurn).unwrap();
    assert_eq!(first_impression(&sim.game, FIRST, SECOND), Some(1));
    assert_eq!(first_impression(&sim.game, SECOND, FIRST), Some(-2));
    sim.execute(SECOND, Command::EndTurn).unwrap();
    assert_eq!(first_impression(&sim.game, FIRST, SECOND), Some(1));
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(first_impression(&sim.game, FIRST, SECOND), Some(0));
    let before = sim.game.rng.clone();
    contact(&rules, &mut sim.game, FIRST, SECOND);
    assert_eq!(
        sim.player_view()
            .unwrap()
            .diplomatic_first_impression(SECOND),
        Some(0)
    );
    assert_eq!(sim.game.rng, before);
}

#[test]
fn older_snapshots_do_not_infer_or_reroll_first_impressions() {
    let rules = Arc::new(Ruleset::stock());
    let mut sim = Simulator::new(rules.clone(), game(&rules, config())).unwrap();
    contact(&rules, &mut sim.game, FIRST, SECOND);
    let rng = sim.game.rng.clone();
    let mut saved: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    saved["game"]["systems"]["diplomacy"]
        .as_object_mut()
        .unwrap()
        .remove("first_impressions");
    let mut old = Simulator::from_snapshot_json(rules.clone(), &saved.to_string()).unwrap();
    assert_eq!(
        old.player_view()
            .unwrap()
            .diplomatic_first_impression(SECOND),
        None
    );
    contact(&rules, &mut old.game, SECOND, FIRST);
    assert_eq!(first_impression(&old.game, SECOND, FIRST), None);
    assert_eq!(old.game.rng, rng);
    assert!(old.game.systems.diplomacy.first_impressions.is_empty());
}

#[test]
fn snapshot_state_checks_historical_seat_references_and_active_pairs() {
    let rules = Ruleset::stock();
    let mut game = game(&rules, config());
    reset_rolls(&mut game);
    contact(&rules, &mut game, FIRST, SECOND);
    assert!(validate(&game).is_ok());
    let additional_major = game.players.insert(Player {
        alive: true,
        ..Player::default()
    });
    let mut bad = game.clone();
    bad.systems
        .diplomacy
        .first_impressions
        .seats
        .get_mut(&FREE_CITIES_SEAT)
        .unwrap()
        .player = Some(SECOND);
    assert!(validate(&bad).is_err());

    let state = &mut game.systems.diplomacy.first_impressions;
    state.seats.get_mut(&BARBARIAN_SEAT).unwrap().player = Some(additional_major);
    assert!(validate(&game).is_ok());
    contact(&rules, &mut game, FIRST, additional_major);
    assert_eq!(first_impression(&game, FIRST, additional_major), None);
    let active = game
        .systems
        .diplomacy
        .first_impressions
        .active
        .get_mut(&FIRST)
        .unwrap();
    active.insert(additional_major, active[&SECOND]);
    assert!(validate(&game).is_err());
}

#[test]
fn authored_reclassification_preserves_historical_rows_without_duplicate_free_city_binding() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = game(&rules, config());
    reset_rolls(&mut game);
    contact(&rules, &mut game, FIRST, SECOND);
    contact(&rules, &mut game, SECOND, FIRST);
    assert_eq!(first_impression(&game, FIRST, SECOND), Some(1));
    let history = game.systems.diplomacy.first_impressions.clone();
    let rng = game.rng.clone();

    game.players.get_mut(SECOND).unwrap().kind = PlayerKind::FreeCities;
    game.systems
        .geography
        .river_names
        .retain(|_, name| name.discoverer != SECOND);
    game.systems.environment.carbon = Default::default();
    bind_free_cities(&mut game, SECOND);
    for _ in 0..10 {
        on_activation(&mut game, FIRST);
        on_activation(&mut game, SECOND);
    }
    assert_eq!(first_impression(&game, FIRST, SECOND), None);
    assert_eq!(first_impression(&game, SECOND, FIRST), None);
    assert_eq!(game.systems.diplomacy.first_impressions, history);

    let simulator = Simulator::new(rules.clone(), game).unwrap();
    let saved = simulator.snapshot_json().unwrap();
    let loaded = Simulator::from_snapshot_json(rules, &saved).unwrap();
    assert_eq!(
        loaded
            .player_view()
            .unwrap()
            .diplomatic_first_impression(SECOND),
        None
    );
    assert_eq!(loaded.game.systems.diplomacy.first_impressions, history);
    assert_eq!(loaded.game.rng, rng);
}

#[test]
fn custom_roster_limits_preserve_native_faction_seats_and_stable_player_ids() {
    let rules = Ruleset::stock();
    let mut game = game(&rules, config());
    game.players = Default::default();
    let empty = game.players.insert(Player::default());
    game.players.remove(empty);
    for _ in 0..64 {
        game.players.insert(Player {
            alive: true,
            ..Player::default()
        });
    }
    let barbarians = game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        ..Player::default()
    });
    reset_rolls(&mut game);
    let state = &game.systems.diplomacy.first_impressions;
    assert_eq!(state.seats.len(), 64);
    assert_eq!(state.native_seat(PlayerId(1)), Some(0));
    assert_eq!(state.native_seat(PlayerId(62)), Some(61));
    assert_eq!(state.native_seat(PlayerId(63)), None);
    assert_eq!(state.native_seat(PlayerId(64)), None);
    assert_eq!(state.native_seat(barbarians), Some(63));
    contact(&rules, &mut game, PlayerId(1), PlayerId(2));
    assert_eq!(first_impression(&game, PlayerId(1), PlayerId(2)), Some(1));
    assert_eq!(game.players.len(), 65);
}
