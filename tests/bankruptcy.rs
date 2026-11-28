//! Treasury bankruptcy exercised through real EndTurn settlement.
use c6_sim::tactics::PromotionId;
use c6_sim::model::UnitKind;
use c6_sim::model::ResourceKind;
use super::owner_activation::next_activation;
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::{ProjectKind};
use c6_sim::religion::BeliefId;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    engine::{Command, Simulator},
    ids::{PlayerId, PlotId, UnitId},
    model::{Production, Treasury, Unit},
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
            .find(|id| sim.game.units.get(*id).unwrap().kind == UnitKind::Settler)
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
                production: Production::Unit(UnitKind::Scout.into()),
            },
        )
        .unwrap();
        let player = sim.game.players.get_mut(owner).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        player.units.clear();
    }
    sim.game.units = Default::default();
    sim.game.systems.environment.hazards.clear();
    sim.game.systems.geography = Default::default();
    sim.game.turn = 2;
    sim.game.active_player = OWNER;
    sim
}
fn add(sim: &mut Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind,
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
    next_activation(sim, OWNER);
}
fn set_cost(sim: &mut Simulator, kind: UnitKind, value: i32) {
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(kind)
        .unwrap()
        .maintenance = value;
}

#[test]
fn ties_follow_recycled_owner_slots_and_ignore_stored_promotion_levels() {
    let mut sim = fixture();
    let plot = center(&sim);
    let departed = add(&mut sim, OWNER, UnitKind::Scout, plot);
    let surviving = add(&mut sim, OWNER, UnitKind::Scout, plot);
    sim.game.units.remove(departed);
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .units
        .retain(|&id| id != departed);
    let replacement = add(&mut sim, OWNER, UnitKind::Scout, plot);
    assert!(replacement > surviving);
    sim.game
        .systems
        .tactics
        .promotion_levels
        .insert(replacement, 5);
    let cost = income(&sim) + 1_000;
    set_cost(&mut sim, UnitKind::Scout, cost);
    sim.game.players.get_mut(OWNER).unwrap().gold.set_cents(0);

    end(&mut sim);

    assert!(!sim.game.units.contains(replacement));
    assert!(sim.game.units.contains(surviving));
}

#[test]
fn spy_disband_ranking_uses_acquired_promotions() {
    use c6_sim::espionage::{MissionState, Promotion, Spy};

    for acquired in [false, true] {
        let mut sim = fixture();
        let plot = center(&sim);
        let spy = add(&mut sim, OWNER, UnitKind::Spy, plot);
        let scout = add(&mut sim, OWNER, UnitKind::Scout, plot);
        sim.game.systems.espionage.spies.insert(
            spy,
            Spy {
                owner: OWNER,
                level: 2,
                promotions: acquired
                    .then_some(Promotion::Disguise)
                    .into_iter()
                    .collect(),
                promotion_pending: true,
                sources_until: 0,
                promotion_offers: [Promotion::AceDriver].into(),
                status: MissionState::Home,
                intel: Vec::new(),
            },
        );
        let cost = income(&sim) + 900;
        set_cost(&mut sim, UnitKind::Spy, cost);
        set_cost(&mut sim, UnitKind::Scout, 100);
        sim.game.players.get_mut(OWNER).unwrap().gold.set_cents(0);

        end(&mut sim);

        assert_eq!(sim.game.units.contains(spy), acquired);
        assert_eq!(sim.game.units.contains(scout), !acquired);
    }
}

#[test]
fn incoming_budget_counts_nuclear_maintenance_and_existing_debt() {
    let mut sim = fixture();
    let plot = center(&sim);
    let unit = add(&mut sim, OWNER, UnitKind::Warrior, plot);
    set_cost(&mut sim, UnitKind::Warrior, 100);
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .resources
        .insert(ResourceKind::Uranium, 20);
    c6_sim::air::on_project_completed(&mut sim.game, OWNER, ProjectKind::ManhattanProject);
    c6_sim::air::on_project_completed(&mut sim.game, OWNER, ProjectKind::BuildNuclearDevice);
    c6_sim::air::on_project_completed(&mut sim.game, OWNER, ProjectKind::BuildNuclearDevice);
    let old_debt = 5_000;
    let shortfall = 2_900 - income(&sim);
    assert!(shortfall >= 1_000);
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .gold
        .set_cents(-old_debt);

    sim.execute(OWNER, Command::EndTurn).unwrap();
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold.cents(), -old_debt);
    assert!(sim.game.units.contains(unit));
    let rival = sim.game.active_player;
    sim.execute(rival, Command::EndTurn).unwrap();
    super::end_free_cities_turn(&mut sim);

    assert_eq!(sim.game.active_player, OWNER);
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold.cents(), 0);
    assert_eq!(
        sim.game.systems.bankruptcy.last_shortfall[&OWNER],
        (old_debt + shortfall) as u32
    );
    assert!(!sim.game.units.contains(unit));
}

#[test]
fn maintenance_uses_survivors_recovery_and_queries_are_pure() {
    let mut sim = fixture();
    let plot = center(&sim);
    let first = add(&mut sim, OWNER, UnitKind::Warrior, plot);
    let second = add(&mut sim, OWNER, UnitKind::Scout, plot);
    let cost = income(&sim) + 1000;
    set_cost(&mut sim, UnitKind::Warrior, cost);
    set_cost(&mut sim, UnitKind::Scout, 0);
    sim.game.units.get_mut(first).unwrap().hp = 20;
    sim.game.players.get_mut(OWNER).unwrap().gold.set_cents(0);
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
        s.game.players.get_mut(OWNER).unwrap().gold.set_cents(-1);
        s.game.active_player = OWNER;
        end(s);
        assert!(s.game.players.get(OWNER).unwrap().gold.cents() >= 0);
        assert!(s.game.units.contains(second));
        assert_eq!(c6_sim::bankruptcy::amenity_penalty(&s.game, OWNER), 0);
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        resumed.snapshot_json().unwrap()
    );
}

#[test]
fn stock_tax_normalizes_existing_debt_and_disbands_one_unit() {
    let mut sim = fixture();
    let plot = center(&sim);
    let first = add(&mut sim, OWNER, UnitKind::Warrior, plot);
    let second = add(&mut sim, OWNER, UnitKind::Scout, plot);
    let cost = income(&sim) + 1_900;
    set_cost(&mut sim, UnitKind::Warrior, cost);
    set_cost(&mut sim, UnitKind::Scout, 100);
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .gold
        .set_cents(-100);

    end(&mut sim);

    assert!(!sim.game.units.contains(first));
    assert!(sim.game.units.contains(second));
    assert_eq!(sim.game.systems.bankruptcy.last_shortfall[&OWNER], 2_100);
}

#[test]
fn funded_tax_clears_the_penalty_even_when_gold_stays_at_zero() {
    let mut sim = fixture();
    let plot = center(&sim);
    let unit = add(&mut sim, OWNER, UnitKind::Warrior, plot);
    set_cost(&mut sim, UnitKind::Warrior, 0);
    let debt = -income(&sim);
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .gold
        .set_cents(debt);
    end(&mut sim);
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold.cents(), 0);
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 0);
    assert!(sim.game.units.contains(unit));

    let mut sim = fixture();
    let plot = center(&sim);
    add(&mut sim, OWNER, UnitKind::Warrior, plot);
    let cost = income(&sim) + 1000;
    set_cost(&mut sim, UnitKind::Warrior, cost);
    sim.game.players.get_mut(OWNER).unwrap().gold.set_cents(0);
    end(&mut sim);
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 2);
    sim.game.players.get_mut(OWNER).unwrap().gold.set_cents(1);
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 2);
    let debt = -income(&sim);
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .gold
        .set_cents(debt);
    end(&mut sim);
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold.cents(), 0);
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 0);
}

#[test]
fn underfunded_installment_credits_the_recipient_on_its_own_tax() {
    use c6_sim::{
        diplomacy,
        modifier::{Condition, Effect, Modifier, Target},
        systems::SystemCommand,
        yields::Yields,
    };

    let mut sim = fixture();
    let recipient = PlayerId(1);
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .met
        .insert(recipient);
    sim.game
        .players
        .get_mut(recipient)
        .unwrap()
        .met
        .insert(OWNER);
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .gold
        .set_cents(100_000);
    let payer_income = income(&sim);
    let payment = (payer_income + 1_099) / 100 * 100;
    let city = sim.game.players.get(OWNER).unwrap().cities[0];
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::FlatYields(Yields {
                gold: 2_000,
                ..Yields::ZERO
            }),
        });
    sim.execute(
        OWNER,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::Propose {
            target: recipient,
            give: diplomacy::Terms {
                gold_per_turn: payment,
                ..Default::default()
            },
            receive: diplomacy::Terms::default(),
            duration: 10,
        })),
    )
    .unwrap();
    sim.execute(OWNER, Command::EndTurn).unwrap();
    let recipient_opening = sim.game.players.get(recipient).unwrap().gold.cents();
    sim.execute(
        recipient,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::Respond {
            offer: 0,
            accept: true,
        })),
    )
    .unwrap();
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold.cents(), 100_000);
    assert_eq!(
        sim.game.players.get(recipient).unwrap().gold.cents(),
        recipient_opening
    );

    sim.game.cities.get_mut(city).unwrap().modifiers.pop();
    sim.game.players.get_mut(OWNER).unwrap().gold.set_cents(0);
    sim.execute(recipient, Command::EndTurn).unwrap();
    super::end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold.cents(), 0);
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 2);
    assert_eq!(
        sim.game.players.get(recipient).unwrap().gold.cents(),
        recipient_opening
    );

    let recipient_city = sim.game.players.get(recipient).unwrap().cities[0];
    let recipient_income = query::city_yields(&sim.rules, &sim.game, recipient_city).gold;
    sim.execute(OWNER, Command::EndTurn).unwrap();
    assert_eq!(
        sim.game.players.get(recipient).unwrap().gold.cents(),
        recipient_opening + recipient_income + payment
    );
}

#[test]
fn downstream_tithe_income_precedes_bankruptcy() {
    let mut sim = fixture();
    let plot = center(&sim);
    let unit = add(&mut sim, OWNER, UnitKind::Warrior, plot);
    let city = city(&sim);
    let religion = sim.game.world.religions.insert(c6_sim::model::Religion {
        founder: OWNER,
        name: "Test".into(),
        beliefs: [BeliefId::Tithe].into(),
        holy_city: Some(city),
    });
    sim.game.players.get_mut(OWNER).unwrap().religion = Some(religion);
    let city_state = sim.game.cities.get_mut(city).unwrap();
    city_state.religious_pressure.insert(religion, 2_000);
    c6_sim::religion::recompute_followers(city_state);
    let cost = income(&sim) + 1000;
    set_cost(&mut sim, UnitKind::Warrior, cost);
    sim.game.players.get_mut(OWNER).unwrap().gold.set_cents(0);
    end(&mut sim);
    assert_eq!(sim.game.players.get(OWNER).unwrap().gold.cents(), 0);
    assert!(sim.game.units.contains(unit));
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, OWNER), 1);
}

#[test]
fn completed_building_maintenance_begins_at_the_next_tax() {
    for finish_monument in [false, true] {
        let mut sim = fixture();
        let city = city(&sim);
        let plot = center(&sim);
        let district = sim.game.board.get(plot).unwrap().district.unwrap();
        let unit = add(&mut sim, OWNER, UnitKind::Warrior, plot);
        let upkeep = income(&sim) + 900;
        set_cost(&mut sim, UnitKind::Warrior, upkeep);
        Arc::make_mut(&mut sim.rules)
            .buildings
            .get_mut(BuildingKind::Monument)
            .unwrap()
            .maintenance = 100;
        sim.game.players.get_mut(OWNER).unwrap().gold.set_cents(0);

        let monument = Production::Building(BuildingKind::Monument);
        sim.execute(
            OWNER,
            Command::SetProduction {
                city,
                production: monument.clone(),
            },
        )
        .unwrap();
        if finish_monument {
            let cost =
                query::production_cost_in_city(&sim.rules, &sim.game, city, &monument).unwrap();
            c6_sim::production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
        }

        end(&mut sim);

        assert_eq!(
            c6_sim::culture::building_active(&sim.game, district, BuildingKind::Monument),
            finish_monument
        );
        assert_eq!(sim.game.players.get(OWNER).unwrap().gold.cents(), 0);
        assert_eq!(sim.game.systems.bankruptcy.last_shortfall[&OWNER], 900);
        assert!(sim.game.units.contains(unit));
        if finish_monument {
            let shortfall = (upkeep + 100 - income(&sim)).max(0) as u32;
            end(&mut sim);
            assert_eq!(
                sim.game.systems.bankruptcy.last_shortfall[&OWNER],
                shortfall
            );
        }
    }
}

#[test]
fn forced_loss_handles_damaged_levied_carrier_cargo_and_escorts() {
    let mut sim = fixture();
    let plot = center(&sim);
    let military = add(&mut sim, OWNER, UnitKind::Warrior, plot);
    let builder = add(&mut sim, OWNER, UnitKind::Builder, plot);
    let carrier = add(&mut sim, OWNER, UnitKind::AircraftCarrier, plot);
    let fighter = add(&mut sim, OWNER, UnitKind::Fighter, plot);
    let city_state = sim.game.players.insert(c6_sim::model::Player {
        kind: c6_sim::model::PlayerKind::CityState,
        alive: true,
        civilization: Some(c6_sim::model::PlayerCivilization::CityState(
            c6_sim::diplomacy::CityStateIdentity::Samarkand,
        )),
        ..Default::default()
    });
    c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, city_state);
    c6_sim::diplomacy::ensure_city_states(&mut sim.game);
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
            stock_turns_remaining: None,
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
    set_cost(&mut sim, UnitKind::Fighter, 0);
    set_cost(&mut sim, UnitKind::Builder, 0);
    set_cost(&mut sim, UnitKind::Warrior, 100);
    for (kind, upkeep) in [(UnitKind::Warrior, 1), (UnitKind::Fighter, 3)] {
        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut(kind)
            .unwrap()
            .resource_cost = Some(c6_sim::unit_economy::UnitResourceCost {
            resource: ResourceKind::Iron,
            acquisition: 0,
            upkeep,
        });
    }
    sim.game
        .systems
        .civilization
        .units
        .entry(fighter)
        .or_default()
        .resource_exempt = true;
    let district = sim.game.cities.get(city(&sim)).unwrap().districts[0];
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install(BuildingKind::Monument);
    let cost = income(&sim) + 1900;
    let set_monument_cost = |sim: &mut Simulator, maintenance| {
        Arc::make_mut(&mut sim.rules)
            .buildings
            .get_mut(BuildingKind::Monument)
            .unwrap()
            .maintenance = maintenance;
    };
    set_monument_cost(&mut sim, cost);
    assert_eq!(
        c6_sim::unit_economy::total_gold_maintenance(&sim.rules, &sim.game, OWNER),
        100
    );
    let player = sim.game.players.get_mut(OWNER).unwrap();
    player.gold.set_cents(0);
    player.resources.insert(ResourceKind::Iron, 2);
    let mut funded = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    let mut single_loss = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    set_monument_cost(&mut single_loss, cost - 1000);
    end(&mut single_loss);
    assert!(single_loss.game.units.contains(carrier));
    assert!(single_loss.game.units.contains(fighter));
    assert!(!single_loss.game.units.contains(military));
    assert!(single_loss.game.units.contains(builder));
    assert_eq!(c6_sim::tactics::escort(&single_loss.game, builder), None);

    sim.game
        .units
        .get_mut(military)
        .unwrap()
        .promotions
        .insert_id(PromotionId::Battlecry);
    funded
        .game
        .players
        .get_mut(OWNER)
        .unwrap()
        .gold
        .set_cents(cost);
    end(&mut funded);
    end(&mut sim);
    assert!(!sim.game.units.contains(carrier));
    assert!(!sim.game.units.contains(fighter));
    assert!(sim.game.units.contains(military));
    assert!(sim.game.units.contains(builder));
    assert!(!sim.game.systems.air.aircraft.contains_key(&fighter));
    assert!(sim.game.systems.diplomacy.levies[0].units.is_empty());
    assert_eq!(c6_sim::tactics::escort(&sim.game, builder), Some(military));
    assert!(funded.game.units.contains(carrier));
    assert!(funded.game.units.contains(military));
    assert_eq!(sim.game.rng, funded.game.rng);
    let fact = &sim.game.systems.unit_economy.upkeep[&OWNER][&ResourceKind::Iron];
    assert_eq!(fact.units, [fighter, military].into());
    assert_eq!((fact.demand, fact.paid), (1, 1));
}

#[test]
fn strategic_upkeep_counts_held_units_before_new_city_units() {
    let mut sim = fixture();
    let plot = center(&sim);
    let city = city(&sim);
    let disbanded = add(&mut sim, OWNER, UnitKind::Warrior, plot);
    let cost = income(&sim) + 1_000;
    set_cost(&mut sim, UnitKind::Warrior, cost);
    for (kind, upkeep) in [(UnitKind::Warrior, 2), (UnitKind::Scout, 3)] {
        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut(kind)
            .unwrap()
            .resource_cost = Some(c6_sim::unit_economy::UnitResourceCost {
            resource: ResourceKind::Iron,
            acquisition: 0,
            upkeep,
        });
    }
    let order = Production::Unit(UnitKind::Scout.into());
    let production = query::production_cost_in_city(&sim.rules, &sim.game, city, &order).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, city, production).unwrap();
    let player = sim.game.players.get_mut(OWNER).unwrap();
    player.resources.insert(ResourceKind::Iron, 6);
    player.gold.set_cents(0);

    end(&mut sim);

    assert!(!sim.game.units.contains(disbanded));
    let player = sim.game.players.get(OWNER).unwrap();
    let &[trained] = player.units.as_slice() else {
        panic!("the City Center should deploy the Scout into the vacated space");
    };
    assert_eq!(sim.game.units.get(trained).unwrap().kind, UnitKind::Scout);
    assert_eq!(player.resources[ResourceKind::Iron], 4);
    let fact = &sim.game.systems.unit_economy.upkeep[&OWNER][&ResourceKind::Iron];
    assert_eq!(fact.units, [disbanded].into());
    assert_eq!((fact.demand, fact.paid), (2, 2));

    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for run in [&mut sim, &mut restored] {
        run.execute(
            OWNER,
            Command::SetProduction {
                city,
                production: Production::Building(BuildingKind::Monument),
            },
        )
        .unwrap();
        end(run);
        let fact = &run.game.systems.unit_economy.upkeep[&OWNER][&ResourceKind::Iron];
        assert_eq!(fact.units, [trained].into());
        assert_eq!((fact.demand, fact.paid), (3, 3));
        assert_eq!(
            run.game.players.get(OWNER).unwrap().resources[ResourceKind::Iron],
            1
        );
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
}

#[test]
fn bankruptcy_defeats_a_major_on_its_last_unit_loss_before_founding() {
    for (destroyed_kind, survivor_kind) in [
        (UnitKind::Archer, None),
        (UnitKind::Archer, Some(UnitKind::Warrior)),
        (UnitKind::Settler, None),
        (UnitKind::Settler, Some(UnitKind::Warrior)),
        (UnitKind::Settler, Some(UnitKind::Settler)),
    ] {
        let remains_alive = survivor_kind.is_some();
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                victory_conditions: c6_sim::model::VictoryConditions::from_enabled([
                    c6_sim::model::VictoryKind::Science,
                ]),
                ..Default::default()
            },
        )
        .unwrap();
        let mut sim = Simulator { rules, game };
        let roster = sim.game.players.get(OWNER).unwrap().units.clone();
        for id in roster.into_iter().rev() {
            sim.game.units.remove(id);
        }
        sim.game.players.get_mut(OWNER).unwrap().units.clear();
        let unit = add(&mut sim, OWNER, destroyed_kind, PlotId(0));
        let survivor = survivor_kind.map(|kind| add(&mut sim, OWNER, kind, PlotId(1)));
        // A positive maintenance cost lets bankruptcy disband this unit.
        set_cost(&mut sim, destroyed_kind, 1000);
        sim.game.players.get_mut(OWNER).unwrap().research.selected =
            Some(ResearchKey::Technology(TechnologyId::Pottery));
        sim.game
            .players
            .get_mut(OWNER)
            .unwrap()
            .civic_research
            .selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        sim.game.players.get_mut(OWNER).unwrap().gold.set_cents(0);
        // The synthetic Settler cost also applies to the rival's starting unit.
        let rival = PlayerId(1);
        sim.game
            .players
            .get_mut(rival)
            .unwrap()
            .gold
            .set_cents(10_000);
        sim.execute(OWNER, Command::EndTurn).unwrap();
        assert!(sim.game.units.contains(unit));
        assert!(survivor.is_none_or(|id| sim.game.units.contains(id)));
        assert_eq!(sim.game.active_player, rival);
        for command in [
            Command::ChooseResearch {
                technology: TechnologyId::Pottery,
            },
            Command::EndTurn,
        ] {
            sim.execute(rival, command).unwrap();
        }
        let report = super::end_free_cities_turn(&mut sim);
        assert!(!sim.game.units.contains(unit));
        let player = sim.game.players.get(OWNER).unwrap();
        assert_eq!(player.alive, remains_alive);
        assert!(player.units.iter().copied().eq(survivor));
        assert!(survivor.is_none_or(|id| sim.game.units.contains(id)));
        assert_eq!(
            report
                .events
                .iter()
                .any(|event| event == "Player 0 eliminated after bankruptcy"),
            !remains_alive
        );
        assert_eq!(
            sim.game.active_player,
            if remains_alive { OWNER } else { rival }
        );
        assert_eq!(
            sim.game.phase,
            c6_sim::model::Phase::Decisions,
            "destroyed {destroyed_kind} with {survivor_kind:?} remaining; winner: {:?}",
            sim.game.world.winner
        );
    }
}

fn npc_owner(sim: &mut Simulator, kind: c6_sim::model::PlayerKind) -> PlayerId {
    let owner = sim.game.players.insert(c6_sim::model::Player {
        kind,
        alive: true,
        ..Default::default()
    });
    c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, owner);
    owner
}
fn open_plot(sim: &Simulator) -> PlotId {
    sim.game
        .board
        .ids()
        .find(|id| {
            let p = sim.game.board.get(*id).unwrap();
            query::is_passable_land(p)
                && p.owner.is_none()
                && p.city.is_none()
                && p.district.is_none()
                && p.resource.is_none()
                && p.improvement.is_none()
                && p.wonder.is_none()
                && c6_sim::geography::natural_wonder_at(&sim.game, *id).is_none()
        })
        .unwrap()
}
fn npc_city(sim: &mut Simulator, owner: PlayerId) -> c6_sim::ids::CityId {
    Arc::make_mut(&mut sim.rules)
        .buildings
        .get_mut(BuildingKind::Monument)
        .unwrap()
        .yields
        .gold = 100;
    let plot = open_plot(sim);
    let city = sim.game.cities.insert(c6_sim::model::City {
        owner,
        founder: owner,
        plot,
        population: 1,
        hp: 200,
        loyalty: 100,
        amenities_bonus: 2,
        territory: [plot].into(),
        ..Default::default()
    });
    let district = sim.game.districts.insert(c6_sim::model::District {
        city,
        plot,
        kind: DistrictKind::CityCenter,
        buildings: [BuildingKind::Monument].into(),
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.players.get_mut(owner).unwrap().cities.push(city);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.city = Some(city);
    tile.district = Some(district);
    city
}

#[test]
fn stock_barbarians_skip_gold_settlement_and_strategic_upkeep() {
    let mut sim = fixture();
    let owner = npc_owner(&mut sim, c6_sim::model::PlayerKind::Barbarian);
    let city = npc_city(&mut sim, owner);
    assert!(query::city_yields(&sim.rules, &sim.game, city).gold > 0);
    let treasury = Treasury::from_stock_q8(-1);
    sim.game.players.get_mut(owner).unwrap().gold = treasury;
    let home = open_plot(&sim);
    c6_sim::npc::place_camp(&mut sim.game, home).unwrap();
    sim.game.world.camps.get_mut(&home).unwrap().next_spawn_turn = u32::MAX;
    let unit = add(&mut sim, owner, UnitKind::Spearman, home);
    sim.game.systems.npc.units.insert(
        unit,
        c6_sim::npc::CampUnit {
            home,
            role: c6_sim::npc::Role::Guardian,
        },
    );
    set_cost(&mut sim, UnitKind::Spearman, 2000);
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(UnitKind::Spearman)
        .unwrap()
        .resource_cost = Some(c6_sim::unit_economy::UnitResourceCost {
        resource: ResourceKind::Iron,
        acquisition: 0,
        upkeep: 1,
    });
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .resources
        .insert(ResourceKind::Iron, 5);
    let mut control = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    set_cost(&mut control, UnitKind::Spearman, 0);
    for _ in 1..=3 {
        sim.game.active_player = owner;
        let budget = sim.player_view().unwrap().diplomatic_terms_budget();
        assert_eq!(budget.net_income, 0);
        assert_eq!(budget.gold_per_turn_limit, Some(0));
        next_activation(&mut sim, owner);
        control.game.active_player = owner;
        next_activation(&mut control, owner);
        assert!(sim.game.units.contains(unit));
        assert_eq!(sim.game.players.get(owner).unwrap().gold, treasury);
        assert_eq!(
            sim.game.players.get(owner).unwrap().resources[ResourceKind::Iron],
            5
        );
        assert!(!sim.game.systems.unit_economy.upkeep.contains_key(&owner));
        assert_eq!(
            c6_sim::unit_economy::total_gold_maintenance(&sim.rules, &sim.game, owner),
            0
        );
        assert!(
            !sim.game
                .systems
                .bankruptcy
                .last_shortfall
                .contains_key(&owner)
        );
    }
    assert_eq!(
        serde_json::to_string(&sim.game.rng).unwrap(),
        serde_json::to_string(&control.game.rng).unwrap()
    );
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn stock_free_cities_collect_income_pay_upkeep_and_clear_bankruptcy() {
    let mut sim = fixture();
    let owner = super::free_cities(&sim.game);
    let city = npc_city(&mut sim, owner);
    let plot = sim.game.cities.get(city).unwrap().plot;
    let unit = add(&mut sim, owner, UnitKind::Archer, plot);
    let unit_cost = 400;
    let district_cost = 200;
    let building_cost = 700;
    set_cost(&mut sim, UnitKind::Archer, unit_cost);
    let rules = Arc::make_mut(&mut sim.rules);
    rules
        .districts
        .get_mut(DistrictKind::CityCenter)
        .unwrap()
        .maintenance = district_cost;
    rules
        .buildings
        .get_mut(BuildingKind::Monument)
        .unwrap()
        .maintenance = building_cost;
    let upkeep = unit_cost + district_cost + building_cost;
    let savings = 2000;
    sim.game.active_player = owner;
    // Older snapshots have no bankruptcy history for Free Cities.
    sim.game.players.get_mut(owner).unwrap().gold = Treasury::from_cents(savings);
    let mut sim =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();

    let income = query::city_yields(&sim.rules, &sim.game, city).gold;
    assert!(income > 0);
    assert_eq!(
        c6_sim::unit_economy::total_gold_maintenance(&sim.rules, &sim.game, owner),
        unit_cost
    );
    assert_eq!(
        sim.player_view()
            .unwrap()
            .diplomatic_terms_budget()
            .net_income,
        i64::from(income - upkeep)
    );
    next_activation(&mut sim, owner);
    assert_eq!(
        sim.game.players.get(owner).unwrap().gold.cents(),
        savings + income - upkeep
    );
    assert!(sim.game.units.contains(unit));
    assert_eq!(sim.game.systems.bankruptcy.last_shortfall[&owner], 0);

    let income = query::city_yields(&sim.rules, &sim.game, city).gold;
    let shortfall = 1000;
    sim.game.players.get_mut(owner).unwrap().gold =
        Treasury::from_cents(upkeep - income - shortfall);
    next_activation(&mut sim, owner);
    assert_eq!(sim.game.players.get(owner).unwrap().gold.cents(), 0);
    assert!(!sim.game.units.contains(unit));
    assert_eq!(
        sim.game.systems.bankruptcy.last_shortfall[&owner],
        shortfall as u32
    );
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, owner), 2);

    let mut sim =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, owner), 2);
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .gold
        .set_cents(savings);
    next_activation(&mut sim, owner);
    assert_eq!(sim.game.systems.bankruptcy.last_shortfall[&owner], 0);
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&sim.game, owner), 0);
}

#[test]
fn free_cities_settle_gold_debt_while_barbarians_are_exempt() {
    use c6_sim::model::PlayerKind;

    for kind in [PlayerKind::FreeCities, PlayerKind::Barbarian] {
        let mut sim = fixture();
        let owner = if kind == PlayerKind::FreeCities {
            super::free_cities(&sim.game)
        } else {
            npc_owner(&mut sim, kind)
        };
        let city = npc_city(&mut sim, owner);
        let plot = sim.game.cities.get(city).unwrap().plot;
        add(&mut sim, owner, UnitKind::Archer, plot);
        set_cost(&mut sim, UnitKind::Archer, 2000);
        Arc::make_mut(&mut sim.rules)
            .buildings
            .get_mut(BuildingKind::Monument)
            .unwrap()
            .maintenance = 3000;
        let income = query::city_yields(&sim.rules, &sim.game, city).gold;
        assert!(income > 0);
        let before = sim.game.players.get(owner).unwrap().gold.cents();
        sim.game.active_player = owner;
        next_activation(&mut sim, owner);
        assert_eq!(sim.game.players.get(owner).unwrap().gold.cents(), before);
        let penalty = c6_sim::bankruptcy::amenity_penalty(&sim.game, owner);
        let shortfall = sim.game.systems.bankruptcy.last_shortfall.get(&owner);
        match kind {
            PlayerKind::FreeCities => {
                assert_eq!(penalty, 5);
                assert!(shortfall.is_some_and(|shortfall| *shortfall > 0));
            }
            PlayerKind::Barbarian => {
                assert_eq!(penalty, 0);
                assert_eq!(shortfall, None);
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn city_state_budget_still_charges_buildings_and_disbands_at_unfunded_threshold() {
    for savings in [0, 2000] {
        let mut sim = fixture();
        let owner = npc_owner(&mut sim, c6_sim::model::PlayerKind::CityState);
        let city = npc_city(&mut sim, owner);
        let plot = sim.game.cities.get(city).unwrap().plot;
        let unit = add(&mut sim, owner, UnitKind::Archer, plot);
        set_cost(&mut sim, UnitKind::Archer, 400);
        assert_eq!(
            c6_sim::unit_economy::total_gold_maintenance(&sim.rules, &sim.game, owner),
            400
        );
        let income = query::city_yields(&sim.rules, &sim.game, city).gold;
        let upkeep = income.div_euclid(100) * 100 + 1100;
        Arc::make_mut(&mut sim.rules)
            .buildings
            .get_mut(BuildingKind::Monument)
            .unwrap()
            .maintenance = upkeep - 400;
        sim.game
            .players
            .get_mut(owner)
            .unwrap()
            .gold
            .set_cents(savings);
        sim.game.active_player = owner;
        next_activation(&mut sim, owner);
        assert_eq!(
            sim.game.players.get(owner).unwrap().gold.cents(),
            (savings + income - upkeep).max(0)
        );
        assert_eq!(sim.game.units.contains(unit), savings > 0);
        assert_eq!(
            c6_sim::bankruptcy::amenity_penalty(&sim.game, owner),
            i32::from(savings == 0) * 2
        );
    }
}

#[test]
fn disbanding_a_nonsettler_rechecks_stock_city_state_defeat_after_city_loss() {
    let mut sim = fixture();
    let owner = npc_owner(&mut sim, c6_sim::model::PlayerKind::CityState);
    let plot = open_plot(&sim);
    let unit = add(&mut sim, owner, UnitKind::Archer, plot);
    let survivor = add(&mut sim, owner, UnitKind::Scout, plot);
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .free_city_slots
        .push(0);
    set_cost(&mut sim, UnitKind::Archer, 1_000);
    set_cost(&mut sim, UnitKind::Scout, 0);

    let rival = PlayerId(1);
    sim.game.active_player = rival;
    sim.execute(rival, Command::EndTurn).unwrap();
    let report = super::end_free_cities_turn(&mut sim);

    let disband = format!(
        "Bankruptcy disbanded unit {} for player {}",
        unit.0, owner.0
    );
    let defeat = format!("Player {} eliminated after bankruptcy", owner.0);
    let disband_index = report
        .events
        .iter()
        .position(|event| event == &disband)
        .unwrap();
    let defeat_index = report
        .events
        .iter()
        .position(|event| event == &defeat)
        .unwrap();
    assert!(disband_index < defeat_index);
    assert!(!sim.game.players.get(owner).unwrap().alive);
    assert!(!sim.game.units.contains(survivor));
    assert_ne!(report.next_player, Some(owner));
}

#[test]
fn building_maintenance_uses_owner_and_building_damage() {
    let mut initial = fixture();
    let plot = center(&initial);
    let district = initial.game.board.get(plot).unwrap().district.unwrap();
    let rival = initial.game.players.get(PlayerId(1)).unwrap().cities[0];
    let rival_district = initial.game.cities.get(rival).unwrap().districts[0];
    let rules = Arc::make_mut(&mut initial.rules);
    for (key, maintenance) in [
        (BuildingKind::FloodBarrier, 125),
        (BuildingKind::Granary, 300),
        (BuildingKind::Monument, 200),
        (BuildingKind::WaterMill, 400),
    ] {
        rules.buildings.get_mut(key).unwrap().maintenance = maintenance;
    }
    initial
        .game
        .districts
        .get_mut(rival_district)
        .unwrap()
        .buildings
        .install(BuildingKind::WaterMill);
    initial
        .game
        .systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .lowland = Some(2);
    initial.game.systems.environment.climate_phase = 2;

    for (district_pillaged, barrier_pillaged, maintenance) in
        [(false, false, 400), (false, true, 200), (true, false, 200)]
    {
        let mut sim = Simulator {
            rules: Arc::clone(&initial.rules),
            game: initial.game.clone(),
        };
        let center = sim.game.districts.get_mut(district).unwrap();
        center.pillaged = district_pillaged;
        for key in [
            BuildingKind::FloodBarrier,
            BuildingKind::Granary,
            BuildingKind::Monument,
        ] {
            center.buildings.install(key);
        }
        center.buildings.set_pillaged(BuildingKind::Granary, true);
        center
            .buildings
            .set_pillaged(BuildingKind::FloodBarrier, barrier_pillaged);

        let treasury = sim.game.players.get(OWNER).unwrap().gold.cents();
        let gold_income = income(&sim);
        end(&mut sim);
        assert_eq!(
            sim.game.players.get(OWNER).unwrap().gold.cents(),
            treasury + gold_income - maintenance,
            "district pillaged: {district_pillaged}, Flood Barrier pillaged: {barrier_pillaged}"
        );
    }
}
