//! Independent public-reference approximation, without native-parity claims.
use c6_sim::city_economy::FoodBank;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use crate::owner_activation::next_activation;
use c6_sim::{
    civilization,
    diplomacy::{self, Terms},
    engine::{Command, Simulator},
    government::GovernmentPhase,
    ids::*,
    model::*,
    modifier::{CityStateCount, NationalYieldModifier, Operation, RecipientKind, Value},
    ordinary_content::{self as ordinary, PolicyEffect},
    query, research,
    rules::*,
    setup::{self, DifficultySettings, GameConfig, GameDifficulty},
    trade,
    validation::validate_game,
    yields::Yields,
};
use std::sync::Arc;
const A: PlayerId = PlayerId(0);
const CARDS: &[&str] = &[
    "raj",
    "merchant_confederation",
    "collective_activism",
    "international_space_agency",
];

fn fork(s: &Simulator) -> Simulator {
    Simulator {
        rules: s.rules.clone(),
        game: s.game.clone(),
    }
}

fn fixture(found: bool, kupe: bool) -> Simulator {
    let mut rules = Ruleset::stock();
    rules.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
    rules.projects.insert(
        "fixture_project".into(),
        ProjectDef {
            cost: 1_000_000,
            ..Default::default()
        },
    );
    let game = setup::new_game_with_roster(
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
        &[
            civilization::CivilizationSelection {
                civilization: if kupe { "maori" } else { "rome" }.into(),
                leader: if kupe { "kupe" } else { "trajan" }.into(),
            },
            civilization::CivilizationSelection {
                civilization: "rome".into(),
                leader: "trajan".into(),
            },
        ],
    )
    .unwrap();
    let mut s = Simulator::new(Arc::new(rules), game).unwrap();
    if found {
        let cmd = s
            .player_view()
            .unwrap()
            .founding_options()
            .next()
            .map(|option| Command::FoundCity {
                settler: option.settler,
                name: option.suggested_name,
            })
            .unwrap();
        s.execute(A, cmd).unwrap();
        let city = s.game.players.get(A).unwrap().cities[0];
        s.execute(
            A,
            Command::SetProduction {
                city,
                production: Production::Project("fixture_project".into()),
            },
        )
        .unwrap();
    }
    s.execute(
        A,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    s.execute(
        A,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
    s.game.systems.environment.hazards.clear();
    s.game.systems.geography = Default::default();
    s.game.turn = 2;
    // Isolate recurring income from unrelated one-time inspiration callbacks.
    s.game.players.get_mut(A).unwrap().boosted_civics.extend(
        s.rules
            .civics
            .keys()
            .filter(|key| key.as_str() != research::ResearchKind::Civic.repeatable_key())
            .cloned(),
    );
    s.game.systems.culture.lifetime_culture.clear();
    s
}
fn select(s: &mut Simulator, cards: &[&str]) {
    let mut rules = (*s.rules).clone();
    configuration_fixture::neutral_government(&mut rules, &mut s.game, A, [0, 0, 0, 4]);
    for key in CARDS {
        let def = &rules.policies[*key];
        if let Some(civic) = &def.requirements.civic {
            s.game
                .players
                .get_mut(A)
                .unwrap()
                .civics
                .insert(civic.clone());
        }
    }
    s.rules = Arc::new(rules);
    s.game.players.get_mut(A).unwrap().free_configuration = true;
    configuration_fixture::select(s, A, cards);
}
fn cs(s: &mut Simulator, envoys: u32) -> PlayerId {
    let id = s.game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        government: "chiefdom".into(),
        government_history: c6_sim::government::initial_history("chiefdom"),
        ..Default::default()
    });
    diplomacy::ensure_city_states(&mut s.game);
    s.game.players.get_mut(A).unwrap().envoys.insert(id, envoys);
    c6_sim::district_pricing::refresh(&s.rules, &mut s.game, id);
    id
}
fn income(s: &Simulator) -> Yields {
    ordinary::policy_recurring_yields(&s.rules, &s.game, A)
}
fn city(s: &Simulator) -> CityId {
    s.game.players.get(A).unwrap().cities[0]
}
fn investment(s: &Simulator, civic: bool) -> i32 {
    let p = s.game.players.get(A).unwrap();
    if civic {
        p.civic_research.invested("code_of_laws") + p.civic_research.overflow.hundredths()
    } else {
        p.research.invested("pottery") + p.research.overflow.hundredths()
    }
}
#[test]
fn stock_cards_credit_fixed_national_income_and_pre_growth_city_yields_once() {
    let mut s = fixture(true, false);
    cs(&mut s, 3);
    select(&mut s, CARDS);
    let c = city(&s);
    Arc::make_mut(&mut s.rules)
        .districts
        .get_mut("city_center")
        .unwrap()
        .base_yields += Yields {
        food: 2000,
        science: 1,
        culture: 7,
        ..Yields::ZERO
    };
    let population = s.game.cities.get(c).unwrap().population;
    s.game.cities.get_mut(c).unwrap().food = FoodBank::from_hundredths(
        c6_sim::city_economy::growth_threshold_for_game(&s.game, population),
    );
    let local = query::city_yields(&s.rules, &s.game, c);
    let mut without = fork(&s);
    select(&mut without, &[]);
    assert_eq!(local, query::city_yields(&without.rules, &without.game, c));
    assert_eq!(
        income(&s),
        Yields {
            gold: 500,
            science: 200,
            culture: 200,
            faith: 200,
            ..Yields::ZERO
        }
    );
    let science_base_q8 = 640 + 2 + 512;
    let culture_base_q8 = 844 + 17 + 512;
    let science_q8 = science_base_q8 + science_base_q8 * 5 / 100;
    let culture_q8 = culture_base_q8 + culture_base_q8 * 5 / 100;
    let cents = |raw| (raw * 100 / 256) as i32;
    assert_eq!(
        query::player_recurring_science(&s.rules, &s.game, A),
        cents(science_q8)
    );
    assert_eq!(
        query::player_recurring_culture(&s.rules, &s.game, A),
        cents(culture_q8)
    );
    let before = s.game.players.get(A).unwrap().clone();
    next_activation(&mut s, A);
    assert_eq!(s.game.cities.get(c).unwrap().population, population + 1);
    let after_growth = query::city_yields(&s.rules, &s.game, c);
    assert!(after_growth.science > local.science);
    assert!(after_growth.culture > local.culture);
    let player = s.game.players.get(A).unwrap();
    assert_eq!(
        player.research.invested_work("pottery").raw_q8(),
        science_q8
    );
    assert_eq!(
        player.civic_research.invested_work("code_of_laws").raw_q8(),
        culture_q8
    );
    assert_eq!(
        s.game.systems.culture.lifetime_culture[&A].hundredths(),
        i64::from(cents(culture_q8))
    );
    assert_eq!(
        s.game.players.get(A).unwrap().gold.cents() - before.gold.cents(),
        local.gold + 500
    );
    assert_eq!(
        s.game.players.get(A).unwrap().faith.hundredths() - before.faith.hundredths(),
        local.faith + 200
    );
    next_activation(&mut without, A);
    assert_eq!(
        s.game.systems.city_economy.cities[&c].border_culture,
        without.game.systems.city_economy.cities[&c].border_culture
    );
}

#[test]
fn raj_trade_route_gold_does_not_require_suzerainty() {
    let mut s = fixture(true, false);
    let target = cs(&mut s, 1);
    let origin = city(&s);
    let plot = s
        .game
        .board
        .ids()
        .find(|&plot| {
            s.game.board.get(plot).is_some_and(|tile| {
                tile.owner.is_none()
                    && tile.city.is_none()
                    && !query::is_water(tile)
                    && tile.terrain != Terrain::Mountain
            })
        })
        .unwrap();
    let destination = s.game.cities.insert(City {
        owner: target,
        founder: target,
        plot,
        territory: [plot].into(),
        ..City::default()
    });
    let center = s.game.districts.insert(District {
        city: destination,
        kind: "city_center".into(),
        plot,
        ..District::default()
    });
    s.game
        .cities
        .get_mut(destination)
        .unwrap()
        .districts
        .push(center);
    let tile = s.game.board.get_mut(plot).unwrap();
    tile.city = Some(destination);
    tile.owner = Some(target);
    tile.district = Some(center);
    s.game
        .players
        .get_mut(target)
        .unwrap()
        .cities
        .push(destination);
    c6_sim::fortifications::initialize_district(&s.rules, &mut s.game, center);
    assert_eq!(diplomacy::suzerain(&s.game, target), None);
    let trader = s.game.units.insert(Unit {
        owner: A,
        kind: "trader".into(),
        hp: 100,
        ..Unit::default()
    });
    let route = trade::TradeRoute {
        owner: A,
        origin,
        destination,
        trader,
        path: vec![],
        path_domains: vec![],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    };
    let base = trade::route_yields(&s.rules, &s.game, &route);
    assert!(base.gold > 0);
    select(&mut s, &["raj"]);
    assert_eq!(income(&s), Yields::ZERO);
    assert_eq!(
        trade::route_yields(&s.rules, &s.game, &route),
        Yields {
            gold: base.gold + 200,
            ..base
        }
    );
}
#[test]
fn fixed_income_ignores_capital_local_conditions_city_count_and_capital_move() {
    let mut s = fixture(true, false);
    cs(&mut s, 3);
    select(&mut s, CARDS);
    let expected = income(&s);
    let c = city(&s);
    s.game.cities.get_mut(c).unwrap().loyalty = 50;
    Arc::make_mut(&mut s.rules)
        .policies
        .get_mut("raj")
        .unwrap()
        .effects
        .push(PolicyEffect::CityYieldPercent(
            ordinary::CityCondition::All,
            Yields {
                gold: 300,
                culture: 300,
                ..Yields::ZERO
            },
        ));
    assert_eq!(income(&s), expected);
    let mut extra = s.game.cities.get(c).unwrap().clone();
    extra.plot = PlotId(0);
    extra.districts.clear();
    let second = s.game.cities.insert(extra);
    s.game.players.get_mut(A).unwrap().cities.push(second);
    s.game.players.get_mut(A).unwrap().capital = Some(second);
    assert_eq!(income(&s), expected);
    s.game.players.get_mut(A).unwrap().capital = None;
    assert_eq!(income(&s), expected);
    let mut without = fork(&s);
    select(&mut without, &[]);
    for c in [c, second] {
        // Remove the deliberately installed local modifier before checking allocation.
        Arc::make_mut(&mut s.rules)
            .policies
            .get_mut("raj")
            .unwrap()
            .effects
            .retain(|e| !matches!(e, PolicyEffect::CityYieldPercent(..)));
        assert_eq!(
            query::city_yields(&s.rules, &s.game, c),
            query::city_yields(&without.rules, &without.game, c)
        );
    }
}
#[test]
fn counts_use_live_typed_targets_real_assignments_ties_and_wartime_envoys() {
    let mut s = fixture(false, false);
    select(&mut s, CARDS);
    let target = cs(&mut s, 2);
    s.game.players.get_mut(A).unwrap().unassigned_envoys = u32::MAX;
    s.game
        .players
        .get_mut(A)
        .unwrap()
        .envoys
        .insert(PlayerId(1), 999);
    let dead = cs(&mut s, 999);
    s.game.players.get_mut(dead).unwrap().alive = false;
    assert_eq!(income(&s).gold, 200);
    for n in 0..=3 {
        s.game.players.get_mut(A).unwrap().envoys.insert(target, n);
        assert_eq!(income(&s).science, if n == 3 { 200 } else { 0 });
    }
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .envoys
        .insert(target, 3);
    assert_eq!(income(&s).science, 0);
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .envoys
        .insert(target, 4);
    assert_eq!(income(&s).science, 0);
    s.game.diplomacy.relation_mut(A, target).at_war = true;
    assert_eq!(income(&s).gold, 300);
    s.game.players.get_mut(A).unwrap().envoys.insert(target, 1);
    let city = s.game.cities.insert(City {
        owner: target,
        ..Default::default()
    });
    s.game.players.get_mut(A).unwrap().governors.push(Governor {
        kind: "amani".into(),
        city: Some(city),
        established_turn: 0,
        ..Default::default()
    });
    s.game.players.get_mut(PlayerId(1)).unwrap().envoys.clear();
    assert_eq!(income(&s).science, 200);
    assert_eq!(income(&s).gold, 300); // 1 real envoy + Raj; no virtual-envoy Gold.
}
#[test]
fn living_cityless_kupe_and_world_church_flow_once_through_national_culture() {
    let mut s = fixture(false, true);
    cs(&mut s, 3);
    select(&mut s, CARDS);
    let religion = s.game.world.religions.insert(Religion {
        founder: A,
        name: "Fixture".into(),
        beliefs: ["world_church".into()].into(),
        holy_city: None,
    });
    s.game.players.get_mut(A).unwrap().religion = Some(religion);
    let foreign_city = s.game.cities.insert(City {
        owner: PlayerId(1),
        population: 8,
        ..Default::default()
    });
    c6_sim::religion::add_pressure(&mut s.game, foreign_city, religion, 10_000);
    s.game.world.difficulty = Some(DifficultySettings {
        level: GameDifficulty::Prince,
        human_player: PlayerId(1),
    });
    // Kupe, World Church and Raj add 6 Culture. Kupe and Raj add 4 Science.
    // A policy adds 5% to each national rate. Difficulty applies at the city.
    assert_eq!(query::player_recurring_culture(&s.rules, &s.game, A), 629);
    assert_eq!(query::player_recurring_science(&s.rules, &s.game, A), 419);
    let mut anarchy = fork(&s);
    let player = anarchy.game.players.get_mut(A).unwrap();
    *player
        .government_history
        .get_mut(&player.government)
        .unwrap() = 2;
    player.policies.clear();
    player.government_phase = GovernmentPhase::StockAnarchy {
        end_turn: anarchy.game.turn + 3,
    };
    player.last_government_adoption_turn = Some(anarchy.game.turn);
    assert_eq!(
        query::player_recurring_science(&anarchy.rules, &anarchy.game, A),
        0
    );
    assert_eq!(
        query::player_recurring_culture(&anarchy.rules, &anarchy.game, A),
        0
    );
    // The opening activation at game setup already credited Kupe's own yields.
    let prior_culture = investment(&s, true);
    let prior_science = investment(&s, false);
    let historical = s
        .game
        .systems
        .culture
        .lifetime_culture
        .get(&A)
        .copied()
        .unwrap_or_default()
        .hundredths();
    next_activation(&mut s, A);
    assert_eq!(investment(&s, true) - prior_culture, 629);
    assert_eq!(investment(&s, false) - prior_science, 419);
    assert_eq!(
        s.game.systems.culture.lifetime_culture[&A].hundredths() - historical,
        i64::from(prior_culture + 629)
    );
    assert_eq!(s.game.players.get(A).unwrap().faith.hundredths(), 200);
    next_activation(&mut anarchy, A);
    assert_eq!(investment(&anarchy, true), prior_culture);
    assert_eq!(investment(&anarchy, false), prior_science);
}
#[test]
fn installed_definitions_and_eligibility_are_the_only_authority() {
    let mut s = fixture(true, false);
    cs(&mut s, 3);
    select(&mut s, CARDS);
    for key in CARDS {
        Arc::make_mut(&mut s.rules)
            .policies
            .get_mut(*key)
            .unwrap()
            .effects
            .clear();
    }
    assert_eq!(income(&s), Yields::ZERO);
    assert_eq!(query::recurring_culture_percent(&s.rules, &s.game, A), 0);
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, A), 0);
    Arc::make_mut(&mut s.rules)
        .policies
        .get_mut("raj")
        .unwrap()
        .effects = vec![PolicyEffect::NationalYieldModifier(NationalYieldModifier {
        recipient: RecipientKind::Player,
        count: CityStateCount::Suzerainties,
        operations: vec![
            Operation::Add(Value::Gold(123)),
            Operation::Add(Value::Culture(456)),
            Operation::AddPercent(Value::Culture(5)),
        ],
    })];
    assert_eq!(income(&s).gold, 123);
    assert_eq!(income(&s).culture, 456);
    assert_eq!(query::recurring_culture_percent(&s.rules, &s.game, A), 5);
    let mut anarchy = fork(&s);
    anarchy.game.players.get_mut(A).unwrap().government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 1,
    };
    assert_eq!(income(&anarchy), Yields::ZERO);
    assert_eq!(
        query::recurring_culture_percent(&anarchy.rules, &anarchy.game, A),
        0
    );
    assert_eq!(
        query::player_recurring_culture(&anarchy.rules, &anarchy.game, A),
        0
    );
    let mut over = fork(&s);
    Arc::make_mut(&mut over.rules)
        .governments
        .get_mut(over.game.players.get(A).unwrap().government.as_str())
        .unwrap()
        .wildcard_slots = 0;
    assert_eq!(income(&over), Yields::ZERO);
    let mut unavailable = fork(&s);
    unavailable
        .game
        .players
        .get_mut(A)
        .unwrap()
        .civics
        .remove("colonialism");
    assert_eq!(income(&unavailable).gold, 0);
    select(&mut s, &[]);
    assert_eq!(income(&s), Yields::ZERO);
}

#[test]
fn serialized_legacy_and_typed_policy_adjustments_compose_before_clamping() {
    let mut s = fixture(false, false);
    cs(&mut s, 3);
    cs(&mut s, 4);
    select(&mut s, &["raj", "merchant_confederation"]);
    let legacy = serde_json::json!([
        {"SuzerainYields": {"food": 0, "production": 0, "gold": -2147483147,
            "science": 0, "culture": 0, "faith": 0}},
        {"SuzerainYieldPercent": {"food": 0, "production": 0, "gold": 0,
            "science": -6, "culture": 21, "faith": 0}},
        {"EnvoyGold": -100}
    ]);
    let mut effects: Vec<PolicyEffect> = serde_json::from_value(legacy).unwrap();
    effects.insert(
        0,
        PolicyEffect::NationalYieldModifier(NationalYieldModifier {
            recipient: RecipientKind::Player,
            count: CityStateCount::Suzerainties,
            operations: vec![
                Operation::Add(Value::Gold(i32::MAX)),
                Operation::Add(Value::Science(-123)),
                Operation::AddPercent(Value::Culture(-20)),
            ],
        }),
    );
    Arc::make_mut(&mut s.rules)
        .policies
        .get_mut("raj")
        .unwrap()
        .effects = effects;
    let rules: Ruleset = serde_json::from_slice(&serde_json::to_vec(&*s.rules).unwrap()).unwrap();
    let restored =
        Simulator::from_snapshot_json(Arc::new(rules), &s.snapshot_json().unwrap()).unwrap();
    assert_eq!(
        income(&restored),
        Yields {
            gold: 1000,
            science: -246,
            ..Yields::ZERO
        }
    );
    assert_eq!(
        query::recurring_science_percent(&restored.rules, &restored.game, A),
        -12
    );
    assert_eq!(
        query::recurring_culture_percent(&restored.rules, &restored.game, A),
        2
    );
}

#[test]
fn unsupported_national_yield_operations_are_rejected() {
    let mut s = fixture(false, false);
    let definitions = [
        (
            RecipientKind::City,
            CityStateCount::Suzerainties,
            vec![Operation::Add(Value::Gold(1))],
        ),
        (RecipientKind::Player, CityStateCount::Suzerainties, vec![]),
        (
            RecipientKind::Player,
            CityStateCount::Suzerainties,
            vec![Operation::Add(Value::Food(1))],
        ),
        (
            RecipientKind::Player,
            CityStateCount::Suzerainties,
            vec![Operation::Add(Value::Production(1))],
        ),
        (
            RecipientKind::Player,
            CityStateCount::Suzerainties,
            vec![Operation::AddPercent(Value::Gold(1))],
        ),
        (
            RecipientKind::Player,
            CityStateCount::AssignedEnvoys,
            vec![Operation::AddPercent(Value::Science(1))],
        ),
    ];
    for (recipient, count, operations) in definitions {
        Arc::make_mut(&mut s.rules)
            .policies
            .get_mut("raj")
            .unwrap()
            .effects = vec![PolicyEffect::NationalYieldModifier(NationalYieldModifier {
            recipient,
            count,
            operations,
        })];
        assert_eq!(
            validate_game(&s.rules, &s.game).unwrap_err(),
            "invalid policy effect: raj"
        );
    }
}
#[test]
fn one_time_research_income_and_recurring_credit_compose_independently() {
    let mut s = fixture(true, false);
    cs(&mut s, 3);
    select(&mut s, CARDS);
    let science = query::player_recurring_science(&s.rules, &s.game, A);
    let culture = query::player_recurring_culture(&s.rules, &s.game, A);
    for kind in [
        research::ResearchKind::Technology,
        research::ResearchKind::Civic,
    ] {
        research::credit_income(&s.rules, &mut s.game, A, kind, 101).unwrap();
    }
    assert_eq!(investment(&s, false), 101);
    assert_eq!(investment(&s, true), 101);
    assert_eq!(
        query::player_recurring_science(&s.rules, &s.game, A),
        science
    );
    assert_eq!(
        query::player_recurring_culture(&s.rules, &s.game, A),
        culture
    );
    next_activation(&mut s, A);
    assert_eq!(investment(&s, false), 101 + science);
    assert_eq!(investment(&s, true), 101 + culture);
}
#[test]
fn large_counts_and_rates_saturate_without_wrapping() {
    let mut s = fixture(false, false);
    select(&mut s, CARDS);
    cs(&mut s, u32::MAX);
    cs(&mut s, u32::MAX);
    assert_eq!(income(&s).gold, i32::MAX);
    Arc::make_mut(&mut s.rules)
        .policies
        .get_mut("raj")
        .unwrap()
        .effects = vec![PolicyEffect::SuzerainYields(Yields {
        science: i32::MAX,
        culture: i32::MAX,
        ..Yields::ZERO
    })];
    assert_eq!(income(&s).science, i32::MAX);
    assert_eq!(
        query::player_recurring_culture(&s.rules, &s.game, A),
        (i64::from(i32::MAX) * 100 / 256) as i32
    );
    Arc::make_mut(&mut s.rules).id = "authored-large-national-rates".into();
    s.game.ruleset_id = s.rules.id.clone();
    assert_eq!(
        query::player_recurring_culture(&s.rules, &s.game, A),
        i32::MAX
    );
    assert_eq!(query::apply_recurring_culture(i64::MAX, i32::MAX), i32::MAX);
}
#[test]
fn pure_queries_snapshot_and_failed_selection_preserve_all_rng_and_state() {
    let mut s = fixture(true, false);
    cs(&mut s, 3);
    select(&mut s, CARDS);
    let before = s.snapshot_json().unwrap();
    for _ in 0..3 {
        income(&s);
        query::player_recurring_culture(&s.rules, &s.game, A);
        query::player_recurring_science(&s.rules, &s.game, A);
    }
    assert_eq!(s.snapshot_json().unwrap(), before);
    assert!(
        s.execute(
            A,
            Command::SetPolicies {
                policies: vec!["missing".into()]
            }
        )
        .is_err()
    );
    assert_eq!(s.snapshot_json().unwrap(), before);
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &before).unwrap();
    next_activation(&mut s, A);
    next_activation(&mut restored, A);
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
}
fn budget(s: &Simulator) -> i64 {
    let mut game = s.game.clone();
    game.active_player = A;
    let sim = Simulator {
        rules: Arc::clone(&s.rules),
        game,
    };
    sim.player_view()
        .unwrap()
        .diplomatic_terms_budget()
        .net_income
}
#[test]
fn authored_installment_budget_rechecks_policy_income_on_consent() {
    let partner = PlayerId(1);
    let duration = 10;
    let mut s = fixture(true, false);
    cs(&mut s, 3);
    select(&mut s, &["raj", "merchant_confederation"]);
    let rules = Arc::make_mut(&mut s.rules);
    rules.id = "authored-policy-installment-budget".into();
    s.game.ruleset_id = rules.id.clone();
    let payer = s.game.players.get_mut(A).unwrap();
    payer.gold.set_cents(3000);
    payer.met.insert(partner);
    s.game.players.get_mut(partner).unwrap().met.insert(A);
    for (agreement, from, to, gold_per_turn, remaining) in [
        (100, A, partner, 300, 1),
        (101, partner, A, 100, 30),
        (102, A, partner, 10000, 0),
    ] {
        s.game.systems.diplomacy.treaties.push(diplomacy::Treaty {
            agreement,
            from,
            to,
            terms: Terms {
                gold_per_turn,
                ..Default::default()
            },
            until: s.game.turn + remaining,
        });
    }

    let mut without = fork(&s);
    select(&mut without, &[]);
    assert_eq!(budget(&s) - budget(&without), 500);
    // Immediate Gold and the delegation use all reserves. The new term spans
    // one existing outgoing installment and thirty incoming ones.
    let limit = budget(&s) as i32 + 90;
    let basket = |gold_per_turn| Terms {
        gold: 500,
        gold_per_turn,
        delegation: true,
        ..Default::default()
    };
    let offer = |gold_per_turn| diplomacy::Command::Propose {
        target: partner,
        give: basket(gold_per_turn),
        receive: Terms::default(),
        duration,
    };
    let system_offer = |offer| Command::System(c6_sim::systems::SystemCommand::Diplomacy(offer));
    for (state, amount, allowed) in [
        (&s, limit, true),
        (&s, limit + 1, false),
        (&without, limit, false),
    ] {
        let view = state.player_view().unwrap();
        assert_eq!(view.player(), A);
        assert_eq!(view.allows(&system_offer(offer(amount))).unwrap(), allowed);
        assert_eq!(
            diplomacy::validate(&state.rules, &state.game, A, &offer(amount)).is_ok(),
            allowed,
        );
    }
    let request = diplomacy::Command::Propose {
        target: A,
        give: Terms::default(),
        receive: basket(limit),
        duration,
    };
    // The prospective payer's private budget is deferred when asking for Gold.
    assert!(diplomacy::validate(&without.rules, &without.game, partner, &request).is_ok());

    let before = without.snapshot_json().unwrap();
    assert!(without.execute(A, system_offer(offer(limit))).is_err());
    assert_eq!(without.snapshot_json().unwrap(), before);
    s.execute(A, system_offer(offer(limit))).unwrap();
    let mut changed = fork(&s);
    select(&mut changed, &[]);
    for (state, outcome, gold, treaty_count) in [
        (&mut s, diplomacy::OfferOutcome::Accepted, 0, 5),
        (&mut changed, diplomacy::OfferOutcome::Unavailable, 3000, 3),
    ] {
        diplomacy::apply_checked(
            &state.rules,
            &mut state.game,
            partner,
            diplomacy::Command::Respond {
                offer: 0,
                accept: true,
            },
        )
        .unwrap();
        let state = &state.game;
        assert_eq!(state.systems.diplomacy.offers[0].outcome, Some(outcome));
        assert_eq!(state.players.get(A).unwrap().gold.cents(), gold);
        assert_eq!(state.systems.diplomacy.treaties.len(), treaty_count);
    }
}
#[test]
fn policy_income_changes_actual_bankruptcy_threshold_without_special_casing() {
    let mut s = fixture(true, false);
    cs(&mut s, 3);
    select(&mut s, &["raj", "merchant_confederation"]);
    let local_gold = query::city_yields(&s.rules, &s.game, city(&s)).gold;
    let warrior = s
        .game
        .players
        .get(A)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| s.game.units.get(*id).unwrap().kind == "warrior")
        .unwrap();
    Arc::make_mut(&mut s.rules)
        .units
        .get_mut("warrior")
        .unwrap()
        .maintenance = local_gold + 1000;
    s.game.players.get_mut(A).unwrap().gold.set_cents(0);
    let mut without = fork(&s);
    select(&mut without, &[]);
    next_activation(&mut s, A);
    next_activation(&mut without, A);
    assert_eq!(s.game.players.get(A).unwrap().gold.cents(), 0);
    assert_eq!(without.game.players.get(A).unwrap().gold.cents(), 0);
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&s.game, A), 1);
    assert_eq!(c6_sim::bankruptcy::amenity_penalty(&without.game, A), 2);
    assert!(s.game.units.contains(warrior));
    assert!(!without.game.units.contains(warrior));
}

#[test]
fn civic_completion_overflow_and_historical_culture_use_existing_spent_credit_owner() {
    let mut s = fixture(true, false);
    cs(&mut s, 3);
    select(&mut s, CARDS);
    Arc::make_mut(&mut s.rules)
        .civics
        .get_mut("code_of_laws")
        .unwrap()
        .cost = 100;
    let expected = query::player_recurring_culture(&s.rules, &s.game, A);
    assert!(expected > 100);
    next_activation(&mut s, A);
    let p = s.game.players.get(A).unwrap();
    assert!(p.civics.contains("code_of_laws"));
    assert_eq!(p.civic_research.overflow.raw_q8(), 1167);
    assert_eq!(
        s.game.systems.culture.lifetime_culture[&A].hundredths(),
        100
    );
}

#[test]
fn custom_food_production_and_other_percent_channels_keep_local_behavior() {
    let mut s = fixture(true, false);
    cs(&mut s, 3);
    select(&mut s, &["raj"]);
    Arc::make_mut(&mut s.rules)
        .policies
        .get_mut("raj")
        .unwrap()
        .effects = vec![
        PolicyEffect::SuzerainYields(Yields {
            food: 123,
            production: 456,
            ..Yields::ZERO
        }),
        PolicyEffect::SuzerainYieldPercent(Yields {
            gold: 17,
            faith: 19,
            science: 23,
            culture: 29,
            ..Yields::ZERO
        }),
    ];
    let c = city(&s);
    let local = ordinary::city_yields(&s.rules, &s.game, c);
    assert_eq!(local.food, 123);
    assert_eq!(local.production, 456);
    assert_eq!(income(&s), Yields::ZERO);
    let percent = ordinary::city_yield_percent(&s.rules, &s.game, c);
    assert_eq!(percent.gold, 17);
    assert_eq!(percent.faith, 19);
    assert_eq!(percent.science, 0);
    assert_eq!(percent.culture, 0);
    assert_eq!(query::recurring_science_percent(&s.rules, &s.game, A), 23);
    assert_eq!(query::recurring_culture_percent(&s.rules, &s.game, A), 29);
}

#[test]
fn actual_margaret_mead_activation_credits_instant_science_and_culture_without_scaling() {
    use c6_sim::culture::{self, Person, PersonLocation, Target};
    let mut s = fixture(true, false);
    cs(&mut s, 3);
    select(&mut s, CARDS);
    let plot = PlotId(0);
    let foreign = s.game.cities.insert(City {
        owner: PlayerId(1),
        plot,
        ..Default::default()
    });
    let district = s.game.districts.insert(District {
        city: foreign,
        plot,
        kind: "campus".into(),
        ..Default::default()
    });
    s.game
        .cities
        .get_mut(foreign)
        .unwrap()
        .districts
        .push(district);
    s.game.board.get_mut(plot).unwrap().district = Some(district);
    s.game.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    s.game.systems.diplomacy.treaties.push(diplomacy::Treaty {
        agreement: 0,
        from: PlayerId(1),
        to: A,
        until: 100,
        terms: Terms {
            open_borders: true,
            ..Default::default()
        },
    });
    s.game.systems.culture.people.push(Person {
        definition: "margaret_mead".into(),
        owner: A,
        charges: 1,
        location: PersonLocation::OnMap {
            plot,
            embarked: false,
            movement: c6_sim::MovementPoints::from_whole(4),
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    let cmd = culture::Command::Activate {
        person: 0,
        target: Target::District(district),
    };
    culture::validate(&s.rules, &s.game, A, &cmd).unwrap();
    s.execute(
        A,
        Command::System(c6_sim::systems::SystemCommand::Culture(cmd)),
    )
    .unwrap();
    assert_eq!(investment(&s, false), 100000);
    assert_eq!(investment(&s, true), 100000);
    assert_eq!(
        s.game.systems.culture.lifetime_culture[&A].hundredths(),
        100000
    );
}

#[test]
fn lay_ministry_uses_national_culture_once_in_actual_settlement() {
    let mut s = fixture(true, false);
    cs(&mut s, 3);
    select(&mut s, CARDS);
    let c = city(&s);
    let religion = s.game.world.religions.insert(Religion {
        founder: A,
        name: "Fixture".into(),
        beliefs: ["lay_ministry".into()].into(),
        holy_city: Some(c),
    });
    s.game.players.get_mut(A).unwrap().religion = Some(religion);
    c6_sim::religion::add_pressure(&mut s.game, c, religion, 10_000);
    let district = s.game.districts.insert(District {
        city: c,
        plot: PlotId(0),
        kind: "acropolis".into(),
        ..Default::default()
    });
    s.game.cities.get_mut(c).unwrap().districts.push(district);
    assert_eq!(
        c6_sim::religion::founder_recurring_yields(&s.rules, &s.game, A).culture,
        100
    );
    let expected = query::player_recurring_culture(&s.rules, &s.game, A);
    let mut without = fork(&s);
    without
        .game
        .world
        .religions
        .get_mut(religion)
        .unwrap()
        .beliefs
        .clear();
    assert_eq!(
        expected - query::player_recurring_culture(&without.rules, &without.game, A),
        105
    );
    next_activation(&mut s, A);
    next_activation(&mut without, A);
    assert_eq!(investment(&s, true), expected);
    assert_eq!(investment(&s, true) - investment(&without, true), 105);
}
