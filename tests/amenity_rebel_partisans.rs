use super::owner_activation;
use c6_sim::{
    Command, Simulator,
    city_economy::HappinessLevel,
    diplomacy,
    engine::{Report, transfer_city},
    environment::DisasterIntensity,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{PlayerKind, Production, Terrain, Unit},
    npc, query,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    systems::{self, CaptureDisposition, PendingCapture, SystemCommand},
};
use std::sync::Arc;

const OWNER: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const BARBARIAN: PlayerId = PlayerId(2);

fn fixture(barbarians: bool, speed: GameSpeed) -> (Simulator, CityId) {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            tribal_villages: false,
            disaster_intensity: DisasterIntensity::Minimal,
            game_speed: speed,
            barbarians,
            ..Default::default()
        },
    )
    .unwrap();
    for plot in game.world.camps.keys().copied().collect::<Vec<_>>() {
        npc::remove_camp(&mut game, plot);
    }
    game.systems.npc.spawn_new_camps = false;
    let settler = game
        .units
        .iter()
        .find(|(_, u)| u.owner == OWNER && u.kind == "settler")
        .unwrap()
        .0;
    let mut sim = Simulator::new(rules, game).unwrap();
    let city = found_city(&mut sim, settler);
    (sim, city)
}

fn found_city(sim: &mut Simulator, settler: UnitId) -> CityId {
    sim.execute(
        OWNER,
        Command::FoundCity {
            settler,
            name: "Test City".into(),
        },
    )
    .unwrap();
    *sim.game.players.get(OWNER).unwrap().cities.last().unwrap()
}

fn set_balance(sim: &mut Simulator, city: CityId, balance: i32) {
    let current = query::amenities(&sim.rules, &sim.game, city);
    sim.game.cities.get_mut(city).unwrap().amenities_bonus += balance - current;
    assert_eq!(query::amenities(&sim.rules, &sim.game, city), balance);
}

fn elapsed(sim: &Simulator, city: CityId) -> u32 {
    sim.game.cities.get(city).unwrap().amenity_rebel_rounds
}

fn npc_round(sim: &mut Simulator) -> Vec<String> {
    sim.game.turn += 1;
    npc::on_round(&sim.rules, &mut sim.game)
}

fn rebels(sim: &Simulator, city: CityId) -> Vec<(UnitId, PlotId)> {
    let territory = &sim.game.cities.get(city).unwrap().territory;
    sim.game
        .units
        .iter()
        .filter(|(_, unit)| unit.owner == BARBARIAN && territory.contains(&unit.plot))
        .map(|(id, unit)| (id, unit.plot))
        .collect()
}

fn command_end_turn(sim: &mut Simulator) -> Report {
    sim.execute(sim.game.active_player, Command::EndTurn)
        .unwrap()
}

#[test]
fn unrest_and_revolt_spawn_repeated_waves_in_nearest_stable_order() {
    let (mut sim, city) = fixture(true, GameSpeed::Standard);
    let state = sim.game.cities.get(city).unwrap();
    let mut suitable: Vec<_> = state
        .territory
        .iter()
        .copied()
        .filter(|&plot| {
            plot != state.plot
                && query::is_passable_land(sim.game.board.get(plot).unwrap())
                && c6_sim::geography::natural_wonder_at(&sim.game, plot).is_none()
                && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .collect();
    suitable.sort_by_key(|&plot| (sim.game.board.distance(state.plot, plot), plot));
    assert!(suitable.len() >= 3);
    let rng = sim.game.rng.clone();
    set_balance(&mut sim, city, -5);
    for round in 1..8 {
        assert!(npc_round(&mut sim).is_empty());
        assert_eq!(elapsed(&sim, city), round);
    }
    assert_eq!(npc_round(&mut sim).len(), 1);
    assert_eq!(elapsed(&sim, city), 0);
    assert_eq!(rebels(&sim, city)[0].1, suitable[0]);
    assert_eq!(rebels(&sim, city).len(), 1);

    set_balance(&mut sim, city, -7);
    for round in 1..4 {
        assert!(npc_round(&mut sim).is_empty());
        assert_eq!(elapsed(&sim, city), round);
    }
    assert_eq!(npc_round(&mut sim).len(), 1);
    let rebels = rebels(&sim, city);
    assert_eq!(
        rebels.iter().map(|&(_, plot)| plot).collect::<Vec<_>>(),
        suitable[..3]
    );
    assert!(rebels.iter().all(|&(id, _)| {
        sim.game.units.get(id).unwrap().kind == "spearman"
            && sim.game.players.get(BARBARIAN).unwrap().units.contains(&id)
            && !sim.game.systems.npc.units.contains_key(&id)
    }));
    assert!(systems::is_at_war(&sim.game, BARBARIAN, OWNER));
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn recovery_clears_elapsed_rounds_and_current_severe_band_sets_the_interval() {
    let (mut sim, city) = fixture(true, GameSpeed::Standard);
    set_balance(&mut sim, city, -7);
    for _ in 0..3 {
        assert!(npc_round(&mut sim).is_empty());
    }
    assert_eq!(elapsed(&sim, city), 3);
    set_balance(&mut sim, city, -4);
    assert!(npc_round(&mut sim).is_empty());
    assert_eq!(elapsed(&sim, city), 0);
    set_balance(&mut sim, city, -6);
    for _ in 0..3 {
        assert!(npc_round(&mut sim).is_empty());
    }
    set_balance(&mut sim, city, -7);
    assert_eq!(npc_round(&mut sim).len(), 1);
    assert_eq!(rebels(&sim, city).len(), 2);
}

#[test]
fn blocked_wave_retries_and_no_barbarians_never_creates_a_faction() {
    let (mut sim, city) = fixture(true, GameSpeed::Standard);
    let state = sim.game.cities.get(city).unwrap();
    let territory = state.territory.clone();
    let center = state.plot;
    let reopened = territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != center
                && c6_sim::geography::natural_wonder_at(&sim.game, plot).is_none()
                && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    for plot in territory.into_iter().filter(|&p| p != center) {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    }
    set_balance(&mut sim, city, -7);
    let rng = sim.game.rng.clone();
    for _ in 0..5 {
        assert!(npc_round(&mut sim).is_empty());
    }
    assert!(rebels(&sim, city).is_empty());
    assert!(elapsed(&sim, city) >= 4);
    assert_eq!(sim.game.rng, rng);
    sim.game.board.get_mut(reopened).unwrap().terrain = Terrain::Grassland;
    assert_eq!(npc_round(&mut sim).len(), 1);
    let rebels = rebels(&sim, city);
    assert_eq!(rebels.len(), 1);
    assert_eq!(rebels[0].1, reopened);
    assert_eq!(elapsed(&sim, city), 0);

    let (mut disabled, city) = fixture(false, GameSpeed::Standard);
    set_balance(&mut disabled, city, -7);
    let rng = disabled.game.rng.clone();
    for _ in 0..8 {
        assert!(npc_round(&mut disabled).is_empty());
    }
    assert!(
        disabled
            .game
            .players
            .iter()
            .all(|(_, player)| player.kind != PlayerKind::Barbarian)
    );
    assert_eq!(elapsed(&disabled, city), 0);
    assert_eq!(disabled.game.rng, rng);
}

#[test]
fn war_weariness_waves_use_the_round_boundary_and_survive_a_save() {
    let (mut sim, city) = fixture(true, GameSpeed::Quick);
    set_balance(&mut sim, city, -6);
    sim.game.players.get_mut(OWNER).unwrap().met.insert(RIVAL);
    sim.game.players.get_mut(RIVAL).unwrap().met.insert(OWNER);
    sim.game
        .systems
        .diplomacy
        .weariness_by_war
        .insert(diplomacy::directed_key(OWNER, RIVAL), 2_000);
    diplomacy::settle_war_weariness(&mut sim.game, OWNER);
    assert_eq!(
        query::happiness(&sim.rules, &sim.game, city),
        HappinessLevel::Revolt
    );
    // Quick scales four Standard rounds to three. Prepare the third check.
    for _ in 0..2 {
        assert!(npc_round(&mut sim).is_empty());
    }
    for actor in [OWNER, RIVAL] {
        assert_eq!(sim.game.active_player, actor);
        sim.execute(
            actor,
            Command::ChooseResearch {
                technology: "pottery".into(),
            },
        )
        .unwrap();
        sim.execute(
            actor,
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
            },
        )
        .unwrap();
        if actor == OWNER {
            sim.execute(
                actor,
                Command::SetProduction {
                    city,
                    production: Production::Building("monument".into()),
                },
            )
            .unwrap();
        }
        let report = command_end_turn(&mut sim);
        assert_eq!(report.round, 3);
        assert_eq!(elapsed(&sim, city), 2);
        assert!(rebels(&sim, city).is_empty());
    }
    assert_eq!(sim.game.active_player, BARBARIAN);
    let saved = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    let report = command_end_turn(&mut sim);
    assert_eq!(report.round, 4);
    assert_eq!(sim.game.active_player, OWNER);
    assert_eq!(
        sim.game.systems.diplomacy.weariness_by_war[&diplomacy::directed_key(OWNER, RIVAL)],
        1_600
    );
    assert!(
        report
            .events
            .iter()
            .any(|event| event.contains("Rebel partisans"))
    );
    assert_eq!(rebels(&sim, city).len(), 2);
    assert_eq!(elapsed(&sim, city), 0);
    assert_eq!(command_end_turn(&mut resumed).events, report.events);
    assert_eq!(
        resumed.snapshot_json().unwrap(),
        sim.snapshot_json().unwrap()
    );
}

#[test]
fn city_production_uses_war_weariness_from_the_current_activation() {
    let (mut control, city) = fixture(false, GameSpeed::Standard);
    set_balance(&mut control, city, 0);
    let order = Production::Building("monument".into());
    control
        .execute(
            OWNER,
            Command::SetProduction {
                city,
                production: order.clone(),
            },
        )
        .unwrap();
    let mut weary =
        Simulator::from_snapshot_json(control.rules.clone(), &control.snapshot_json().unwrap())
            .unwrap();
    weary.game.players.get_mut(OWNER).unwrap().met.insert(RIVAL);
    weary.game.players.get_mut(RIVAL).unwrap().met.insert(OWNER);
    let key = diplomacy::directed_key(OWNER, RIVAL);
    weary
        .game
        .systems
        .diplomacy
        .weariness_by_war
        .insert(key, 600);
    assert_eq!(
        diplomacy::war_weariness_city_amenities(&weary.game, city),
        0
    );
    assert_eq!(
        query::city_yields(&control.rules, &control.game, city).production,
        query::city_yields(&weary.rules, &weary.game, city).production
    );

    owner_activation::next_activation(&mut control, OWNER);
    owner_activation::next_activation(&mut weary, OWNER);

    assert_eq!(weary.game.systems.diplomacy.weariness_by_war[&key], 400);
    assert_eq!(
        diplomacy::war_weariness_city_amenities(&weary.game, city),
        -1
    );
    let invested = |sim: &Simulator| {
        sim.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&order)
    };
    assert!(invested(&weary) > 0);
    assert!(invested(&weary) < invested(&control));
}

#[test]
fn ownership_transfer_resets_elapsed_rounds_and_raze_removes_them() {
    let (mut sim, capital) = fixture(true, GameSpeed::Standard);
    let center = sim.game.cities.get(capital).unwrap().plot;
    let plot = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            sim.game.board.distance(center, plot).unwrap() >= 4
                && sim
                    .game
                    .board
                    .get(plot)
                    .is_some_and(query::is_passable_land)
                && c6_sim::geography::natural_wonder_at(&sim.game, plot).is_none()
                && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    let settler = sim.game.units.insert(Unit {
        owner: OWNER,
        kind: "settler".into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(sim.rules.units["settler"].movement),
        ..Default::default()
    });
    sim.game.players.get_mut(OWNER).unwrap().units.push(settler);
    let city = found_city(&mut sim, settler);
    set_balance(&mut sim, city, -7);
    for _ in 0..3 {
        assert!(npc_round(&mut sim).is_empty());
    }
    assert_eq!(elapsed(&sim, city), 3);
    sim.game
        .systems
        .diplomacy
        .weariness_city_losses
        .insert(city, 1);
    transfer_city(&sim.rules, &mut sim.game, city, RIVAL).unwrap();
    assert_eq!(diplomacy::war_weariness_city_amenities(&sim.game, city), 0);
    assert_eq!(elapsed(&sim, city), 0);
    set_balance(&mut sim, city, -7);
    assert!(npc_round(&mut sim).is_empty());
    assert_eq!(elapsed(&sim, city), 1);

    sim.game.systems.pending_captures.insert(
        city,
        PendingCapture {
            captor: RIVAL,
            previous_owner: OWNER,
        },
    );
    sim.game.active_player = RIVAL;
    sim.game
        .systems
        .diplomacy
        .weariness_city_losses
        .insert(city, 1);
    sim.execute(
        RIVAL,
        Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Raze,
        }),
    )
    .unwrap();
    assert!(!sim.game.cities.contains(city));
    assert!(
        !sim.game
            .systems
            .diplomacy
            .weariness_city_losses
            .contains_key(&city)
    );
    for _ in 0..4 {
        assert!(npc_round(&mut sim).is_empty());
    }
    let saved = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    assert!(!restored.game.cities.contains(city));
}
