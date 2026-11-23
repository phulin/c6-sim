use c6_sim::{
    Command, MovementPoints, Simulator, engine,
    ids::{CityId, PlayerId, PlotId},
    model::Unit,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::{CaptureDisposition, PendingCapture, SystemCommand},
};
use std::sync::Arc;

const DONOR: PlayerId = PlayerId(0);
const RECIPIENT: PlayerId = PlayerId(1);

fn fixture() -> Simulator {
    let mut rules = Ruleset::stock();
    rules.resources.get_mut("diamonds").unwrap().amenity_cities = 1;
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            natural_wonder_pool: Some(vec![]),
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    Simulator::new(Arc::new(rules), game).unwrap()
}

fn found(sim: &mut Simulator, actor: PlayerId) -> CityId {
    sim.game.active_player = actor;
    let settler = sim.game.units.insert(Unit {
        owner: actor,
        kind: "settler".into(),
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Unit::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(settler);
    let command = Command::FoundCity {
        settler,
        name: format!("Settlement {}", settler.0),
    };
    let plot = (0..sim.game.board.width * sim.game.board.height)
        .map(PlotId)
        .find(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            if tile.resource.is_some() || sim.game.units.iter().any(|(_, u)| u.plot == plot) {
                return false;
            }
            sim.game.units.get_mut(settler).unwrap().plot = plot;
            sim.validate(actor, &command).is_ok()
        })
        .expect("available settlement plot");
    sim.execute(actor, command).unwrap();
    sim.game.board.get(plot).unwrap().city.unwrap()
}

fn raze_captured(sim: &mut Simulator, city: CityId, captor: PlayerId, previous_owner: PlayerId) {
    sim.game.active_player = captor;
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .owner_before_occupation = Some(previous_owner);
    sim.game.systems.pending_captures.insert(
        city,
        PendingCapture {
            captor,
            previous_owner,
        },
    );
    sim.execute(
        captor,
        Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Raze,
        }),
    )
    .unwrap();
}

#[test]
fn founding_reuses_most_recent_vacancy_across_snapshot_replay() {
    let mut sim = fixture();
    crate::disable_domination(&mut sim.game);
    sim.game.systems.luxury_amenities = None;
    let [capital, second, third, fourth] = [(); 4].map(|()| found(&mut sim, DONOR));
    for removed in [second, fourth] {
        engine::transfer_city(&sim.rules, &mut sim.game, removed, RECIPIENT).unwrap();
        raze_captured(&mut sim, removed, RECIPIENT, DONOR);
    }
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for replay in [&mut sim, &mut restored] {
        let first_replacement = found(replay, DONOR);
        assert_eq!(
            replay.game.players.get(DONOR).unwrap().cities,
            [capital, third, first_replacement]
        );
        let second_replacement = found(replay, DONOR);
        let expected = [capital, second_replacement, third, first_replacement];
        assert_eq!(replay.game.players.get(DONOR).unwrap().cities, expected);
        assert!(first_replacement > fourth && second_replacement > first_replacement);

        // The Palace puts the capital ahead on Amenities. The three equally
        // needy cities compete for a grant that supplies only one of them.
        let balance = |sim: &Simulator, city| query::amenities(&sim.rules, &sim.game, city);
        assert_eq!(balance(replay, second_replacement), balance(replay, third));
        assert_eq!(balance(replay, third), balance(replay, first_replacement));
        assert!(balance(replay, capital) > balance(replay, third));
        replay
            .game
            .players
            .get_mut(DONOR)
            .unwrap()
            .resources
            .insert("diamonds".into(), 1);
        assert_eq!(
            expected.map(|city| query::luxury_amenities(&replay.rules, &replay.game, city)),
            [0, 1, 0, 0]
        );
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
}

#[test]
fn ownership_transfer_uses_the_recipients_slot_and_frees_the_donors_slot() {
    let mut sim = fixture();
    let [capital, second, captured, fourth] = [(); 4].map(|()| found(&mut sim, DONOR));
    let [recipient_capital, removed, recipient_third] =
        [(); 3].map(|()| found(&mut sim, RECIPIENT));
    engine::transfer_city(&sim.rules, &mut sim.game, removed, DONOR).unwrap();
    raze_captured(&mut sim, removed, DONOR, RECIPIENT);
    engine::transfer_city(&sim.rules, &mut sim.game, captured, RECIPIENT).unwrap();
    assert_eq!(sim.game.cities.get(captured).unwrap().owner, RECIPIENT);
    assert_eq!(
        sim.game.players.get(RECIPIENT).unwrap().cities,
        [recipient_capital, captured, recipient_third]
    );
    let replacement = found(&mut sim, DONOR);
    assert_eq!(
        sim.game.players.get(DONOR).unwrap().cities,
        [capital, second, replacement, fourth]
    );
    raze_captured(&mut sim, captured, RECIPIENT, DONOR);
    let successor = found(&mut sim, RECIPIENT);
    assert_eq!(
        sim.game.players.get(RECIPIENT).unwrap().cities,
        [recipient_capital, successor, recipient_third]
    );
}

#[test]
fn snapshots_reject_missing_duplicate_or_out_of_range_city_slots() {
    let sim = fixture();
    let snapshot: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    for invalid_slots in [None, Some(vec![0, 0]), Some(vec![1])] {
        let mut corrupted = snapshot.clone();
        let player = &mut corrupted["game"]["players"]["slots"][0];
        if let Some(slots) = invalid_slots {
            player["free_city_slots"] = serde_json::json!(slots);
        } else {
            player.as_object_mut().unwrap().remove("free_city_slots");
        }
        assert!(Simulator::from_snapshot_json(sim.rules.clone(), &corrupted.to_string()).is_err());
    }
}
