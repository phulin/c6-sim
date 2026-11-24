use super::owner_activation;
use c6_sim::{
    Command, Simulator,
    city_economy::{self, HappinessLevel},
    diplomacy,
    engine::transfer_city,
    environment::DisasterIntensity,
    ids::{CityId, PlayerId, UnitId},
    model::{City, PlayerKind, Production, Unit},
    npc, query,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    systems::{CaptureDisposition, PendingCapture, SystemCommand},
};
use std::sync::Arc;

const OWNER: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);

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

#[test]
fn sustained_unrest_and_revolt_leave_barbarian_units_and_gameplay_rng_unchanged() {
    for speed in [
        GameSpeed::Online,
        GameSpeed::Quick,
        GameSpeed::Standard,
        GameSpeed::Epic,
        GameSpeed::Marathon,
    ] {
        for (balance, happiness) in [
            (-5, HappinessLevel::Unrest),
            (-6, HappinessLevel::Unrest),
            (-7, HappinessLevel::Revolt),
        ] {
            let (mut sim, city) = fixture(true, speed);
            // Let Barbarian research synchronize before applying the amenity penalty.
            assert!(npc::on_round(&sim.rules, &mut sim.game).is_empty());
            set_balance(&mut sim, city, balance);
            assert_eq!(query::happiness(&sim.rules, &sim.game, city), happiness);
            let state = sim.game.cities.get(city).unwrap();
            assert!(state.territory.iter().any(|&plot| {
                plot != state.plot
                    && sim
                        .game
                        .board
                        .get(plot)
                        .is_some_and(query::is_passable_land)
                    && c6_sim::geography::passable(&sim.game, plot)
                    && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
            }));
            let (barbarian_id, barbarian) = sim
                .game
                .players
                .iter()
                .find(|(_, player)| player.kind == PlayerKind::Barbarian)
                .unwrap();
            assert!(barbarian.alive);
            let units = barbarian.units.clone();
            let rng = sim.game.rng.gameplay.clone();

            // Thirty rounds exceed even the old 24-round Marathon Unrest interval.
            for _ in 0..30 {
                sim.game.turn += 1;
                assert!(npc::on_round(&sim.rules, &mut sim.game).is_empty());
                assert_eq!(sim.game.players.get(barbarian_id).unwrap().units, units);
                assert_eq!(sim.game.rng.gameplay, rng);
            }
        }
    }
}

#[test]
fn unrest_and_revolt_apply_loyalty_growth_and_yield_penalties() {
    let (mut control, city) = fixture(true, GameSpeed::Standard);
    set_balance(&mut control, city, 0);
    control.game.cities.get_mut(city).unwrap().set_loyalty(60);
    let baseline = control.snapshot_json().unwrap();
    let content_yields = query::city_yields(&control.rules, &control.game, city);
    owner_activation::next_activation(&mut control, OWNER);
    let content_loyalty = control.game.cities.get(city).unwrap().loyalty_units();
    let mut previous_production = content_yields.production;
    for balance in [-5, -7] {
        let mut severe = Simulator::from_snapshot_json(control.rules.clone(), &baseline).unwrap();
        set_balance(&mut severe, city, balance);
        let yields = query::city_yields(&severe.rules, &severe.game, city);
        assert_eq!(yields.food, content_yields.food);
        assert!(yields.production < previous_production);
        previous_production = yields.production;
        assert_eq!(
            city_economy::growth_percent(&severe.rules, &severe.game, city),
            0
        );
        assert_eq!(
            diplomacy::loyalty_breakdown(&severe.rules, &severe.game, city).happiness,
            -6
        );

        owner_activation::next_activation(&mut severe, OWNER);
        let state = severe.game.cities.get(city).unwrap();
        assert_eq!(state.owner, OWNER);
        assert_eq!(
            content_loyalty - state.loyalty_units(),
            6 * City::LOYALTY_SCALE
        );
    }
}

#[test]
fn obsolete_amenity_rebel_timer_is_ignored_when_deserializing_city_state() {
    let (mut sim, city) = fixture(true, GameSpeed::Standard);
    set_balance(&mut sim, city, -7);
    let clean = sim.snapshot_json().unwrap();
    let mut with_timer: serde_json::Value = serde_json::from_str(&clean).unwrap();
    with_timer["game"]["cities"]["slots"][city.0 as usize]["amenity_rebel_rounds"] =
        u32::MAX.into();

    let resumed =
        Simulator::from_snapshot_json(sim.rules.clone(), &with_timer.to_string()).unwrap();
    assert_eq!(resumed.snapshot_json().unwrap(), clean);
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
fn ownership_transfer_and_raze_clear_war_weariness_amenity_losses() {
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
    sim.game
        .systems
        .diplomacy
        .weariness_city_losses
        .insert(city, 1);
    transfer_city(&sim.rules, &mut sim.game, city, RIVAL).unwrap();
    assert_eq!(diplomacy::war_weariness_city_amenities(&sim.game, city), 0);

    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .owner_before_occupation = Some(OWNER);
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
    let saved = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    assert!(!restored.game.cities.contains(city));
}
