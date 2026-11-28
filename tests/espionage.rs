use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    action_space::ActionFamily,
    content::stock_ruleset,
    diplomacy::{self, AllianceKind, Command as DiplomaticCommand, Terms},
    engine::{Command as EngineCommand, Obligation, Report, Simulator},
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
    p.civics.insert("diplomatic_service".into());
    p.met.insert(b);
    p.known_plots
        .insert(PlotId(5), g.board.get(PlotId(5)).unwrap().clone());
    let spy = g.units.insert(Unit {
        owner: a,
        kind: "spy".into(),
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
    rules.technologies.get_mut("pottery").unwrap().cost = 100_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 100_000;
    rules.units.get_mut("scout").unwrap().cost = 100_000;
    rules.buildings.get_mut("market").unwrap().yields.gold = 1_200;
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
            .find(|&id| sim.game.units.get(id).unwrap().kind == "settler")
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
        kind: "spy".into(),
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
        kind: "spy".into(),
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

fn prepare_spy_diplomacy(sim: &mut Simulator) {
    let active = sim.game.active_player;
    for (actor, peer) in [(PlayerId(0), PlayerId(1)), (PlayerId(1), PlayerId(0))] {
        let player = sim.game.players.get_mut(actor).unwrap();
        player.met.insert(peer);
        player.civics.insert("civil_service".into());
        sim.game.active_player = actor;
        configuration_fixture::repair(sim, actor);
    }
    sim.game.active_player = active;
}

fn spy_diplomacy(sim: &mut Simulator, actor: PlayerId, command: DiplomaticCommand) {
    sim.game.active_player = actor;
    let order = EngineCommand::System(SystemCommand::Diplomacy(command));
    sim.validate(actor, &order).unwrap();
    assert!(
        sim.player_view().unwrap().allows(&order).unwrap(),
        "{order:?}"
    );
    sim.execute(actor, order).unwrap();
}

fn sign_spy_terms(sim: &mut Simulator, terms: Terms) {
    let (proposer, target) = (PlayerId(0), PlayerId(1));
    sim.game.active_player = proposer;
    let duration = sim
        .player_view()
        .unwrap()
        .diplomatic_peer_options(target)
        .into_iter()
        .find_map(|family| match family.choices {
            ActionFamily::NegotiatedDeal(deal) => Some(deal.duration.max),
            _ => None,
        })
        .unwrap();
    let offer = sim.game.systems.diplomacy.offers.len() as u32;
    spy_diplomacy(
        sim,
        proposer,
        DiplomaticCommand::Propose {
            target,
            give: terms.clone(),
            receive: terms,
            duration,
        },
    );
    spy_diplomacy(
        sim,
        target,
        DiplomaticCommand::Respond {
            offer,
            accept: true,
        },
    );
}

fn spy_alliance() -> Terms {
    Terms {
        alliance: Some(AllianceKind::Military),
        ..Terms::default()
    }
}

fn spy_friendship() -> Terms {
    Terms {
        friendship: true,
        ..Terms::default()
    }
}

#[test]
fn stock_spies_can_foment_unrest_against_declared_friends_and_existing_teammate_hosts() {
    let (rules, mut game, spy, _, city, _) = fixture();
    let (actor, host) = (PlayerId(0), PlayerId(1));
    establish(&rules, &mut game, spy, city);
    let sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let foment = EngineCommand::System(SystemCommand::Espionage(Command::Start {
        spy,
        mission: Mission::FomentUnrest,
        district: None,
    }));
    let travel = EngineCommand::System(SystemCommand::Espionage(Command::Travel { spy, city }));
    for teammates in [false, true] {
        let mut sim = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        prepare_spy_diplomacy(&mut sim);
        if teammates {
            for player in [actor, host] {
                sim.game.players.get_mut(player).unwrap().team = Some(0);
            }
            // An old relationship flag without a typed agreement is cleared at upkeep.
            sim.game.diplomacy.relation_mut(actor, host).alliance = true;
        } else {
            sign_spy_terms(&mut sim, spy_friendship());
            assert!(sim.game.diplomacy.relation(actor, host).unwrap().friendship);
        }
        diplomacy::on_round(&sim.rules, &mut sim.game);
        espionage::reconcile(&sim.rules, &mut sim.game);
        sim.game.active_player = actor;
        assert!(diplomacy::alliance(&sim.game, actor, host).is_none());
        let view = sim.player_view().unwrap();
        assert_eq!(
            view.spy_status(spy),
            Some(&MissionState::Ready { city, owner: host })
        );
        assert_eq!(view.spy_travel_quote(spy, city).is_some(), !teammates);
        assert_eq!(view.allows(&travel).unwrap(), !teammates);
        assert_eq!(sim.validate(actor, &travel).is_ok(), !teammates);
        assert!(view.allows(&foment).unwrap());
        assert!(
            view.espionage_options(spy)
                .iter()
                .any(|family| family.choices.contains(&foment))
        );
        sim.execute(actor, foment.clone()).unwrap();
        assert!(matches!(
            sim.game.systems.espionage.spies[&spy].status,
            MissionState::Active {
                mission: Mission::FomentUnrest,
                ..
            }
        ));
    }
}

#[test]
fn stock_alliance_formation_parks_active_and_ready_spies_and_preserves_progression() {
    let (rules, mut game, active, home, away, district) = fixture();
    let (actor, partner) = (PlayerId(0), PlayerId(1));
    game.districts.get_mut(district).unwrap().kind = DistrictKind::Spaceport;
    establish(&rules, &mut game, active, away);
    for promote in [true, false] {
        game.districts.get_mut(district).unwrap().pillaged = false;
        espionage::on_player_turn(&rules, &mut game, actor);
        act(
            &rules,
            &mut game,
            actor,
            Command::Start {
                spy: active,
                mission: Mission::DisruptRocketry,
                district: Some(district),
            },
        );
        game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(144);
        game.turn += 8;
        espionage::on_player_turn(&rules, &mut game, actor);
        if promote {
            let promotion = game.systems.espionage.spies[&active].promotion_offers[0];
            act(
                &rules,
                &mut game,
                actor,
                Command::Promote {
                    spy: active,
                    promotion,
                },
            );
        }
    }
    game.districts.get_mut(district).unwrap().kind = DistrictKind::CommercialHub;
    game.districts.get_mut(district).unwrap().pillaged = false;
    act(
        &rules,
        &mut game,
        actor,
        Command::Start {
            spy: active,
            mission: Mission::GainSources,
            district: None,
        },
    );
    game.turn += 8;
    espionage::on_player_turn(&rules, &mut game, actor);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    prepare_spy_diplomacy(&mut sim);
    sign_spy_terms(&mut sim, spy_friendship());
    sim.game.active_player = partner;
    let ready = deploy_spy(&mut sim, home);
    finish_travel(&sim.rules, &mut sim.game, partner, ready);

    sim.game.active_player = actor;
    let siphon = EngineCommand::System(SystemCommand::Espionage(Command::Start {
        spy: active,
        mission: Mission::SiphonFunds,
        district: Some(district),
    }));
    sim.execute(actor, siphon).unwrap();
    espionage::on_player_turn(&sim.rules, &mut sim.game, actor);
    let previous = sim.game.systems.espionage.spies[&active].clone();
    assert_eq!(previous.level, 1);
    assert!(previous.promotion_pending);
    assert!(!previous.promotion_offers.is_empty());
    assert!(!previous.intel.is_empty());
    for id in [active, ready] {
        sim.game.units.get_mut(id).unwrap().standing_order = StandingOrder::Sleep;
    }
    // Use an actual foreign plot for the Ready Spy. The Active Spy's
    // effective plot is its mission district even while its base plot is home.
    sim.game.units.get_mut(ready).unwrap().plot = sim.game.cities.get(home).unwrap().plot;
    let before = serde_json::to_value(&sim.game.systems.espionage).unwrap();
    let key = active.0.to_string();
    assert_eq!(before["stock_experience"][&key], 45);
    assert!(before["siphon_estimates"].get(&key).is_some());
    assert!(
        sim.player_view()
            .unwrap()
            .spy_sources_until(active)
            .unwrap()
            > sim.game.turn
    );

    sign_spy_terms(&mut sim, spy_alliance());
    for (id, owner, city) in [(active, actor, home), (ready, partner, away)] {
        let state = &sim.game.systems.espionage.spies[&id];
        assert_eq!(state.status, MissionState::Ready { city, owner });
        assert!(state.intel.is_empty());
        let unit = sim.game.units.get(id).unwrap();
        assert_eq!(unit.plot, sim.game.cities.get(city).unwrap().plot);
        assert_eq!(unit.standing_order, StandingOrder::None);
        sim.game.active_player = owner;
        let counterspy = EngineCommand::System(SystemCommand::Espionage(Command::Start {
            spy: id,
            mission: Mission::Counterspy,
            district: None,
        }));
        assert!(sim.player_view().unwrap().allows(&counterspy).unwrap());
        sim.validate(owner, &counterspy).unwrap();
    }
    let returned = &sim.game.systems.espionage.spies[&active];
    assert_eq!(returned.level, previous.level);
    assert_eq!(returned.promotions, previous.promotions);
    assert_eq!(returned.promotion_pending, previous.promotion_pending);
    assert_eq!(returned.promotion_offers, previous.promotion_offers);
    let after = serde_json::to_value(&sim.game.systems.espionage).unwrap();
    for state in ["sources", "stock_experience", "stock_promotion_selections"] {
        assert_eq!(before[state], after[state]);
    }
    assert!(after["siphon_estimates"].get(&key).is_none());
    espionage::validate_state(&sim.rules, &sim.game).unwrap();
}

#[test]
fn stock_alliance_sweep_kills_a_spy_without_a_valid_current_capital() {
    let (rules, mut game, spy, _, city, _) = fixture();
    let actor = PlayerId(0);
    establish(&rules, &mut game, spy, city);
    game.players.get_mut(actor).unwrap().capital = None;
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    prepare_spy_diplomacy(&mut sim);
    sign_spy_terms(&mut sim, spy_friendship());
    assert!(sim.game.units.contains(spy));
    sign_spy_terms(&mut sim, spy_alliance());
    assert!(!sim.game.units.contains(spy));
    assert!(!sim.game.players.get(actor).unwrap().units.contains(&spy));
    assert!(!sim.game.systems.espionage.spies.contains_key(&spy));
}

#[test]
fn stock_spy_arrives_after_alliance_formation_and_stays_until_renewed_alliance_expires() {
    let (actor, partner) = (PlayerId(0), PlayerId(1));
    let (mut sim, city, district) = siphon_fixture(2, partner);
    let home = sim.game.players.get(actor).unwrap().capital.unwrap();
    prepare_spy_diplomacy(&mut sim);
    let spy = deploy_spy(&mut sim, city);
    let traveling = sim.game.systems.espionage.spies[&spy].status.clone();
    let MissionState::Traveling { due, .. } = traveling else {
        panic!("Spy should be in transit");
    };
    sign_spy_terms(&mut sim, spy_friendship());
    sign_spy_terms(&mut sim, spy_alliance());
    assert_eq!(sim.game.systems.espionage.spies[&spy].status, traveling);
    before_spy_opening(&mut sim, actor, due);
    assert_eq!(sim.game.systems.espionage.spies[&spy].status, traveling);
    end_activation(&mut sim);
    let foreign_ready = MissionState::Ready {
        city,
        owner: partner,
    };
    assert_eq!(
        sim.player_view().unwrap().spy_status(spy),
        Some(&foreign_ready)
    );
    for (mission, district) in [
        (Mission::GainSources, None),
        (Mission::ListeningPost, None),
        (Mission::FomentUnrest, None),
        (Mission::SiphonFunds, Some(district)),
    ] {
        let order = EngineCommand::System(SystemCommand::Espionage(Command::Start {
            spy,
            mission,
            district,
        }));
        let view = sim.player_view().unwrap();
        assert!(!view.allows(&order).unwrap());
        assert!(
            !view
                .espionage_options(spy)
                .iter()
                .any(|family| family.choices.contains(&order))
        );
        assert!(sim.execute(actor, order).is_err());
    }
    let travel = EngineCommand::System(SystemCommand::Espionage(Command::Travel { spy, city }));
    assert!(
        sim.player_view()
            .unwrap()
            .spy_travel_quote(spy, city)
            .is_none()
    );
    assert!(!sim.player_view().unwrap().allows(&travel).unwrap());
    assert!(sim.execute(actor, travel).is_err());

    // Renew Alliance is a permanent-team command. Use the stationed spy to
    // exercise renewal and expiration for a fixture with those team settings.
    for player in [actor, partner] {
        sim.game.players.get_mut(player).unwrap().team = Some(0);
    }
    let initial_until = diplomacy::alliance(&sim.game, actor, partner)
        .unwrap()
        .until;
    sim.game.turn = initial_until - 6;
    let offer = sim.game.systems.diplomacy.offers.len() as u32;
    spy_diplomacy(
        &mut sim,
        actor,
        DiplomaticCommand::RenewAlliance { target: partner },
    );
    spy_diplomacy(
        &mut sim,
        partner,
        DiplomaticCommand::Respond {
            offer,
            accept: true,
        },
    );
    let renewed_until = diplomacy::alliance(&sim.game, actor, partner)
        .unwrap()
        .until;
    assert!(renewed_until > initial_until);
    assert_eq!(sim.game.systems.espionage.spies[&spy].status, foreign_ready);
    sim.game.turn = initial_until;
    diplomacy::on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.systems.espionage.spies[&spy].status, foreign_ready);
    for turn in [renewed_until, renewed_until + 1] {
        let mut game = sim.game.clone();
        game.turn = turn;
        diplomacy::on_round(&sim.rules, &mut game);
        assert!(diplomacy::alliance(&game, actor, partner).is_none());
        assert_eq!(
            game.systems.espionage.spies[&spy].status,
            MissionState::Ready {
                city: home,
                owner: actor,
            },
        );
    }
}

#[test]
fn stock_deployment_keeps_one_off_map_timer_and_replays_at_owner_opening() {
    let owner = PlayerId(0);
    let host = PlayerId(1);
    let (mut sim, city, commercial) = siphon_fixture(2, host);
    let district = sim.game.districts.get(commercial).unwrap();
    assert!(
        !sim.game
            .players
            .get(owner)
            .unwrap()
            .visible
            .contains(&district.plot)
    );
    let spy = deploy_spy(&mut sim, city);
    let due = sim.game.turn + 2;
    let traveling = MissionState::Traveling {
        city,
        owner: host,
        due,
        journey: Some(Journey::StockDeployment),
    };
    let start = EngineCommand::System(SystemCommand::Espionage(Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(commercial),
    }));
    assert_eq!(sim.player_view().unwrap().spy_status(spy), Some(&traveling));
    assert!(!sim.player_view().unwrap().allows(&start).unwrap());
    let saved = sim.snapshot_json().unwrap();
    let wire: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let held_in_roster = |wire: &serde_json::Value| {
        wire["game"]["units"]["owner_rosters"][owner.0.to_string()]["slots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry.get("id") == Some(&serde_json::json!(spy)))
    };
    assert!(held_in_roster(&wire));
    assert_eq!(
        wire["game"]["units"]["detached_owner_units"],
        serde_json::json!([spy]),
    );
    let mut legacy = wire;
    let legacy_units = legacy["game"]["units"].as_object_mut().unwrap();
    legacy_units.remove("owner_rosters");
    legacy_units.remove("detached_owner_units");
    let old = Simulator::from_snapshot_json(sim.rules.clone(), &legacy.to_string()).unwrap();
    let migrated: serde_json::Value = serde_json::from_str(&old.snapshot_json().unwrap()).unwrap();
    assert_eq!(
        migrated["game"]["units"]["detached_owner_units"],
        serde_json::json!([spy])
    );
    assert!(!held_in_roster(&migrated));

    let mut loaded = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    let departure_turn = sim.game.turn;
    for _ in 0..8 {
        assert_eq!(sim.game.systems.espionage.spies[&spy].status, traveling);
        let actual = end_activation(&mut sim);
        let replay = end_activation(&mut loaded);
        assert_eq!(
            serde_json::to_value(&actual).unwrap(),
            serde_json::to_value(&replay).unwrap()
        );
        assert_eq!(
            sim.snapshot_json().unwrap(),
            loaded.snapshot_json().unwrap()
        );
        let wire: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
        assert_eq!(held_in_roster(&wire), sim.game.turn == departure_turn);
        if sim.game.active_player == owner && sim.game.turn == due {
            assert_eq!(
                sim.player_view().unwrap().spy_status(spy),
                Some(&MissionState::Ready { city, owner: host })
            );
            assert!(sim.player_view().unwrap().allows(&start).unwrap());
            assert!(sim.validate(owner, &start).is_ok());
            assert_eq!(
                wire["game"]["units"]["detached_owner_units"],
                serde_json::json!([])
            );
            assert!(
                wire["game"]["units"]["owner_rosters"][owner.0.to_string()]["slots"]
                    .as_array()
                    .unwrap()
                    .contains(&serde_json::json!(spy))
            );
            assert!(
                actual
                    .events
                    .iter()
                    .any(|event| event == &format!("spy {} established", spy.0))
            );
            return;
        }
        assert!(sim.game.systems.espionage.spies[&spy].intel.is_empty());
    }
    panic!("owner never reached the recorded deployment turn");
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
                    production: Production::Unit("scout".into()),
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

#[test]
fn defeating_a_captor_clears_custody_and_keeps_the_off_map_capacity_charge() {
    let (owner, captor, third) = (PlayerId(0), PlayerId(1), PlayerId(2));
    for unfounded in [None, Some(owner)] {
        let (mut sim, city, district) = siphon_fixture_with_unfounded_player(3, captor, unfounded);
        let captor_warrior = add_warrior(&mut sim, captor, city);
        if unfounded.is_some() {
            add_warrior(&mut sim, owner, city);
        }
        let capital = sim.game.players.get(owner).unwrap().capital;
        let (spy, due) = start_siphon(&mut sim, city, district);
        sim.game.turn = due;
        sim.game.rng.gameplay = mission_rng(10..11);
        espionage::on_player_turn(&sim.rules, &mut sim.game, owner);
        assert_eq!(
            sim.game.systems.espionage.spies[&spy].status,
            MissionState::Captured { captor }
        );
        let player = sim.game.players.get_mut(owner).unwrap();
        player.civics.insert("diplomatic_service".into());
        if capital.is_some() {
            player.civics.insert("nationalism".into());
        }
        assert_eq!(
            espionage::can_produce_spy(&sim.game, owner),
            capital.is_some()
        );

        c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, third).unwrap();
        sim.game.active_player = captor;
        let release = EngineCommand::System(SystemCommand::Espionage(Command::Release { spy }));
        assert!(sim.validate(captor, &release).is_ok());
        sim.execute(
            captor,
            EngineCommand::DisbandUnit {
                unit: captor_warrior,
            },
        )
        .unwrap();

        assert!(!sim.game.players.get(captor).unwrap().alive);
        assert!(sim.game.players.get(owner).unwrap().alive);
        assert!(!espionage::can_produce_spy(&sim.game, owner));
        if let Some(capital) = capital {
            assert_eq!(
                sim.game.systems.espionage.spies[&spy].status,
                MissionState::Home
            );
            assert_eq!(
                sim.game.units.get(spy).unwrap().plot,
                sim.game.cities.get(capital).unwrap().plot
            );
            assert!(!espionage::can_produce_spy_in_city(
                &sim.game, owner, capital
            ));
        } else {
            assert!(!sim.game.systems.espionage.spies.contains_key(&spy));
            assert!(!sim.game.units.contains(spy));
        }
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();

        if capital.is_some() {
            sim.game
                .systems
                .espionage
                .spies
                .get_mut(&spy)
                .unwrap()
                .status = MissionState::Ready { city, owner: third };
            espionage::on_player_turn(&sim.rules, &mut sim.game, owner);
            act(
                &sim.rules,
                &mut sim.game,
                owner,
                Command::Start {
                    spy,
                    mission: Mission::SiphonFunds,
                    district: Some(district),
                },
            );
            let MissionState::Active { due, .. } = sim.game.systems.espionage.spies[&spy].status
            else {
                panic!("expected Siphon Funds");
            };
            sim.game.turn = due;
            sim.game.rng.gameplay = mission_rng(10..11);
            espionage::on_player_turn(&sim.rules, &mut sim.game, owner);
            assert_eq!(
                sim.game.systems.espionage.spies[&spy].status,
                MissionState::Captured { captor: third }
            );
            sim.game.active_player = third;
            sim.execute(third, release).unwrap();
            assert_eq!(
                sim.game.systems.espionage.spies[&spy].status,
                MissionState::Home
            );
            assert!(espionage::can_produce_spy(&sim.game, owner));
        }
    }
}

fn add_warrior(sim: &mut Simulator, owner: PlayerId, city: CityId) -> UnitId {
    let unit = sim.game.units.insert(Unit {
        owner,
        kind: "warrior".into(),
        plot: sim.game.cities.get(city).unwrap().plot,
        hp: 100,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(unit);
    unit
}

#[test]
fn discarding_a_lost_stock_deployment_does_not_repeat_the_roster_check() {
    let (owner, host) = (PlayerId(0), PlayerId(1));
    let (mut sim, city, _) = siphon_fixture_with_unfounded_player(3, host, Some(owner));
    let spy = add_spy_for_travel(&mut sim, city);
    let reserve = add_warrior(&mut sim, owner, city);
    travel_spy(&mut sim, spy, city);
    assert!(sim.game.players.get(owner).unwrap().alive);

    // Isolate disposal of the off-map record from any other roster-loss callbacks.
    sim.game.units.remove(reserve).unwrap();
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .units
        .retain(|&id| id != reserve);
    sim.game.cities.remove(city).unwrap();
    espionage::on_player_turn(&sim.rules, &mut sim.game, owner);

    assert!(!sim.game.units.contains(spy));
    assert!(!sim.game.systems.espionage.spies.contains_key(&spy));
    assert!(sim.game.players.get(owner).unwrap().alive);
}

#[test]
fn stock_deployments_due_together_restore_in_departure_order_after_reload() {
    let owner = PlayerId(0);
    let (mut sim, city, _) = siphon_fixture(2, PlayerId(1));
    let earlier_id = add_spy_for_travel(&mut sim, city);
    let later_id = deploy_spy(&mut sim, city);
    travel_spy(&mut sim, earlier_id, city);
    let status = &sim.game.systems.espionage.spies[&later_id].status;
    let MissionState::Traveling { due, .. } = *status else {
        panic!("expected a stock deployment");
    };
    assert_eq!(
        sim.game.systems.espionage.spies[&earlier_id].status,
        *status
    );

    let saved = sim.snapshot_json().unwrap();
    let mut loaded = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    let mut legacy: serde_json::Value = serde_json::from_str(&saved).unwrap();
    legacy["game"]["systems"]["espionage"]
        .as_object_mut()
        .unwrap()
        .remove("stock_deployment_order");
    let mut legacy = Simulator::from_snapshot_json(sim.rules.clone(), &legacy.to_string()).unwrap();
    let established = |id: UnitId| format!("spy {} established", id.0);
    let finish = |sim: &mut Simulator| {
        for _ in 0..8 {
            let report = end_activation(sim);
            let events: Vec<_> = report
                .events
                .into_iter()
                .filter(|event| event.starts_with("spy ") && event.ends_with(" established"))
                .collect();
            if sim.game.turn == due && sim.game.active_player == owner {
                let wire = serde_json::to_value(&sim.game).unwrap();
                assert!(
                    wire["systems"]["espionage"]
                        .get("stock_deployment_order")
                        .is_none()
                );
                return (events, wire["units"]["owner_rosters"]["0"]["slots"].clone());
            }
            assert!(events.is_empty());
        }
        panic!("owner never reached the recorded deployment turn");
    };
    let expected = (
        vec![established(later_id), established(earlier_id)],
        // The original slots were released in ascending order and are reused from the end.
        serde_json::json!([earlier_id, later_id]),
    );
    assert_eq!(finish(&mut sim), expected);
    assert_eq!(finish(&mut loaded), expected);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        loaded.snapshot_json().unwrap()
    );
    assert_eq!(
        finish(&mut legacy),
        (
            vec![established(earlier_id), established(later_id)],
            serde_json::json!([later_id, earlier_id]),
        ),
    );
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
        .get_mut("spy")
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

#[test]
fn due_stock_counterspy_finishes_before_the_owners_decisions() {
    let owner = PlayerId(0);
    let (mut sim, home, district) = siphon_fixture(2, owner);
    sim.game.districts.get_mut(district).unwrap().kind = DistrictKind::Aerodrome;
    let opening = sim.game.turn + 1;
    let spy = deploy_spy(&mut sim, home);
    before_spy_opening(&mut sim, owner, opening);
    end_activation(&mut sim);
    let order = EngineCommand::System(SystemCommand::Espionage(Command::Start {
        spy,
        mission: Mission::Counterspy,
        district: None,
    }));
    sim.execute(owner, order.clone()).unwrap();
    let MissionState::Active { due, .. } = sim.game.systems.espionage.spies[&spy].status else {
        panic!("Counterspy must be active");
    };
    before_spy_opening(&mut sim, owner, due);
    assert!(matches!(
        sim.game.systems.espionage.spies[&spy].status,
        MissionState::Active {
            mission: Mission::Counterspy,
            ..
        }
    ));
    let completed = end_activation(&mut sim);
    assert_eq!((sim.game.active_player, sim.game.turn), (owner, due));
    assert_eq!(
        sim.game.systems.espionage.spies[&spy].status,
        MissionState::Ready { city: home, owner },
    );
    let guard = &sim.game.systems.espionage.spies[&spy];
    assert_eq!(guard.level, 0);
    assert!(!guard.promotion_pending);
    assert!(guard.promotion_offers.is_empty());
    assert!(
        completed
            .events
            .iter()
            .any(|event| event == &format!("spy {} completed Counterspy", spy.0))
    );
    assert!(sim.player_view().unwrap().allows(&order).unwrap());
    assert!(sim.validate(owner, &order).is_ok());
}

#[test]
fn stock_gain_sources_finishes_before_the_owners_decisions() {
    let (owner, host) = (PlayerId(0), PlayerId(1));
    let (mut sim, city, district) = siphon_fixture(2, host);
    let capital = sim.game.players.get(owner).unwrap().capital.unwrap();
    let reserve = sim.game.units.insert(Unit {
        owner,
        kind: "warrior".into(),
        plot: sim.game.cities.get(capital).unwrap().plot,
        hp: 100,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(reserve);
    let spy = deploy_spy(&mut sim, city);
    let MissionState::Traveling { due, .. } = sim.game.systems.espionage.spies[&spy].status else {
        panic!("Spy must be traveling");
    };
    before_spy_opening(&mut sim, owner, due);
    end_activation(&mut sim);

    // The second Spy reuses the earlier owner slot despite having a larger ID.
    sim.game.units.remove(reserve).unwrap();
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .units
        .retain(|&id| id != reserve);
    let (siphon_spy, siphon_due) = start_siphon(&mut sim, city, district);
    assert!(spy < siphon_spy);
    let gain_sources = EngineCommand::System(SystemCommand::Espionage(Command::Start {
        spy,
        mission: Mission::GainSources,
        district: None,
    }));
    sim.execute(owner, gain_sources).unwrap();
    let MissionState::Active { due, .. } = sim.game.systems.espionage.spies[&spy].status else {
        panic!("Gain Sources must be active");
    };
    assert_eq!(due, siphon_due);
    before_spy_opening(&mut sim, owner, due);
    assert!(matches!(
        sim.game.systems.espionage.spies[&spy].status,
        MissionState::Active {
            mission: Mission::GainSources,
            ..
        },
    ));

    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("scout")
        .unwrap()
        .cost = 100;
    let report = end_activation(&mut sim);
    let view = sim.player_view().unwrap();
    assert_eq!((view.player(), sim.game.turn), (owner, due));
    assert_eq!(
        view.spy_status(spy),
        Some(&MissionState::Ready { city, owner: host })
    );
    assert_eq!(view.spy_sources_until(spy), Some(due + 12));
    let siphon = EngineCommand::System(SystemCommand::Espionage(Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(district),
    }));
    assert!(view.allows(&siphon).unwrap());
    let find_event = |message: String| {
        report
            .events
            .iter()
            .position(|event| event == &message)
            .unwrap_or_else(|| panic!("Missing event {message:?} in {:?}", report.events))
    };
    let production = find_event(format!("City {} completed scout", capital.0));
    let operation = find_event(format!("spy {} completed GainSources", spy.0));
    let siphon_event = format!("spy {} SiphonFunds:", siphon_spy.0);
    let siphon_operation = report
        .events
        .iter()
        .position(|event| event.starts_with(&siphon_event))
        .unwrap();
    assert!(production < siphon_operation);
    assert!(siphon_operation < operation);
}

#[test]
fn stock_deployment_handles_lost_destination_before_due() {
    let actor = PlayerId(0);
    let (rules, mut game, spy, home, away, _) = fixture();
    let upkeep = |game: &Game| c6_sim::unit_economy::total_gold_maintenance(&rules, game, actor);
    let opening_upkeep = upkeep(&game);
    let spy_upkeep = rules.units["spy"].maintenance;
    assert!(spy_upkeep > 0);
    act(
        &rules,
        &mut game,
        actor,
        Command::Travel { spy, city: away },
    );
    assert_eq!(upkeep(&game), opening_upkeep - spy_upkeep);

    let mut canceled = game.clone();
    canceled.players.get_mut(PlayerId(1)).unwrap().alive = false;
    espionage::reconcile(&rules, &mut canceled);
    assert_eq!(
        canceled.systems.espionage.spies[&spy].status,
        MissionState::Home
    );
    assert_eq!(upkeep(&canceled), opening_upkeep);
    espionage::validate_state(&rules, &canceled).unwrap();

    let barbarian = game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::Barbarian).then_some(id))
        .unwrap();
    game.cities.get_mut(away).unwrap().owner = barbarian;
    espionage::reconcile(&rules, &mut game);
    assert!(matches!(
        game.systems.espionage.spies[&spy].status,
        MissionState::Traveling { city, due, journey: Some(Journey::StockDeployment), .. }
        if city == away && due > game.turn + 1
    ));
    let saved = serde_json::to_string(&game).unwrap();
    for capital in [Some(home), None] {
        let mut loaded: Game = serde_json::from_str(&saved).unwrap();
        let player = loaded.players.get_mut(actor).unwrap();
        player.capital = capital;
        if capital.is_none() {
            loaded.cities.remove(away);
        }
        espionage::validate_state(&rules, &loaded).unwrap();
        loaded.turn += 1;
        espionage::on_player_turn(&rules, &mut loaded, actor);
        let wire = serde_json::to_value(&loaded.systems.espionage).unwrap();
        assert!(wire.get("stock_deployment_order").is_none());
        if let Some(city) = capital {
            assert!(loaded.units.contains(spy));
            assert_eq!(upkeep(&loaded), opening_upkeep);
            assert_eq!(
                loaded.systems.espionage.spies[&spy].status,
                MissionState::Ready { city, owner: actor }
            );
        } else {
            assert!(!loaded.units.contains(spy));
            assert!(!loaded.players.get(actor).unwrap().units.contains(&spy));
            assert!(!loaded.systems.espionage.spies.contains_key(&spy));
        }
    }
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
        kind: "trader".into(),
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
            .install("market".into());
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
            .get_mut("market")
            .unwrap()
            .yields
            .gold = 9000;
        sim.game
            .districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged("market", false);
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
fn simultaneous_siphons_each_pay_out_and_share_the_city_income_cap() {
    let first = PlayerId(0);
    let second = PlayerId(1);
    let defender = PlayerId(2);
    let (mut sim, city, district) = siphon_fixture(3, defender);
    let start = sim.game.turn;
    let (_, due) = start_siphon(&mut sim, city, district);
    end_activation(&mut sim);
    let (second_spy, second_due) = start_siphon(&mut sim, city, district);
    assert_eq!(due, second_due);

    before_spy_opening(&mut sim, first, start + 1);
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install("market".into());
    let first_payout = siphon_estimate(&sim, city, due - start);
    end_activation(&mut sim);
    Arc::make_mut(&mut sim.rules)
        .buildings
        .get_mut("market")
        .unwrap()
        .yields
        .gold = 175;
    let mut second_payout = 0;
    for turn in start + 1..due {
        before_spy_opening(&mut sim, second, turn);
        end_activation(&mut sim);
        second_payout = second_payout.max(siphon_estimate(&sim, city, due - start));
    }
    assert!(first_payout > second_payout && second_payout > 0);
    before_spy_opening(&mut sim, first, due);
    let state = serde_json::to_value(&sim.game.systems.espionage).unwrap();
    assert!(state.get("siphon_debt").is_none());

    for (actor, payout) in [(first, first_payout), (second, second_payout)] {
        let closing = gold(&sim, actor) + budget_income(&sim, actor) + payout;
        resolve_siphon(&mut sim, true, false);
        assert_eq!(sim.game.active_player, actor);
        assert_eq!(gold(&sim, actor), closing);
    }
    sim = resume(&sim);
    let mut transferred = sim.game.clone();
    transferred.cities.get_mut(city).unwrap().owner = first;
    espionage::reconcile(&sim.rules, &mut transferred);
    let state = serde_json::to_value(&transferred.systems.espionage).unwrap();
    assert!(state.get("siphon_debt").is_none());

    let check_withholding = |sim: &mut Simulator, withheld: i32| {
        // Replay the same opening without Siphon Funds debt so both Treasury
        // balances include the same fractional Gold carried across activations.
        let mut control = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        let mut state = serde_json::to_value(&control.game.systems.espionage).unwrap();
        state.as_object_mut().unwrap().remove("siphon_debt");
        control.game.systems.espionage = serde_json::from_value(state).unwrap();
        end_activation(&mut control);
        let mut expected = control.game.players.get(defender).unwrap().gold;
        expected.add_cents(-i64::from(withheld));

        end_activation(sim);
        assert_eq!(sim.game.active_player, defender);
        assert_eq!(sim.game.players.get(defender).unwrap().gold, expected);
    };

    let mut remaining = first_payout + second_payout;
    while remaining > 0 {
        assert!(
            sim.game.turn <= due + 20,
            "overlapping repayments did not finish"
        );
        assert_eq!(sim.game.active_player, second);
        let city_gold = query::city_yields(&sim.rules, &sim.game, city).gold;
        assert_ne!(city_gold % 100, 0);
        let withheld = remaining.min(city_gold / 100 * 100);
        check_withholding(&mut sim, withheld);
        if sim.game.turn == due {
            assert!(withheld > 0);
            sim = resume(&sim);
        }
        // The Commercial Hub can earn a Great Merchant during repayment.
        let merchant = c6_sim::culture::Class::Merchant;
        if sim
            .player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::GreatPerson(merchant))
        {
            sim.execute(
                defender,
                EngineCommand::System(SystemCommand::Culture(c6_sim::culture::Command::Pass {
                    class: merchant,
                })),
            )
            .unwrap();
        }
        remaining -= withheld;
        let next_turn = sim.game.turn + 1;
        before_spy_opening(&mut sim, second, next_turn);
        end_activation(&mut sim);
        if sim.game.turn == due + 1 {
            sim.execute(
                second,
                EngineCommand::System(SystemCommand::Espionage(Command::Recall {
                    spy: second_spy,
                })),
            )
            .unwrap();
        }
    }
    check_withholding(&mut sim, 0);
    let state = serde_json::to_value(&sim.game.systems.espionage).unwrap();
    assert!(state.get("siphon_debt").is_none());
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
fn travel_sources_cap_pure_queries_and_snapshot() {
    let (r, mut g, spy, home, away, d) = fixture();
    let actor = PlayerId(0);
    let destination = g.cities.get(away).unwrap();
    let tile = g.board.get_mut(destination.plot).unwrap();
    tile.owner = Some(destination.owner);
    g.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(destination.plot, tile.clone());
    let sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    assert!(!espionage::can_produce_spy(&sim.game, actor));
    let before = serde_json::to_value(&sim.game).unwrap();
    let families = sim.player_view().unwrap().espionage_options(spy);
    let [travel] = families.as_slice() else {
        panic!("expected one travel family");
    };
    let ActionFamily::Espionage(orders) = &travel.choices else {
        panic!("expected an espionage family");
    };
    assert_eq!(
        orders,
        &[
            Command::Travel { spy, city: home },
            Command::Travel { spy, city: away },
        ]
    );
    assert_eq!(before, serde_json::to_value(&sim.game).unwrap());
    let Simulator {
        rules: r,
        game: mut g,
    } = sim;
    let before = g.rng.clone();
    assert!(
        espionage::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Start {
                spy,
                mission: Mission::SiphonFunds,
                district: Some(d)
            }
        )
        .is_err()
    );
    establish(&r, &mut g, spy, away);
    assert_eq!(g.rng, before);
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
    g.turn += 7;
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(g.systems.espionage.spies[&spy].sources_until, 0);
    g.turn += 1;
    espionage::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(
        active_simulator(&r, &g, PlayerId(0))
            .player_view()
            .unwrap()
            .spy_sources_until(spy),
        Some(g.turn + 24)
    );
    assert_eq!(g.rng, before);
    let encoded = serde_json::to_string(&g).unwrap();
    let loaded: Game = serde_json::from_str(&encoded).unwrap();
    espionage::validate_state(&r, &loaded).unwrap();
    let original = active_simulator(&r, &g, actor);
    let restored = active_simulator(&r, &loaded, actor);
    let original = original.player_view().unwrap().espionage_options(spy);
    assert!(!original.is_empty());
    let restored = restored.player_view().unwrap();
    assert_eq!(
        serde_json::to_value(original).unwrap(),
        serde_json::to_value(restored.espionage_options(spy)).unwrap(),
    );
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
                    .extend(["workshop".into(), "factory".into()]);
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
            .insert("pottery".into());
        c6_sim::production::select(
            &r,
            &mut g,
            away,
            c6_sim::model::Production::Unit("warrior".into()),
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
                assert!(player.boosted_techs.contains("pottery"));
                assert_eq!(
                    player.research.invested("pottery"),
                    r.technologies["pottery"].cost * 40 / 100
                );
            }
            Mission::SabotageProduction => {
                assert!(!g.districts.get(d).unwrap().pillaged);
                let district = g.districts.get(d).unwrap();
                assert!(district.operating_buildings().next().is_none());
                assert_eq!(
                    district
                        .buildings
                        .pillaged()
                        .map(String::as_str)
                        .collect::<Vec<_>>(),
                    ["factory", "workshop"]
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
                        r.units[unit.kind.as_str()].class,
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
fn recruit_partisans_pillages_without_a_barbarian_faction_or_eligible_unit() {
    for barbarians in [false, true] {
        let (mut rules, mut game, spy, _, away, district) = fixture_with_barbarians(barbarians);
        if barbarians {
            rules
                .units
                .retain(|_, unit| unit.class != c6_sim::rules::UnitClass::AntiCavalry);
        }
        game.districts.get_mut(district).unwrap().kind = DistrictKind::Neighborhood;
        let actor = PlayerId(0);
        establish(&rules, &mut game, spy, away);
        let start = Command::Start {
            spy,
            mission: Mission::RecruitPartisans,
            district: Some(district),
        };
        act(&rules, &mut game, actor, start.clone());
        let MissionState::Active { due, .. } = game.systems.espionage.spies[&spy].status else {
            panic!("Recruit Partisans did not begin");
        };
        assert_eq!(due, game.turn + 8);
        force_success(&mut game);
        let mut expected_rng = game.rng.clone();
        expected_rng.gameplay.below(216).unwrap(); // Mission outcome.
        for choices in (1..=17).rev() {
            expected_rng.gameplay.below(choices).unwrap();
        }
        game.turn = due;
        let events = espionage::on_player_turn(&rules, &mut game, actor);
        assert!(
            events
                .iter()
                .any(|event| event.contains("success=true, detected=false")),
            "{events:?}"
        );
        assert_eq!(game.rng, expected_rng);
        assert_eq!(game.units.len(), 1);
        assert!(game.districts.get(district).unwrap().pillaged);
        assert_eq!(game.systems.espionage.spies[&spy].level, 0);
        assert!(game.systems.espionage.spies[&spy].promotion_pending);
        assert!(espionage::validate(&rules, &game, actor, &start).is_err());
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
        kind: "spy".into(),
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
fn stock_escape_matches_the_police_district_exactly_and_returns_on_owner_opening() {
    let (rules, mut game, spy, home, away, district) = fixture();
    let (actor, captor) = (PlayerId(0), PlayerId(1));
    game.districts.get_mut(district).unwrap().kind = DistrictKind::Harbor;
    game.districts.get_mut(district).unwrap().pillaged = true;
    game.systems.environment.speed_percent = 300;
    establish(&rules, &mut game, spy, away);
    game.systems.espionage.spies.get_mut(&spy).unwrap().status =
        MissionState::EscapeChoice { city: away, captor };

    // A Harbor supplies the Harbor, Royal Navy Dockyard and Cothon pursuit weights.
    for (tickets, captured) in [(0..1, false), (1..4, true), (4..7, false), (7..10, false)] {
        let mut game = game.clone();
        game.rng.gameplay = escape_rng(10, tickets, 160..161);
        let mut rng = game.rng.clone();
        rng.gameplay.below(10).unwrap();
        rng.gameplay.below(216).unwrap();
        act(
            &rules,
            &mut game,
            actor,
            Command::Escape {
                spy,
                route: EscapeRoute::Boat,
            },
        );
        assert_eq!(game.rng, rng);
        if captured {
            assert_eq!(
                game.systems.espionage.spies[&spy].status,
                MissionState::Captured { captor }
            );
        } else {
            let due = game.turn + 2;
            let traveling = MissionState::Traveling {
                city: home,
                owner: actor,
                due,
                journey: Some(Journey::StockDeployment),
            };
            assert_eq!(game.systems.espionage.spies[&spy].status, traveling);
            let wire = serde_json::to_value(&game.systems.espionage).unwrap();
            assert_eq!(wire["stock_deployment_order"], serde_json::json!([spy]));
            let roster = serde_json::to_value(&game.units).unwrap();
            assert_eq!(roster["detached_owner_units"], serde_json::json!([spy]));
            game.turn = due - 1;
            espionage::on_player_turn(&rules, &mut game, actor);
            game.turn = due;
            espionage::on_player_turn(&rules, &mut game, captor);
            assert_eq!(game.systems.espionage.spies[&spy].status, traveling);
            espionage::on_player_turn(&rules, &mut game, actor);
            assert_eq!(
                game.systems.espionage.spies[&spy].status,
                MissionState::Ready {
                    city: home,
                    owner: actor
                }
            );
            let roster = serde_json::to_value(&game.units).unwrap();
            assert_eq!(roster["detached_owner_units"], serde_json::json!([]));
        }
    }

    let mut ace = game.clone();
    let agent = ace.systems.espionage.spies.get_mut(&spy).unwrap();
    agent.level = 1;
    agent.promotions.insert(Promotion::AceDriver);
    ace.rng.gameplay = escape_rng(10, 1..4, 56..57);
    act(
        &rules,
        &mut ace,
        actor,
        Command::Escape {
            spy,
            route: EscapeRoute::Boat,
        },
    );
    assert!(matches!(
        ace.systems.espionage.spies[&spy].status,
        MissionState::Traveling { .. }
    ));

    game.players.get_mut(actor).unwrap().capital = None;
    game.rng.gameplay = escape_rng(10, 1..4, 215..216);
    act(
        &rules,
        &mut game,
        actor,
        Command::Escape {
            spy,
            route: EscapeRoute::Boat,
        },
    );
    assert!(!game.units.contains(spy));
    assert!(!game.systems.espionage.spies.contains_key(&spy));
    let roster = serde_json::to_value(&game.units).unwrap();
    assert_eq!(roster["owner_rosters"]["0"]["slots"][0]["id"], spy.0);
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
fn stock_spy_xp_locks_the_offer_and_selection_history_survives_return() {
    use Promotion::*;

    let (rules, mut game, spy, home, away, district) = fixture();
    let actor = PlayerId(0);
    game.districts.get_mut(district).unwrap().kind = DistrictKind::Spaceport;
    establish(&rules, &mut game, spy, away);
    let sabotage = |game: &mut Game| {
        game.districts.get_mut(district).unwrap().pillaged = false;
        espionage::on_player_turn(&rules, game, actor);
        act(
            &rules,
            game,
            actor,
            Command::Start {
                spy,
                mission: Mission::DisruptRocketry,
                district: Some(district),
            },
        );
        game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(144);
        game.turn += 8;
        espionage::on_player_turn(&rules, game, actor);
    };
    let spy_key = spy.0.to_string();
    for (level, xp, proposals) in [
        (0, 15, [RocketScientist, Surveillance, SmearCampaign]),
        (1, 45, [Surveillance, SmearCampaign, Quartermaster]),
        (2, 90, [SmearCampaign, Quartermaster, Polygraph]),
    ] {
        sabotage(&mut game);
        let spy_state = &game.systems.espionage.spies[&spy];
        assert_eq!(spy_state.level, level);
        assert!(spy_state.promotion_pending);
        assert_eq!(spy_state.promotion_offers, proposals);
        assert_eq!(game.rng.gameplay.state, 3_458_521_662);
        let state = serde_json::to_value(&game.systems.espionage).unwrap();
        assert_eq!(state["stock_experience"][&spy_key], xp);
        if level == 0 {
            sabotage(&mut game);
            let mut game_rng = c6_sim::rng::Rng::stock_gameplay(144);
            game_rng.below(216).unwrap();
            assert_eq!(game.rng.gameplay, game_rng);
            assert_eq!(
                game.systems.espionage.spies[&spy].promotion_offers,
                proposals
            );
            let saved = serde_json::to_string(&game).unwrap();
            game = serde_json::from_str(&saved).unwrap();
            espionage::validate_state(&rules, &game).unwrap();
        }
        // This fixture settles Spy operations directly, outside unit readiness refresh.
        game.units.get_mut(spy).unwrap().movement = c6_sim::MovementPoints::ONE;
        act(
            &rules,
            &mut game,
            actor,
            Command::Promote {
                spy,
                promotion: proposals[0],
            },
        );
        assert_eq!(game.systems.espionage.spies[&spy].level, level + 1);
        assert!(!game.systems.espionage.spies[&spy].promotion_pending);
    }
    game.units.get_mut(spy).unwrap().movement = c6_sim::MovementPoints::ONE;
    establish(&rules, &mut game, spy, home);
    let state = serde_json::to_value(&game.systems.espionage).unwrap();
    assert_eq!(state["stock_experience"][&spy_key], 90);
    assert_eq!(
        state["stock_promotion_selections"]["0"],
        serde_json::json!({
            "RocketScientist": 2, "Surveillance": 2, "SmearCampaign": 2,
        })
    );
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
            .extend(["animal_husbandry", "pottery"].map(String::from));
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
            ["animal_husbandry", "pottery"][expected_rng.gameplay.below(2).unwrap() as usize]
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
                assert!(expected.insert(technology.into()));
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
        .install("amphitheater".into());
    let own_d = g.board.get(PlotId(0)).unwrap().district.unwrap();
    g.districts
        .get_mut(own_d)
        .unwrap()
        .buildings
        .install("palace".into());
    g.systems.culture.works.push(c6_sim::culture::Work {
        name: "Stolen writing".into(),
        creator: "Writer".into(),
        kind: c6_sim::culture::WorkKind::Writing,
        era: Era::Classical,
        origin: PlayerId(1),
        location: c6_sim::culture::Slot {
            city: away,
            building: "amphitheater".into(),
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
fn defenders_reduce_actual_success_and_detection_yields_pending_choice() {
    let (r, mut g, spy, _, away, d) = fixture();
    g.districts.get_mut(d).unwrap().kind = DistrictKind::Campus;
    g.players
        .get_mut(PlayerId(1))
        .unwrap()
        .technologies
        .insert("pottery".into());
    establish(&r, &mut g, spy, away);
    let defender = g.units.insert(Unit {
        owner: PlayerId(1),
        kind: "spy".into(),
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
    g.systems.espionage.spies.get_mut(&defender).unwrap().level = 3;
    act(
        &r,
        &mut g,
        PlayerId(0),
        Command::Start {
            spy,
            mission: Mission::StealTechBoost,
            district: Some(d),
        },
    );
    // The same roll succeeds quietly without the guard and fails with detection
    // against a Master Spy counterspying in the target district.
    g.rng.gameplay = mission_rng(200..201);
    let mut no_guard = g.clone();
    no_guard.systems.espionage.spies.remove(&defender);
    g.turn += 8;
    no_guard.turn += 8;
    let events = espionage::on_player_turn(&r, &mut g, PlayerId(0));
    espionage::on_player_turn(&r, &mut no_guard, PlayerId(0));
    assert!(
        !g.players
            .get(PlayerId(0))
            .unwrap()
            .boosted_techs
            .contains("pottery"),
        "{events:?}"
    );
    assert!(
        no_guard
            .players
            .get(PlayerId(0))
            .unwrap()
            .boosted_techs
            .contains("pottery")
    );
    assert!(matches!(
        g.systems.espionage.spies[&spy].status,
        MissionState::EscapeChoice { .. }
    ));
}

#[test]
fn stock_counterspy_uses_first_covering_roster_slot_and_finishes_on_interception() {
    let (rules, mut game, spy, _, target, district) = fixture();
    let (actor, defender) = (PlayerId(0), PlayerId(1));
    let neighboring_plot = PlotId(7);
    assert_eq!(game.board.distance(PlotId(6), neighboring_plot), Some(1));
    let neighbor = game.cities.insert(City {
        owner: defender,
        founder: defender,
        plot: neighboring_plot,
        territory: [neighboring_plot].into(),
        ..Default::default()
    });
    let tile = game.board.get_mut(neighboring_plot).unwrap();
    tile.city = Some(neighbor);
    tile.owner = Some(defender);
    game.players
        .get_mut(defender)
        .unwrap()
        .cities
        .push(neighbor);

    let reserve = game.units.insert(Unit {
        owner: defender,
        kind: "warrior".into(),
        hp: 100,
        ..Default::default()
    });
    let add_guard = |game: &mut Game| {
        let id = game.units.insert(Unit {
            owner: defender,
            kind: "spy".into(),
            plot: PlotId(5),
            hp: 100,
            ..Default::default()
        });
        game.players.get_mut(defender).unwrap().units.push(id);
        id
    };
    let veteran = add_guard(&mut game);
    game.units.remove(reserve).unwrap();
    let first = add_guard(&mut game);
    assert!(veteran < first);

    establish(&rules, &mut game, spy, target);
    act(
        &rules,
        &mut game,
        actor,
        Command::Start {
            spy,
            mission: Mission::SiphonFunds,
            district: Some(district),
        },
    );
    let MissionState::Active { due, .. } = game.systems.espionage.spies[&spy].status else {
        panic!("mission must be active");
    };
    espionage::on_player_turn(&rules, &mut game, defender);
    for (guard, city, guarded, level) in [
        (first, neighbor, None, 0),
        (veteran, target, Some(district), 2),
    ] {
        let agent = game.systems.espionage.spies.get_mut(&guard).unwrap();
        agent.status = MissionState::Ready {
            city,
            owner: defender,
        };
        agent.level = level;
        act(
            &rules,
            &mut game,
            defender,
            Command::Start {
                spy: guard,
                mission: Mission::Counterspy,
                district: guarded,
            },
        );
    }
    // The first guard is still queued when the attacker settles on the same turn.
    if let MissionState::Active { due: guard_due, .. } =
        &mut game.systems.espionage.spies.get_mut(&first).unwrap().status
    {
        *guard_due = due;
    }
    game.turn = due;
    let mut escapes = game.clone();
    game.rng.gameplay = mission_rng(100..101);
    espionage::on_player_turn(&rules, &mut game, actor);
    assert_eq!(
        game.systems.espionage.spies[&spy].status,
        MissionState::Captured { captor: defender },
    );
    assert_eq!(game.systems.espionage.spies[&first].level, 0);
    assert!(game.systems.espionage.spies[&first].promotion_pending);
    assert_eq!(
        game.systems.espionage.spies[&first].status,
        MissionState::Ready {
            city: neighbor,
            owner: defender
        },
    );
    assert_eq!(game.systems.espionage.spies[&veteran].level, 2);
    assert!(matches!(
        game.systems.espionage.spies[&veteran].status,
        MissionState::Active { .. }
    ));

    escapes.rng.gameplay = mission_rng(135..136);
    espionage::on_player_turn(&rules, &mut escapes, actor);
    assert_eq!(
        escapes.systems.espionage.spies[&spy].status,
        MissionState::EscapeChoice {
            city: target,
            captor: defender
        },
    );
    let wire = serde_json::to_value(&escapes.systems.espionage).unwrap();
    assert!(wire["pursuit"].get(spy.0.to_string()).is_none());
    escapes.rng.gameplay = escape_rng(5, 1..5, 35..81);
    act(
        &rules,
        &mut escapes,
        actor,
        Command::Escape {
            spy,
            route: EscapeRoute::Foot,
        },
    );
    assert_eq!(
        escapes.systems.espionage.spies[&spy].status,
        MissionState::Captured { captor: defender },
    );
    assert_eq!(escapes.systems.espionage.spies[&first].level, 0);
    assert!(matches!(
        escapes.systems.espionage.spies[&first].status,
        MissionState::Active { .. }
    ));
}
#[test]
fn spy_production_unlock_cost_queue_and_completion_recheck() {
    let (r, mut g, spy, home, away, _) = fixture();
    assert_eq!(r.units["spy"].cost, 22500);
    assert_eq!(r.units["spy"].gold_cost, 0);
    assert_eq!(r.units["spy"].faith_cost, 0);
    let item = Production::Unit("spy".into());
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
        .remove("diplomatic_service");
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
fn city_sources_and_mission_clocks_apply_to_the_correct_owner_and_scope() {
    let (mut r, mut g, spy, home, away, district) = fixture();
    let actor = PlayerId(0);
    let second = g.units.insert(g.units.get(spy).unwrap().clone());
    g.players.get_mut(actor).unwrap().units.push(second);
    g.systems.environment.speed_percent = 200;
    g.players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert("machiavellianism".into());
    configuration_fixture::neutral_government(&mut r, &mut g, actor, [0, 0, 1, 0]);
    for agent in [spy, second] {
        act(
            &r,
            &mut g,
            actor,
            Command::Travel {
                spy: agent,
                city: away,
            },
        );
        assert!(
            matches!(g.systems.espionage.spies[&agent].status, MissionState::Traveling { due, .. } if due == g.turn + 12)
        );
    }
    finish_travel(&r, &mut g, actor, spy);
    let start = Command::Start {
        spy,
        mission: Mission::GainSources,
        district: None,
    };
    act(&r, &mut g, actor, start);
    assert!(
        matches!(g.systems.espionage.spies[&spy].status, MissionState::Active { due, .. } if due == g.turn + 12)
    );
    assert!(
        espionage::validate(
            &r,
            &g,
            actor,
            &Command::Start {
                spy: second,
                mission: Mission::GainSources,
                district: None
            }
        )
        .is_err()
    );
    let before =
        espionage::success_probability(&r, &g, second, Mission::SiphonFunds, Some(district));
    assert_eq!(before, 50);
    g.turn += 12;
    espionage::on_player_turn(&r, &mut g, actor);
    assert_eq!(
        espionage::success_probability(&r, &g, second, Mission::SiphonFunds, Some(district)),
        74
    );
    act(&r, &mut g, actor, Command::Recall { spy });
    assert_eq!(
        active_simulator(&r, &g, actor)
            .player_view()
            .unwrap()
            .spy_sources_until(second),
        Some(g.turn + 48)
    );
    act(&r, &mut g, actor, Command::Travel { spy, city: home });
    finish_travel(&r, &mut g, actor, spy);
    act(
        &r,
        &mut g,
        actor,
        Command::Start {
            spy,
            mission: Mission::Counterspy,
            district: None,
        },
    );
    assert!(
        matches!(g.systems.espionage.spies[&spy].status, MissionState::Active { due, .. } if due == g.turn + 24)
    );
}

#[test]
fn governor_recovery_keeps_promotions_and_requires_external_reassignment() {
    let (r, mut g, spy, _, away, _) = fixture();
    let defender = PlayerId(1);
    g.players
        .get_mut(defender)
        .unwrap()
        .governors
        .push(Governor {
            kind: "amani".into(),
            city: Some(away),
            promotions: ["local_informants".into()].into(),
            established_turn: 0,
            ..Governor::default()
        });
    g.cities.get_mut(away).unwrap().governor = Some("amani".into());
    establish(&r, &mut g, spy, away);
    let actor = PlayerId(0);
    let before = espionage::success_probability(&r, &g, spy, Mission::NeutralizeGovernor, None);
    assert_eq!(before, 37);
    let mission = Command::Start {
        spy,
        mission: Mission::NeutralizeGovernor,
        district: None,
    };
    act(&r, &mut g, actor, mission);
    force_success(&mut g);
    g.turn += 8;
    espionage::on_player_turn(&r, &mut g, actor);
    let governor = &g.players.get(defender).unwrap().governors[0];
    assert!(governor.city.is_none());
    assert_eq!(governor.established_turn, g.turn + 7);
    assert!(governor.promotions.contains("local_informants"));
    assert_eq!(c6_sim::diplomacy::spy_defense_levels(&g, away), 0);
    let assign = c6_sim::diplomacy::Command::AssignGovernor {
        kind: c6_sim::diplomacy::GovernorKind::Amani,
        city: Some(away),
    };
    assert!(c6_sim::diplomacy::validate(&r, &g, defender, &assign).is_err());
    for _ in 0..7 {
        g.turn += 1;
        c6_sim::systems::on_player_turn(&r, &mut g, defender);
    }
    assert!(c6_sim::diplomacy::validate(&r, &g, defender, &assign).is_ok());
    assert!(c6_sim::diplomacy::established_governor(&g, away).is_none());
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
fn authored_pursuit_credit_and_chancery_science_settle_after_escape_choice() {
    let (mut r, mut g, spy, _, away, d) = fixture();
    r.id = "authored-counterspy".into();
    g.ruleset_id = r.id.clone();
    let attacker = PlayerId(0);
    let defender = PlayerId(1);
    g.districts.get_mut(d).unwrap().kind = DistrictKind::Campus;
    let chancery = g.districts.insert(District {
        city: away,
        kind: DistrictKind::DiplomaticQuarter,
        plot: PlotId(7),
        buildings: ["chancery".into()].into(),
        ..Default::default()
    });
    g.cities.get_mut(away).unwrap().districts.push(chancery);
    let guard = g.units.insert(Unit {
        owner: defender,
        kind: "spy".into(),
        plot: PlotId(5),
        hp: 100,
        movement: c6_sim::MovementPoints::ONE,
        ..Default::default()
    });
    g.players.get_mut(defender).unwrap().units.push(guard);
    establish(&r, &mut g, spy, away);
    act(
        &r,
        &mut g,
        defender,
        Command::Travel {
            spy: guard,
            city: away,
        },
    );
    finish_travel(&r, &mut g, defender, guard);
    act(
        &r,
        &mut g,
        defender,
        Command::Start {
            spy: guard,
            mission: Mission::Counterspy,
            district: Some(d),
        },
    );
    act(
        &r,
        &mut g,
        attacker,
        Command::Start {
            spy,
            mission: Mission::StealTechBoost,
            district: Some(d),
        },
    );
    g.rng.gameplay = mission_rng(150..151);
    g.turn += 8;
    espionage::on_player_turn(&r, &mut g, attacker);
    assert!(matches!(
        g.systems.espionage.spies[&spy].status,
        MissionState::EscapeChoice { .. }
    ));
    assert_eq!(g.systems.espionage.spies[&guard].level, 0);
    assert_eq!(g.players.get(defender).unwrap().research.overflow, 0);
    let sim = active_simulator(&r, &g, attacker);
    let view = sim.player_view().unwrap();
    assert_eq!(view.spy_status(guard), None);
    assert_eq!(
        view.spy_status(spy),
        Some(&MissionState::EscapeChoice {
            city: away,
            captor: defender
        }),
    );
    let saved = serde_json::to_value(&g).unwrap();
    // Counterspy-only pursuit values were scalar IDs in older saves.
    assert_eq!(
        saved["systems"]["espionage"]["pursuit"][spy.0.to_string()],
        serde_json::json!(guard.0)
    );
    let mut g: Game = serde_json::from_value(saved).unwrap();
    espionage::validate_state(&r, &g).unwrap();
    let seed = (0..1000)
        .find(|&seed| (80..95).contains(&c6_sim::rng::Rng::new(seed).below(100).unwrap()))
        .unwrap();
    g.rng.gameplay = c6_sim::rng::Rng::new(seed);
    act(
        &r,
        &mut g,
        attacker,
        Command::Escape {
            spy,
            route: EscapeRoute::Foot,
        },
    );
    assert_eq!(g.players.get(defender).unwrap().research.overflow, 5000);
    let s = &g.systems.espionage.spies[&guard];
    assert_eq!(s.level, 1);
    assert_eq!(s.promotion_offers.len(), 3);
    assert!(s.promotion_pending);
    assert!(matches!(
        g.systems.espionage.spies[&spy].status,
        MissionState::Captured { .. }
    ));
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
    p.government = "democracy".into();
    p.government_history = c6_sim::government::initial_history(&p.government);
    p.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&rules, &p.government);
    p.civics
        .extend(["cold_war", "nuclear_program", "cultural_hegemony"].map(String::from));
    let p = game.players.get_mut(defender).unwrap();
    p.government = "democracy".into();
    p.government_history = c6_sim::government::initial_history(&p.government);
    p.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&rules, &p.government);
    p.civics.insert("cold_war".into());
    p.technologies
        .extend(["pottery", "animal_husbandry"].map(String::from));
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
            "cryptography",
            "machiavellianism",
            "nuclear_espionage",
            "future_counter_science",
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
    sim.game.cities.get_mut(home).unwrap().production = Some(Production::Unit("spy".into()));
    assert_eq!(
        c6_sim::query::production_yield(&sim.rules, &sim.game, home, 100),
        150
    );
    let mut protected = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    protected.game.active_player = defender;
    configuration_fixture::select(&mut protected, defender, &["cryptography"]);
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
        ["pottery", "animal_husbandry"]
            .into_iter()
            .filter(|key| p.boosted_techs.contains(*key))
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
fn authored_legacy_spy_effects_stack_and_keep_the_started_counterspy_clock() {
    use c6_sim::ordinary_content::{
        spy_defensive_levels, spy_duration_percent, spy_offensive_levels,
    };

    let (mut rules, mut game, spy, home, _, _) = fixture();
    let actor = PlayerId(0);
    let legacy = "legacy_spy_card";
    rules.policies.insert(
        legacy.into(),
        c6_sim::rules::PolicyDef {
            slot: c6_sim::rules::PolicySlot::Diplomatic,
            effects: serde_json::from_str(
                r#"[{"SpyOffense":2},{"SpyDefense":3},{"SpyTimePercent":-5}]"#,
            )
            .unwrap(),
            ..Default::default()
        },
    );
    configuration_fixture::neutral_government(&mut rules, &mut game, actor, [0, 0, 3, 0]);
    let player = game.players.get_mut(actor).unwrap();
    player.civics.insert("cold_war".into());
    player
        .policies
        .extend([legacy, "cryptography", "machiavellianism"].map(String::from));
    assert_eq!(spy_offensive_levels(&rules, &game, actor), 3);
    assert_eq!(spy_defensive_levels(&rules, &game, actor), 5);
    assert_eq!(spy_duration_percent(&rules, &game, actor), -30);
    assert_eq!(spy_duration_percent(&rules, &game, PlayerId(1)), 0);

    establish(&rules, &mut game, spy, home);
    game.systems.environment.speed_percent = 181;
    let mission = Mission::Counterspy;
    // First truncate 16 * 70% to 11 turns, then apply the 181% game speed.
    let turns = 19;
    assert_eq!(
        active_simulator(&rules, &game, actor)
            .player_view()
            .unwrap()
            .spy_mission_turns(spy, mission),
        Some(turns)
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
    let player = game.players.get_mut(actor).unwrap();
    player.government_phase = c6_sim::government::GovernmentPhase::Anarchy {
        remaining_owner_settlements: 1,
    };
    assert_eq!(spy_offensive_levels(&rules, &game, actor), 0);
    assert_eq!(spy_defensive_levels(&rules, &game, actor), 0);
    assert_eq!(spy_duration_percent(&rules, &game, actor), 0);
    let sim = active_simulator(&rules, &game, actor);
    let view = sim.player_view().unwrap();
    assert_eq!(view.spy_mission_turns(spy, mission), None);
    assert!(
        matches!(view.spy_status(spy), Some(MissionState::Active { due, .. }) if *due == game.turn + turns)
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
            ["consulate".into()].into(),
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
        .insert("pottery".into());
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
                .contains("pottery"),
            !protected
        );
    }
}

#[test]
fn spy_operation_rules_validate_the_operation_for_each_recipient() {
    use c6_sim::modifier::{Operation, SpyOperationModifier, SpyOperationRecipient, Value};
    use c6_sim::ordinary_content::PolicyEffect;

    let mut rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    c6_sim::validation::validate_game(&rules, &game).unwrap();
    for (recipient, operation) in [
        (
            SpyOperationRecipient::MissionDuration,
            Operation::Add(Value::SpyRank(1)),
        ),
        (
            SpyOperationRecipient::OffensiveCheck,
            Operation::AddPercent(Value::SpyRank(1)),
        ),
        (
            SpyOperationRecipient::ForeignOperationInCity,
            Operation::Add(Value::CombatStrength(1)),
        ),
    ] {
        rules.policies.get_mut("cryptography").unwrap().effects =
            vec![PolicyEffect::SpyOperationModifier(SpyOperationModifier {
                recipient,
                operation,
            })];
        assert_eq!(
            c6_sim::validation::validate_game(&rules, &game).unwrap_err(),
            "invalid policy effect: cryptography"
        );
    }
}
