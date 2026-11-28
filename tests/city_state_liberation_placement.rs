use c6_sim::research::{ResearchKey, membership::CivicId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::model::GovernmentKind;
use c6_sim::model::{CivilizationKind, PlayerCivilization};
use c6_sim::model::UnitKind;
use c6_sim::{
    Simulator,
    air::{Aircraft, Base},
    capital::CapitalIdentity,
    diplomacy::{self, Quest},
    engine::{self, AttackMode, AttackTarget, Command, Report},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Diplomacy, Era, Player, PlayerKind, Terrain},
    systems::{CaptureDisposition, SystemCommand, is_at_war},
    tactics, trade,
};
use support::{activate, attack, unit};

const LIBERATOR: PlayerId = PlayerId(0);
const OCCUPIER: PlayerId = PlayerId(1);
const FOUNDER: PlayerId = PlayerId(3);

fn fixture(kind: PlayerKind) -> (Simulator, CityId) {
    let (mut sim, _, city, _, _) = support::fixture();
    super::disable_domination(&mut sim.game);
    let civilization = Some(if kind == PlayerKind::CityState {
        PlayerCivilization::CityState(c6_sim::diplomacy::CityStateIdentity::Geneva)
    } else {
        PlayerCivilization::Major(CivilizationKind::Rome)
    });
    assert_eq!(
        sim.game.players.insert(Player {
            kind,
            civilization,
            government: Some(GovernmentKind::Chiefdom),
            met: [LIBERATOR, OCCUPIER].into(),
            ..Default::default()
        }),
        FOUNDER
    );
    for major in [LIBERATOR, OCCUPIER] {
        let player = sim.game.players.get_mut(major).unwrap();
        player.civics.insert(CivicId::EarlyEmpire);
        player.met.insert(FOUNDER);
    }
    if kind == PlayerKind::CityState {
        sim.game.world.era = Era::Classical;
        let plot = sim.game.cities.get(city).unwrap().plot;
        sim.game.players.get_mut(FOUNDER).unwrap().capital_identity = Some(CapitalIdentity {
            first_founded_plot: plot,
            domination_city: city,
        });
        sim.game
            .systems
            .diplomacy
            .first_meet_envoys
            .insert(FOUNDER, LIBERATOR);
    }
    sim.game.cities.get_mut(city).unwrap().founder = FOUNDER;
    let plots = ring(&sim, city, 1).into_iter().chain(ring(&sim, city, 2));
    for plot in plots {
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(plot);
        sim.game.board.get_mut(plot).unwrap().owner = Some(OCCUPIER);
    }
    sim.game.diplomacy.relation_mut(LIBERATOR, FOUNDER).at_war = true;
    configuration_fixture::repair(&mut sim, LIBERATOR);
    (sim, city)
}

fn ring(sim: &Simulator, city: CityId, radius: u32) -> Vec<PlotId> {
    let center = sim.game.cities.get(city).unwrap().plot;
    sim.game
        .board
        .ids()
        .filter(|&plot| sim.game.board.distance(center, plot) == Some(radius))
        .collect()
}

fn at(sim: &Simulator, unit: UnitId) -> PlotId {
    sim.game.units.get(unit).unwrap().plot
}

fn capture(sim: &mut Simulator, city: CityId) -> UnitId {
    let site = sim.game.cities.get_mut(city).unwrap();
    site.hp = 1;
    let center = site.plot;
    let from = ring(sim, city, 1)[1];
    let attacker = unit(sim, LIBERATOR.0, UnitKind::Warrior, from);
    activate(sim, LIBERATOR);
    sim.execute(
        LIBERATOR,
        attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();
    assert_eq!(at(sim, attacker), center);
    assert_eq!(sim.game.cities.get(city).unwrap().owner, LIBERATOR);
    assert!(sim.game.systems.pending_captures.contains_key(&city));
    attacker
}

fn liberate(sim: &mut Simulator, city: CityId) -> Report {
    sim.execute(
        LIBERATOR,
        Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Liberate,
        }),
    )
    .unwrap()
}

fn placements(report: &Report) -> usize {
    report
        .events
        .iter()
        .filter(|event| *event == "A unit was expelled after City-State liberation")
        .count()
}

#[test]
fn lawful_civilian_escort_stays_and_parked_aircraft_follows_its_carrier() {
    let (mut sim, city) = fixture(PlayerKind::CityState);
    let inner = ring(&sim, city, 1);
    let civilian = unit(&mut sim, LIBERATOR.0, UnitKind::Builder, inner[0]);
    let anchor = unit(&mut sim, LIBERATOR.0, UnitKind::Archer, inner[0]);
    activate(&mut sim, LIBERATOR);
    sim.execute(
        LIBERATOR,
        Command::System(SystemCommand::Tactics(tactics::Command::LinkEscort {
            military: anchor,
            civilian,
        })),
    )
    .unwrap();
    assert_eq!(tactics::escort(&sim.game, civilian), Some(anchor));

    let carrier_from = inner[3];
    let carrier_to = ring(&sim, city, 2)
        .into_iter()
        .find(|&plot| sim.game.board.distance(carrier_from, plot) == Some(1))
        .unwrap();
    for plot in [carrier_from, carrier_to] {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    let carrier = unit(
        &mut sim,
        LIBERATOR.0,
        UnitKind::AircraftCarrier,
        carrier_from,
    );
    let plane = unit(&mut sim, LIBERATOR.0, UnitKind::Fighter, carrier_from);
    sim.game.systems.air.aircraft.insert(
        plane,
        Aircraft {
            base: Base::Carrier(carrier),
            patrol: None,
        },
    );
    capture(&mut sim, city);

    assert_eq!(placements(&liberate(&mut sim, city)), 3);
    assert_eq!(at(&sim, civilian), inner[0]);
    assert!(ring(&sim, city, 2).contains(&at(&sim, anchor)));
    assert_eq!(tactics::escort(&sim.game, civilian), None);
    assert_eq!(tactics::escort(&sim.game, anchor), None);
    assert_eq!(at(&sim, carrier), carrier_to);
    assert_eq!(at(&sim, plane), carrier_to);
    assert_eq!(
        sim.game.systems.air.aircraft[&plane].base,
        Base::Carrier(carrier)
    );
}

#[test]
fn major_city_liberation_does_not_require_first_ring_placement() {
    let (mut sim, city) = fixture(PlayerKind::Major);
    let first_ring = ring(&sim, city, 1)[0];
    let military = unit(&mut sim, LIBERATOR.0, UnitKind::Archer, first_ring);
    let attacker = capture(&mut sim, city);
    let center = at(&sim, attacker);

    assert_eq!(placements(&liberate(&mut sim, city)), 0);
    assert_eq!(sim.game.cities.get(city).unwrap().owner, FOUNDER);
    assert_eq!(at(&sim, attacker), center);
    assert_eq!(at(&sim, military), first_ring);
}

fn final_city_fixture(era: Era) -> (Simulator, CityId) {
    let (mut sim, _, _, _, _) = support::fixture();
    super::disable_domination(&mut sim.game);
    sim.game.world.era = era;
    assert_eq!(
        sim.game.players.insert(Player {
            kind: PlayerKind::CityState,
            name: "Geneva".into(),
            civilization: Some(PlayerCivilization::CityState(
                c6_sim::diplomacy::CityStateIdentity::Geneva
            )),
            government: Some(GovernmentKind::Chiefdom),
            government_history: c6_sim::government::initial_history(Some(GovernmentKind::Chiefdom)),
            alive: true,
            met: [LIBERATOR, OCCUPIER].into(),
            ..Default::default()
        }),
        FOUNDER
    );
    for major in [LIBERATOR, OCCUPIER] {
        sim.game.players.get_mut(major).unwrap().met.insert(FOUNDER);
        activate(&mut sim, major);
        configuration_fixture::repair(&mut sim, major);
    }
    diplomacy::ensure_city_states(&mut sim.game);
    let city = support::city(&mut sim.game, FOUNDER.0, PlotId(82));
    let city_state = sim.game.players.get_mut(FOUNDER).unwrap();
    city_state.capital_identity = Some(CapitalIdentity {
        first_founded_plot: PlotId(82),
        domination_city: city,
    });
    city_state.capital = Some(city);
    c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, FOUNDER);
    diplomacy::grant_envoys(&sim.rules, &mut sim.game, LIBERATOR, FOUNDER, 1);
    diplomacy::grant_envoys(&sim.rules, &mut sim.game, OCCUPIER, FOUNDER, 4);
    (sim, city)
}

#[test]
fn final_military_capture_eliminates_city_state_before_disposition() {
    let (mut sim, city) = final_city_fixture(Era::Ancient);
    let army = unit(&mut sim, FOUNDER.0, UnitKind::Warrior, PlotId(82));
    sim.game
        .players
        .get_mut(OCCUPIER)
        .unwrap()
        .gold
        .set_cents(9_000);
    sim.execute(
        OCCUPIER,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::LevyArmy {
            city_state: FOUNDER,
        })),
    )
    .unwrap();
    assert_eq!(sim.game.units.get(army).unwrap().owner, OCCUPIER);
    assert!(!sim.game.systems.diplomacy.levies[0].returned);
    engine::grant_research(
        &sim.rules,
        &mut sim.game,
        OCCUPIER,
        &ResearchKey::Civic(CivicId::ForeignTrade),
        true,
    )
    .unwrap();
    let trader = unit(&mut sim, OCCUPIER.0, UnitKind::Trader, PlotId(39));
    activate(&mut sim, OCCUPIER);
    configuration_fixture::repair(&mut sim, OCCUPIER);
    sim.execute(
        OCCUPIER,
        Command::System(SystemCommand::Trade(trade::Command::Establish {
            trader,
            destination: city,
        })),
    )
    .unwrap();
    assert!(trade::unit_route(&sim.game, trader).is_some());
    let settler = unit(&mut sim, FOUNDER.0, UnitKind::Settler, PlotId(81));
    let scout = unit(&mut sim, FOUNDER.0, UnitKind::Scout, PlotId(83));
    let builder = unit(&mut sim, FOUNDER.0, UnitKind::Builder, PlotId(98));
    diplomacy::enact_war_obligation(&mut sim.game, LIBERATOR, FOUNDER).unwrap();
    // The peaceful suzerain's quest remains active during the captor's war.
    sim.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&FOUNDER)
        .unwrap()
        .quests
        .insert(OCCUPIER, Quest::TrainUnit(UnitKind::Archer));
    let war = Diplomacy::key(LIBERATOR, FOUNDER);
    assert!(sim.game.systems.diplomacy.wars.contains_key(&war));
    assert_eq!(diplomacy::suzerain(&sim.game, FOUNDER), Some(OCCUPIER));

    capture(&mut sim, city);
    let city_state = sim.game.players.get(FOUNDER).unwrap();
    assert!(!city_state.alive);
    assert!(city_state.cities.is_empty());
    assert!(city_state.units.is_empty());
    assert!(city_state.capital.is_none());
    for unit in [army, settler, scout, builder] {
        assert!(!sim.game.units.contains(unit));
    }
    let levy = &sim.game.systems.diplomacy.levies[0];
    assert!(levy.returned);
    assert_eq!(levy.stock_turns_remaining, Some(0));
    assert!(levy.units.is_empty());
    assert!(sim.game.units.contains(trader));
    assert!(trade::unit_route(&sim.game, trader).is_none());
    assert!(!is_at_war(&sim.game, LIBERATOR, FOUNDER));
    assert!(!sim.game.systems.diplomacy.wars.contains_key(&war));
    assert!(
        sim.game.systems.diplomacy.city_states[&FOUNDER]
            .quests
            .is_empty()
    );
    assert_eq!(diplomacy::suzerain(&sim.game, FOUNDER), None);
    for major in [LIBERATOR, OCCUPIER] {
        assert!(
            !sim.game
                .players
                .get(major)
                .unwrap()
                .envoys
                .contains_key(&FOUNDER)
        );
    }

    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    liberate(&mut restored, city);
    let revived = restored.game.players.get(FOUNDER).unwrap();
    assert!(revived.alive);
    assert_eq!(
        revived.civilization,
        Some(PlayerCivilization::CityState(
            c6_sim::diplomacy::CityStateIdentity::Geneva
        ))
    );
    assert_eq!(revived.cities, [city]);
    assert_eq!(revived.capital, Some(city));
    assert!(revived.units.is_empty());
    assert!(!is_at_war(&restored.game, LIBERATOR, FOUNDER));
    assert_eq!(
        diplomacy::effective_envoys(&restored.game, LIBERATOR, FOUNDER),
        2
    );
    assert_eq!(
        diplomacy::effective_envoys(&restored.game, OCCUPIER, FOUNDER),
        0
    );
    assert_eq!(restored.game.active_player, LIBERATOR);
}

#[test]
fn original_capital_liberation_replaces_existing_assignments_when_city_state_lives() {
    let (mut sim, city) = final_city_fixture(Era::Ancient);
    let other = support::city(&mut sim.game, FOUNDER.0, PlotId(160));
    diplomacy::grant_envoys(&sim.rules, &mut sim.game, LIBERATOR, FOUNDER, 2);
    assert_eq!(
        diplomacy::effective_envoys(&sim.game, LIBERATOR, FOUNDER),
        3
    );
    diplomacy::enact_war_obligation(&mut sim.game, LIBERATOR, FOUNDER).unwrap();
    capture(&mut sim, city);
    assert!(sim.game.players.get(FOUNDER).unwrap().alive);
    assert!(is_at_war(&sim.game, LIBERATOR, FOUNDER));
    liberate(&mut sim, city);
    let state = sim.game.players.get(FOUNDER).unwrap();
    assert!(state.cities.contains(&other));
    assert!(!is_at_war(&sim.game, LIBERATOR, FOUNDER));
    assert_eq!(diplomacy::effective_envoys(&sim.game, OCCUPIER, FOUNDER), 0);
    assert_eq!(
        diplomacy::effective_envoys(&sim.game, LIBERATOR, FOUNDER),
        2
    );

    // Losing and liberating a non-original city leaves the living City-State
    // and its existing suzerain assignment intact.
    let (mut sim, original) = final_city_fixture(Era::Ancient);
    let other = support::city(&mut sim.game, FOUNDER.0, PlotId(160));
    let settler = unit(&mut sim, FOUNDER.0, UnitKind::Settler, PlotId(81));
    diplomacy::enact_war_obligation(&mut sim.game, LIBERATOR, FOUNDER).unwrap();
    capture(&mut sim, other);
    let city_state = sim.game.players.get(FOUNDER).unwrap();
    assert!(city_state.alive);
    assert_eq!(city_state.cities, [original]);
    assert_eq!(city_state.units, [settler]);
    assert_eq!(diplomacy::suzerain(&sim.game, FOUNDER), Some(OCCUPIER));
    assert!(is_at_war(&sim.game, LIBERATOR, FOUNDER));
    liberate(&mut sim, other);
    assert_eq!(diplomacy::suzerain(&sim.game, FOUNDER), Some(OCCUPIER));
    assert!(is_at_war(&sim.game, LIBERATOR, FOUNDER));
    assert_eq!(
        diplomacy::effective_envoys(&sim.game, LIBERATOR, FOUNDER),
        1
    );
}

#[test]
fn liberated_city_state_awards_envoys_for_the_world_era() {
    for (era, expected) in [
        (Era::Ancient, 2),
        (Era::Classical, 3),
        (Era::Medieval, 3),
        (Era::Renaissance, 6),
        (Era::Industrial, 6),
        (Era::Modern, 9),
        (Era::Future, 9),
    ] {
        let (mut sim, city) = final_city_fixture(era);
        diplomacy::enact_war_obligation(&mut sim.game, LIBERATOR, FOUNDER).unwrap();
        capture(&mut sim, city);
        liberate(&mut sim, city);
        assert_eq!(
            diplomacy::effective_envoys(&sim.game, LIBERATOR, FOUNDER),
            expected,
            "{era:?}"
        );
    }
}
