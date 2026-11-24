use c6_sim::{
    MovementPoints, Simulator, air,
    engine::Command,
    ids::{PlayerId, PlotId, UnitId},
    model::{
        District, Game, Improvement, PlayerKind, Production, StandingOrder, Terrain, Unit,
        VictoryConditions, VictoryKind,
    },
    query::is_passable_land,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

const FIRST: PlayerId = PlayerId(0);
const SECOND: PlayerId = PlayerId(1);

fn fixture(city_states: u32, barbarians: bool) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states,
            barbarians,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    for (_, player) in game
        .players
        .iter_mut()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
    {
        player.gold.set_cents(100_000);
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    Simulator::new(rules, game).unwrap()
}

fn reactor_fallout(game: &mut Game, plot: PlotId, until: u32) {
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .fallout_until = until;
}

fn player(game: &Game, kind: PlayerKind) -> PlayerId {
    game.players
        .iter()
        .find(|(_, player)| player.kind == kind)
        .unwrap()
        .0
}

fn end_free_cities_turn(sim: &mut Simulator) {
    let free_cities = player(&sim.game, PlayerKind::FreeCities);
    sim.execute(free_cities, Command::EndTurn).unwrap();
}

fn unit(game: &Game, owner: PlayerId, kind: &str) -> UnitId {
    *game
        .players
        .get(owner)
        .unwrap()
        .units
        .iter()
        .find(|&&id| game.units.get(id).unwrap().kind == kind)
        .unwrap()
}

#[test]
fn fallout_damages_units_that_stay_when_the_round_closes() {
    let mut sim = fixture(0, false);
    let escaping = unit(&sim.game, FIRST, "settler");
    let staying = unit(&sim.game, FIRST, "warrior");
    let vulnerable = unit(&sim.game, SECOND, "warrior");
    let other = unit(&sim.game, SECOND, "settler");
    let overlap = sim.game.units.get(escaping).unwrap().plot;
    let reactor_only = sim.game.units.get(other).unwrap().plot;
    assert_ne!(overlap, reactor_only);
    sim.game.units.get_mut(staying).unwrap().plot = overlap;
    let vulnerable_unit = sim.game.units.get_mut(vulnerable).unwrap();
    vulnerable_unit.plot = reactor_only;
    vulnerable_unit.hp = 50;

    let until = sim.game.turn + 1;
    sim.game.systems.air.fallout.insert(overlap, until);
    reactor_fallout(&mut sim.game, overlap, until);
    reactor_fallout(&mut sim.game, reactor_only, until);

    let order = sim
        .game
        .board
        .neighbors(overlap)
        .into_iter()
        .filter(|&destination| !air::fallout_at(&sim.game, destination))
        .map(|destination| Command::MoveTo {
            unit: escaping,
            destination,
        })
        .find(|command| sim.validate(FIRST, command).is_ok())
        .unwrap();
    let name_draw_count = |game: &Game| {
        game.systems.geography.river_names.len()
            + game
                .systems
                .environment
                .volcano_sites
                .iter()
                .flatten()
                .filter(|site| site.name_ordinal.is_some())
                .count()
    };
    let initial_names = name_draw_count(&sim.game);
    let mut rng = sim.game.rng.clone();
    sim.execute(FIRST, order).unwrap();
    assert_ne!(sim.game.units.get(escaping).unwrap().plot, overlap);
    sim.execute(FIRST, Command::EndTurn).unwrap();

    assert_eq!(sim.game.units.get(escaping).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(staying).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(vulnerable).unwrap().hp, 50);
    assert_eq!(sim.game.units.get(other).unwrap().hp, 100);
    for _ in initial_names..name_draw_count(&sim.game) {
        rng.gameplay.next_u64();
    }
    assert_eq!(sim.game.rng, rng);

    let turn = sim.game.turn;
    sim.execute(SECOND, Command::EndTurn).unwrap();
    assert_eq!(sim.game.turn, turn);
    assert_eq!(sim.game.units.get(staying).unwrap().hp, 100);
    end_free_cities_turn(&mut sim);
    assert_eq!(sim.game.turn, turn + 1);
    assert!(!air::fallout_at(&sim.game, overlap));
    assert!(!air::fallout_at(&sim.game, reactor_only));
    assert_eq!(sim.game.units.get(escaping).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(staying).unwrap().hp, 50);
    assert_eq!(sim.game.units.get(other).unwrap().hp, 50);
    assert!(!sim.game.units.contains(vulnerable));
    assert!(
        !sim.game
            .players
            .get(SECOND)
            .unwrap()
            .units
            .contains(&vulnerable)
    );
}

#[test]
fn fallout_damages_city_states_and_free_cities_and_spares_barbarians() {
    let mut sim = fixture(1, true);
    let city_state = player(&sim.game, PlayerKind::CityState);
    let free_cities = player(&sim.game, PlayerKind::FreeCities);
    let barbarians = player(&sim.game, PlayerKind::Barbarian);
    let city_guard = unit(&sim.game, city_state, "warrior");
    let city_plot = sim.game.units.get(city_guard).unwrap().plot;
    let until = sim.game.turn + 3;
    reactor_fallout(&mut sim.game, city_plot, until);

    let mut watched = vec![(city_state, city_guard)];
    for owner in [barbarians, free_cities] {
        let plot = sim
            .game
            .board
            .ids()
            .find(|&id| {
                let plot = sim.game.board.get(id).unwrap();
                plot.owner.is_none()
                    && is_passable_land(plot)
                    && !sim.game.units.iter().any(|(_, unit)| unit.plot == id)
            })
            .unwrap();
        let id = sim.game.units.insert(Unit {
            owner,
            kind: "warrior".into(),
            plot,
            hp: 100,
            movement: MovementPoints::from_whole(2),
            ..Unit::default()
        });
        sim.game.players.get_mut(owner).unwrap().units.push(id);
        sim.game.systems.air.fallout.insert(plot, until);
        reactor_fallout(&mut sim.game, plot, until);
        watched.push((owner, id));
    }

    let barbarian_guard = watched
        .iter()
        .find(|&&(owner, _)| owner == barbarians)
        .unwrap()
        .1;
    for actor in [FIRST, SECOND, city_state, free_cities, barbarians] {
        assert_eq!(sim.game.active_player, actor);
        if actor == barbarians {
            let guard = sim.game.units.get_mut(barbarian_guard).unwrap();
            guard.standing_order = StandingOrder::Hold;
            guard.fortified_turns = 0;
        }
        for &(_, id) in &watched {
            assert_eq!(sim.game.units.get(id).unwrap().hp, 100);
        }
        sim.execute(actor, Command::EndTurn).unwrap();
    }
    for (owner, id) in watched {
        let expected = if owner == barbarians { 100 } else { 50 };
        assert_eq!(sim.game.units.get(id).unwrap().hp, expected);
    }
    assert_eq!(
        sim.game.units.get(barbarian_guard).unwrap().standing_order,
        StandingOrder::Hold
    );
}

#[test]
fn either_source_can_outlast_the_other() {
    for (weapon_lifetime, reactor_lifetime, expected_hp) in [(0, 1, 50), (1, 0, 50), (0, 0, 100)] {
        let mut sim = fixture(0, false);
        let guard = unit(&sim.game, FIRST, "warrior");
        let plot = sim.game.units.get(guard).unwrap().plot;
        let turn = sim.game.turn;
        sim.game
            .systems
            .air
            .fallout
            .insert(plot, turn + weapon_lifetime);
        reactor_fallout(&mut sim.game, plot, turn + reactor_lifetime);
        air::on_player_turn(&sim.rules, &mut sim.game, FIRST);
        assert_eq!(sim.game.units.get(guard).unwrap().hp, expected_hp);
    }
}

fn add_unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId, hp: i32) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn close_round(sim: &mut Simulator) {
    sim.execute(FIRST, Command::EndTurn).unwrap();
    sim.execute(SECOND, Command::EndTurn).unwrap();
    end_free_cities_turn(sim);
}

#[test]
fn fallout_exposes_great_people_once_per_round() {
    use c6_sim::culture::{Person, PersonLocation, move_person_to};

    let mut sim = fixture(0, false);
    let (scientist_plot, prophet_plot) = {
        let mut land = sim.game.board.ids().filter(|&plot| {
            is_passable_land(sim.game.board.get(plot).unwrap())
                && !sim.game.units.iter().any(|(_, unit)| unit.plot == plot)
        });
        (land.next().unwrap(), land.next().unwrap())
    };
    let admiral_plot = sim
        .game
        .board
        .ids()
        .find(|&plot| sim.game.board.get(plot).unwrap().terrain == Terrain::Coast)
        .unwrap();
    let prophet = add_unit(&mut sim.game, SECOND, "great_prophet", prophet_plot, 100);
    sim.game.units.get_mut(prophet).unwrap().charges = 1;
    let movement = MovementPoints::from_whole(4);
    let people = [("euclid", scientist_plot), ("artemisia", admiral_plot)].map(|(key, plot)| {
        let culture = &mut sim.game.systems.culture;
        let person = culture.people.len() as u32;
        culture.claimed.insert(key.into());
        culture.people.push(Person {
            definition: key.into(),
            owner: SECOND,
            charges: 1,
            location: PersonLocation::OnMap {
                plot,
                movement,
                embarked: false,
            },
            activations: 0,
            charge_grants: Default::default(),
        });
        move_person_to(&mut sim.game, person, plot, movement);
        person
    });
    let culture = &mut sim.game.systems.culture;
    let linked = culture.people.len();
    culture.claimed.insert("confucius".into());
    culture.people.push(Person {
        definition: "confucius".into(),
        owner: SECOND,
        charges: 0,
        location: PersonLocation::Unit(prophet),
        activations: 0,
        charge_grants: Default::default(),
    });
    let until = sim.game.turn + 2;
    for plot in [scientist_plot, admiral_plot, prophet_plot] {
        sim.game.systems.air.fallout.insert(plot, until);
        reactor_fallout(&mut sim.game, plot, until);
    }

    sim.execute(FIRST, Command::EndTurn).unwrap();
    sim.execute(SECOND, Command::EndTurn).unwrap();
    assert!(
        sim.game
            .systems
            .culture
            .people_effects
            .person_damage
            .is_empty()
    );
    assert_eq!(sim.game.units.get(prophet).unwrap().hp, 100);

    end_free_cities_turn(&mut sim);
    let culture = &sim.game.systems.culture;
    for person in people {
        assert_eq!(culture.people_effects.person_damage[&person], 50);
        assert!(
            culture
                .people_effects
                .person_recovery_blocked
                .contains(&person)
        );
        assert!(culture.people[person as usize].on_map().is_some());
    }
    assert_eq!(sim.game.units.get(prophet).unwrap().hp, 50);
    assert_eq!(
        culture.people[linked].location,
        PersonLocation::Unit(prophet)
    );

    let saved = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    close_round(&mut sim);

    let culture = &sim.game.systems.culture;
    for person in people {
        assert!(!culture.people_effects.person_damage.contains_key(&person));
        let person = &culture.people[person as usize];
        assert_eq!(person.location, PersonLocation::Retired);
        assert_eq!(person.activations, 0);
        assert!(culture.claimed.contains(person.definition.as_str()));
    }
    assert!(!sim.game.units.contains(prophet));
    assert_eq!(culture.people[linked].location, PersonLocation::Retired);
}

#[test]
fn carrier_death_reclaims_only_cargo_slots_still_ahead_in_the_pass() {
    let mut sim = fixture(0, false);
    let coast = sim
        .game
        .board
        .ids()
        .find(|&plot| sim.game.board.get(plot).unwrap().terrain == Terrain::Coast)
        .unwrap();
    let patrol = sim.game.board.neighbors(coast)[0];
    let placeholder = add_unit(&mut sim.game, SECOND, "builder", patrol, 100);
    let carrier = add_unit(&mut sim.game, SECOND, "aircraft_carrier", coast, 50);
    let deployed = add_unit(&mut sim.game, SECOND, "fighter", patrol, 100);
    sim.game.units.remove(placeholder).unwrap();
    sim.game
        .players
        .get_mut(SECOND)
        .unwrap()
        .units
        .retain(|&id| id != placeholder);
    let parked = add_unit(&mut sim.game, SECOND, "fighter", coast, 100);
    assert!(parked > deployed);
    for (id, patrol) in [(parked, None), (deployed, Some(patrol))] {
        sim.game.systems.air.aircraft.insert(
            id,
            air::Aircraft {
                base: air::Base::Carrier(carrier),
                patrol,
            },
        );
    }
    let before = serde_json::to_value(&sim.game.units).unwrap();
    let slots = before["owner_rosters"]["1"]["slots"].as_array().unwrap();
    let slot_of = |id| {
        slots
            .iter()
            .position(|value| value == &serde_json::json!(id))
            .unwrap()
    };
    let (parked_slot, carrier_slot, deployed_slot) =
        (slot_of(parked), slot_of(carrier), slot_of(deployed));
    assert!(parked_slot < carrier_slot && carrier_slot < deployed_slot);
    let until = sim.game.turn + 1;
    reactor_fallout(&mut sim.game, coast, until);

    close_round(&mut sim);

    for id in [parked, carrier, deployed] {
        assert!(!sim.game.units.contains(id));
        assert!(!sim.game.players.get(SECOND).unwrap().units.contains(&id));
        assert!(!sim.game.systems.air.aircraft.contains_key(&id));
    }
    let after = serde_json::to_value(&sim.game.units).unwrap();
    let roster = &after["owner_rosters"]["1"];
    assert_eq!(
        roster["slots"][parked_slot]["id"],
        serde_json::json!(parked)
    );
    assert_eq!(roster["slots"][parked_slot]["unit"]["hp"], 50);
    assert_eq!(
        roster["slots"][carrier_slot]["id"],
        serde_json::json!(carrier)
    );
    assert!(roster["slots"][deployed_slot].is_null());
    assert_eq!(roster["released"], serde_json::json!([deployed_slot]));

    let replacement = add_unit(&mut sim.game, SECOND, "builder", patrol, 100);
    let after_replacement = serde_json::to_value(&sim.game.units).unwrap();
    assert_eq!(
        after_replacement["owner_rosters"]["1"]["slots"][deployed_slot],
        serde_json::json!(replacement)
    );

    let saved = serde_json::to_vec(&sim.game).unwrap();
    sim.game = serde_json::from_slice(&saved).unwrap();
    close_round(&mut sim);
    let later = serde_json::to_value(&sim.game.units).unwrap();
    let roster = &later["owner_rosters"]["1"];
    assert!(roster["slots"][parked_slot].is_null());
    assert!(roster["slots"][carrier_slot].is_null());
    assert_eq!(
        roster["released"],
        serde_json::json!([parked_slot, carrier_slot])
    );
}

#[test]
fn stock_fallout_clears_giant_death_robot_healing_despite_full_resistance() {
    let mut sim = fixture(0, false);
    let plots: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&id| {
            let plot = sim.game.board.get(id).unwrap();
            plot.owner.is_none()
                && is_passable_land(plot)
                && !sim.game.units.iter().any(|(_, unit)| unit.plot == id)
        })
        .take(2)
        .collect();
    let exposed = add_unit(&mut sim.game, SECOND, "giant_death_robot", plots[0], 75);
    let safe = add_unit(&mut sim.game, SECOND, "giant_death_robot", plots[1], 75);
    for id in [exposed, safe] {
        let unit = sim.game.units.get_mut(id).unwrap();
        unit.recovery_eligible = Some(true);
        unit.standing_order = StandingOrder::Hold;
    }
    sim.game
        .players
        .get_mut(SECOND)
        .unwrap()
        .resources
        .insert("uranium".into(), 100);
    let until = sim.game.turn + 1;
    reactor_fallout(&mut sim.game, plots[0], until);

    close_round(&mut sim);

    let unit = sim.game.units.get(exposed).unwrap();
    assert_eq!(unit.hp, 75);
    assert_eq!(unit.recovery_eligible, Some(false));
    assert_eq!(unit.standing_order, StandingOrder::None);
    assert!(sim.game.units.get(safe).unwrap().hp > 75);
}

#[test]
fn fallout_exposes_aircraft_at_their_current_base_or_patrol_plot() {
    let mut sim = fixture(0, false);
    let coast = sim
        .game
        .board
        .ids()
        .find(|&plot| sim.game.board.get(plot).unwrap().terrain == Terrain::Coast)
        .unwrap();
    let neighbors = sim.game.board.neighbors(coast);
    let clean = *neighbors
        .iter()
        .find(|&&plot| {
            matches!(
                sim.game.board.get(plot).unwrap().terrain,
                Terrain::Coast | Terrain::Ocean
            )
        })
        .unwrap();
    let irradiated = neighbors.into_iter().find(|&plot| plot != clean).unwrap();
    let carrier = add_unit(&mut sim.game, SECOND, "aircraft_carrier", coast, 100);
    let carrier_two = add_unit(&mut sim.game, SECOND, "aircraft_carrier", clean, 100);
    let parked = add_unit(&mut sim.game, SECOND, "fighter", coast, 100);
    let deployed_from_fallout = add_unit(&mut sim.game, SECOND, "fighter", clean, 100);
    let deployed_into_fallout = add_unit(&mut sim.game, SECOND, "fighter", irradiated, 100);
    for (id, base, patrol) in [
        (parked, carrier, None),
        (deployed_from_fallout, carrier, Some(clean)),
        (deployed_into_fallout, carrier_two, Some(irradiated)),
    ] {
        sim.game.systems.air.aircraft.insert(
            id,
            air::Aircraft {
                base: air::Base::Carrier(base),
                patrol,
            },
        );
    }
    let until = sim.game.turn + 1;
    reactor_fallout(&mut sim.game, coast, until);
    reactor_fallout(&mut sim.game, irradiated, until);

    close_round(&mut sim);

    assert_eq!(sim.game.units.get(parked).unwrap().hp, 50);
    assert_eq!(sim.game.units.get(deployed_from_fallout).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(deployed_into_fallout).unwrap().hp, 50);
}

#[test]
fn fallout_exposes_a_parked_aircraft_after_its_airstrip_is_removed() {
    let mut sim = fixture(0, false);
    let plot = sim
        .game
        .board
        .ids()
        .find(|&id| {
            let plot = sim.game.board.get(id).unwrap();
            plot.owner.is_none()
                && is_passable_land(plot)
                && !sim.game.units.iter().any(|(_, unit)| unit.plot == id)
        })
        .unwrap();
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "airstrip".into(),
        pillaged: false,
    });
    sim.game.systems.air.airstrip_owners.insert(plot, FIRST);
    let builder = add_unit(&mut sim.game, FIRST, "builder", plot, 100);
    let worker = sim.game.units.get_mut(builder).unwrap();
    worker.movement = MovementPoints::from_whole(2);
    worker.charges = 3;
    let fighter = add_unit(&mut sim.game, FIRST, "fighter", plot, 100);
    let pairing = air::Aircraft {
        base: air::Base::Airstrip(plot),
        patrol: None,
    };
    sim.game
        .systems
        .air
        .aircraft
        .insert(fighter, pairing.clone());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);

    sim.execute(FIRST, Command::RemoveImprovement { builder })
        .unwrap();
    assert!(sim.game.board.get(plot).unwrap().improvement.is_none());
    assert_eq!(sim.game.units.get(fighter).unwrap().plot, plot);
    assert_eq!(sim.game.systems.air.aircraft[&fighter], pairing);
    let turn = sim.game.turn;
    reactor_fallout(&mut sim.game, plot, turn + 1);
    let saved = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();

    sim.execute(FIRST, Command::EndTurn).unwrap();
    sim.execute(SECOND, Command::EndTurn).unwrap();
    assert_eq!(sim.game.units.get(fighter).unwrap().hp, 100);
    end_free_cities_turn(&mut sim);

    assert_eq!(sim.game.turn, turn + 1);
    let aircraft = sim.game.units.get(fighter).unwrap();
    assert_eq!((aircraft.plot, aircraft.hp), (plot, 50));
    assert_eq!(sim.game.systems.air.aircraft[&fighter], pairing);
}

#[test]
fn fallout_exposes_a_spy_at_the_mission_district_and_spares_a_traveling_spy() {
    use c6_sim::espionage::{self, Mission, MissionState, Spy};

    let mut sim = fixture(0, false);
    let settler = unit(&sim.game, FIRST, "settler");
    sim.execute(
        FIRST,
        Command::FoundCity {
            settler,
            name: "Spy target".into(),
        },
    )
    .unwrap();
    let city = sim.game.players.get(FIRST).unwrap().capital.unwrap();
    let center = sim.game.cities.get(city).unwrap().plot;
    let district_plot = sim
        .game
        .board
        .neighbors(center)
        .into_iter()
        .find(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.owner == Some(FIRST) && is_passable_land(tile)
        })
        .unwrap();
    let district = sim.game.districts.insert(District {
        city,
        plot: district_plot,
        kind: "commercial_hub".into(),
        ..District::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(district_plot).unwrap().district = Some(district);
    c6_sim::production::select(
        &sim.rules,
        &mut sim.game,
        city,
        Production::Unit("warrior".into()),
    )
    .unwrap();

    let active = add_unit(&mut sim.game, SECOND, "spy", center, 100);
    let traveling = add_unit(&mut sim.game, SECOND, "spy", district_plot, 100);
    sim.game.units.get_mut(traveling).unwrap().movement = MovementPoints::ONE;
    let observed_city = sim.game.board.get(center).unwrap().clone();
    let guest = sim.game.players.get_mut(SECOND).unwrap();
    guest.met.insert(FIRST);
    guest.known_plots.insert(center, observed_city);
    let due = sim.game.turn + 4;
    sim.game.systems.espionage.spies.insert(
        active,
        Spy {
            owner: SECOND,
            level: 1,
            promotions: Default::default(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Default::default(),
            status: MissionState::Active {
                city,
                owner: FIRST,
                district: Some(district),
                mission: Mission::SiphonFunds,
                due,
            },
            intel: Vec::new(),
        },
    );
    espionage::apply(
        &sim.rules,
        &mut sim.game,
        SECOND,
        espionage::Command::Travel {
            spy: traveling,
            city,
        },
    );
    let until = sim.game.turn + 1;
    reactor_fallout(&mut sim.game, district_plot, until);

    close_round(&mut sim);

    assert_eq!(sim.game.units.get(active).unwrap().hp, 50);
    assert_eq!(sim.game.units.get(traveling).unwrap().hp, 100);
    assert!(matches!(
        sim.game.systems.espionage.spies[&traveling].status,
        MissionState::Traveling { .. }
    ));
}

#[test]
fn fallout_defeats_an_unfounded_owner_only_after_the_last_settler_dies() {
    let mut sim = fixture(0, false);
    sim.game.world.victory_conditions = VictoryConditions::from_enabled([VictoryKind::Science]);
    let settler = unit(&sim.game, SECOND, "settler");
    let warrior = unit(&sim.game, SECOND, "warrior");
    let plot = sim.game.units.get(settler).unwrap().plot;
    let mut nearby_land = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .filter(|&at| is_passable_land(sim.game.board.get(at).unwrap()));
    let alternate = nearby_land.next().unwrap();
    let builder_plot = nearby_land.next().unwrap();
    let backup = add_unit(&mut sim.game, SECOND, "settler", alternate, 50);
    let builder = add_unit(&mut sim.game, SECOND, "builder", builder_plot, 100);
    let before = serde_json::to_value(&sim.game.units).unwrap();
    let slots = before["owner_rosters"]["1"]["slots"].as_array().unwrap();
    let slot_of = |id| {
        slots
            .iter()
            .position(|value| value == &serde_json::json!(id))
            .unwrap()
    };
    let (warrior_slot, backup_slot, builder_slot) =
        (slot_of(warrior), slot_of(backup), slot_of(builder));
    assert!(warrior_slot < backup_slot && backup_slot < builder_slot);

    sim.game.units.get_mut(settler).unwrap().hp = 50;
    let until = sim.game.turn + 1;
    reactor_fallout(&mut sim.game, plot, until);
    close_round(&mut sim);
    assert!(!sim.game.units.contains(settler));
    assert!(sim.game.players.get(SECOND).unwrap().alive);
    assert!(sim.game.units.contains(warrior));

    sim.game.units.get_mut(backup).unwrap().hp = 50;
    let until = sim.game.turn + 1;
    reactor_fallout(&mut sim.game, alternate, until);
    close_round(&mut sim);
    let defeated = sim.game.players.get(SECOND).unwrap();
    assert!(!defeated.alive);
    assert!(defeated.units.is_empty());
    let after = serde_json::to_value(&sim.game.units).unwrap();
    let slots = &after["owner_rosters"]["1"]["slots"];
    assert_eq!(slots[warrior_slot]["id"], serde_json::json!(warrior));
    assert_eq!(slots[backup_slot]["id"], serde_json::json!(backup));
    assert!(slots[builder_slot].is_null());

    sim.execute(FIRST, Command::EndTurn).unwrap();
    let later = serde_json::to_value(&sim.game.units).unwrap();
    assert_eq!(later["owner_rosters"]["1"], after["owner_rosters"]["1"]);
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}
