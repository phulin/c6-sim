use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    culture, diplomacy,
    espionage::{self, Command, Mission, MissionState, Promotion},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    trade,
};
fn fixture() -> (Ruleset, Game, UnitId, CityId, CityId, DistrictId) {
    let mut r = stock_ruleset();
    espionage::install_rules(&mut r);
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: true,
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
        let p = g.players.get_mut(owner).unwrap();
        p.cities.push(city);
        p.capital = Some(city);
        g.board.get_mut(plot).unwrap().city = Some(city);
    }
    g.players.get_mut(b).unwrap().met.insert(a);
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
    g.board.get_mut(PlotId(6)).unwrap().district = Some(district);
    (r, g, spy, home, away, district)
}

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
fn dominate(rules: &Ruleset, g: &mut Game, a: PlayerId, b: PlayerId) {
    let n = culture::tourist_threshold(g);
    if culture::domestic_tourists(g, b) == 0 {
        culture::record_culture(g, b, 10_000);
    }
    culture::accrue_tourism(g, a, b, n);
    culture::on_player_turn(rules, g, a);
}

#[test]
fn dominance_is_directed_and_keeps_the_last_result_at_equality() {
    let (rules, mut g, _, _, _, _) = fixture();
    let third = g.players.insert(Player {
        alive: true,
        kind: PlayerKind::Major,
        met: [A].into(),
        ..Default::default()
    });
    g.players.get_mut(A).unwrap().met.insert(third);
    let n = culture::tourist_threshold(&g);
    culture::record_culture(&mut g, B, 10000);
    culture::record_culture(&mut g, third, 50000);
    culture::accrue_tourism(&mut g, A, third, n);
    culture::on_player_turn(&rules, &mut g, A);
    assert!(!culture::culturally_dominates(&g, A, B)); // first equality
    culture::accrue_tourism(&mut g, A, third, n);
    assert!(!culture::culturally_dominates(&g, A, B));
    culture::on_player_turn(&rules, &mut g, B);
    assert!(!culture::culturally_dominates(&g, A, B));
    culture::on_player_turn(&rules, &mut g, A);
    assert!(culture::culturally_dominates(&g, A, B)); // third party supplies the visitors
    assert!(!culture::culturally_dominates(&g, B, A));
    assert!(!culture::culturally_dominates(&g, A, A));
    culture::record_culture(&mut g, B, 10000);
    let save = serde_json::to_string(&g).unwrap();
    let mut g: Game = serde_json::from_str(&save).unwrap();
    assert!(culture::DominanceFacts::new(&g).dominates(A, B)); // second equality

    g.players.get_mut(A).unwrap().met.remove(&B);
    assert!(culture::culturally_dominates(&g, A, B));
    culture::on_player_turn(&rules, &mut g, A);
    assert!(g.systems.culture.cultural_dominance.is_empty());
    g.players.get_mut(A).unwrap().met.insert(B);
    culture::on_player_turn(&rules, &mut g, A);
    assert!(!culture::culturally_dominates(&g, A, B));

    culture::accrue_tourism(&mut g, A, third, n);
    assert!(!culture::culturally_dominates(&g, A, B));
    culture::on_player_turn(&rules, &mut g, B);
    assert!(!culture::culturally_dominates(&g, A, B));
    culture::on_player_turn(&rules, &mut g, A);
    assert!(culture::culturally_dominates(&g, A, B));
    culture::record_culture(&mut g, B, 10000);
    g.players.get_mut(A).unwrap().team = Some(4);
    g.players.get_mut(B).unwrap().team = Some(4);
    assert!(culture::culturally_dominates(&g, A, B));
    culture::on_player_turn(&rules, &mut g, A);
    assert!(!culture::culturally_dominates(&g, A, B));
    assert!(!g.systems.culture.cultural_dominance[&A].contains(&B));
    g.players.get_mut(B).unwrap().team = None;
    culture::on_player_turn(&rules, &mut g, A);
    assert!(!culture::culturally_dominates(&g, A, B));

    culture::accrue_tourism(&mut g, A, third, n);
    culture::on_player_turn(&rules, &mut g, A);
    assert!(culture::culturally_dominates(&g, A, B));
    g.players.get_mut(third).unwrap().alive = false;
    culture::on_player_turn(&rules, &mut g, A);
    assert!(!culture::culturally_dominates(&g, A, B));
}

#[test]
fn spy_start_estimates_speed_linguist_policy_and_frozen_clocks() {
    for speed in [50, 75, 100, 150] {
        for linguist in [false, true] {
            for policy in [false, true] {
                let (mut r, mut g, spy, _, city, _) = fixture();
                espionage::apply(&r, &mut g, A, Command::Travel { spy, city });
                let MissionState::Traveling { due, .. } = g.systems.espionage.spies[&spy].status
                else {
                    panic!("spy should have a deployment due turn");
                };
                g.turn = due;
                espionage::on_player_turn(&r, &mut g, A);
                assert!(matches!(
                    g.systems.espionage.spies[&spy].status,
                    MissionState::Ready { .. }
                ));
                g.systems.environment.speed_percent = speed;
                if linguist {
                    g.systems
                        .espionage
                        .spies
                        .get_mut(&spy)
                        .unwrap()
                        .promotions
                        .insert(Promotion::Linguist);
                }
                if policy {
                    g.players
                        .get_mut(A)
                        .unwrap()
                        .policies
                        .insert("machiavellianism".into());
                    configuration_fixture::neutral_government(&mut r, &mut g, A, [0, 0, 1, 0]);
                }
                dominate(&r, &mut g, A, B);
                let rng = g.rng.clone();
                let staged = c6_sim::Simulator {
                    rules: r.clone().into(),
                    game: g.clone(),
                };
                let view = staged.player_view().unwrap();
                assert_eq!(view.player(), A);
                let turns = view.spy_mission_turns(spy, Mission::GainSources).unwrap();
                let percent = 50 - 25 * u32::from(linguist) - 25 * u32::from(policy);
                assert_eq!(turns, (8 * percent / 100) * speed / 100);
                assert_eq!(g.rng, rng);
                let command = Command::Start {
                    spy,
                    mission: Mission::GainSources,
                    district: None,
                };
                espionage::validate(&r, &g, A, &command).unwrap();
                espionage::apply(&r, &mut g, A, command);
                let due = g.turn + turns;
                assert!(
                    matches!(g.systems.espionage.spies[&spy].status,MissionState::Active{due: d,..} if d==due)
                );
                g.systems.culture.tourism_by_target.clear();
                culture::accrue_tourism(&mut g, A, B, 0);
                culture::on_player_turn(&r, &mut g, A);
                assert!(!culture::culturally_dominates(&g, A, B));
                let encoded = serde_json::to_string(&g).unwrap();
                let loaded = c6_sim::Simulator {
                    rules: staged.rules,
                    game: serde_json::from_str(&encoded).unwrap(),
                };
                let view = loaded.player_view().unwrap();
                assert_eq!(view.player(), A);
                assert_eq!(view.spy_mission_turns(spy, Mission::GainSources), None);
                assert!(matches!(
                    view.spy_status(spy),
                    Some(MissionState::Active { due: active_due, .. }) if *active_due == due
                ));
                espionage::on_player_turn(&r, &mut g, A);
                let status = &g.systems.espionage.spies[&spy].status;
                if turns == 0 {
                    assert_eq!(status, &MissionState::Ready { city, owner: B });
                } else {
                    assert!(matches!(status, MissionState::Active { due: d, .. } if *d == due));
                }
                assert_eq!(g.rng, rng);
            }
        }
    }
}
#[test]
fn source_pressure_stacks_after_age_capital_project_and_respects_alliance() {
    let (r, mut g, _, home, away, _) = fixture();
    g.cities.get_mut(home).unwrap().population = 3;
    g.board.get_mut(PlotId(5)).unwrap().city = None;
    g.board.get_mut(PlotId(4)).unwrap().city = Some(away);
    g.cities.get_mut(away).unwrap().plot = PlotId(4);
    for (age, factor, project) in [
        (c6_sim::environment::Age::Dark, 128, "bread_and_circuses"),
        (c6_sim::environment::Age::Normal, 256, "bread_and_circuses"),
        (c6_sim::environment::Age::Golden, 384, "bread_and_circuses"),
        (
            c6_sim::environment::Age::Heroic,
            384,
            "bread_and_circuses_coastal",
        ),
    ] {
        g.systems.environment.eras.entry(A).or_default().age = age;
        g.cities.get_mut(home).unwrap().production = Some(Production::Project(project.into()));
        g.systems.culture.tourism_by_target.clear();
        culture::accrue_tourism(&mut g, A, B, 0);
        culture::on_player_turn(&r, &mut g, A);
        let base = diplomacy::citizen_pressure(&r, &g, away);
        let home_base = diplomacy::citizen_pressure(&r, &g, home);
        let unattenuated = 3 * (factor + 512);
        assert_eq!(base[&A], unattenuated * 153 / 256);
        dominate(&r, &mut g, A, B);
        let rng = g.rng.clone();
        let after = diplomacy::citizen_pressure(&r, &g, away);
        assert_eq!(after[&A], unattenuated * 125 / 100 * 153 / 256);
        if factor == 384 {
            assert_eq!((base[&A], after[&A]), (1606, 2008));
        }
        assert_eq!(after[&B], base[&B]);
        assert_eq!(diplomacy::citizen_pressure(&r, &g, home), home_base);
        g.cities.get_mut(away).unwrap().set_loyalty(50);
        let delta = diplomacy::loyalty_breakdown(&r, &g, away).total_units();
        diplomacy::settle_city_loyalty(&r, &mut g, away);
        assert_eq!(
            g.cities.get(away).unwrap().loyalty_units(),
            (50 * City::LOYALTY_SCALE + delta).clamp(0, City::MAX_LOYALTY_UNITS)
        );
        assert_eq!(g.rng.policy, rng.policy);
    }
    g.systems.diplomacy.alliances.insert(
        Diplomacy::key(A, B),
        diplomacy::Alliance {
            a: A,
            b: B,
            kind: diplomacy::AllianceKind::Cultural,
            experience: 0,
            until: g.turn + 100,
            boost_elapsed: 0,
        },
    );
    assert!(!diplomacy::citizen_pressure(&r, &g, away).contains_key(&A));
}
#[test]
fn route_outgoing_bonus_reaches_city_income_without_destination_reward() {
    let (r, mut g, _, home, away, _) = fixture();
    g.cities.get_mut(home).unwrap().population = 1;
    let trader = g.units.insert(Unit {
        owner: A,
        kind: "trader".into(),
        movement: c6_sim::MovementPoints::from_whole(2),
        plot: PlotId(0),
        hp: 100,
        ..Default::default()
    });
    g.players.get_mut(A).unwrap().units.push(trader);
    let route = trade::TradeRoute {
        owner: A,
        origin: home,
        destination: away,
        trader,
        path: vec![PlotId(0), PlotId(5)],
        path_domains: vec![],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    };
    let raw = trade::route_yields(&r, &g, &route);
    g.trade_routes.insert(route.clone());
    let city_base = c6_sim::query::city_yields(&r, &g, home);
    let incoming = trade::incoming_yields(&r, &g, away);
    dominate(&r, &mut g, A, B);
    assert_eq!(trade::route_yields(&r, &g, &route).gold, raw.gold + 400);
    assert_eq!(
        c6_sim::query::city_yields(&r, &g, home).gold,
        city_base.gold + 400
    );
    assert_eq!(trade::incoming_yields(&r, &g, away), incoming);
    g.systems.culture.tourism_by_target.clear();
    culture::accrue_tourism(&mut g, A, B, 0);
    culture::on_player_turn(&r, &mut g, A);
    dominate(&r, &mut g, B, A);
    assert_eq!(trade::route_yields(&r, &g, &route), raw);
}

#[test]
fn end_turn_pays_route_preview_and_applies_dominance_loyalty() {
    use c6_sim::engine::{Command as EngineCommand, Simulator};
    use std::sync::Arc;
    let (mut r, mut g, _, home, away, _) = fixture();
    // This fixture adds its third major after stock victory registration.
    g.world.victory_conditions = VictoryConditions::from_enabled(
        VictoryKind::ALL
            .into_iter()
            .filter(|&kind| kind != VictoryKind::Culture),
    );
    for (_, p) in g.players.iter_mut() {
        if p.kind != PlayerKind::Major {
            p.alive = false;
        }
    }
    // The source of the visitors still has enough Domestic Tourists to prevent a Culture Victory.
    let third = g.players.insert(Player {
        alive: true,
        kind: PlayerKind::Major,
        government: "chiefdom".into(),
        government_history: c6_sim::government::initial_history("chiefdom"),
        met: [A].into(),
        ..Default::default()
    });
    g.players.get_mut(A).unwrap().met.insert(third);
    g.systems.culture.lifetime_culture.insert(B, 10000.into());
    g.systems
        .culture
        .lifetime_culture
        .insert(third, 100000000.into());
    for (_, p) in g.players.iter_mut() {
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
        p.gold.set_cents(100000);
    }
    for (_, c) in g.cities.iter_mut() {
        c.loyalty = 50;
    }
    for city in [home, away] {
        c6_sim::production::select(&r, &mut g, city, Production::Unit("warrior".into())).unwrap();
    }
    g.players
        .get_mut(A)
        .unwrap()
        .civics
        .insert("foreign_trade".into());
    g.players.get_mut(A).unwrap().visible = g.board.ids().collect();
    g.players.get_mut(A).unwrap().discovered = g.board.ids().collect();
    let trader = g.units.insert(Unit {
        owner: A,
        kind: "trader".into(),
        movement: c6_sim::MovementPoints::from_whole(2),
        plot: PlotId(0),
        hp: 100,
        ..Default::default()
    });
    g.players.get_mut(A).unwrap().units.push(trader);
    let base = trade::preview(&r, &g, A, trader, away).unwrap();
    let tourist_threshold = culture::tourist_threshold(&g);
    culture::accrue_tourism(&mut g, A, third, 2 * tourist_threshold);
    culture::on_player_turn(&r, &mut g, A);
    let preview = trade::preview(&r, &g, A, trader, away).unwrap();
    assert_eq!(preview.yields.gold, base.yields.gold + 400);
    trade::apply(
        &r,
        &mut g,
        A,
        trade::Command::Establish {
            trader,
            destination: away,
        },
    );
    let route = g.trade_routes.iter().next().unwrap().1;
    assert_eq!(preview.yields, trade::route_yields(&r, &g, route));
    configuration_fixture::repair_state(&mut r, &mut g, A);
    let mut control = g.clone();
    control.systems.culture.tourism_by_target.clear();
    culture::accrue_tourism(&mut control, A, third, 0);
    culture::on_player_turn(&r, &mut control, A);
    let expected_income = c6_sim::query::city_yields(&r, &g, home).gold
        - c6_sim::query::city_yields(&r, &control, home).gold;
    assert!(expected_income > 0);
    let mut sim = Simulator {
        rules: Arc::new(r.clone()),
        game: g,
    };
    let mut ordinary = Simulator {
        rules: Arc::new(r),
        game: control,
    };
    for actor in [A, B, third] {
        sim.execute(actor, EngineCommand::EndTurn).unwrap();
        ordinary.execute(actor, EngineCommand::EndTurn).unwrap();
    }
    assert_eq!(
        sim.game.players.get(A).unwrap().gold.cents(),
        ordinary.game.players.get(A).unwrap().gold.cents() + expected_income
    );
    assert!(
        sim.game.cities.get(away).unwrap().loyalty
            < ordinary.game.cities.get(away).unwrap().loyalty
    );
    assert_eq!(
        sim.game.players.get(B).unwrap().gold.cents(),
        ordinary.game.players.get(B).unwrap().gold.cents()
    );
    assert_eq!(sim.game.rng, ordinary.game.rng);
    assert_eq!(
        sim.game.cities.get(home).unwrap().loyalty,
        ordinary.game.cities.get(home).unwrap().loyalty
    );
}

#[test]
fn stock_negative_domestic_balance_and_flags_keep_their_own_settlement_history() {
    use c6_sim::Simulator;
    let rules = std::sync::Arc::new(stock_ruleset());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 4,
            city_states: 0,
            barbarians: false,
            victory_conditions: VictoryConditions::from_enabled([]),
            ..Default::default()
        },
    )
    .unwrap();
    let [c, observer] = [PlayerId(2), PlayerId(3)];
    for player in [A, c, observer] {
        game.players.get_mut(player).unwrap().met.insert(B);
        game.players.get_mut(B).unwrap().met.insert(player);
    }
    let threshold = culture::tourist_threshold(&game);
    culture::record_culture(&mut game, B, 50_000);
    culture::accrue_tourism(&mut game, A, B, 4 * threshold);
    culture::accrue_tourism(&mut game, c, B, 3 * threshold);
    assert_eq!(game.systems.culture.remaining_domestic_tourists[&B], -1);
    assert_eq!(culture::domestic_tourists(&game, B), 0);
    assert_eq!(culture::visiting_tourists(&game, observer), 0);
    assert!(!culture::culturally_dominates(&game, observer, B));
    culture::on_player_turn(&rules, &mut game, observer);
    assert!(culture::culturally_dominates(&game, observer, B));

    let sim = Simulator::new(rules.clone(), game).unwrap();
    let save = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(rules.clone(), &save).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), save);
    assert_eq!(
        restored.game.systems.culture.remaining_domestic_tourists[&B],
        -1
    );
    let mut legacy: serde_json::Value = serde_json::from_str(&save).unwrap();
    legacy["game"]["systems"]["culture"]
        .as_object_mut()
        .unwrap()
        .remove("remaining_domestic_tourists");
    let legacy = Simulator::from_snapshot_json(rules.clone(), &legacy.to_string()).unwrap();
    assert_eq!(
        legacy.game.systems.culture.remaining_domestic_tourists[&B],
        -1
    );

    culture::record_culture(&mut restored.game, B, 1);
    let stale = restored.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(rules.clone(), &stale).unwrap();
    let game = &mut restored.game;
    assert_eq!(culture::domestic_tourists(game, B), 1);
    assert_eq!(culture::visiting_tourists(game, A), 4);
    assert!(culture::culturally_dominates(game, observer, B));
    game.players.get_mut(B).unwrap().alive = false;
    culture::on_player_turn(&rules, game, observer);
    assert!(culture::culturally_dominates(game, observer, B));
    game.players.get_mut(B).unwrap().alive = true;
    assert!(culture::culturally_dominates(game, observer, B));
    culture::on_player_turn(&rules, game, observer);
    assert!(!culture::culturally_dominates(game, observer, B));
}

#[test]
fn stock_visitors_from_teammates_count_toward_dominance_over_other_rivals() {
    let (rules, mut game, _, home, _, _) = fixture();
    game.world.wonders.insert(WonderKind::Pyramids, home);
    let rival = game.players.insert(Player {
        alive: true,
        kind: PlayerKind::Major,
        met: [A].into(),
        ..Player::default()
    });
    game.players.get_mut(A).unwrap().met.insert(rival);
    for player in [A, B] {
        game.players.get_mut(player).unwrap().team = Some(1);
    }
    culture::record_culture(&mut game, B, 30_000);
    culture::record_culture(&mut game, rival, 10_000);
    let threshold = culture::tourist_threshold(&game);
    assert!(culture::tourism_to_with_rules(&rules, &game, A, B) > 0);
    culture::accrue_tourism(&mut game, A, B, 2 * threshold - 1);
    assert_eq!(culture::visiting_tourists(&game, A), 1);
    assert_eq!(culture::domestic_tourists(&game, B), 2);
    assert!(!culture::culturally_dominates(&game, A, rival));
    culture::on_player_turn(&rules, &mut game, A);
    assert_eq!(culture::visiting_tourists(&game, A), 2);
    assert_eq!(culture::domestic_tourists(&game, B), 1);
    assert!(culture::culturally_dominates(&game, A, rival));
    assert!(!culture::culturally_dominates(&game, A, B));
}

#[test]
fn cultural_dominance_changes_only_when_comparisons_settle() {
    let (_, mut game, ..) = fixture();
    culture::record_culture(&mut game, B, 10_000);
    let threshold = culture::tourist_threshold(&game);
    culture::accrue_tourism(&mut game, A, B, threshold);
    assert!(!culture::culturally_dominates(&game, A, B));
    culture::settle_dominance(&mut game);
    assert!(culture::culturally_dominates(&game, A, B));
    culture::record_culture(&mut game, B, 20_000);
    assert!(culture::culturally_dominates(&game, A, B));
    culture::settle_dominance(&mut game);
    assert!(!culture::culturally_dominates(&game, A, B));
}
