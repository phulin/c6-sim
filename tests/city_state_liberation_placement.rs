#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::{
    MovementPoints, Simulator,
    action_space::resolves,
    air::{Aircraft, Base},
    capital::CapitalIdentity,
    diplomacy::{self, Quest},
    engine::{self, AttackMode, AttackTarget, Command, Report},
    espionage::{Journey, MissionState, Spy},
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
    sim.game.diplomacy.relation_mut(LIBERATOR, FOUNDER).at_war = false;
    sim.game.players.get_mut(FOUNDER).unwrap().alive = true;
    let original = support::city(&mut sim.game, FOUNDER.0, PlotId(160));
    sim.game.players.get_mut(FOUNDER).unwrap().capital_identity = Some(CapitalIdentity {
        first_founded_plot: PlotId(160),
        domination_city: original,
    });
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
    assert_eq!(
        diplomacy::effective_envoys(&sim.game, LIBERATOR, FOUNDER),
        0
    );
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

fn final_city_fixture(era: Era) -> (Simulator, CityId) {
    let (mut sim, _, _, _, _) = support::fixture();
    super::disable_domination(&mut sim.game);
    sim.game.world.era = era;
    assert_eq!(
        sim.game.players.insert(Player {
            kind: PlayerKind::CityState,
            name: "Geneva".into(),
            civilization: "geneva".into(),
            government: "chiefdom".into(),
            government_history: c6_sim::government::initial_history("chiefdom"),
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
    let army = unit(&mut sim, FOUNDER.0, "warrior", PlotId(82));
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
    engine::grant_research(&sim.rules, &mut sim.game, OCCUPIER, "foreign_trade", true).unwrap();
    let trader = unit(&mut sim, OCCUPIER.0, "trader", PlotId(39));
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
    let settler = unit(&mut sim, FOUNDER.0, "settler", PlotId(81));
    let scout = unit(&mut sim, FOUNDER.0, "scout", PlotId(83));
    let builder = unit(&mut sim, FOUNDER.0, "builder", PlotId(98));
    diplomacy::enact_war_obligation(&mut sim.game, LIBERATOR, FOUNDER).unwrap();
    // The peaceful suzerain's quest remains active during the captor's war.
    sim.game
        .systems
        .diplomacy
        .city_states
        .get_mut(&FOUNDER)
        .unwrap()
        .quests
        .insert(OCCUPIER, Quest::TrainUnit("archer".into()));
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
    assert_eq!(revived.civilization, "geneva");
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
fn non_original_city_capture_and_liberation_preserve_the_living_city_state() {
    let (mut sim, original) = final_city_fixture(Era::Ancient);
    let other = support::city(&mut sim.game, FOUNDER.0, PlotId(160));
    let settler = unit(&mut sim, FOUNDER.0, "settler", PlotId(81));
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
}

#[test]
fn revived_city_state_skips_its_pending_seat_after_snapshot() {
    let (mut sim, city) = final_city_fixture(Era::Ancient);
    let player = sim.game.players.get_mut(LIBERATOR).unwrap();
    player.government = "classical_republic".into();
    player.government_history = c6_sim::government::initial_history("classical_republic");
    player.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&sim.rules, "classical_republic");
    player.civics.insert("political_philosophy".into());
    player.unassigned_envoys = 5;
    activate(&mut sim, LIBERATOR);
    configuration_fixture::select(&mut sim, LIBERATOR, &["diplomatic_league"]);
    diplomacy::enact_war_obligation(&mut sim.game, LIBERATOR, FOUNDER).unwrap();
    capture(&mut sim, city);
    liberate(&mut sim, city);
    let player = sim.game.players.get(LIBERATOR).unwrap();
    assert_eq!(player.envoys[&FOUNDER], 2);
    assert_eq!(player.unassigned_envoys, 5);

    let mut snapshot: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let flow = snapshot["game"]["flow"].as_object_mut().unwrap();
    let skipped = flow.remove("revived_players").unwrap();
    assert_eq!(skipped, serde_json::json!([FOUNDER]));
    flow.insert("revived_city_states".into(), skipped);
    let mut sim = Simulator::from_snapshot_json(sim.rules, &snapshot.to_string()).unwrap();
    let next_round = sim.game.turn + 1;
    for _ in 0..40 {
        if sim.game.active_player == FOUNDER {
            assert_eq!(sim.game.turn, next_round);
            return;
        }
        resolve_turn_decision(&mut sim);
    }
    panic!("did not reach the revived City-State's next-round activation");
}

fn resolve_turn_decision(sim: &mut Simulator) -> Report {
    let actor = sim.game.active_player;
    let view = sim.player_view().unwrap();
    let command = view
        .end_turn_option()
        .or_else(|| {
            view.action_space()
                .unwrap()
                .representative_commands()
                .into_iter()
                .find(|command| {
                    view.obligations()
                        .iter()
                        .any(|need| resolves(need, command))
                })
        })
        .expect("fixture resolves every required decision");
    sim.execute(actor, command).unwrap()
}

#[test]
fn revived_major_skips_upkeep_and_opening_until_the_next_round_after_snapshot() {
    let (mut sim, city) = fixture(PlayerKind::Major);
    let founder = sim.game.players.get_mut(FOUNDER).unwrap();
    founder.leader = "trajan".into();
    founder.government_history = c6_sim::government::initial_history("chiefdom");
    assert!(!founder.alive);
    let round = sim.game.turn;
    capture(&mut sim, city);
    let report = liberate(&mut sim, city);
    assert_eq!(report.next_player, Some(LIBERATOR));
    assert_eq!(sim.game.cities.get(city).unwrap().owner, FOUNDER);
    let founder = sim.game.players.get(FOUNDER).unwrap();
    assert!(founder.alive);
    assert_eq!(founder.capital, Some(city));
    let starting_gold = founder.gold.cents();

    // Supply a due deployment to observe the first opening checkpoint.
    let center = sim.game.cities.get(city).unwrap().plot;
    let spy = unit(&mut sim, FOUNDER.0, "spy", center);
    let traveling = MissionState::Traveling {
        city,
        owner: FOUNDER,
        due: round,
        journey: Some(Journey::StockDeployment),
    };
    sim.game.systems.espionage.spies.insert(
        spy,
        Spy {
            owner: FOUNDER,
            level: 0,
            promotions: Default::default(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Vec::new(),
            status: traveling.clone(),
            intel: Vec::new(),
        },
    );

    // Add a depleted unit to measure when the first readiness reset runs.
    let plot = ring(&sim, city, 1)[0];
    let warrior = unit(&mut sim, FOUNDER.0, "warrior", plot);
    sim.game.units.get_mut(warrior).unwrap().movement = MovementPoints::ZERO;

    let mut sim = Simulator::new(sim.rules, sim.game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let established = format!("spy {} established", spy.0);
    for _ in 0..40 {
        for candidate in [&sim, &restored] {
            assert_eq!(
                candidate.game.players.get(FOUNDER).unwrap().gold.cents(),
                starting_gold
            );
            assert_eq!(
                candidate.game.units.get(warrior).unwrap().movement,
                MovementPoints::ZERO
            );
            assert_eq!(
                candidate.game.systems.espionage.spies[&spy].status,
                traveling
            );
        }
        let report = resolve_turn_decision(&mut sim);
        let loaded_report = resolve_turn_decision(&mut restored);
        assert_eq!(report.events, loaded_report.events);
        assert_eq!(report.next_player, loaded_report.next_player);
        assert_eq!(report.round, loaded_report.round);
        if report.next_player == Some(FOUNDER) {
            assert_eq!(report.round, round + 1);
            assert!(report.events.contains(&established));
            assert!(sim.game.players.get(FOUNDER).unwrap().gold.cents() > starting_gold);
            assert!(sim.game.units.get(warrior).unwrap().movement > MovementPoints::ZERO);
            assert_eq!(
                sim.game.systems.espionage.spies[&spy].status,
                MissionState::Ready {
                    city,
                    owner: FOUNDER
                }
            );
            assert_eq!(
                sim.snapshot_json().unwrap(),
                restored.snapshot_json().unwrap()
            );
            return;
        }
        assert!(!report.events.contains(&established));
    }
    panic!("did not reach the revived civilization's next-round activation");
}

#[test]
fn living_major_keeps_its_pending_seat_after_liberation() {
    let (mut sim, city) = fixture(PlayerKind::Major);
    let founder = sim.game.players.get_mut(FOUNDER).unwrap();
    founder.alive = true;
    let existing = support::city(&mut sim.game, FOUNDER.0, PlotId(160));
    sim.game.players.get_mut(FOUNDER).unwrap().capital = Some(existing);
    let round = sim.game.turn;
    capture(&mut sim, city);
    liberate(&mut sim, city);
    for _ in 0..40 {
        if sim.game.active_player == FOUNDER {
            assert_eq!(sim.game.turn, round);
            return;
        }
        resolve_turn_decision(&mut sim);
    }
    panic!("did not reach the living civilization's current-round activation");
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
