use super::*;
use crate::model::{BuildingKind, ProjectKind};
use crate::model::{CivilizationKind, LeaderKind};
use crate::{
    Simulator,
    civilization::CivilizationSelection,
    engine::Command,
    ids::{PlayerId, PlotId},
    model::MapSize,
    npc::opening_combat::{CityStateBuildCombat, city_state_build_combat},
    policy::{NpcPolicy, Policy},
    rules::Ruleset,
    setup::{GameConfig, GameDifficulty, MapProfile, new_game_with_roster},
};
use std::sync::Arc;

#[test]
fn opening_discount_preserves_native_fixed_point_rounding() {
    let discount = |turns| opening_discount(turns, 256, 100);
    assert_eq!(discount(0), 256);
    assert_eq!(discount(13), 3_072);
    assert_eq!(discount(23), 5_083);
    assert_eq!(discount(39), 6_860);
    assert_eq!(discount(67), 9_261);
    assert_eq!(discount(100), 10_834);
    assert_eq!(opening_value(20, 199, 100), 4_977);
}

#[test]
fn opening_delay_and_value_match_preslav_and_geneva() {
    let delays = |rate| [6_000, 3_500, 4_000].map(|cost| opening_delay(cost, rate).unwrap());
    assert_eq!(opening_rate(256, -10), 231);
    assert_eq!(opening_rate(768, -10), 692);
    assert_eq!(delays(opening_rate(256, -10)), [67, 39, 45]);
    assert_eq!(delays(opening_rate(768, -10)), [23, 13, 15]);
    assert_eq!(opening_monument_value(67, 100), Some(3_109));
    assert_eq!(opening_value(39, 256, 100), 3_974);
    assert_eq!(opening_monument_value(23, 100), Some(11_383));
    assert_eq!(opening_value(13, 256, 100), 7_762);
    assert_eq!(opening_monument_value(17, 100), Some(14_528));
    assert_eq!(opening_monument_value(34, 100), Some(8_445));
}

#[test]
fn opening_score_ties_follow_category_and_stock_unit_order() {
    let items = [
        Production::Project(ProjectKind::CampusResearchGrants),
        Production::Unit(UnitKind::Slinger.into()),
        Production::Unit(UnitKind::Warrior.into()),
        Production::Building(BuildingKind::Monument),
        Production::Unit(UnitKind::Scout.into()),
    ];
    let mut ranked: Vec<_> = items.iter().collect();
    ranked.sort_by_key(|item| opening_priority(item).unwrap());
    assert_eq!(
        ranked,
        [&items[3], &items[4], &items[2], &items[1], &items[0]]
    );
}

#[test]
fn stock_continents_city_states_score_their_first_production_order() {
    let roster = [
        (CivilizationKind::America, LeaderKind::TeddyRoosevelt),
        (CivilizationKind::Japan, LeaderKind::HojoTokimune),
        (CivilizationKind::Arabia, LeaderKind::Saladin),
        (CivilizationKind::Brazil, LeaderKind::PedroIi),
        (CivilizationKind::Canada, LeaderKind::WilfridLaurier),
        (CivilizationKind::England, LeaderKind::Victoria),
        (CivilizationKind::France, LeaderKind::CatherineDeMedici),
        (CivilizationKind::Germany, LeaderKind::FrederickBarbarossa),
    ]
    .map(|(civilization, leader)| CivilizationSelection {
        civilization: civilization,
        leader: leader,
    });
    let rules = Arc::new(Ruleset::stock());
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            map_size: MapSize::Standard,
            map_profile: MapProfile::Continents,
            width: 84,
            height: 54,
            seed: 591_941,
            map_seed: Some(917_431),
            major_players: 8,
            city_states: 12,
            difficulty: Some(GameDifficulty::Prince),
            barbarians: false,
            ..GameConfig::default()
        },
        &roster,
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let mut session = sim.decision_session();
    for major in 0..8 {
        session.execute(PlayerId(major), Command::EndTurn).unwrap();
    }

    for (actor, plot, expected, delays) in [
        (
            PlayerId(8),
            PlotId(1664),
            Production::Unit(UnitKind::Slinger.into()),
            [67, 39, 45],
        ),
        (
            PlayerId(9),
            PlotId(1817),
            Production::Building(BuildingKind::Monument),
            [23, 13, 15],
        ),
    ] {
        let mut policy = NpcPolicy::new(u64::from(actor.0));
        let view = session.player_view().unwrap();
        assert_eq!(view.player(), actor);
        let founding = policy.choose_view(&view).unwrap().unwrap();
        assert!(matches!(founding, Command::FoundCity { .. }));
        session.execute(actor, founding).unwrap();

        let view = session.player_view().unwrap();
        let (city, state) = view.owned_cities().next().unwrap();
        assert_eq!((view.turn(), state.plot), (1, plot));
        assert!(state.production.is_none());
        let forecast = view.npc_opening_production_choices().unwrap();
        assert_eq!(forecast.known_warriors, 0);
        let rate = opening_rate(forecast.tile_production_q8, forecast.happiness_percent);
        let items = [
            Production::Building(BuildingKind::Monument),
            Production::Unit(UnitKind::Slinger.into()),
            Production::Unit(UnitKind::Warrior.into()),
        ];
        for (production, delay) in items.into_iter().zip(delays) {
            let expected = Command::SetProduction { city, production };
            let (_, cost) = forecast
                .choices
                .iter()
                .find(|(command, _)| command == &expected)
                .unwrap();
            assert_eq!(opening_delay(*cost, rate), Some(delay));
        }
        let rng = policy.rng.clone();
        let command = policy.choose_view(&view).unwrap().unwrap();
        assert_eq!(
            command,
            Command::SetProduction {
                city,
                production: expected.clone(),
            },
        );
        assert_eq!(policy.rng, rng);
        assert!(view.allows(&command).unwrap());
        session.execute(actor, command).unwrap();
        assert_eq!(
            session.game().cities.get(city).unwrap().production,
            Some(expected),
        );
        session.execute(actor, Command::EndTurn).unwrap();
    }

    let kumasi = PlayerId(17);
    let known_warriors =
        |game: &crate::model::Game| crate::npc::opening_combat::opening_warrior_count(game, kumasi);
    while (session.game().turn, session.game().active_player) != (1, kumasi) {
        session
            .execute(session.game().active_player, Command::EndTurn)
            .unwrap();
    }
    assert_eq!(known_warriors(session.game()), Some(0));
    while (session.game().turn, session.game().active_player) != (2, kumasi) {
        session
            .execute(session.game().active_player, Command::EndTurn)
            .unwrap();
    }
    assert_eq!(known_warriors(session.game()), Some(2));
    let mut policy = NpcPolicy::new(u64::from(kumasi.0));
    let founding = policy
        .choose_view(&session.player_view().unwrap())
        .unwrap()
        .unwrap();
    assert!(matches!(founding, Command::FoundCity { .. }));
    session.execute(kumasi, founding).unwrap();

    let view = session.player_view().unwrap();
    let (city, state) = view.owned_cities().next().unwrap();
    assert_eq!((view.turn(), state.plot), (2, PlotId(2795)));
    let forecast = view.npc_opening_production_choices().unwrap();
    assert_eq!(forecast.known_warriors, 2);
    assert_eq!(
        opening_unit_rating(&Production::Unit(UnitKind::Warrior.into()), 2),
        256
    );
    assert_eq!(
        opening_unit_rating(&Production::Unit(UnitKind::Slinger.into()), 2),
        199
    );
    let monument = Command::SetProduction {
        city,
        production: Production::Building(BuildingKind::Monument),
    };
    assert_eq!(policy.choose_view(&view).unwrap(), Some(monument.clone()));
    assert!(view.allows(&monument).unwrap());

    drop(session);
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
    let view = restored.player_view().unwrap();
    assert_eq!(
        view.npc_opening_production_choices()
            .unwrap()
            .known_warriors,
        2
    );
    assert_eq!(
        NpcPolicy::new(0).choose_view(&view).unwrap(),
        Some(monument)
    );

    let mut legacy: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    legacy["game"]["systems"]["npc"]
        .as_object_mut()
        .unwrap()
        .remove("opening_combat")
        .unwrap();
    let restored =
        Simulator::from_snapshot_json(Arc::clone(&sim.rules), &legacy.to_string()).unwrap();
    let view = restored.player_view().unwrap();
    assert!(view.npc_opening_production_choices().is_none());
    let fallback = NpcPolicy::new(0).choose_view(&view).unwrap().unwrap();
    assert!(view.allows(&fallback).unwrap());

    for (actor, name, plot) in [
        (PlayerId(8), "Preslav", PlotId(1664)),
        (PlayerId(9), "Geneva", PlotId(1817)),
    ] {
        while (sim.game.turn, sim.game.active_player) != (3, actor) {
            assert!(sim.game.turn <= 3);
            sim.execute(sim.game.active_player, Command::EndTurn)
                .unwrap();
        }
        let city = sim.game.players.get(actor).unwrap().capital.unwrap();
        let state = sim.game.cities.get(city).unwrap();
        assert_eq!((state.name.as_str(), state.plot), (name, plot));
        assert!(crate::capital::has_operational_palace(&sim.game, city));
        let expected = Some(CityStateBuildCombat {
            own_warriors: 2,
            warrior_q8: 256,
            slinger_q8: 199,
            scout_q8: 0,
            has_combat: true,
            has_foreign_combat: false,
        });
        assert_eq!(
            city_state_build_combat(&sim.game, actor),
            expected,
            "{name}"
        );
        let snapshot = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
        assert_eq!(city_state_build_combat(&restored.game, actor), expected);
    }
}
