//! Approximate public-rule bankruptcy, exercised through real EndTurn settlement.
use c6_sim::{
    engine::{Command, Simulator},
    ids::{PlayerId, PlotId, UnitId},
    model::{Production, Unit},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;
const OWNER: PlayerId = PlayerId(0);
fn fixture() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator { rules, game };
    for owner in [OWNER, PlayerId(1)] {
        sim.game.active_player = owner;
        let settler = sim
            .game
            .players
            .get(owner)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|id| sim.game.units.get(*id).unwrap().kind == "settler")
            .unwrap();
        sim.execute(
            owner,
            Command::FoundCity {
                settler,
                name: format!("City {}", owner.0),
            },
        )
        .unwrap();
        let city = sim.game.players.get(owner).unwrap().cities[0];
        sim.execute(
            owner,
            Command::SetProduction {
                city,
                production: Production::Unit("scout".into()),
            },
        )
        .unwrap();
        let player = sim.game.players.get_mut(owner).unwrap();
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
        player.units.clear();
    }
    sim.game.units = Default::default();
    sim.game.systems.environment.hazards.clear();
    sim.game.systems.geography = Default::default();
    sim.game.turn = 2;
    sim.game.active_player = OWNER;
    sim
}
fn add(sim: &mut Simulator, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    let movement = query::unit_stats(&sim.rules, &sim.game, id)
        .unwrap()
        .movement;
    sim.game.units.get_mut(id).unwrap().movement = movement;
    id
}
fn center(sim: &Simulator) -> PlotId {
    sim.game
        .cities
        .get(sim.game.players.get(OWNER).unwrap().cities[0])
        .unwrap()
        .plot
}

fn city(sim: &Simulator) -> c6_sim::ids::CityId {
    sim.game.players.get(OWNER).unwrap().cities[0]
}
fn income(sim: &Simulator) -> i32 {
    query::city_yields(&sim.rules, &sim.game, city(sim)).gold
}
fn end(sim: &mut Simulator) {
    sim.execute(OWNER, Command::EndTurn).unwrap();
}
fn set_cost(sim: &mut Simulator, kind: &str, value: i32) {
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(kind)
        .unwrap()
        .maintenance = value;
}

#[test]
fn exact_ten_gold_thresholds_and_savings_use_hundredths() {
    for (debt, expected) in [
        (999, 0),
        (1000, 1),
        (1001, 1),
        (1999, 1),
        (2000, 2),
        (2001, 2),
    ] {
        let mut sim = fixture();
        let plot = center(&sim);
        let first = add(&mut sim, OWNER, "warrior", plot);
        let second = add(&mut sim, OWNER, "scout", plot);
        let third = add(&mut sim, OWNER, "scout", plot);
        set_cost(&mut sim, "scout", 0);
        let cost = income(&sim) + debt;
        set_cost(&mut sim, "warrior", cost);
        sim.game.players.get_mut(OWNER).unwrap().gold = 0;
        let before = query::amenities(&sim.rules, &sim.game, city(&sim));
        end(&mut sim);
        assert_eq!(sim.game.players.get(OWNER).unwrap().gold, -debt);
        assert_eq!(
            query::amenities(&sim.rules, &sim.game, city(&sim)),
            before - expected
        );
        assert_eq!(sim.game.units.contains(first), expected == 0);
        assert_eq!(sim.game.units.contains(second), expected < 2);
        assert!(sim.game.units.contains(third));
    }
    let mut sim = fixture();
    let plot = center(&sim);
    let unit = add(&mut sim, OWNER, "warrior", plot);
    let cost = income(&sim) + 1000;
    set_cost(&mut sim, "warrior", cost);
    sim.game.players.get_mut(OWNER).unwrap().gold = 1001;
    end(&mut sim);
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold, 1);
    assert!(sim.game.units.contains(unit));
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 0);
}

#[test]
fn maintenance_uses_survivors_recovery_and_queries_are_pure() {
    let mut sim = fixture();
    let plot = center(&sim);
    let first = add(&mut sim, OWNER, "warrior", plot);
    let second = add(&mut sim, OWNER, "scout", plot);
    let cost = income(&sim) + 1000;
    set_cost(&mut sim, "warrior", cost);
    set_cost(&mut sim, "scout", 0);
    sim.game.units.get_mut(first).unwrap().hp = 20;
    sim.game.players.get_mut(OWNER).unwrap().gold = 0;
    end(&mut sim);
    assert!(!sim.game.units.contains(first));
    assert!(sim.game.units.contains(second));
    assert_eq!(
        c6_sim::unit_economy::total_gold_maintenance(&sim.rules, &sim.game, OWNER),
        0
    );
    let snapshot = sim.snapshot_json().unwrap();
    for _ in 0..5 {
        query::amenities(&sim.rules, &sim.game, city(&sim));
    }
    assert_eq!(snapshot, sim.snapshot_json().unwrap());
    let mut resumed = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for s in [&mut sim, &mut resumed] {
        s.game.players.get_mut(OWNER).unwrap().gold = -1;
        s.game.active_player = OWNER;
        end(s);
        assert!(s.game.players.get(OWNER).unwrap().gold >= 0);
        assert!(s.game.units.contains(second));
        assert_eq!(c6_sim::bankruptcy::amenity_penalty(&s.game, OWNER), 0);
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        resumed.snapshot_json().unwrap()
    );
}

#[test]
fn no_units_and_extreme_debt_are_bounded_and_not_forgiven() {
    let mut sim = fixture();
    sim.game.players.get_mut(OWNER).unwrap().gold = i32::MIN;
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 0);
    end(&mut sim);
    assert!(sim.game.players.get(OWNER).unwrap().gold < 0);
    assert!(sim.game.players.get(OWNER).unwrap().units.is_empty());
}

#[test]
fn recovering_old_debt_has_no_losses_and_positive_cash_suspends_penalty() {
    let mut sim = fixture();
    let plot = center(&sim);
    let unit = add(&mut sim, OWNER, "warrior", plot);
    set_cost(&mut sim, "warrior", 0);
    sim.game.players.get_mut(OWNER).unwrap().gold = -100_000;
    end(&mut sim);
    assert!(sim.game.players.get(OWNER).unwrap().gold < 0);
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 0);
    assert!(sim.game.units.contains(unit));

    let mut sim = fixture();
    let plot = center(&sim);
    add(&mut sim, OWNER, "warrior", plot);
    let cost = income(&sim) + 1000;
    set_cost(&mut sim, "warrior", cost);
    sim.game.players.get_mut(OWNER).unwrap().gold = 0;
    end(&mut sim);
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 1);
    sim.game.players.get_mut(OWNER).unwrap().gold = 1;
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 0);
}

#[test]
fn installment_debt_is_included_once_at_next_owners_settlement() {
    let mut sim = fixture();
    let plot = center(&sim);
    let first = add(&mut sim, OWNER, "warrior", plot);
    let second = add(&mut sim, OWNER, "scout", plot);
    set_cost(&mut sim, "warrior", 0);
    set_cost(&mut sim, "scout", 0);
    let payment = income(&sim) + 1000;
    sim.game
        .systems
        .diplomacy
        .treaties
        .push(c6_sim::diplomacy::Treaty {
            agreement: 0,
            from: OWNER,
            to: PlayerId(1),
            until: sim.game.turn + 1,
            terms: c6_sim::diplomacy::Terms {
                gold_per_turn: payment,
                ..Default::default()
            },
        });
    // Settle the other owner to reach the existing round payment checkpoint.
    sim.game.players.get_mut(OWNER).unwrap().gold = 0;
    sim.game.active_player = PlayerId(1);
    sim.execute(PlayerId(1), Command::EndTurn).unwrap();
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold, -payment);
    assert_eq!(
        sim.game.systems.bankruptcy.pending_installments[&OWNER],
        -i64::from(payment)
    );
    let saved = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    for s in [&mut sim, &mut resumed] {
        end(s);
        assert_eq!(s.game.players.get(OWNER).unwrap().gold, -1000);
        assert!(!s.game.units.contains(first));
        assert!(s.game.units.contains(second));
        assert!(
            !s.game
                .systems
                .bankruptcy
                .pending_installments
                .contains_key(&OWNER)
        );
        assert_eq!(c6_sim::bankruptcy::amenity_penalty(&s.game, OWNER), 1);
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        resumed.snapshot_json().unwrap()
    );
    sim.game.active_player = OWNER;
    end(&mut sim);
    assert!(sim.game.units.contains(second));
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 0);
}

#[test]
fn empty_military_roster_keeps_civilians_religion_support_and_debt() {
    let mut sim = fixture();
    let plot = center(&sim);
    let civilian = add(&mut sim, OWNER, "builder", plot);
    let support = add(&mut sim, OWNER, "battering_ram", plot);
    let religious = add(&mut sim, OWNER, "missionary", plot);
    for kind in ["builder", "battering_ram", "missionary"] {
        set_cost(&mut sim, kind, 0);
    }
    let district = sim.game.cities.get(city(&sim)).unwrap().districts[0];
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .extend(["monument".to_string()]);
    let cost = income(&sim) + 2000;
    Arc::make_mut(&mut sim.rules)
        .buildings
        .get_mut("monument")
        .unwrap()
        .maintenance = cost;
    sim.game.players.get_mut(OWNER).unwrap().gold = 0;
    end(&mut sim);
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold, -2000);
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 2);
    for id in [civilian, support, religious] {
        assert!(sim.game.units.contains(id));
    }
    assert!(sim.game.players.get(OWNER).unwrap().alive);
}

#[test]
fn downstream_tithe_income_precedes_bankruptcy() {
    let mut sim = fixture();
    let plot = center(&sim);
    let unit = add(&mut sim, OWNER, "warrior", plot);
    let city = city(&sim);
    let religion = sim.game.world.religions.insert(c6_sim::model::Religion {
        founder: OWNER,
        name: "Test".into(),
        beliefs: ["tithe".into()].into(),
        holy_city: Some(city),
    });
    sim.game.players.get_mut(OWNER).unwrap().religion = Some(religion);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .religion_followers
        .insert(religion, 1);
    let cost = income(&sim) + 1000;
    set_cost(&mut sim, "warrior", cost);
    sim.game.players.get_mut(OWNER).unwrap().gold = 0;
    end(&mut sim);
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold, -700);
    assert!(sim.game.units.contains(unit));
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 0);
}

#[test]
fn forced_loss_handles_damaged_levied_carrier_cargo_and_escorts() {
    let mut sim = fixture();
    let plot = center(&sim);
    let carrier = add(&mut sim, OWNER, "aircraft_carrier", plot);
    let fighter = add(&mut sim, OWNER, "fighter", plot);
    let military = add(&mut sim, OWNER, "warrior", plot);
    let builder = add(&mut sim, OWNER, "builder", plot);
    let city_state = sim.game.players.insert(c6_sim::model::Player {
        kind: c6_sim::model::PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .envoys
        .insert(city_state, 3);
    sim.game.units.get_mut(carrier).unwrap().hp = 40;
    sim.game.systems.air.aircraft.insert(
        fighter,
        c6_sim::air::Aircraft {
            base: c6_sim::air::Base::Carrier(carrier),
            patrol: Some(plot),
        },
    );
    sim.game
        .systems
        .diplomacy
        .levies
        .push(c6_sim::diplomacy::ArmyLevy {
            city_state,
            controller: OWNER,
            units: vec![carrier],
            expires: sim.game.turn + 30,
            paid: 0,
            returned: false,
        });
    sim.execute(
        OWNER,
        Command::System(c6_sim::systems::SystemCommand::Tactics(
            c6_sim::tactics::Command::LinkEscort {
                military,
                civilian: builder,
            },
        )),
    )
    .unwrap();
    set_cost(&mut sim, "fighter", 0);
    set_cost(&mut sim, "builder", 0);
    set_cost(&mut sim, "warrior", 0);
    let cost = income(&sim) + 2000;
    set_cost(&mut sim, "aircraft_carrier", cost);
    sim.game.players.get_mut(OWNER).unwrap().gold = 0;
    let rng = serde_json::to_string(&sim.game.rng).unwrap();
    end(&mut sim);
    assert!(!sim.game.units.contains(carrier));
    assert!(!sim.game.units.contains(fighter));
    assert!(!sim.game.units.contains(military));
    assert!(sim.game.units.contains(builder));
    assert!(!sim.game.systems.air.aircraft.contains_key(&fighter));
    assert!(sim.game.systems.diplomacy.levies[0].units.is_empty());
    assert_eq!(c6_sim::tactics::escort(&sim.game, builder), None);
    assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
}

#[test]
fn losing_last_cityless_major_unit_eliminates_before_next_activation() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator { rules, game };
    let roster = sim.game.players.get(OWNER).unwrap().units.clone();
    for id in roster {
        sim.game.units.remove(id);
    }
    sim.game.players.get_mut(OWNER).unwrap().units.clear();
    let unit = add(&mut sim, OWNER, "warrior", PlotId(0));
    set_cost(&mut sim, "warrior", 1000);
    sim.game.players.get_mut(OWNER).unwrap().research.selected = Some("pottery".into());
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .civic_research
        .selected = Some("code_of_laws".into());
    sim.game.players.get_mut(OWNER).unwrap().gold = 0;
    end(&mut sim);
    assert!(!sim.game.units.contains(unit));
    assert!(!sim.game.players.get(OWNER).unwrap().alive);
    assert_ne!(sim.game.active_player, OWNER);
}
