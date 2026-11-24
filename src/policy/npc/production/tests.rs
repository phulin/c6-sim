use super::*;
use crate::{
    Simulator,
    civilization::CivilizationSelection,
    engine::Command,
    ids::{PlayerId, PlotId},
    model::MapSize,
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
        Production::Project("campus_research_grants".into()),
        Production::Unit("slinger".into()),
        Production::Unit("warrior".into()),
        Production::Building("monument".into()),
        Production::Unit("scout".into()),
    ];
    let mut ranked: Vec<_> = items.iter().collect();
    ranked.sort_by_key(|item| opening_priority(item).unwrap());
    assert_eq!(
        ranked,
        [&items[3], &items[4], &items[2], &items[1], &items[0]]
    );
}

#[test]
fn stock_continents_preslav_and_geneva_start_with_different_production() {
    let roster = [
        ("america", "teddy_roosevelt"),
        ("japan", "hojo_tokimune"),
        ("arabia", "saladin"),
        ("brazil", "pedro_ii"),
        ("canada", "wilfrid_laurier"),
        ("england", "victoria"),
        ("france", "catherine_de_medici"),
        ("germany", "frederick_barbarossa"),
    ]
    .map(|(civilization, leader)| CivilizationSelection {
        civilization: civilization.into(),
        leader: leader.into(),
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
            Production::Unit("slinger".into()),
            [67, 39, 45],
        ),
        (
            PlayerId(9),
            PlotId(1817),
            Production::Building("monument".into()),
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
        let rate = opening_rate(forecast.tile_production_q8, forecast.happiness_percent);
        let items = [
            Production::Building("monument".into()),
            Production::Unit("slinger".into()),
            Production::Unit("warrior".into()),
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
}
