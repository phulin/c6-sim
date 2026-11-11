//! Independent public-rules regression coverage; not original-engine parity.
use c6_sim::{
    MovementPoints,
    content::stock_ruleset,
    diplomacy::{self as d, CasusBelli},
    engine::{AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    setup::{GameConfig, new_game},
    systems::{CaptureDisposition, SystemCommand},
    visibility,
};
use std::sync::Arc;

fn fixture(cyrus: bool) -> (Simulator, CityId, UnitId) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.cities = Default::default();
    game.districts = Default::default();
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
    for tile in &mut game.board.plots {
        *tile = Plot::default();
    }
    game.board.river_edges.clear();
    game.board.cliff_edges.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.cities.clear();
        p.capital = None;
        p.capital_identity = None;
        p.visible.clear();
        p.discovered.clear();
        p.known_plots.clear();
        p.met.extend((0..3).map(PlayerId));
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
    }
    let actor = game.players.get_mut(PlayerId(0)).unwrap();
    actor.civilization = if cyrus { "persia" } else { "rome" }.into();
    actor.leader = if cyrus { "cyrus" } else { "trajan" }.into();
    game.turn = 10;
    game.active_player = PlayerId(0);
    let city = game.cities.insert(City {
        owner: PlayerId(1),
        founder: PlayerId(1),
        plot: PlotId(2),
        population: 5,
        hp: 1,
        loyalty: 100,
        territory: [PlotId(2)].into(),
        ..Default::default()
    });
    game.players.get_mut(PlayerId(1)).unwrap().cities.push(city);
    let center = game.districts.insert(District {
        city,
        kind: "city_center".into(),
        plot: PlotId(2),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    let tile = game.board.get_mut(PlotId(2)).unwrap();
    tile.district = Some(center);
    tile.city = Some(city);
    tile.owner = Some(PlayerId(1));
    // Keep the victim alive for peace negotiations after losing the target city.
    let reserve = game.cities.insert(City {
        owner: PlayerId(1),
        founder: PlayerId(1),
        plot: PlotId(10),
        population: 4,
        hp: 200,
        loyalty: 100,
        territory: [PlotId(10)].into(),
        ..Default::default()
    });
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .cities
        .push(reserve);
    let center = game.districts.insert(District {
        city: reserve,
        kind: "city_center".into(),
        plot: PlotId(10),
        ..Default::default()
    });
    game.cities.get_mut(reserve).unwrap().districts.push(center);
    let tile = game.board.get_mut(PlotId(10)).unwrap();
    tile.city = Some(reserve);
    tile.owner = Some(PlayerId(1));
    tile.district = Some(center);
    let unit = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: "tank".into(),
        plot: PlotId(1),
        hp: 100,
        movement: MovementPoints::from_whole(4),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(PlayerId(0)).unwrap().units.push(unit);
    visibility::refresh_visibility(&rules, &mut game);
    (Simulator::new(Arc::new(rules), game).unwrap(), city, unit)
}
fn declare(sim: &mut Simulator) {
    sim.execute(
        PlayerId(0),
        Command::System(SystemCommand::DeclareWar {
            target: PlayerId(1),
        }),
    )
    .unwrap();
}
fn capture(sim: &mut Simulator, city: CityId, unit: UnitId) {
    sim.execute(
        PlayerId(0),
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker: unit,
            target: AttackTarget::City(city),
        },
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().owner, PlayerId(0));
}
fn balance(sim: &Simulator) -> i32 {
    d::grievances(&sim.game, PlayerId(1), PlayerId(0))
}
fn event_cost(sim: &Simulator, reason: &str) -> i32 {
    sim.game
        .systems
        .diplomacy
        .grievances
        .iter()
        .filter(|g| g.victim == PlayerId(1) && g.offender == PlayerId(0) && g.reason == reason)
        .map(|g| g.remaining)
        .sum()
}
#[test]
fn declaration_keeps_surprise_identity_and_movement_callback() {
    for (cyrus, expected) in [(true, 100), (false, 150)] {
        let (mut sim, _, unit) = fixture(cyrus);
        declare(&mut sim);
        assert_eq!(balance(&sim), expected);
        assert_eq!(
            sim.game.systems.diplomacy.wars[&Diplomacy::key(PlayerId(0), PlayerId(1))].casus_belli,
            CasusBelli::Surprise
        );
        assert_eq!(
            c6_sim::civilization::complete::movement_bonus(&sim.rules, &sim.game, unit),
            if cyrus { 2 } else { 0 }
        );
        if cyrus {
            assert_eq!(
                sim.game.systems.civilization.players[&PlayerId(0)].movement_until,
                20
            );
        }
    }
}
#[test]
fn combat_capture_then_raze_uses_formal_cost_and_occupation_credit() {
    for (cyrus, declaration, occupied, total) in [(true, 100, 20, 60), (false, 150, 30, 90)] {
        let (mut sim, city, unit) = fixture(cyrus);
        declare(&mut sim);
        capture(&mut sim, city, unit);
        assert_eq!(event_cost(&sim, "city occupied"), occupied);
        assert_eq!(
            sim.game.systems.diplomacy.occupations[&city].grievances,
            occupied
        );
        sim.execute(
            PlayerId(0),
            Command::System(SystemCommand::ResolveCapturedCity {
                city,
                disposition: CaptureDisposition::Raze,
            }),
        )
        .unwrap();
        assert!(!sim.game.cities.contains(city));
        assert_eq!(balance(&sim), declaration + total);
        assert!(!sim.game.systems.diplomacy.occupations.contains_key(&city));
    }
}
#[test]
fn liberation_keeps_existing_reduction_after_normalized_capture() {
    for (cyrus, declaration, occupied) in [(true, 100, 20), (false, 150, 30)] {
        let (mut sim, city, unit) = fixture(cyrus);
        declare(&mut sim);
        capture(&mut sim, city, unit);
        assert_eq!(balance(&sim), declaration + occupied);
        sim.execute(
            PlayerId(0),
            Command::System(SystemCommand::ResolveCapturedCity {
                city,
                disposition: CaptureDisposition::Liberate,
            }),
        )
        .unwrap();
        assert_eq!(sim.game.cities.get(city).unwrap().owner, PlayerId(1));
        // Existing approximation reduces each grievance event by population * 5.
        assert_eq!(balance(&sim), declaration - 20 + (occupied - 20).max(0));
        assert!(!sim.game.systems.diplomacy.occupations.contains_key(&city));
    }
}
#[test]
fn raw_surprise_snapshot_uses_current_identity_for_future_capture_penalties() {
    let (mut sim, city, unit) = fixture(false);
    declare(&mut sim);
    sim.game.players.get_mut(PlayerId(0)).unwrap().civilization = "persia".into();
    sim.game.players.get_mut(PlayerId(0)).unwrap().leader = "cyrus".into();
    let json = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    capture(&mut restored, city, unit);
    assert_eq!(event_cost(&restored, "city occupied"), 20);
    assert_eq!(event_cost(&restored, "war declaration"), 150);
    assert_eq!(
        restored.game.systems.diplomacy.wars[&Diplomacy::key(PlayerId(0), PlayerId(1))].casus_belli,
        CasusBelli::Surprise
    );
}
#[test]
fn penalty_normalization_uses_captor_not_opponent_identity() {
    let (mut sim, city, _) = fixture(false);
    sim.game.players.get_mut(PlayerId(1)).unwrap().civilization = "persia".into();
    sim.game.players.get_mut(PlayerId(1)).unwrap().leader = "cyrus".into();
    sim.game.systems.diplomacy.wars.insert(
        Diplomacy::key(PlayerId(0), PlayerId(1)),
        d::War {
            aggressor: PlayerId(1),
            started: 10,
            casus_belli: CasusBelli::Surprise,
        },
    );
    d::record_city_capture(&mut sim.game, PlayerId(0), city, PlayerId(1), false);
    assert_eq!(balance(&sim), 37);
}

#[test]
fn formal_and_advanced_war_penalties_are_unchanged_for_cyrus() {
    let (sim, _, _) = fixture(true);
    for cause in [
        CasusBelli::Formal,
        CasusBelli::HolyWar,
        CasusBelli::Liberation,
        CasusBelli::Reconquest,
        CasusBelli::Protectorate,
        CasusBelli::Colonial,
        CasusBelli::TerritorialExpansion,
        CasusBelli::GoldenAge,
        CasusBelli::Retribution,
        CasusBelli::Ideological,
    ] {
        assert_eq!(
            c6_sim::civilization::complete::effective_war_penalties(&sim.game, PlayerId(0), cause),
            cause
        );
    }
}

#[test]
fn peace_ceding_retains_normalized_occupation_cost() {
    for (cyrus, declaration, occupied) in [(true, 100, 20), (false, 150, 30)] {
        let (mut sim, city, unit) = fixture(cyrus);
        declare(&mut sim);
        capture(&mut sim, city, unit);
        sim.execute(
            PlayerId(0),
            Command::System(SystemCommand::ResolveCapturedCity {
                city,
                disposition: CaptureDisposition::Keep,
            }),
        )
        .unwrap();
        sim.game.turn += 10;
        let terms = d::Terms {
            peace: true,
            ..Default::default()
        };
        d::apply_checked(
            &sim.rules,
            &mut sim.game,
            PlayerId(0),
            d::Command::Propose {
                target: PlayerId(1),
                give: terms.clone(),
                receive: terms,
                duration: 10,
            },
        )
        .unwrap();
        d::apply_checked(
            &sim.rules,
            &mut sim.game,
            PlayerId(1),
            d::Command::Respond {
                offer: 0,
                accept: true,
            },
        )
        .unwrap();
        assert_eq!(balance(&sim), declaration + occupied * 2);
        assert_eq!(event_cost(&sim, "city ceded at peace"), occupied);
        assert!(!sim.game.systems.diplomacy.occupations.contains_key(&city));
    }
}
