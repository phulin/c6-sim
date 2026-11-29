use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    engine::{Command as EngineCommand, Report, Simulator},
    espionage::{self, Command, EscapeRoute, Journey, Mission, MissionState, Promotion},
    ids::*,
    model::*,
    query,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;
fn fixture() -> (Ruleset, Game, UnitId, CityId, CityId, DistrictId) {
    fixture_with_barbarians(true)
}
fn fixture_with_barbarians(
    barbarians: bool,
) -> (Ruleset, Game, UnitId, CityId, CityId, DistrictId) {
    let mut r = stock_ruleset();
    espionage::install_rules(&mut r);
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians,
            ..Default::default()
        },
    )
    .unwrap();
    g.units = Default::default();
    g.cities = Default::default();
    g.districts = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.cities.clear();
        p.capital = None;
    }
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut g.board.plots {
        *p = Plot::default();
    }
    let a = PlayerId(0);
    let b = PlayerId(1);
    let home = g.cities.insert(City {
        owner: a,
        founder: a,
        plot: PlotId(0),
        population: 5,
        loyalty: 100,
        hp: 200,
        ..Default::default()
    });
    let away = g.cities.insert(City {
        owner: b,
        founder: b,
        plot: PlotId(5),
        population: 5,
        loyalty: 100,
        hp: 200,
        ..Default::default()
    });
    for (owner, city, plot) in [(a, home, PlotId(0)), (b, away, PlotId(5))] {
        let center = g.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..Default::default()
        });
        g.cities.get_mut(city).unwrap().districts.push(center);
        let p = g.players.get_mut(owner).unwrap();
        p.cities.push(city);
        p.capital = Some(city);
        let tile = g.board.get_mut(plot).unwrap();
        tile.city = Some(city);
        tile.owner = Some(owner);
        tile.district = Some(center);
    }
    let p = g.players.get_mut(a).unwrap();
    p.civics.insert(CivicId::DiplomaticService);
    p.met.insert(b);
    p.known_plots
        .insert(PlotId(5), g.board.get(PlotId(5)).unwrap().clone());
    let spy = g.units.insert(Unit {
        owner: a,
        kind: UnitKind::Spy,
        plot: PlotId(0),
        hp: 100,
        movement: c6_sim::MovementPoints::ONE,
        ..Default::default()
    });
    g.players.get_mut(a).unwrap().units.push(spy);
    let district = g.districts.insert(District {
        city: away,
        kind: DistrictKind::CommercialHub,
        plot: PlotId(6),
        ..Default::default()
    });
    g.cities.get_mut(away).unwrap().districts.push(district);
    let tile = g.board.get_mut(PlotId(6)).unwrap();
    tile.owner = Some(b);
    tile.district = Some(district);
    (r, g, spy, home, away, district)
}
fn act(r: &Ruleset, g: &mut Game, actor: PlayerId, c: Command) {
    espionage::validate(r, g, actor, &c).unwrap();
    espionage::apply(r, g, actor, c);
}
fn establish(r: &Ruleset, g: &mut Game, spy: UnitId, city: CityId) {
    act(r, g, PlayerId(0), Command::Travel { spy, city });
    finish_travel(r, g, PlayerId(0), spy);
}
fn finish_travel(r: &Ruleset, g: &mut Game, owner: PlayerId, spy: UnitId) {
    let MissionState::Traveling { due, .. } = g.systems.espionage.spies[&spy].status else {
        panic!("travel should lock a due turn");
    };
    g.turn = due;
    espionage::on_player_turn(r, g, owner);
}
#[test]
fn reconcile_removes_destroyed_districts_from_spy_intel() {
    let (rules, mut game, spy, _, away, district) = fixture();
    establish(&rules, &mut game, spy, away);
    let record = &game.systems.espionage.spies[&spy];
    assert!(record.intel.iter().any(|intel| intel.district == district));
    let retained: Vec<_> = record
        .intel
        .iter()
        .map(|intel| intel.district)
        .filter(|&id| id != district)
        .collect();
    assert!(!retained.is_empty());
    let mission = record.status.clone();
    let rng = game.rng.clone();

    game.districts.remove(district).unwrap();
    espionage::reconcile(&rules, &mut game);

    let record = &game.systems.espionage.spies[&spy];
    assert_eq!(
        record
            .intel
            .iter()
            .map(|intel| intel.district)
            .collect::<Vec<_>>(),
        retained
    );
    assert_eq!(record.status, mission);
    assert_eq!(game.rng, rng);
}

#[test]
fn reconcile_expires_source_networks_without_registered_spies() {
    let (rules, mut game, spy, _, away, _) = fixture();
    establish(&rules, &mut game, spy, away);
    let until = game.turn + 1;
    game.systems
        .espionage
        .spies
        .get_mut(&spy)
        .unwrap()
        .sources_until = until;
    espionage::reconcile(&rules, &mut game);
    assert_eq!(game.systems.espionage.spies[&spy].sources_until, 0);
    game.systems.espionage.spies.clear();

    espionage::reconcile(&rules, &mut game);
    let state = serde_json::to_value(&game.systems.espionage).unwrap();
    assert_eq!(state["sources"]["0"][away.0.to_string()]["until"], until);

    game.turn = until;
    espionage::reconcile(&rules, &mut game);
    let state = serde_json::to_value(&game.systems.espionage).unwrap();
    assert_eq!(state["sources"], serde_json::json!({}));
}

fn active_simulator(rules: &Ruleset, game: &Game, actor: PlayerId) -> Simulator {
    assert_eq!(game.active_player, actor);
    Simulator {
        rules: Arc::new(rules.clone()),
        game: game.clone(),
    }
}

fn mission_rng(rolls: std::ops::Range<u32>) -> c6_sim::rng::Rng {
    (0..10_000)
        .map(c6_sim::rng::Rng::new)
        .find(|rng| rolls.contains(&rng.clone().below(216).unwrap()))
        .expect("seed for mission outcome")
}

fn escape_rng(
    police_weight: u32,
    police_tickets: std::ops::Range<u32>,
    outcome_tickets: std::ops::Range<u32>,
) -> c6_sim::rng::Rng {
    (0..10_000)
        .map(c6_sim::rng::Rng::stock_gameplay)
        .find(|rng| {
            let mut candidate = rng.clone();
            police_tickets.contains(&candidate.below(police_weight).unwrap())
                && outcome_tickets.contains(&candidate.below(216).unwrap())
        })
        .expect("seed for police and escape outcome")
}

fn force_success(g: &mut Game) {
    g.rng.gameplay = mission_rng(215..216);
}

#[test]
fn mission_outcome_precedes_escape_and_interception_needs_no_route() {
    let (rules, mut game, spy, home, city, district) = fixture();
    let (actor, captor) = (PlayerId(0), PlayerId(1));
    establish(&rules, &mut game, spy, city);
    assert_eq!(
        espionage::success_probability(&rules, &game, spy, Mission::SiphonFunds, Some(district)),
        50,
    );
    let command = Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(district),
    };
    let start_rng = game.rng.clone();
    act(&rules, &mut game, actor, command);
    assert_eq!(game.rng, start_rng);
    let MissionState::Active { due, .. } = game.systems.espionage.spies[&spy].status else {
        panic!("mission should be active");
    };
    game.turn = due - 1;
    espionage::on_player_turn(&rules, &mut game, actor);
    assert_eq!(game.rng, start_rng);
    game.turn = due;

    for (roll, status) in [
        (0, None),
        (10, Some(MissionState::Captured { captor })),
        (35, Some(MissionState::EscapeChoice { city, captor })),
        (
            81,
            Some(MissionState::Ready {
                city,
                owner: captor,
            }),
        ),
    ] {
        let mut game = game.clone();
        game.rng.gameplay = (0..10_000)
            .map(c6_sim::rng::Rng::stock_gameplay)
            .find(|rng| {
                let mut candidate = rng.clone();
                let mission = candidate.below(216).unwrap();
                candidate.below(5).unwrap();
                mission == roll && candidate.below(216).unwrap() >= 181
            })
            .unwrap();
        let mut expected_rng = game.rng.clone();
        assert_eq!(expected_rng.gameplay.below(216), Some(roll));
        espionage::on_player_turn(&rules, &mut game, actor);
        assert_eq!(game.rng, expected_rng);
        let agent = game.systems.espionage.spies.get(&spy);
        assert_eq!(agent.map(|agent| &agent.status), status.as_ref());
        assert_eq!(game.units.contains(spy), status.is_some());

        let saved = serde_json::to_string(&game).unwrap();
        let mut game: Game = serde_json::from_str(&saved).unwrap();
        espionage::validate_state(&rules, &game).unwrap();
        let escape = Command::Escape {
            spy,
            route: EscapeRoute::Foot,
        };
        if roll == 35 {
            expected_rng.gameplay.below(5).unwrap();
            expected_rng.gameplay.below(216).unwrap();
            act(&rules, &mut game, actor, escape);
            assert_eq!(game.rng, expected_rng);
            assert!(matches!(
                game.systems.espionage.spies[&spy].status,
                MissionState::Traveling { city, owner, .. } if city == home && owner == actor
            ));
        } else {
            assert!(espionage::validate(&rules, &game, actor, &escape).is_err());
        }
        assert_eq!(game.rng, expected_rng);
    }
}

#[test]
fn quick_speed_truncates_a_linguist_mission_after_reduction() {
    for (speed, unreduced_turns) in [(GameSpeed::Quick.percent(), 5), (75, 6)] {
        let (rules, mut game, spy, _, city, _) = fixture();
        let actor = PlayerId(0);
        establish(&rules, &mut game, spy, city);
        game.systems.environment.speed_percent = speed;
        let mission = Mission::GainSources;
        assert_eq!(
            active_simulator(&rules, &game, actor)
                .player_view()
                .unwrap()
                .spy_mission_turns(spy, mission),
            Some(unreduced_turns)
        );
        let agent = game.systems.espionage.spies.get_mut(&spy).unwrap();
        agent.level = 1;
        agent.promotions.insert(Promotion::Linguist);
        let rng = game.rng.clone();
        assert_eq!(
            active_simulator(&rules, &game, actor)
                .player_view()
                .unwrap()
                .spy_mission_turns(spy, mission),
            Some(4)
        );
        act(
            &rules,
            &mut game,
            actor,
            Command::Start {
                spy,
                mission,
                district: None,
            },
        );
        let saved = serde_json::to_string(&game).unwrap();
        let game: Game = serde_json::from_str(&saved).unwrap();
        assert!(matches!(
            game.systems.espionage.spies[&spy].status,
            MissionState::Active { due, .. } if due == game.turn + 4
        ));
        assert_eq!(game.rng, rng);
    }
}

fn siphon_fixture(players: u32, defender: PlayerId) -> (Simulator, CityId, DistrictId) {
    siphon_fixture_with_unfounded_player(players, defender, None)
}

fn siphon_fixture_with_unfounded_player(
    players: u32,
    defender: PlayerId,
    unfounded: Option<PlayerId>,
) -> (Simulator, CityId, DistrictId) {
    let mut rules = stock_ruleset();
    rules
        .technologies
        .get_mut(&ResearchKey::Technology(TechnologyId::Pottery))
        .unwrap()
        .cost = 100_000;
    rules
        .civics
        .get_mut(&ResearchKey::Civic(CivicId::CodeOfLaws))
        .unwrap()
        .cost = 100_000;
    rules.units.get_mut(UnitKind::Scout).unwrap().cost = 100_000;
    rules
        .buildings
        .get_mut(BuildingKind::Market)
        .unwrap()
        .yields
        .gold = 1_200;
    let rules = Arc::new(rules);
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            // Both capital starts are within land Trade Route range.
            map_seed: Some(54),
            map_profile: c6_sim::setup::MapProfile::Pangaea,
            game_speed: GameSpeed::Online,
            major_players: players,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            disaster_intensity: c6_sim::setup::DisasterIntensity::Minimal,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator { rules, game };
    for owner in (0..players).map(PlayerId) {
        if Some(owner) == unfounded {
            sim.game.players.get_mut(owner).unwrap().units.clear();
            continue;
        }
        sim.game.active_player = owner;
        let settler = sim
            .game
            .players
            .get(owner)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|&id| sim.game.units.get(id).unwrap().kind == UnitKind::Settler)
            .unwrap();
        sim.execute(
            owner,
            EngineCommand::FoundCity {
                settler,
                name: format!("City {}", owner.0),
            },
        )
        .unwrap();
        let city = sim.game.players.get(owner).unwrap().capital.unwrap();
        sim.execute(
            owner,
            EngineCommand::SetProduction {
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
    sim.game.active_player = PlayerId(0);
    let city = sim.game.players.get(defender).unwrap().capital.unwrap();
    let city_state = sim.game.cities.get_mut(city).unwrap();
    let plot = city_state
        .territory
        .iter()
        .copied()
        .find(|&p| p != city_state.plot)
        .unwrap();
    let district = sim.game.districts.insert(District {
        city,
        kind: DistrictKind::CommercialHub,
        plot,
        ..Default::default()
    });
    city_state.districts.push(district);
    sim.game.board.get_mut(plot).unwrap().district = Some(district);
    (sim, city, district)
}

fn start_siphon(sim: &mut Simulator, city: CityId, district: DistrictId) -> (UnitId, u32) {
    let actor = sim.game.active_player;
    let player = sim.game.players.get_mut(actor).unwrap();
    let plot = sim
        .game
        .cities
        .get(player.capital.unwrap_or(city))
        .unwrap()
        .plot;
    let spy = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Spy,
        plot,
        hp: 100,
        ..Default::default()
    });
    player.units.push(spy);
    sim.game.systems.espionage.spies.insert(
        spy,
        espionage::Spy {
            owner: actor,
            level: 0,
            promotions: Default::default(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Default::default(),
            status: MissionState::Ready {
                city,
                owner: sim.game.cities.get(city).unwrap().owner,
            },
            intel: vec![espionage::DistrictIntel {
                district,
                kind: DistrictKind::CommercialHub,
            }],
        },
    );
    sim.execute(
        actor,
        EngineCommand::System(SystemCommand::Espionage(Command::Start {
            spy,
            mission: Mission::SiphonFunds,
            district: Some(district),
        })),
    )
    .unwrap();
    let MissionState::Active { due, .. } = sim.game.systems.espionage.spies[&spy].status else {
        panic!("Siphon Funds did not begin");
    };
    (spy, due)
}

fn end_activation(sim: &mut Simulator) -> Report {
    sim.execute(sim.game.active_player, EngineCommand::EndTurn)
        .unwrap()
}

fn deploy_spy(sim: &mut Simulator, destination: CityId) -> UnitId {
    let spy = add_spy_for_travel(sim, destination);
    travel_spy(sim, spy, destination);
    spy
}

fn add_spy_for_travel(sim: &mut Simulator, destination: CityId) -> UnitId {
    let actor = sim.game.active_player;
    let city = sim.game.cities.get(destination).unwrap();
    let (host, target) = (city.owner, city.plot);
    let player = sim.game.players.get_mut(actor).unwrap();
    let plot = player
        .capital
        .and_then(|capital| sim.game.cities.get(capital))
        .map_or(target, |capital| capital.plot);
    if host != actor {
        player.met.insert(host);
        player
            .known_plots
            .insert(target, sim.game.board.get(target).unwrap().clone());
    }
    let spy = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Spy,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::ONE,
        ..Default::default()
    });
    player.units.push(spy);
    spy
}

fn travel_spy(sim: &mut Simulator, spy: UnitId, destination: CityId) {
    let order = EngineCommand::System(SystemCommand::Espionage(Command::Travel {
        spy,
        city: destination,
    }));
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    sim.execute(sim.game.active_player, order).unwrap();
}

#[test]
fn departing_with_the_last_spy_defeats_an_unfounded_player() {
    let (owner, host) = (PlayerId(0), PlayerId(1));
    let (mut sim, city, _) = siphon_fixture_with_unfounded_player(3, host, Some(owner));
    let spy = add_spy_for_travel(&mut sim, city);
    let order = EngineCommand::System(SystemCommand::Espionage(Command::Travel { spy, city }));
    assert!(sim.player_view().unwrap().allows(&order).unwrap());

    let report = sim.execute(owner, order).unwrap();

    assert!(!sim.game.players.get(owner).unwrap().alive);
    assert_eq!(
        c6_sim::unit_economy::total_gold_maintenance(&sim.rules, &sim.game, owner),
        0
    );
    assert_eq!(
        (report.next_player, sim.game.active_player),
        (Some(host), host)
    );
    assert!(sim.player_view().unwrap().spy_status(spy).is_none());
    let snapshot = sim.snapshot_json().unwrap();
    let wire: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(
        wire["game"]["units"]["detached_owner_units"],
        serde_json::json!([spy])
    );
    let mut loaded = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    espionage::reconcile(&loaded.rules, &mut loaded.game);
    assert!(matches!(
        loaded.game.systems.espionage.spies[&spy].status,
        MissionState::Traveling { city: destination, .. } if destination == city
    ));
}

#[test]
fn a_defeated_players_traveling_spy_arrives_on_the_first_opening_after_liberation() {
    use c6_sim::systems::{CaptureDisposition, PendingCapture};

    let (owner, host, liberator) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let (mut sim, destination, _) = siphon_fixture(3, host);
    let home = sim.game.players.get(owner).unwrap().capital.unwrap();
    let reserve = add_warrior(&mut sim, owner, home);
    let spy = deploy_spy(&mut sim, destination);
    let traveling = sim.game.systems.espionage.spies[&spy].status.clone();
    let MissionState::Traveling { due, .. } = traveling else {
        panic!("expected a scheduled deployment");
    };

    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, home, liberator).unwrap();
    sim.execute(owner, EngineCommand::DisbandUnit { unit: reserve })
        .unwrap();
    assert!(!sim.game.players.get(owner).unwrap().alive);
    while (sim.game.turn, sim.game.active_player) != (due + 1, liberator) {
        assert!(sim.game.turn <= due + 1);
        if sim.game.active_player == liberator
            && sim.game.cities.get(home).unwrap().production.is_none()
        {
            sim.execute(
                liberator,
                EngineCommand::SetProduction {
                    city: home,
                    production: Production::Unit(UnitKind::Scout.into()),
                },
            )
            .unwrap();
        }
        end_activation(&mut sim);
        assert_eq!(sim.game.systems.espionage.spies[&spy].status, traveling);
    }

    sim.game.systems.pending_captures.insert(
        home,
        PendingCapture {
            captor: liberator,
            previous_owner: owner,
        },
    );
    sim.execute(
        liberator,
        EngineCommand::System(SystemCommand::ResolveCapturedCity {
            city: home,
            disposition: CaptureDisposition::Liberate,
        }),
    )
    .unwrap();
    assert!(sim.game.players.get(owner).unwrap().alive);
    assert_eq!(sim.game.systems.espionage.spies[&spy].status, traveling);

    let report = loop {
        assert!(sim.game.turn <= due + 2);
        let report = end_activation(&mut sim);
        if report.next_player == Some(owner) {
            break report;
        }
        assert_eq!(sim.game.systems.espionage.spies[&spy].status, traveling);
    };
    assert_eq!(
        sim.game.systems.espionage.spies[&spy].status,
        MissionState::Ready {
            city: destination,
            owner: host,
        }
    );
    assert!(
        report
            .events
            .contains(&format!("spy {} established", spy.0))
    );
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn intercepting_the_last_stationed_spy_defeats_an_unfounded_player() {
    use c6_sim::research_boosts::Historical;

    let (owner, host) = (PlayerId(0), PlayerId(1));
    let (mut sim, city, district) = siphon_fixture_with_unfounded_player(3, host, Some(owner));
    let (spy, due) = start_siphon(&mut sim, city, district);
    before_spy_opening(&mut sim, owner, due);
    let mut outcomes = [false; 2];

    for seed in 0..100 {
        let mut candidate = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        candidate.game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(seed);
        let report = end_activation(&mut candidate);
        if candidate.game.players.get(owner).unwrap().alive {
            continue;
        }

        let killed = candidate
            .game
            .systems
            .research_boosts
            .players
            .get(&host)
            .and_then(|history| history.counters.get(&Historical::SpyKilled))
            .is_some_and(|&count| count == 1);
        let snapshot = candidate.snapshot_json().unwrap();
        let wire: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
        let record = &wire["game"]["systems"]["espionage"]["stock_spies_without_return"][0];
        if killed {
            assert!(record.is_null());
        } else {
            assert_eq!(record["source"], serde_json::json!(spy));
            assert_eq!(
                record["spy"]["status"]["Captured"]["captor"],
                serde_json::json!(host)
            );
        }
        assert_eq!(report.next_player, Some(host));
        assert!(!candidate.game.units.contains(spy));
        let release = EngineCommand::System(SystemCommand::Espionage(Command::Release { spy }));
        assert!(!candidate.player_view().unwrap().allows(&release).unwrap());
        assert!(candidate.validate(host, &release).is_err());
        Simulator::from_snapshot_json(candidate.rules.clone(), &snapshot).unwrap();

        outcomes[usize::from(killed)] = true;
        if outcomes == [true; 2] {
            return;
        }
    }
    assert_eq!(outcomes, [true; 2]);
}

fn add_warrior(sim: &mut Simulator, owner: PlayerId, city: CityId) -> UnitId {
    let unit = sim.game.units.insert(Unit {
        owner,
        kind: UnitKind::Warrior,
        plot: sim.game.cities.get(city).unwrap().plot,
        hp: 100,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(unit);
    unit
}

#[test]
fn zero_turn_stock_deployment_to_own_city_waits_for_next_opening() {
    let actor = PlayerId(0);
    let (mut sim, home, district) = siphon_fixture(2, actor);
    sim.game.districts.get_mut(district).unwrap().kind = DistrictKind::Aerodrome;
    let turn = sim.game.turn;
    let spy = deploy_spy(&mut sim, home);
    let traveling = MissionState::Traveling {
        city: home,
        owner: actor,
        due: turn,
        journey: Some(Journey::StockDeployment),
    };
    assert_eq!(sim.game.systems.espionage.spies[&spy].status, traveling);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .add_cents(10_000);
    let mut control = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    Arc::make_mut(&mut control.rules)
        .units
        .get_mut(UnitKind::Spy)
        .unwrap()
        .maintenance = 0;
    for _ in 0..4 {
        end_activation(&mut sim);
        end_activation(&mut control);
        if sim.game.active_player == actor {
            assert_eq!(sim.game.turn, turn + 1);
            assert_eq!(
                sim.game.systems.espionage.spies[&spy].status,
                MissionState::Ready {
                    city: home,
                    owner: actor
                }
            );
            assert_eq!(
                sim.game.players.get(actor).unwrap().gold,
                control.game.players.get(actor).unwrap().gold,
            );
            return;
        }
        assert_eq!(sim.game.systems.espionage.spies[&spy].status, traveling);
    }
    panic!("owner never opened the next turn");
}

fn gold(sim: &Simulator, player: PlayerId) -> i32 {
    sim.game.players.get(player).unwrap().gold.cents()
}

fn budget_income(sim: &Simulator, actor: PlayerId) -> i32 {
    sim.game
        .players
        .get(actor)
        .unwrap()
        .cities
        .iter()
        .map(|&city| query::city_yields(&sim.rules, &sim.game, city).gold)
        .sum::<i32>()
        - c6_sim::unit_economy::total_gold_maintenance(&sim.rules, &sim.game, actor)
}

fn before_spy_opening(sim: &mut Simulator, actor: PlayerId, turn: u32) {
    let players = sim.game.players.ids().count() as u32;
    let previous = PlayerId((actor.0 + players - 1) % players);
    let opening = (turn - u32::from(actor.0 == 0), previous);
    while (sim.game.turn, sim.game.active_player) != opening {
        assert!(sim.game.turn <= turn);
        end_activation(sim);
    }
}

fn resolve_siphon(sim: &mut Simulator, success: bool, detected: bool) {
    let expected = format!("SiphonFunds: success={success}, detected={detected}");
    // Opening growth and border expansion can consume rolls before the spy check.
    for seed in 0..100 {
        let mut candidate = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        candidate.game.rng.gameplay = c6_sim::rng::Rng::new(seed);
        let report = end_activation(&mut candidate);
        if report.events.iter().any(|event| event.contains(&expected)) {
            *sim = candidate;
            return;
        }
    }
    panic!("no seed produced {expected}");
}

fn outgoing_route(sim: &mut Simulator, origin: CityId, destination: CityId) -> TradeRouteId {
    let city = sim.game.cities.get(origin).unwrap();
    let owner = city.owner;
    let trader = sim.game.units.insert(Unit {
        owner,
        kind: UnitKind::Trader,
        plot: city.plot,
        hp: 100,
        ..Default::default()
    });
    let player = sim.game.players.get_mut(owner).unwrap();
    player.units.push(trader);
    player
        .discovered
        .extend((0..sim.game.board.plots.len() as u32).map(PlotId));
    let trip = c6_sim::trade::find_itinerary(&sim.rules, &sim.game, owner, origin, destination)
        .expect("route between fixture cities");
    sim.game.trade_routes.insert(c6_sim::trade::TradeRoute {
        owner,
        origin,
        destination,
        trader,
        path: trip.path,
        path_domains: trip.domains,
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    })
}

fn resume(sim: &Simulator) -> Simulator {
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap()
}

fn siphon_estimate(sim: &Simulator, city: CityId, turns: u32) -> i32 {
    let gold = query::city_yields(&sim.rules, &sim.game, city).gold / 100;
    (gold + 1) * turns as i32 * 100
}

#[test]
fn siphon_retains_the_highest_spy_sample_in_both_seat_orders() {
    use c6_sim::research_boosts::Historical;

    for (actor, defender) in [(PlayerId(0), PlayerId(1)), (PlayerId(1), PlayerId(0))] {
        let (mut sim, city, district) = siphon_fixture(2, defender);
        let destination = sim.game.players.get(actor).unwrap().capital.unwrap();
        let base = query::city_yields(&sim.rules, &sim.game, city).gold;
        let route = outgoing_route(&mut sim, city, destination);
        assert!(query::city_yields(&sim.rules, &sim.game, city).gold > base);
        if actor != sim.game.active_player {
            end_activation(&mut sim);
        }
        let start = sim.game.turn;
        let (spy, due) = start_siphon(&mut sim, city, district);
        let turns = due - start;
        let initial = siphon_estimate(&sim, city, turns);
        before_spy_opening(&mut sim, actor, start + 1);
        let state = serde_json::to_value(&sim.game.systems.espionage).unwrap();
        assert!(state.get("siphon_estimates").is_none());
        end_activation(&mut sim);
        assert_eq!((sim.game.turn, sim.game.active_player), (start + 1, actor));
        assert_eq!(
            serde_json::to_value(&sim.game.systems.espionage).unwrap()["siphon_estimates"]
                [spy.0.to_string()],
            initial / 100,
        );
        c6_sim::trade::cancel(&mut sim.game, route);
        sim.game
            .districts
            .get_mut(district)
            .unwrap()
            .buildings
            .install(BuildingKind::Market);
        let peak = siphon_estimate(&sim, city, turns);
        assert!(peak > initial);
        before_spy_opening(&mut sim, actor, start + 2);
        end_activation(&mut sim);
        sim = resume(&sim);
        sim.game
            .districts
            .get_mut(district)
            .unwrap()
            .buildings
            .pillage_all();
        before_spy_opening(&mut sim, actor, due);
        assert!(siphon_estimate(&sim, city, turns) < peak);
        assert_eq!(
            serde_json::to_value(&sim.game.systems.espionage).unwrap()["siphon_estimates"]
                [spy.0.to_string()],
            peak / 100,
        );
        // Changing the city on the due turn cannot revise the saved estimate.
        Arc::make_mut(&mut sim.rules)
            .buildings
            .get_mut(BuildingKind::Market)
            .unwrap()
            .yields
            .gold = 9000;
        sim.game
            .districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged(BuildingKind::Market, false);
        assert!(siphon_estimate(&sim, city, turns) > peak);
        let before_payout = gold(&sim, actor) + budget_income(&sim, actor);
        resolve_siphon(&mut sim, true, false);
        assert_eq!((sim.game.turn, sim.game.active_player), (due, actor));
        assert_eq!(gold(&sim, actor) - before_payout, peak);
        assert_eq!(
            sim.game.systems.research_boosts.players[&actor].counters[&Historical::SpySucceeded],
            1
        );
        let victim_gold = gold(&sim, defender);
        let income = budget_income(&sim, defender);
        let city_gold = query::city_yields(&sim.rules, &sim.game, city).gold;
        let defender_turn = due + u32::from(defender < actor);
        before_spy_opening(&mut sim, defender, defender_turn);
        end_activation(&mut sim);
        assert_eq!(
            (sim.game.turn, sim.game.active_player),
            (defender_turn, defender),
        );
        let view = sim.player_view().unwrap();
        assert_eq!(view.player(), defender);
        assert_eq!(view.spy_status(spy), None);
        assert_eq!(view.spy_sources_until(spy), None);
        assert_eq!(view.spy_mission_turns(spy, Mission::SiphonFunds), None);
        assert_eq!(
            gold(&sim, defender) - victim_gold,
            income - peak.min(city_gold / 100 * 100)
        );
    }
}

#[test]
fn pillaged_commercial_hub_is_a_siphon_target_outside_fallout() {
    let (rules, mut game, spy, _, city, district) = fixture();
    let actor = PlayerId(0);
    let target = game.districts.get_mut(district).unwrap();
    target.pillaged = true;
    let plot = target.plot;
    establish(&rules, &mut game, spy, city);
    let command = Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(district),
    };
    let sim = active_simulator(&rules, &game, actor);
    let view = sim.player_view().unwrap();
    let order = EngineCommand::System(SystemCommand::Espionage(command.clone()));
    assert!(
        view.espionage_options(spy)
            .iter()
            .any(|family| family.choices.contains(&order))
    );
    game.systems.air.fallout.insert(plot, game.turn + 2);
    assert!(espionage::validate(&rules, &game, actor, &command).is_err());
    game.systems.air.fallout.remove(&plot);
    act(&rules, &mut game, actor, command);
    let MissionState::Active { due, .. } = game.systems.espionage.spies[&spy].status else {
        panic!("mission should be active");
    };
    game.turn += 1;
    espionage::on_player_turn(&rules, &mut game, actor);
    let before = game.players.get(actor).unwrap().gold.cents();
    game.turn = due;
    force_success(&mut game);
    let events = espionage::on_player_turn(&rules, &mut game, actor);
    assert!(events.iter().any(|event| event.contains("success=true")));
    assert!(game.players.get(actor).unwrap().gold.cents() > before);
}

#[test]
fn failed_and_recalled_siphons_leave_the_full_city_income() {
    let actor = PlayerId(0);
    let defender = PlayerId(1);
    for recall in [false, true] {
        let (mut sim, city, district) = siphon_fixture(2, defender);
        let start = sim.game.turn;
        let (spy, due) = start_siphon(&mut sim, city, district);
        while (sim.game.turn, sim.game.active_player) != (due + 1, defender) {
            let outgoing = sim.game.active_player;
            if recall && (sim.game.turn, outgoing) == (start + 1, actor) {
                sim.execute(
                    actor,
                    EngineCommand::System(SystemCommand::Espionage(Command::Recall { spy })),
                )
                .unwrap();
            }
            let incoming = if outgoing == actor { defender } else { actor };
            let opening_turn = sim.game.turn + u32::from(incoming < outgoing);
            let income = budget_income(&sim, incoming);
            let before = gold(&sim, incoming);
            let outgoing_gold = gold(&sim, outgoing);
            before_spy_opening(&mut sim, incoming, opening_turn);
            if (opening_turn, incoming) == (due, actor) && !recall {
                resolve_siphon(&mut sim, false, false);
            } else {
                end_activation(&mut sim);
            }
            assert_eq!(sim.game.active_player, incoming);
            assert_eq!(gold(&sim, incoming) - before, income);
            assert_eq!(gold(&sim, outgoing), outgoing_gold);
        }
        assert!(!matches!(
            sim.game.systems.espionage.spies[&spy].status,
            MissionState::Active { .. }
        ));
        let saved = serde_json::to_value(&sim.game.systems.espionage).unwrap();
        assert!(saved.get("siphon_estimates").is_none() && saved.get("siphon_debt").is_none());
    }
}

#[test]
fn detected_siphon_waits_for_successful_escape_to_settle_gold() {
    let actor = PlayerId(0);
    let defender = PlayerId(1);
    let (mut sim, city, district) = siphon_fixture(2, defender);
    let start = sim.game.turn;
    let (spy, due) = start_siphon(&mut sim, city, district);
    let mut payout = 0;
    for turn in start + 1..due {
        before_spy_opening(&mut sim, actor, turn);
        end_activation(&mut sim);
        payout = payout.max(siphon_estimate(&sim, city, due - start));
    }
    assert!(payout > 0);
    before_spy_opening(&mut sim, actor, due);
    let before_payout = gold(&sim, actor) + budget_income(&sim, actor);
    let opening_gold = gold(&sim, defender);
    resolve_siphon(&mut sim, true, true);
    assert_eq!(gold(&sim, actor), before_payout);
    assert_eq!(sim.game.systems.espionage.spies[&spy].level, 0);
    assert_eq!(
        sim.game.systems.espionage.spies[&spy].status,
        MissionState::EscapeChoice {
            city,
            captor: defender
        }
    );
    assert_eq!((sim.game.turn, sim.game.active_player), (due, actor));
    assert_eq!(gold(&sim, defender), opening_gold);

    for (rolls, escaped, killed) in [
        (81..216, true, false),
        (35..81, false, false),
        (0..35, false, true),
    ] {
        let mut sim = resume(&sim);
        sim.game.rng.gameplay = escape_rng(5, 1..5, rolls);
        let mut expected_rng = sim.game.rng.clone();
        let before = gold(&sim, actor);
        let opening_defender_gold = gold(&sim, defender);
        let command =
            |route| EngineCommand::System(SystemCommand::Espionage(Command::Escape { spy, route }));
        assert!(sim.execute(actor, command(EscapeRoute::Air)).is_err());
        assert_eq!(sim.game.rng, expected_rng);
        expected_rng.gameplay.below(5).unwrap();
        expected_rng.gameplay.below(216).unwrap();
        if escaped {
            for remaining in (1..=17).rev() {
                expected_rng.gameplay.below(remaining).unwrap();
            }
        }
        sim.execute(actor, command(EscapeRoute::Foot)).unwrap();
        assert_eq!(sim.game.rng, expected_rng);
        assert_eq!(gold(&sim, actor) - before, if escaped { payout } else { 0 });
        assert_eq!(gold(&sim, defender), opening_defender_gold);
        if escaped {
            let agent = &sim.game.systems.espionage.spies[&spy];
            assert_eq!(agent.level, 0);
            assert!(agent.promotion_pending);
            let capital = sim.game.players.get(actor).unwrap().capital.unwrap();
            assert_eq!(
                sim.game.systems.espionage.spies[&spy].status,
                MissionState::Traveling {
                    city: capital,
                    owner: actor,
                    due: sim.game.turn + 4,
                    journey: Some(Journey::StockDeployment),
                }
            );
        } else if killed {
            assert!(!sim.game.units.contains(spy));
        } else {
            assert_eq!(
                sim.game.systems.espionage.spies[&spy].status,
                MissionState::Captured { captor: defender }
            );
        }
        assert!(sim.execute(actor, command(EscapeRoute::Foot)).is_err());
        assert_eq!(sim.game.rng, expected_rng);
        let state = serde_json::to_value(&sim.game.systems.espionage).unwrap();
        assert_eq!(state["pursuit"], serde_json::json!({}));
        assert_eq!(state.get("siphon_debt").is_some(), escaped);
    }
}
#[test]
fn mission_effects_rng_and_promotion() {
    for (kind, mission) in [
        (DistrictKind::Campus, Mission::StealTechBoost),
        (DistrictKind::IndustrialZone, Mission::SabotageProduction),
        (DistrictKind::Spaceport, Mission::DisruptRocketry),
        (DistrictKind::Dam, Mission::BreachDam),
        (DistrictKind::Neighborhood, Mission::RecruitPartisans),
    ] {
        let (r, mut g, spy, _, away, d) = fixture();
        g.districts.get_mut(d).unwrap().kind = kind.into();
        match mission {
            Mission::SabotageProduction => {
                g.districts
                    .get_mut(d)
                    .unwrap()
                    .buildings
                    .extend([BuildingKind::Workshop, BuildingKind::Factory]);
            }
            Mission::BreachDam => {
                g.board.get_mut(PlotId(6)).unwrap().river = true;
                g.board.get_mut(PlotId(5)).unwrap().river = true;
                let covert = g.units.get_mut(spy).unwrap();
                covert.plot = PlotId(5);
                covert.hp = 20;
            }
            _ => {}
        }
        g.players
            .get_mut(PlayerId(1))
            .unwrap()
            .technologies
            .insert(TechnologyId::Pottery);
        c6_sim::production::select(
            &r,
            &mut g,
            away,
            c6_sim::model::Production::Unit(UnitKind::Warrior.into()),
        )
        .unwrap();
        c6_sim::production::add(&r, &mut g, away, 9000).unwrap();
        establish(&r, &mut g, spy, away);
        act(
            &r,
            &mut g,
            PlayerId(0),
            Command::Start {
                spy,
                mission,
                district: Some(d),
            },
        );
        force_success(&mut g);
        let before = g.rng.clone();
        let unit_count = g.units.len();
        g.turn += 8;
        let events = espionage::on_player_turn(&r, &mut g, PlayerId(0));
        assert!(
            events.iter().any(|e| e.contains("success=true")),
            "{events:?}"
        );
        assert_ne!(g.rng, before);
        assert_eq!(g.systems.espionage.spies[&spy].level, 0);
        assert!(g.systems.espionage.spies[&spy].promotion_pending);
        match mission {
            Mission::StealTechBoost => {
                let player = g.players.get(PlayerId(0)).unwrap();
                assert!(player.boosted_techs.contains(&TechnologyId::Pottery));
                assert_eq!(
                    player
                        .research
                        .invested(&ResearchKey::Technology(TechnologyId::Pottery)),
                    r.technologies[&ResearchKey::Technology(TechnologyId::Pottery)].cost * 40 / 100
                );
            }
            Mission::SabotageProduction => {
                assert!(!g.districts.get(d).unwrap().pillaged);
                let district = g.districts.get(d).unwrap();
                assert!(district.operating_buildings().next().is_none());
                assert_eq!(
                    district.buildings.pillaged().collect::<Vec<_>>(),
                    [BuildingKind::Factory, BuildingKind::Workshop]
                );
                assert_eq!(c6_sim::production::progress(&g, away), 9000);
            }
            Mission::BreachDam => {
                assert_eq!(g.cities.get(away).unwrap().population, 4);
                assert_eq!(g.units.get(spy).unwrap().hp, 20);
            }
            Mission::RecruitPartisans => {
                assert!(g.districts.get(d).unwrap().pillaged);
                let mut spawn_rng = before.gameplay;
                spawn_rng.below(216).unwrap();
                let count = 2 + spawn_rng.below(3).unwrap() as usize;
                let slots: Vec<_> = g
                    .board
                    .neighbors(g.districts.get(d).unwrap().plot)
                    .into_iter()
                    .filter(|&plot| {
                        g.board.get(plot).unwrap().city.is_none()
                            && c6_sim::geography::passable(&g, plot)
                    })
                    .take(count)
                    .collect();
                assert!(!slots.is_empty());
                assert_eq!(g.units.len() - unit_count, slots.len());
                for (unit, plot) in g
                    .units
                    .iter()
                    .filter(|(id, _)| *id != spy)
                    .map(|(_, u)| u)
                    .zip(slots)
                {
                    assert_eq!(unit.plot, plot);
                    assert_eq!(
                        g.players.get(unit.owner).unwrap().kind,
                        PlayerKind::Barbarian
                    );
                    assert_eq!(
                        r.units[unit.kind].class,
                        c6_sim::rules::UnitClass::AntiCavalry
                    );
                }
            }
            _ => {
                assert!(g.districts.get(d).unwrap().pillaged);
                assert_eq!(c6_sim::production::progress(&g, away), 9000);
            }
        }
    }
}
#[test]
fn fog_reconnaissance_counterspy_and_control_cleanup() {
    let (r, mut g, spy, home, away, d) = fixture();
    let attacker = PlayerId(0);
    let before = active_simulator(&r, &g, attacker);
    let before = before.player_view().unwrap();
    g.districts.get_mut(d).unwrap().kind = DistrictKind::Campus;
    let hidden = active_simulator(&r, &g, attacker);
    let hidden = hidden.player_view().unwrap();
    assert_eq!(
        serde_json::to_value(before.espionage_options(spy)).unwrap(),
        serde_json::to_value(hidden.espionage_options(spy)).unwrap(),
    );
    establish(&r, &mut g, spy, away);
    let reconnoitered = active_simulator(&r, &g, attacker);
    let view = reconnoitered.player_view().unwrap();
    let families = view.espionage_options(spy);
    let advertises = |mission| {
        let order = EngineCommand::System(SystemCommand::Espionage(Command::Start {
            spy,
            mission,
            district: Some(d),
        }));
        families
            .iter()
            .any(|family| family.choices.contains(&order))
    };
    assert!(advertises(Mission::StealTechBoost));
    assert!(!advertises(Mission::SiphonFunds));
    let defender = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: UnitKind::Spy,
        plot: PlotId(5),
        hp: 100,
        movement: c6_sim::MovementPoints::ONE,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(1)).unwrap().units.push(defender);
    act(
        &r,
        &mut g,
        PlayerId(1),
        Command::Travel {
            spy: defender,
            city: away,
        },
    );
    finish_travel(&r, &mut g, PlayerId(1), defender);
    act(
        &r,
        &mut g,
        PlayerId(1),
        Command::Start {
            spy: defender,
            mission: Mission::Counterspy,
            district: Some(d),
        },
    );
    let probability = espionage::success_probability(&r, &g, spy, Mission::StealTechBoost, Some(d));
    g.systems.espionage.spies.get_mut(&defender).unwrap().level = 3;
    assert_eq!(
        probability,
        espionage::success_probability(&r, &g, spy, Mission::StealTechBoost, Some(d)),
        "estimated probability must not disclose counterspy rank"
    );
    let sim = active_simulator(&r, &g, attacker);
    let view = sim.player_view().unwrap();
    assert_eq!(view.spy_status(defender), None);
    assert_eq!(view.spy_sources_until(defender), None);
    assert_eq!(view.spy_mission_turns(defender, Mission::Counterspy), None);
    let turns = view.spy_mission_turns(spy, Mission::StealTechBoost);
    assert_eq!(turns, Some(8));
    assert_eq!(view.spy_mission_turns(spy, Mission::Counterspy), None);
    g.cities.get_mut(away).unwrap().owner = attacker;
    assert_eq!(
        active_simulator(&r, &g, attacker)
            .player_view()
            .unwrap()
            .spy_mission_turns(spy, Mission::StealTechBoost),
        turns,
    );
    espionage::reconcile(&r, &mut g);
    assert_eq!(g.systems.espionage.spies[&spy].status, MissionState::Home);
    assert!(espionage::validate(&r, &g, PlayerId(0), &Command::Travel { spy, city: home }).is_ok());
}
#[test]
fn pending_escape_capture_release_and_promote_are_external() {
    let (r, mut g, spy, home, away, _) = fixture();
    let owner = PlayerId(0);
    let captor = PlayerId(1);
    establish(&r, &mut g, spy, away);
    let s = g.systems.espionage.spies.get_mut(&spy).unwrap();
    s.status = MissionState::EscapeChoice { city: away, captor };
    let state = g.rng.clone();
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(state, g.rng);
    assert!(espionage::validate(&r, &g, PlayerId(0), &Command::Recall { spy }).is_err());
    // Pick a deterministic roll producing capture for the foot route.
    g.rng.gameplay = escape_rng(5, 1..5, 35..81);
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Escape {
            spy,
            route: EscapeRoute::Foot,
        },
    );
    let sim = active_simulator(&r, &g, owner);
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.spy_status(spy),
        Some(&MissionState::Captured { captor })
    );
    let release = Command::Release { spy };
    assert!(espionage::validate(&r, &g, owner, &release).is_err());
    g.active_player = captor;
    let sim = active_simulator(&r, &g, captor);
    let view = sim.player_view().unwrap();
    assert!(view.espionage_spies().any(|id| id == spy));
    assert_eq!(view.spy_status(spy), None);
    assert_eq!(view.spy_sources_until(spy), None);
    assert!(
        view.allows(&EngineCommand::System(SystemCommand::Espionage(
            release.clone()
        )))
        .unwrap()
    );
    g.units.get_mut(spy).unwrap().plot = g.cities.get(away).unwrap().plot;
    act(&r, &mut g, captor, release);
    assert_eq!(
        g.units.get(spy).unwrap().plot,
        g.cities.get(home).unwrap().plot
    );
    let wire = serde_json::to_value(&g.units).unwrap();
    assert_eq!(wire["detached_owner_units"], serde_json::json!([]));
    g.active_player = owner;
    let s = g.systems.espionage.spies.get_mut(&spy).unwrap();
    s.level = 1;
    s.promotion_pending = true;
    s.promotion_offers.push(Promotion::AceDriver);
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Promote {
            spy,
            promotion: Promotion::AceDriver,
        },
    );
    assert!(
        g.systems.espionage.spies[&spy]
            .promotions
            .contains(&Promotion::AceDriver)
    );
    assert!(
        espionage::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Promote {
                spy,
                promotion: Promotion::Seduction
            }
        )
        .is_err()
    );
}

#[test]
fn stock_city_state_capture_depends_on_the_operation_plot() {
    let (rules, mut game, spy, _, away, district) = fixture();
    let (actor, captor) = (PlayerId(0), PlayerId(1));
    game.districts.get_mut(district).unwrap().kind = DistrictKind::IndustrialZone;
    let harbor = game.districts.insert(District {
        city: away,
        kind: DistrictKind::Harbor,
        plot: PlotId(7),
        ..Default::default()
    });
    game.cities.get_mut(away).unwrap().districts.push(harbor);
    establish(&rules, &mut game, spy, away);

    for (mission, site, roll, killed) in [
        (Mission::FomentUnrest, None, 50, true),
        (Mission::SabotageProduction, Some(district), 75, false),
    ] {
        let mut game = game.clone();
        act(
            &rules,
            &mut game,
            actor,
            Command::Start {
                spy,
                mission,
                district: site,
            },
        );
        game.rng.gameplay = mission_rng(roll..roll + 1);
        game.turn += 8;
        espionage::on_player_turn(&rules, &mut game, actor);
        assert!(matches!(
            game.systems.espionage.spies[&spy].status,
            MissionState::EscapeChoice { .. }
        ));
        game.players.get_mut(captor).unwrap().kind = PlayerKind::CityState;
        let save = serde_json::to_string(&game).unwrap();
        let mut game: Game = serde_json::from_str(&save).unwrap();
        game.rng.gameplay = escape_rng(10, 1..4, 135..181);
        act(
            &rules,
            &mut game,
            actor,
            Command::Escape {
                spy,
                route: EscapeRoute::Boat,
            },
        );
        let agent = game.systems.espionage.spies.get(&spy);
        if killed {
            assert!(agent.is_none());
        } else {
            assert_eq!(agent.unwrap().status, MissionState::Captured { captor });
        }
    }
}

#[test]
fn stolen_eureka_depends_on_escape_but_sabotage_persists() {
    let actor = PlayerId(0);
    let defender = PlayerId(1);
    for mission in [Mission::StealTechBoost, Mission::DisruptRocketry] {
        let (rules, mut game, spy, _, city, district) = fixture();
        let steals_eureka = mission == Mission::StealTechBoost;
        game.districts.get_mut(district).unwrap().kind = if steals_eureka {
            DistrictKind::Campus
        } else {
            DistrictKind::Spaceport
        }
        .into();
        game.players
            .get_mut(defender)
            .unwrap()
            .technologies
            .extend([TechnologyId::AnimalHusbandry, TechnologyId::Pottery]);
        establish(&rules, &mut game, spy, city);
        act(
            &rules,
            &mut game,
            actor,
            Command::Start {
                spy,
                mission,
                district: Some(district),
            },
        );
        let initial_boosts = game.players.get(actor).unwrap().boosted_techs.clone();
        let detected_success = if steals_eureka { 135..181 } else { 160..196 };
        game.rng.gameplay = mission_rng(detected_success);
        let mut expected_rng = game.rng.clone();
        expected_rng.gameplay.below(216).unwrap();
        let expected_eureka = steals_eureka.then(|| {
            [TechnologyId::AnimalHusbandry, TechnologyId::Pottery]
                [expected_rng.gameplay.below(2).unwrap() as usize]
        });
        if !steals_eureka {
            for available in (1..=17).rev() {
                expected_rng.gameplay.below(available).unwrap();
            }
        }
        game.turn += 8;
        espionage::on_player_turn(&rules, &mut game, actor);
        assert_eq!(
            game.systems.espionage.spies[&spy].status,
            MissionState::EscapeChoice {
                city,
                captor: defender
            }
        );
        assert_eq!(
            game.players.get(actor).unwrap().boosted_techs,
            initial_boosts
        );
        assert_eq!(
            game.districts.get(district).unwrap().pillaged,
            !steals_eureka
        );
        assert_eq!(game.rng, expected_rng);
        let saved = serde_json::to_string(&game).unwrap();

        for escape in [true, false] {
            let mut game: Game = serde_json::from_str(&saved).unwrap();
            espionage::validate_state(&rules, &game).unwrap();
            game.rng.gameplay = escape_rng(1, 0..1, if escape { 181..216 } else { 0..181 });
            let mut expected_rng = game.rng.clone();
            expected_rng.gameplay.below(1).unwrap();
            expected_rng.gameplay.below(216).unwrap();
            if escape && steals_eureka {
                for available in (1..=17).rev() {
                    expected_rng.gameplay.below(available).unwrap();
                }
            }
            act(
                &rules,
                &mut game,
                actor,
                Command::Escape {
                    spy,
                    route: EscapeRoute::Foot,
                },
            );
            let boosts = &game.players.get(actor).unwrap().boosted_techs;
            let mut expected = initial_boosts.clone();
            if let Some(technology) = expected_eureka.filter(|_| escape) {
                assert!(expected.insert(technology));
            }
            assert_eq!(boosts, &expected);
            assert_eq!(
                game.districts.get(district).unwrap().pillaged,
                !steals_eureka
            );
            assert_eq!(game.rng, expected_rng);
        }
    }
}
#[test]
fn heist_moves_work_to_compatible_empty_slot_and_listening_post_expires() {
    let (r, mut g, spy, home, away, d) = fixture();
    g.districts.get_mut(d).unwrap().kind = DistrictKind::TheaterSquare;
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install(BuildingKind::Amphitheater);
    let own_d = g.board.get(PlotId(0)).unwrap().district.unwrap();
    g.districts
        .get_mut(own_d)
        .unwrap()
        .buildings
        .install(BuildingKind::Palace);
    g.systems.culture.works.push(c6_sim::culture::Work {
        name: "Stolen writing".into(),
        creator: "Writer".into(),
        kind: c6_sim::culture::WorkKind::Writing,
        era: Era::Classical,
        origin: PlayerId(1),
        location: c6_sim::culture::Slot {
            city: away,
            owner: BuildingKind::Amphitheater.into(),
            index: 0,
        }
        .into(),
    });
    establish(&r, &mut g, spy, away);
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Start {
            spy,
            mission: Mission::GreatWorkHeist,
            district: Some(d),
        },
    );
    let mut detected = g.clone();
    detected.rng.gameplay = mission_rng(165..166);
    detected.turn += 8;
    espionage::on_player_turn(&r, &mut detected, PlayerId(0));
    assert_eq!(
        detected.systems.culture.works[0].location.city(),
        Some(away)
    );
    assert!(!detected.systems.espionage.spies[&spy].promotion_pending);
    let saved = serde_json::to_string(&detected).unwrap();
    for (escape, has_slot) in [(true, true), (true, false), (false, true)] {
        let mut game: Game = serde_json::from_str(&saved).unwrap();
        if !has_slot {
            for slot in c6_sim::culture::slots(&game, home) {
                let mut resident = game.systems.culture.works[0].clone();
                resident.location = slot.into();
                game.systems.culture.works.push(resident);
            }
        }
        game.rng.gameplay = escape_rng(1, 0..1, if escape { 181..216 } else { 135..181 });
        act(
            &r,
            &mut game,
            PlayerId(0),
            Command::Escape {
                spy,
                route: EscapeRoute::Foot,
            },
        );
        assert_eq!(
            game.systems.culture.works[0].location.city(),
            Some(if escape && has_slot { home } else { away })
        );
        assert_eq!(game.systems.espionage.spies[&spy].promotion_pending, escape);
    }
    force_success(&mut g);
    g.turn += 8;
    let events = espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert!(
        events.iter().any(|e| e.contains("success=true")),
        "{events:?}"
    );
    assert_eq!(
        g.systems.culture.works[0].location.slot().unwrap().city,
        home
    );
    g.systems.espionage.spies.get_mut(&spy).unwrap().status = MissionState::Ready {
        city: away,
        owner: PlayerId(1),
    };
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Start {
            spy,
            mission: Mission::ListeningPost,
            district: None,
        },
    );
    assert_eq!(
        espionage::diplomatic_visibility(&g, PlayerId(0), PlayerId(1)),
        1
    );
    assert_eq!(
        c6_sim::query::diplomatic_combat_bonus(&g, PlayerId(0), PlayerId(1)),
        3
    );
    g.turn += 8;
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(
        espionage::diplomatic_visibility(&g, PlayerId(0), PlayerId(1)),
        0
    );
}

#[test]
fn spy_production_unlock_cost_queue_and_completion_recheck() {
    let (r, mut g, spy, home, away, _) = fixture();
    assert_eq!(r.units[UnitKind::Spy].cost, 22500);
    assert_eq!(r.units[UnitKind::Spy].gold_cost, 0);
    assert_eq!(r.units[UnitKind::Spy].faith_cost, 0);
    let item = Production::Unit(UnitKind::Spy.into());
    assert!(c6_sim::query::can_produce(&r, &g, home, &item).is_err());
    g.units.remove(spy);
    g.players.get_mut(PlayerId(0)).unwrap().units.clear();
    assert!(c6_sim::query::can_produce(&r, &g, home, &item).is_ok());
    g.cities.get_mut(home).unwrap().production = Some(item.clone());
    assert!(espionage::can_produce_spy_in_city(&g, PlayerId(0), home));
    assert!(!espionage::can_produce_spy(&g, PlayerId(0)));
    g.cities.get_mut(away).unwrap().owner = PlayerId(0);
    assert!(!espionage::can_produce_spy_in_city(&g, PlayerId(0), away));
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .remove(&CivicId::DiplomaticService);
    assert!(!espionage::can_produce_spy_in_city(&g, PlayerId(0), home));
}
#[test]
fn research_history_records_effect_success_and_defender_kills_only() {
    use c6_sim::research_boosts::Historical;
    fn count(g: &Game, player: PlayerId, kind: Historical) -> u32 {
        g.systems
            .research_boosts
            .players
            .get(&player)
            .and_then(|h| h.counters.get(&kind))
            .copied()
            .unwrap_or(0)
    }
    let (r, mut g, spy, _, away, district) = fixture();
    establish(&r, &mut g, spy, away);
    assert_eq!(count(&g, PlayerId(0), Historical::SpySucceeded), 0);
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Start {
            spy,
            mission: Mission::GainSources,
            district: None,
        },
    );
    g.turn += 8;
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(count(&g, PlayerId(0), Historical::SpySucceeded), 0);
    // A passed RNG check still succeeds when there is no saved estimate.
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Start {
            spy,
            mission: Mission::SiphonFunds,
            district: Some(district),
        },
    );
    assert_eq!(count(&g, PlayerId(0), Historical::SpySucceeded), 0);
    force_success(&mut g);
    g.turn += 8;
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(count(&g, PlayerId(0), Historical::SpySucceeded), 1);
    g.systems.espionage.spies.get_mut(&spy).unwrap().status = MissionState::EscapeChoice {
        city: away,
        captor: PlayerId(1),
    };
    let before = g.rng.clone();
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(g.rng, before);
    assert_eq!(count(&g, PlayerId(1), Historical::SpyKilled), 0);
    g.rng.gameplay = escape_rng(5, 1..5, 0..35);
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Escape {
            spy,
            route: EscapeRoute::Foot,
        },
    );
    assert!(!g.units.contains(spy));
    assert_eq!(count(&g, PlayerId(1), Historical::SpyKilled), 1);
    assert_eq!(count(&g, PlayerId(0), Historical::SpyKilled), 0);
}

#[test]
fn scandal_targets_one_ranked_rival_and_supports_city_state_deployment() {
    let (r, mut g, spy, _, away, _) = fixture();
    let actor = PlayerId(0);
    let host = PlayerId(1);
    g.players.get_mut(host).unwrap().kind = PlayerKind::CityState;
    let rival = g.players.insert(Player {
        alive: true,
        kind: PlayerKind::Major,
        envoys: [(host, 8)].into(),
        ..Default::default()
    });
    let other = g.players.insert(Player {
        alive: true,
        kind: PlayerKind::Major,
        envoys: [(host, 6)].into(),
        ..Default::default()
    });
    establish(&r, &mut g, spy, away);
    assert!(
        espionage::validate(
            &r,
            &g,
            actor,
            &Command::Start {
                spy,
                mission: Mission::GainSources,
                district: None
            }
        )
        .is_err()
    );
    act(
        &r,
        &mut g,
        actor,
        Command::Start {
            spy,
            mission: Mission::FabricateScandal,
            district: None,
        },
    );
    force_success(&mut g);
    g.turn += 15;
    espionage::on_player_turn(&r, &mut g, actor);
    assert_eq!(g.players.get(rival).unwrap().envoys[&host], 8);
    g.turn += 1;
    espionage::on_player_turn(&r, &mut g, actor);
    assert_eq!(g.players.get(rival).unwrap().envoys[&host], 5);
    assert_eq!(g.players.get(other).unwrap().envoys[&host], 6);
}

#[test]
fn foment_unrest_at_zero_holds_with_nonnegative_loyalty_change() {
    use c6_sim::diplomacy;

    for (home_population, sign) in [(1, 1), (6, 0)] {
        let (rules, mut game, spy, home, target, _) = fixture();
        let actor = PlayerId(0);
        let host = PlayerId(1);
        let free_cities = game
            .players
            .iter()
            .find_map(|(id, player)| (player.kind == PlayerKind::FreeCities).then_some(id))
            .unwrap();
        game.players.get_mut(host).unwrap().met.insert(actor);
        game.cities.get_mut(home).unwrap().population = home_population;
        let city = game.cities.get_mut(target).unwrap();
        city.population = 3;
        city.amenities_bonus = 2;
        city.set_loyalty(15);
        // At six foreign citizens the pressure is even. Offset the city's starvation
        // so this fixture reaches an exact zero per-turn change after Foment Unrest.
        game.systems.culture.people_effects.cities.insert(
            target,
            [(c6_sim::culture::CityBonusKind::Loyalty, 4)].into(),
        );
        establish(&rules, &mut game, spy, target);
        act(
            &rules,
            &mut game,
            actor,
            Command::Start {
                spy,
                mission: Mission::FomentUnrest,
                district: None,
            },
        );
        force_success(&mut game);
        game.turn += 8;
        let events = espionage::on_player_turn(&rules, &mut game, actor);
        assert!(events.iter().any(|event| event.contains("success=true")));
        assert_eq!(game.systems.espionage.spies[&spy].level, 0);
        assert!(game.systems.espionage.spies[&spy].promotion_pending);
        let city = game.cities.get(target).unwrap();
        assert_eq!((city.owner, city.loyalty), (host, 0));

        let forecast = diplomacy::loyalty_breakdown(&rules, &game, target);
        assert_eq!(forecast.starvation, -4);
        let delta = forecast.total_units();
        assert_eq!(delta.signum(), sign);
        game.turn += 1;
        diplomacy::settle_city_loyalty(&rules, &mut game, target);
        let city = game.cities.get(target).unwrap();
        assert_eq!((city.owner, city.loyalty_units()), (host, delta));
        assert!(!game.systems.diplomacy.defections.contains_key(&target));
        assert!(game.players.get(free_cities).unwrap().cities.is_empty());

        if sign == 0 {
            game.cities.get_mut(home).unwrap().population = 30;
            assert!(diplomacy::loyalty_change(&rules, &game, target) < 0);
            game.turn += 1;
            diplomacy::settle_city_loyalty(&rules, &mut game, target);
            assert_eq!(game.cities.get(target).unwrap().owner, free_cities);
        }
    }
}

#[test]
fn standard_spy_cards_apply_through_policy_loadouts_and_hide_defender_cryptography() {
    use c6_sim::Simulator;
    let (rules, mut game, spy, home, away, district) = fixture();
    let actor = PlayerId(0);
    let defender = PlayerId(1);
    let p = game.players.get_mut(actor).unwrap();
    p.government = Some(GovernmentKind::Democracy);
    p.government_history = c6_sim::government::initial_history(p.government);
    p.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&rules, p.government);
    p.civics.extend([
        CivicId::ColdWar,
        CivicId::NuclearProgram,
        CivicId::CulturalHegemony,
    ]);
    let p = game.players.get_mut(defender).unwrap();
    p.government = Some(GovernmentKind::Democracy);
    p.government_history = c6_sim::government::initial_history(p.government);
    p.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&rules, p.government);
    p.civics.insert(CivicId::ColdWar);
    p.technologies
        .extend([TechnologyId::Pottery, TechnologyId::AnimalHusbandry]);
    game.districts.get_mut(district).unwrap().kind = DistrictKind::Campus;
    establish(&rules, &mut game, spy, away);
    let mut sim = Simulator {
        rules: std::sync::Arc::new(rules),
        game,
    };
    let mission = Mission::StealTechBoost;
    assert_eq!(
        espionage::success_probability(&sim.rules, &sim.game, spy, mission, Some(district)),
        37
    );
    configuration_fixture::select(
        &mut sim,
        actor,
        &[
            PolicyKind::Cryptography,
            PolicyKind::Machiavellianism,
            PolicyKind::NuclearEspionage,
            PolicyKind::FutureCounterScience,
        ],
    );
    assert_eq!(
        espionage::success_probability(&sim.rules, &sim.game, spy, mission, Some(district)),
        50
    );
    let mut probe = active_simulator(&sim.rules, &sim.game, actor);
    let agent = probe.game.systems.espionage.spies.get_mut(&spy).unwrap();
    agent.level = 1;
    agent.promotion_pending = true;
    agent.promotion_offers.push(Promotion::AceDriver);
    let outside_offer = EngineCommand::System(SystemCommand::Espionage(Command::Promote {
        spy,
        promotion: Promotion::Linguist,
    }));
    assert!(!probe.player_view().unwrap().allows(&outside_offer).unwrap());
    sim.game.cities.get_mut(home).unwrap().production =
        Some(Production::Unit(UnitKind::Spy.into()));
    assert_eq!(
        c6_sim::query::production_yield(&sim.rules, &sim.game, home, 100),
        150
    );
    let mut protected = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    protected.game.active_player = defender;
    configuration_fixture::select(&mut protected, defender, &[PolicyKind::Cryptography]);
    // Both comparison arms use the same installed neutral fixture definitions.
    sim.rules = protected.rules.clone();
    let query_rules = sim.rules.clone();
    let estimate = |game: &Game| {
        espionage::success_probability(&query_rules, game, spy, mission, Some(district))
    };
    assert_eq!(estimate(&protected.game), estimate(&sim.game));
    protected.game.active_player = actor;
    let before = sim.player_view().unwrap();
    let after = protected.player_view().unwrap();
    assert_eq!(before.player(), actor);
    assert_eq!(after.player(), actor);
    assert_eq!(before.spy_status(spy), after.spy_status(spy));
    assert_eq!(before.spy_sources_until(spy), after.spy_sources_until(spy));
    assert_eq!(before.spy_mission_turns(spy, mission), Some(6));
    assert_eq!(
        before.spy_mission_turns(spy, mission),
        after.spy_mission_turns(spy, mission)
    );
    assert!(before.spy_travel_quote(spy, away).is_some());
    assert_eq!(
        before.spy_travel_quote(spy, away),
        after.spy_travel_quote(spy, away)
    );
    assert_eq!(
        serde_json::to_value(before.espionage_options(spy)).unwrap(),
        serde_json::to_value(after.espionage_options(spy)).unwrap(),
    );
    // Cryptography moves N from 13 to 15, so this success requires an escape
    // from the protected city.
    let rng = mission_rng(160..161);
    for game in [&mut sim.game, &mut protected.game] {
        act(
            &sim.rules,
            game,
            actor,
            Command::Start {
                spy,
                mission,
                district: Some(district),
            },
        );
        assert!(
            matches!(game.systems.espionage.spies[&spy].status, MissionState::Active { due, .. } if due == game.turn + 6)
        );
        game.rng.gameplay = rng.clone();
        game.turn += 6;
        espionage::on_player_turn(&sim.rules, game, actor);
    }
    let boosted = |game: &Game| {
        let p = game.players.get(actor).unwrap();
        [TechnologyId::Pottery, TechnologyId::AnimalHusbandry]
            .into_iter()
            .filter(|key| p.boosted_techs.contains(key))
            .count()
    };
    assert_eq!(boosted(&sim.game), 2);
    assert_eq!(boosted(&protected.game), 0);
    assert_eq!(
        protected.game.systems.espionage.spies[&spy].status,
        MissionState::EscapeChoice {
            city: away,
            captor: defender,
        }
    );
    let mut detected_rng = rng;
    detected_rng.below(216).unwrap(); // Mission outcome.
    detected_rng.below(2).unwrap(); // Stolen Eureka awaits escape.
    assert_eq!(protected.game.rng.gameplay, detected_rng);
    let agent = &sim.game.systems.espionage.spies[&spy];
    assert_eq!(agent.promotion_offers.len(), 17);
    let outside_sample = Promotion::Linguist;
    configuration_fixture::select(&mut sim, actor, &[]);

    assert!(
        espionage::validate(
            &sim.rules,
            &sim.game,
            actor,
            &Command::Promote {
                spy,
                promotion: outside_sample
            }
        )
        .is_ok()
    );
}

#[test]
fn consulate_protects_a_remote_city_with_an_operational_encampment_family() {
    use c6_sim::production::ConstructionStatus::{Complete, Placed};

    let (rules, mut game, spy, _, target, campus) = fixture();
    let (actor, defender) = (PlayerId(0), PlayerId(1));
    let (source_plot, quarter_plot, encampment_plot) = (PlotId(56), PlotId(57), PlotId(8));
    let source = game.cities.insert(City {
        plot: source_plot,
        owner: defender,
        founder: defender,
        ..City::default()
    });
    game.players.get_mut(defender).unwrap().cities.push(source);
    game.board.get_mut(source_plot).unwrap().city = Some(source);
    for (city, plot, kind, buildings) in [
        (
            source,
            quarter_plot,
            DistrictKind::DiplomaticQuarter,
            [BuildingKind::Consulate].into(),
        ),
        (
            target,
            encampment_plot,
            DistrictKind::Encampment,
            BuildingInventory::default(),
        ),
    ] {
        let district = game.districts.insert(District {
            city,
            plot,
            kind: kind.into(),
            buildings,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        game.board.get_mut(plot).unwrap().district = Some(district);
    }
    let encampment = game.board.get(encampment_plot).unwrap().district.unwrap();
    assert!(game.board.distance(quarter_plot, PlotId(6)).unwrap() > 1);
    game.districts.get_mut(campus).unwrap().kind = DistrictKind::Campus;
    game.players
        .get_mut(defender)
        .unwrap()
        .technologies
        .insert(TechnologyId::Pottery);
    establish(&rules, &mut game, spy, target);
    let mission = Mission::StealTechBoost;
    let rng = mission_rng(185..186);
    for (kind, construction, pillaged, legacy_security, protected) in [
        (DistrictKind::Encampment, Placed, false, 1, false),
        (DistrictKind::Encampment, Complete, true, 0, false),
        (DistrictKind::Encampment, Complete, false, 1, true),
        (DistrictKind::Ikanda, Complete, false, 0, true),
    ] {
        let mut game = game.clone();
        let district = game.districts.get_mut(encampment).unwrap();
        district.kind = kind.into();
        district.construction = construction;
        district.pillaged = pillaged;
        assert_eq!(
            c6_sim::ordinary_content::spy_city_security(&game, target),
            legacy_security
        );
        assert_eq!(
            espionage::success_probability(&rules, &game, spy, mission, Some(campus)),
            37
        );
        act(
            &rules,
            &mut game,
            actor,
            Command::Start {
                spy,
                mission,
                district: Some(campus),
            },
        );
        game.rng.gameplay = rng.clone();
        game.turn += 8;
        espionage::on_player_turn(&rules, &mut game, actor);
        assert_eq!(
            game.players
                .get(actor)
                .unwrap()
                .boosted_techs
                .contains(&TechnologyId::Pottery),
            !protected
        );
    }
}

#[test]
fn spy_policy_definitions_round_trip_and_defense_checks_the_target_city() {
    use c6_sim::{
        modifier::recipient::{Adjustment, CityCondition, CityModifier, Modifier, UnitModifier},
        ordinary_content::{self, CityCondition as CityFact},
    };

    let (mut rules, game, _, home, away, _) = fixture();
    let modifier = |condition| {
        Modifier::City(CityModifier::ForeignSpyDefense(Adjustment {
            conditions: vec![condition],
            value: 2,
        }))
    };
    let defense = modifier(CityCondition::City(CityFact::PopulationAtLeast(6)));
    let offense = Modifier::Unit(UnitModifier::OffensiveSpyRank(1));
    rules
        .policies
        .get_mut(PolicyKind::Cryptography)
        .unwrap()
        .modifiers = vec![defense.clone(), offense];
    let rules: Ruleset = serde_json::from_value(serde_json::to_value(rules).unwrap()).unwrap();
    assert_eq!(
        rules.policies[PolicyKind::Cryptography].modifiers[0],
        defense
    );

    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let owner = PlayerId(0);
    let player = sim.game.players.get_mut(owner).unwrap();
    player.government = Some(GovernmentKind::Democracy);
    player.government_history = c6_sim::government::initial_history(player.government);
    player.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&sim.rules, player.government);
    player.civics.insert(CivicId::ColdWar);
    configuration_fixture::select(&mut sim, owner, &[PolicyKind::Cryptography]);

    assert_eq!(
        ordinary_content::spy_offensive_levels(&sim.rules, &sim.game, owner),
        1
    );
    assert_eq!(
        ordinary_content::spy_defensive_levels(&sim.rules, &sim.game, home),
        0
    );
    sim.game.cities.get_mut(home).unwrap().population = 6;
    assert_eq!(
        ordinary_content::spy_defensive_levels(&sim.rules, &sim.game, home),
        2
    );
    assert_eq!(
        ordinary_content::spy_defensive_levels(&sim.rules, &sim.game, away),
        0
    );

    let mut invalid_rules = (*sim.rules).clone();
    invalid_rules
        .policies
        .get_mut(PolicyKind::Cryptography)
        .unwrap()
        .modifiers[0] = modifier(CityCondition::SameCity);
    let game = new_game(&invalid_rules, GameConfig::default()).unwrap();
    let error = c6_sim::validation::validate_game(&invalid_rules, &game).unwrap_err();
    assert!(
        error.contains("invalid or unsupported recipient modifier"),
        "{error}"
    );
}
