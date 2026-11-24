#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::{
    Simulator,
    air::{Aircraft, Base},
    diplomacy,
    engine::{AttackMode, AttackTarget, Command, Report},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Player, PlayerKind, Terrain},
    systems::{CaptureDisposition, SystemCommand, is_at_war},
    tactics,
};
use support::{activate, attack, unit};

const LIBERATOR: PlayerId = PlayerId(0);
const OCCUPIER: PlayerId = PlayerId(1);
const FOUNDER: PlayerId = PlayerId(2);

fn fixture(kind: PlayerKind) -> (Simulator, CityId) {
    let (mut sim, _, city, _, _) = support::fixture();
    super::disable_domination(&mut sim.game);
    let civilization = if kind == PlayerKind::CityState {
        "geneva"
    } else {
        "rome"
    };
    assert_eq!(
        sim.game.players.insert(Player {
            kind,
            civilization: civilization.into(),
            government: "chiefdom".into(),
            met: [LIBERATOR, OCCUPIER].into(),
            ..Default::default()
        }),
        FOUNDER
    );
    for major in [LIBERATOR, OCCUPIER] {
        let player = sim.game.players.get_mut(major).unwrap();
        player.civics.insert("early_empire".into());
        player.met.insert(FOUNDER);
    }
    if kind == PlayerKind::CityState {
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
    let attacker = unit(sim, LIBERATOR.0, "warrior", from);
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
fn military_placement_uses_suzerainty_and_keeps_lawful_outer_ring_units() {
    let (mut sim, city) = fixture(PlayerKind::CityState);
    let outer = ring(&sim, city, 2);
    let outer_unit = unit(&mut sim, LIBERATOR.0, "archer", outer[0]);
    let wartime_visitor = unit(&mut sim, OCCUPIER.0, "archer", outer[1]);
    let attacker = capture(&mut sim, city);
    let mut expected_rng = sim.game.rng.clone();

    assert_eq!(placements(&liberate(&mut sim, city)), 1);
    assert_eq!(sim.game.cities.get(city).unwrap().owner, FOUNDER);
    assert!(!is_at_war(&sim.game, LIBERATOR, FOUNDER));
    assert!(is_at_war(&sim.game, OCCUPIER, FOUNDER));
    assert_eq!(
        diplomacy::effective_envoys(&sim.game, LIBERATOR, FOUNDER),
        3
    );
    assert_eq!(diplomacy::suzerain(&sim.game, FOUNDER), Some(LIBERATOR));
    assert_eq!(at(&sim, outer_unit), outer[0]);
    assert_eq!(at(&sim, wartime_visitor), outer[1]);
    assert_eq!(at(&sim, attacker), outer[2]);
    // The three Envoy border grants each have a tied winning score.
    for _ in 0..3 {
        expected_rng.gameplay.next_u64();
    }
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn lawful_civilian_escort_stays_and_parked_aircraft_follows_its_carrier() {
    let (mut sim, city) = fixture(PlayerKind::CityState);
    let inner = ring(&sim, city, 1);
    let civilian = unit(&mut sim, LIBERATOR.0, "builder", inner[0]);
    let anchor = unit(&mut sim, LIBERATOR.0, "archer", inner[0]);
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
    let carrier = unit(&mut sim, LIBERATOR.0, "aircraft_carrier", carrier_from);
    let plane = unit(&mut sim, LIBERATOR.0, "fighter", carrier_from);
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
fn restored_territory_applies_ordinary_closed_borders_without_suzerainty() {
    let (mut sim, city) = fixture(PlayerKind::CityState);
    sim.game.players.get_mut(FOUNDER).unwrap().alive = true;
    support::city(&mut sim.game, FOUNDER.0, PlotId(160));
    let rival = sim.game.players.insert(Player {
        kind: PlayerKind::Major,
        civilization: "rome".into(),
        government: "chiefdom".into(),
        alive: true,
        civics: ["early_empire".into()].into(),
        met: [OCCUPIER, LIBERATOR].into(),
        envoys: [(FOUNDER, 6)].into(),
        ..Default::default()
    });
    // The rival can stand here under both majors before the City-State is restored.
    for from in [OCCUPIER, LIBERATOR] {
        sim.game.players.get_mut(from).unwrap().met.insert(rival);
        let offer = sim.game.systems.diplomacy.offers.len() as u32;
        diplomacy::apply_checked(
            &sim.rules,
            &mut sim.game,
            from,
            diplomacy::Command::Propose {
                target: rival,
                give: diplomacy::Terms {
                    open_borders: true,
                    ..Default::default()
                },
                receive: diplomacy::Terms::default(),
                duration: 30,
            },
        )
        .unwrap();
        diplomacy::apply_checked(
            &sim.rules,
            &mut sim.game,
            rival,
            diplomacy::Command::Respond {
                offer,
                accept: true,
            },
        )
        .unwrap();
    }
    let inner = ring(&sim, city, 1);
    let outer = ring(&sim, city, 2);
    let rival_same_ring = unit(&mut sim, rival.0, "warrior", inner[0]);
    let liberator_outer = unit(&mut sim, LIBERATOR.0, "builder", outer[0]);
    let occupier_outer = unit(&mut sim, OCCUPIER.0, "archer", outer[1]);
    let attacker = capture(&mut sim, city);
    let center = sim.game.cities.get(city).unwrap().plot;
    let visitors = [
        (attacker, center),
        (liberator_outer, outer[0]),
        (occupier_outer, outer[1]),
    ];
    assert_eq!(at(&sim, rival_same_ring), inner[0]);
    for (visitor, origin) in visitors {
        assert_eq!(at(&sim, visitor), origin);
    }

    assert_eq!(placements(&liberate(&mut sim, city)), 3);
    assert_eq!(diplomacy::suzerain(&sim.game, FOUNDER), Some(rival));
    assert_eq!(sim.game.board.get(inner[0]).unwrap().owner, Some(FOUNDER));
    assert_eq!(at(&sim, rival_same_ring), inner[0]);
    for (visitor, origin) in visitors {
        assert_eq!(sim.game.board.get(origin).unwrap().owner, Some(FOUNDER));
        let plot = at(&sim, visitor);
        assert_ne!(sim.game.board.get(plot).unwrap().owner, Some(FOUNDER));
    }
}

#[test]
fn major_city_liberation_does_not_require_first_ring_placement() {
    let (mut sim, city) = fixture(PlayerKind::Major);
    let first_ring = ring(&sim, city, 1)[0];
    let military = unit(&mut sim, LIBERATOR.0, "archer", first_ring);
    let attacker = capture(&mut sim, city);
    let center = at(&sim, attacker);

    assert_eq!(placements(&liberate(&mut sim, city)), 0);
    assert_eq!(sim.game.cities.get(city).unwrap().owner, FOUNDER);
    assert_eq!(at(&sim, attacker), center);
    assert_eq!(at(&sim, military), first_ring);
}
