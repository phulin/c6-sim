use c6_sim::{
    Simulator,
    engine::Command,
    ids::*,
    setup::{GameConfig, new_game},
    validation::validate_game,
};
use serde_json::Value;
use std::sync::Arc;

fn simulator() -> Simulator {
    let rules = Arc::new(c6_sim::content::stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            seed: 7,
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 1,
            barbarians: true,
            turn_limit: 20,
        },
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}
fn reject(mut change: impl FnMut(&mut Value)) {
    let sim = simulator();
    let mut value: Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    change(&mut value);
    let json = value.to_string();
    let result = std::panic::catch_unwind(|| Simulator::from_snapshot_json(sim.rules, &json));
    assert!(result.is_ok(), "malformed import panicked");
    assert!(result.unwrap().is_err(), "malformed snapshot was accepted");
}

#[test]
fn malformed_board_and_identity_rejected_without_panicking() {
    reject(|v| v["game"]["board"]["width"] = 0.into());
    reject(|v| v["game"]["board"]["height"] = 0.into());
    reject(|v| v["game"]["board"]["width"] = u32::MAX.into());
    reject(|v| {
        v["game"]["board"]["plots"].as_array_mut().unwrap().pop();
    });
    reject(|v| v["game"]["schema_version"] = 0.into());
    reject(|v| v["game"]["ruleset_id"] = "other".into());
    reject(|v| v["game"]["board"]["river_edges"] = serde_json::json!([[1, 0]]));
    reject(|v| v["game"]["board"]["river_edges"] = serde_json::json!([[0, 300]]));
    reject(|v| {
        let p = &mut v["game"]["board"]["plots"][0]["river"];
        *p = (!p.as_bool().unwrap()).into();
    });
}

#[test]
fn malformed_membership_and_dangling_references_rejected() {
    reject(|v| v["game"]["active_player"] = 999.into());
    reject(|v| v["game"]["players"]["slots"][0]["alive"] = false.into());
    reject(|v| v["game"]["players"]["slots"][0]["units"] = serde_json::json!([0, 0, 1]));
    reject(|v| v["game"]["players"]["slots"][0]["units"] = serde_json::json!([0]));
    reject(|v| v["game"]["units"]["slots"][0]["plot"] = 999999.into());
    reject(|v| v["game"]["units"]["slots"][0]["owner"] = 999.into());
    reject(|v| v["game"]["units"]["slots"][0]["kind"] = "unknown".into());
    reject(|v| v["game"]["units"]["slots"][0]["hp"] = (-1).into());
    reject(|v| v["game"]["cities"]["slots"][0]["districts"] = serde_json::json!([]));
    reject(|v| v["game"]["cities"]["slots"][0]["territory"] = serde_json::json!([]));
    reject(|v| v["game"]["cities"]["slots"][0]["worked_plots"] = serde_json::json!([999999]));
    reject(|v| {
        v["game"]["cities"]["slots"][0]["production"] = serde_json::json!({"Building":"unknown"})
    });
    reject(|v| v["game"]["districts"]["slots"][0]["city"] = 999.into());
    reject(|v| v["game"]["players"]["slots"][0]["researching"] = "unknown".into());
    reject(|v| v["game"]["players"]["slots"][0]["religion"] = 999.into());
    reject(|v| v["game"]["players"]["slots"][0]["visible"] = serde_json::json!([999999]));
    reject(|v| v["game"]["phase"] = "Finished".into());
    reject(
        |v| v["game"]["systems"]["proposals"] = serde_json::json!([{"proposer":0,"target":999,"gold":1,"open_borders":false,"peace":false,"expires":10,"resolved":false}]),
    );
}

#[test]
fn generated_and_executed_states_roundtrip() {
    let mut sim = simulator();
    for _ in 0..80 {
        validate_game(&sim.rules, &sim.game).unwrap();
        sim = Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap())
            .unwrap();
        let decision = sim.decision();
        let priority = |c: &Command| match c {
            Command::FoundCity { .. } => 0,
            Command::ChooseResearch { .. }
                if sim
                    .game
                    .players
                    .get(decision.player)
                    .unwrap()
                    .researching
                    .is_none() =>
            {
                1
            }
            Command::ChooseCivic { .. }
                if sim
                    .game
                    .players
                    .get(decision.player)
                    .unwrap()
                    .civic
                    .is_none() =>
            {
                1
            }
            Command::SetProduction { city, .. }
                if sim.game.cities.get(*city).unwrap().production.is_none() =>
            {
                2
            }
            Command::EndTurn => 3,
            _ => 10,
        };
        let command = decision.legal_commands.into_iter().min_by_key(priority);
        if let Some(c) = command {
            sim.execute(decision.player, c).unwrap();
        } else {
            break;
        }
    }
    validate_game(&sim.rules, &sim.game).unwrap();
    assert!(!sim.game.cities.is_empty());
    assert!(sim.game.turn > 1);
}

#[test]
fn stores_ownership_and_stale_memories_are_distinct() {
    let mut sim = simulator();
    let unit = UnitId(0);
    let plot = sim.game.units.get(unit).unwrap().plot;
    // Frozen knowledge deliberately keeps an old reference while live state changes.
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .known_plots
        .get_mut(&plot)
        .unwrap()
        .city = Some(CityId(999));
    validate_game(&sim.rules, &sim.game).unwrap();
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .retain(|id| *id != unit);
    assert!(validate_game(&sim.rules, &sim.game).is_err());
}

#[test]
fn invalid_rules_fail_at_constructor_boundary() {
    let sim = simulator();
    let mut rules = (*sim.rules).clone();
    rules.units.remove("settler");
    assert!(Simulator::new(Arc::new(rules), sim.game.clone()).is_err());
    let mut rules = (*sim.rules).clone();
    rules.buildings.values_mut().next().unwrap().district = "missing".into();
    assert!(Simulator::new(Arc::new(rules), sim.game).is_err());
}

#[test]
fn placed_wonders_require_consistent_unique_city_links() {
    let mut sim = simulator();
    let (city_id, city) = sim.game.cities.iter().next().unwrap();
    let plot = *city.territory.iter().find(|&&p| p != city.plot).unwrap();
    let other = *city
        .territory
        .iter()
        .find(|&&p| p != plot && p != city.plot)
        .unwrap();
    let kind = sim.rules.wonders.keys().next().unwrap().clone();
    sim.game.board.get_mut(plot).unwrap().wonder = Some(kind.clone());
    sim.game.world.wonders.insert(kind.clone(), city_id);
    validate_game(&sim.rules, &sim.game).unwrap();
    let json = sim.snapshot_json().unwrap();
    Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();

    // A remembered wonder can outlive its old owner and live world reference.
    let player = sim.game.active_player;
    let mut memory = sim.game.board.get(plot).unwrap().clone();
    memory.owner = Some(PlayerId(999));
    sim.game
        .players
        .get_mut(player)
        .unwrap()
        .known_plots
        .insert(plot, memory);
    validate_game(&sim.rules, &sim.game).unwrap();

    let mut game = sim.game.clone();
    game.board.get_mut(plot).unwrap().wonder = None;
    game.world.wonders.remove(&kind);
    validate_game(&sim.rules, &game).unwrap();

    let mut game = sim.game.clone();
    game.board.get_mut(other).unwrap().wonder = Some(kind.clone());
    assert!(validate_game(&sim.rules, &game).is_err());
    let mut game = sim.game.clone();
    game.world.wonders.remove(&kind);
    assert!(validate_game(&sim.rules, &game).is_err());
    let mut game = sim.game.clone();
    game.board.get_mut(plot).unwrap().wonder = None;
    assert!(validate_game(&sim.rules, &game).is_err());
    let mut game = sim.game.clone();
    game.world.wonders.insert(kind.clone(), CityId(999));
    assert!(validate_game(&sim.rules, &game).is_err());
    let mut game = sim.game.clone();
    game.board.get_mut(plot).unwrap().owner = Some(PlayerId(0));
    assert!(validate_game(&sim.rules, &game).is_err());
    let mut game = sim.game.clone();
    game.board.get_mut(plot).unwrap().wonder = Some("unknown".into());
    assert!(validate_game(&sim.rules, &game).is_err());
    let mut game = sim.game.clone();
    game.board.get_mut(plot).unwrap().wonder = None;
    game.board.get_mut(plot).unwrap().improvement = Some(c6_sim::model::Improvement {
        kind: format!("wonder:{kind}"),
        pillaged: false,
    });
    assert!(validate_game(&sim.rules, &game).is_err());
}

#[test]
fn no_surviving_major_is_a_terminal_snapshot_without_a_winner() {
    use c6_sim::model::{Phase, PlayerKind};
    let mut sim = simulator();
    let majors: Vec<_> = sim
        .game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
        .map(|(id, _)| id)
        .collect();
    for id in majors {
        let units = std::mem::take(&mut sim.game.players.get_mut(id).unwrap().units);
        for unit in units {
            sim.game.units.remove(unit);
        }
        sim.game.players.get_mut(id).unwrap().alive = false;
    }
    sim.game.active_player = sim
        .game
        .players
        .iter()
        .find(|(_, p)| p.alive)
        .map(|(id, _)| id)
        .unwrap();
    assert!(validate_game(&sim.rules, &sim.game).is_err());
    sim.game.phase = Phase::Finished;
    validate_game(&sim.rules, &sim.game).unwrap();
    let restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(restored.game.phase, Phase::Finished);
    assert!(restored.game.world.winner.is_none());
    assert!(restored.decision().legal_commands.is_empty());

    sim.game.players.get_mut(PlayerId(0)).unwrap().alive = true;
    assert!(validate_game(&sim.rules, &sim.game).is_err());
}
