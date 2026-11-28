//! Public-prose colonial policy profile, independently authored; no native parity claim.
use c6_sim::city_economy::{FoodBank, HappinessLevel};
use c6_sim::model::WonderKind;
#[path = "support/policy_configuration.rs"]
mod policy_configuration;

use c6_sim::{
    Command, Simulator, city_economy,
    diplomacy::{loyalty_breakdown, loyalty_change},
    geography::{self, ContinentId},
    government::GovernmentPhase,
    ids::*,
    model::{OriginalVegetation, Production, Terrain, Unit},
    modifier::{
        Condition, Effect, Modifier, Operation, Recipient, RecipientCondition, RecipientKind, Rule,
        Target, Value, city_policy_modifiers, wonder_modifiers,
    },
    ordinary_content::{self, CityCondition, PolicyEffect, ProductionSelector, WonderEffect},
    production, query,
    rules::{PolicyDef, PolicySlot, ProjectDef, ProjectProcess, Ruleset},
    setup::{GameConfig, new_game},
    visibility,
    yields::Yields,
};
use std::sync::Arc;

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const CARDS: &[&str] = &["colonial_offices", "colonial_taxes"];

fn production_hundredths(raw_q8: i64) -> i32 {
    production::ProductionWork::from_raw_q8(raw_q8).hundredths()
}

fn colonial_production_q8(base: i32) -> i64 {
    assert_eq!(base, 900);
    (9 * 256) * 110 / 100
}

fn item_production_q8(base: i64, bonus: i32) -> i64 {
    base * (256 + i64::from(bonus) * 256 / 100) / 256
}

fn fixture() -> (Simulator, [CityId; 3]) {
    let mut rules = Ruleset::stock();
    rules.units.get_mut("warrior").unwrap().cost = 1_000_000;
    rules.projects.insert(
        "fixture_project".into(),
        ProjectDef {
            cost: 1_000_000,
            ..Default::default()
        },
    );
    rules.projects.insert(
        "fixture_process".into(),
        ProjectDef {
            process: Some(ProjectProcess::Gold),
            ..Default::default()
        },
    );
    // Installed custom content isolates an existing project item rate from the colonial rate.
    rules.policies.insert(
        "fixture_project_rate".into(),
        PolicyDef {
            slot: PolicySlot::Economic,
            effects: vec![PolicyEffect::Production(ProductionSelector::Projects, 50)],
            ..Default::default()
        },
    );
    let mut game = new_game(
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
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment.hazards.clear();
    game.board.cliff_edges.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.known_cliff_edges.clear();
        p.gold.set_cents(1_000_000);
        p.civics
            .extend(["exploration", "colonialism", "craftsmanship"].map(str::to_owned));
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
    }
    for tile in &mut game.board.plots {
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.resource = None;
    }
    for actor in [A, B] {
        policy_configuration::neutral_government(&mut rules, &mut game, actor, [1, 1, 2, 0]);
    }
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let cities = [(A, PlotId(75)), (A, PlotId(82)), (B, PlotId(257))].map(|(actor, plot)| {
        sim.game.active_player = actor;
        policy_configuration::repair(&mut sim, actor);
        let settler = sim.game.units.insert(Unit {
            owner: actor,
            kind: "settler".into(),
            plot,
            hp: 100,
            movement: c6_sim::MovementPoints::from_whole(2),
            ..Default::default()
        });
        sim.game.players.get_mut(actor).unwrap().units.push(settler);
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        sim.execute(
            actor,
            Command::FoundCity {
                settler,
                name: format!("Fixture {}", plot.0),
            },
        )
        .unwrap();
        let city = sim.game.board.get(plot).unwrap().city.unwrap();
        let c = sim.game.cities.get_mut(city).unwrap();
        c.loyalty = 77;
        c.food = FoodBank::default();
        c.modifiers.push(Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::FlatYields(Yields {
                production: 900,
                gold: 400,
                ..Yields::ZERO
            }),
        });
        sim.game
            .systems
            .geography
            .continents
            .insert(plot, ContinentId(if plot == PlotId(75) { 1 } else { 2 }));
        city
    });
    for actor in [A, B] {
        sim.game.active_player = actor;
        policy_configuration::select(&mut sim, actor, &[]);
    }
    sim.game.active_player = A;
    (sim, cities)
}

fn slot(sim: &mut Simulator, keys: &[&str]) {
    policy_configuration::select(sim, A, keys);
    for key in keys {
        assert!(ordinary_content::policy_allowed(&sim.rules, &sim.game, A, key).is_ok());
    }
}
fn family(sim: &Simulator, city: CityId) -> (i32, i32, i32, i32) {
    let y = ordinary_content::city_yield_percent(&sim.rules, &sim.game, city);
    (
        ordinary_content::growth_percent(&sim.rules, &sim.game, city),
        loyalty_breakdown(&sim.rules, &sim.game, city).policy,
        y.production,
        y.gold,
    )
}
fn without_colonial(sim: &Simulator) -> c6_sim::model::Game {
    let mut game = sim.game.clone();
    game.players
        .get_mut(A)
        .unwrap()
        .policies
        .retain(|k| !CARDS.contains(&k.as_str()));
    game
}
fn production_order(sim: &mut Simulator, city: CityId, production: Production) {
    sim.execute(A, Command::SetProduction { city, production })
        .unwrap();
}

#[test]
fn stock_cards_external_configuration_scope_live_queries_and_purity() {
    let (mut sim, [home, overseas, other]) = fixture();
    slot(&mut sim, CARDS);
    let before = serde_json::to_vec(&sim.game).unwrap();
    assert_eq!(family(&sim, home), (0, 0, 0, 0));
    assert_eq!(family(&sim, overseas), (15, 3, 10, 25));
    assert_eq!(family(&sim, other), (0, 0, 0, 0));
    let baseline = without_colonial(&sim);
    let old = query::city_yields(&sim.rules, &baseline, overseas);
    let new = query::city_yields(&sim.rules, &sim.game, overseas);
    assert_eq!(
        new.production,
        production_hundredths(colonial_production_q8(old.production))
    );
    // Colonial Taxes adds 25 percentage points to the Displeased city's
    // -10% yield modifier. Round the combined result through stock Q8 Gold.
    assert_eq!(
        query::happiness(&sim.rules, &sim.game, overseas),
        HappinessLevel::Displeased
    );
    let gold_base_q8 = 4 * 256;
    assert_eq!(
        old.gold,
        (gold_base_q8 - gold_base_q8 * 10 / 100) * 100 / 256
    );
    assert_eq!(
        new.gold,
        (gold_base_q8 + gold_base_q8 * 15 / 100) * 100 / 256
    );
    assert_eq!(
        loyalty_change(&sim.rules, &sim.game, overseas)
            - loyalty_change(&sim.rules, &baseline, overseas),
        3
    );
    assert_eq!(before, serde_json::to_vec(&sim.game).unwrap()); // Includes all three RNG streams.
    let invalid = Command::SetPolicies {
        policies: vec!["colonial_taxes".into(); 2],
    };
    assert!(sim.execute(A, invalid).is_err());
    assert_eq!(before, serde_json::to_vec(&sim.game).unwrap());
}

#[test]
fn unit_nonunit_and_continuous_process_compose_city_then_item_rates_once() {
    let (mut sim, [home, overseas, other]) = fixture();
    production_order(
        &mut sim,
        home,
        Production::Project("fixture_project".into()),
    );
    slot(
        &mut sim,
        &[
            "colonial_offices",
            "colonial_taxes",
            "agoge",
            "fixture_project_rate",
        ],
    );
    for (order, item_percent) in [
        (Production::Unit("warrior".into()), 50),
        (Production::Project("fixture_project".into()), 50),
    ] {
        production_order(&mut sim, overseas, order.clone());
        let baseline = without_colonial(&sim);
        let base = query::city_yields(&sim.rules, &baseline, overseas).production;
        let city = query::city_yields(&sim.rules, &sim.game, overseas).production;
        let exact_city_work = colonial_production_q8(base);
        assert_eq!(city, production_hundredths(exact_city_work));
        let quoted_city_work = (i64::from(city) * 256 + 50) / 100;
        assert_eq!(
            query::production_yield(&sim.rules, &sim.game, overseas, city),
            production_hundredths(item_production_q8(quoted_city_work, item_percent))
        );
        assert_eq!(
            query::production_yield(&sim.rules, &sim.game, overseas, 1000),
            1500
        );
        let mut settlement = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        let work = |s: &Simulator| {
            s.game
                .cities
                .get(overseas)
                .unwrap()
                .production_bank
                .exact_investment(&order)
                .raw_q8()
        };
        let opening = work(&settlement);
        end_owner_cycle(&mut settlement, other);
        assert_eq!(
            work(&settlement) - opening,
            item_production_q8(exact_city_work, item_percent)
        );
    }
    let unconverted = query::city_yields(&sim.rules, &sim.game, overseas);
    production_order(
        &mut sim,
        overseas,
        Production::Project("fixture_process".into()),
    );
    let converted = query::city_yields(&sim.rules, &sim.game, overseas);
    assert_eq!(converted.production, 0);
    assert_eq!(
        converted.gold,
        unconverted.gold
            + production_hundredths(item_production_q8(
                (i64::from(unconverted.production) * 256 + 50) / 100,
                50
            ))
    );
    let mut faith_rules = (*sim.rules).clone();
    faith_rules
        .projects
        .get_mut("fixture_process")
        .unwrap()
        .process = Some(ProjectProcess::Faith);
    // Halving the native work credits 742 hundredths. Quoting the city's rounded
    // Production first would credit 741.
    let faith_q8 = item_production_q8(colonial_production_q8(900), 50) / 2;
    assert_eq!(
        query::city_yields(&faith_rules, &sim.game, overseas).faith,
        unconverted.faith + production_hundredths(faith_q8)
    );
    let before = production::progress(&sim.game, overseas);
    let opening_gold = sim.game.players.get(A).unwrap().gold.cents();
    let total_gold = sim
        .game
        .players
        .get(A)
        .unwrap()
        .cities
        .iter()
        .map(|id| query::city_yields(&sim.rules, &sim.game, *id).gold)
        .sum::<i32>();
    // The incoming economy settles the process through the ordinary city-yield conversion.
    end_owner_cycle(&mut sim, other);
    assert_eq!(production::progress(&sim.game, overseas), before);
    assert_eq!(
        sim.game.players.get(A).unwrap().gold.cents(),
        opening_gold + total_gold
    );
}

fn end_owner_cycle(sim: &mut Simulator, other: CityId) {
    sim.execute(A, Command::EndTurn).unwrap();
    sim.execute(
        B,
        Command::SetProduction {
            city: other,
            production: Production::Project("fixture_project".into()),
        },
    )
    .unwrap();
    sim.execute(B, Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(sim);
}

#[test]
fn incoming_production_and_loyalty_settle_once() {
    let (mut sim, [home, overseas, other]) = fixture();
    slot(&mut sim, CARDS);
    for city in [home, overseas] {
        production_order(
            &mut sim,
            city,
            Production::Project("fixture_project".into()),
        );
    }
    let before = production::progress(&sim.game, overseas);
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(production::progress(&sim.game, overseas), before);
    assert_eq!(sim.game.cities.get(overseas).unwrap().loyalty, 77);
    sim.execute(
        B,
        Command::SetProduction {
            city: other,
            production: Production::Project("fixture_project".into()),
        },
    )
    .unwrap();
    // Choose a below-cap Loyalty value immediately before its owner's activation.
    sim.game.cities.get_mut(overseas).unwrap().loyalty = 60;
    let expected = query::city_yields(&sim.rules, &sim.game, overseas).production;
    let delta = loyalty_change(&sim.rules, &sim.game, overseas);
    assert_eq!(loyalty_breakdown(&sim.rules, &sim.game, overseas).policy, 3);
    sim.execute(B, Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(&mut sim);
    assert_eq!(production::progress(&sim.game, overseas) - before, expected);
    assert_eq!(
        sim.game.cities.get(overseas).unwrap().loyalty,
        (60 + delta).clamp(0, 100)
    );
}

#[test]
fn growth_rules_stack_on_surplus_and_match_legacy_effects() {
    let (mut sim, [home, overseas, other]) = fixture();
    slot(&mut sim, &["colonial_offices"]);
    let city = sim.game.cities.get_mut(overseas).unwrap();
    city.loyalty = 60;
    city.housing_bonus = 20;
    city.amenities_bonus = 1;
    let base_food = query::city_yields(&sim.rules, &without_colonial(&sim), overseas).food;
    sim.game
        .world
        .wonders
        .insert(WonderKind::HangingGardens, home);

    assert_eq!(family(&sim, home), (15, 0, 0, 0));
    assert_eq!(family(&sim, overseas), (30, 3, 0, 0));
    assert_eq!(family(&sim, other), (0, 0, 0, 0));
    assert_eq!(
        query::city_yields(&sim.rules, &sim.game, overseas).food,
        base_food
    );
    let wonder = wonder_modifiers(&sim.rules, &sim.game, Recipient::City(overseas))
        .find(|modifier| modifier.wonder == WonderKind::HangingGardens)
        .unwrap();
    assert_eq!(wonder.adjustments.percent.growth, 15);
    assert_eq!(wonder.adjustments.percent.yields, Yields::ZERO);

    let mut legacy = (*sim.rules).clone();
    legacy.policies.get_mut("colonial_offices").unwrap().effects = vec![
        PolicyEffect::Growth(CityCondition::ForeignContinent, 15),
        PolicyEffect::Loyalty(CityCondition::ForeignContinent, 3),
    ];
    let gardens = legacy.wonders.get_mut(WonderKind::HangingGardens).unwrap();
    gardens.modifier_rules.clear();
    gardens.effects = vec![WonderEffect::Growth(15)];
    let legacy: Ruleset = serde_json::from_slice(&serde_json::to_vec(&legacy).unwrap()).unwrap();
    assert_eq!(
        ordinary_content::growth_percent(&legacy, &sim.game, overseas),
        30
    );
    assert_eq!(
        city_policy_modifiers(&legacy, &sim.game, overseas).collect::<Vec<_>>(),
        city_policy_modifiers(&sim.rules, &sim.game, overseas).collect::<Vec<_>>()
    );
    assert_eq!(
        ordinary_content::loyalty_per_turn(&legacy, &sim.game, overseas),
        ordinary_content::loyalty_per_turn(&sim.rules, &sim.game, overseas)
    );

    for rules in [&*sim.rules, &legacy] {
        // At 60 Loyalty a city retains 75% of its growth rate.
        assert_eq!(city_economy::growth_percent(rules, &sim.game, overseas), 97);
        let mut game = sim.game.clone();
        city_economy::advance_growth(rules, &mut game, overseas, 600);
        assert_eq!(game.cities.get(overseas).unwrap().food.raw_q8(), 996);
        city_economy::advance_growth(rules, &mut game, overseas, 100);
        assert_eq!(game.cities.get(overseas).unwrap().food.raw_q8(), 740);
    }
}

#[test]
fn garrison_loyalty_combines_with_legacy_regional_loyalty_before_wonder_percent() {
    let (mut sim, [home, overseas, _]) = fixture();
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .civics
        .insert("early_empire".into());
    slot(&mut sim, &["limitanei"]);
    let loyalty =
        |sim: &Simulator| ordinary_content::loyalty_per_turn(&sim.rules, &sim.game, overseas);
    let baseline = loyalty(&sim);
    let policy = |sim: &Simulator| loyalty_breakdown(&sim.rules, &sim.game, overseas).policy;
    assert_eq!(policy(&sim), 0);
    let plot = sim.game.cities.get(overseas).unwrap().plot;
    let garrison = sim.game.units.insert(Unit {
        owner: A,
        kind: "warrior".into(),
        plot,
        hp: 100,
        ..Default::default()
    });
    sim.game.players.get_mut(A).unwrap().units.push(garrison);
    assert_eq!(loyalty(&sim), baseline + 2);
    assert_eq!(policy(&sim), 2);

    let wonder = Arc::make_mut(&mut sim.rules)
        .wonders
        .get_mut(WonderKind::Colosseum)
        .unwrap();
    wonder.effects.push(WonderEffect::RegionalYields {
        radius: 0,
        yields: Yields::ZERO,
        amenities: 0,
        loyalty: 5,
    });
    wonder.modifier_rules.push(Rule {
        recipient: RecipientKind::City,
        conditions: vec![RecipientCondition::SameCity],
        operations: vec![Operation::AddPercent(Value::Loyalty(100))],
    });
    sim.game
        .world
        .wonders
        .insert(WonderKind::Colosseum, overseas);
    sim.game.board.get_mut(plot).unwrap().wonder = Some(WonderKind::Colosseum);
    assert_eq!(loyalty(&sim), (baseline + 2 + 5 + 2) * 2);
    sim.game.units.get_mut(garrison).unwrap().plot = sim.game.cities.get(home).unwrap().plot;
    assert_eq!(loyalty(&sim), (baseline + 5 + 2) * 2);
    assert_eq!(policy(&sim), 0);
}

#[test]
fn unslot_anarchy_and_ineligible_retained_cards_suppress_the_whole_family() {
    let (mut sim, [_, overseas, _]) = fixture();
    slot(&mut sim, CARDS);
    slot(&mut sim, &[]);
    assert_eq!(family(&sim, overseas), (0, 0, 0, 0));
    slot(&mut sim, CARDS);
    sim.game.players.get_mut(A).unwrap().government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 1,
    };
    assert_eq!(family(&sim, overseas), (0, 0, 0, 0));
    sim.game.players.get_mut(A).unwrap().government_phase = GovernmentPhase::Stable;
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .civics
        .remove("exploration");
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .civics
        .remove("colonialism");
    assert!(
        sim.game
            .players
            .get(A)
            .unwrap()
            .policies
            .contains("colonial_offices")
    );
    assert!(
        sim.game
            .players
            .get(A)
            .unwrap()
            .policies
            .contains("colonial_taxes")
    );
    assert_eq!(family(&sim, overseas), (0, 0, 0, 0));
}

#[test]
fn taxes_use_original_capital_while_offices_use_current_seat_and_missing_facts_fail_closed() {
    let (mut sim, [home, overseas, _]) = fixture();
    slot(&mut sim, CARDS);
    let identity = sim.game.players.get(A).unwrap().capital_identity;
    // Canonical replacement/relocation seat fact; original claim and birth plot stay unchanged.
    sim.game.players.get_mut(A).unwrap().capital = Some(overseas);
    assert_eq!(sim.game.players.get(A).unwrap().capital_identity, identity);
    assert_eq!(
        geography::original_capital_continent(&sim.game, A),
        Some(ContinentId(1))
    );
    assert_eq!(family(&sim, home), (15, 3, 0, 0));
    assert_eq!(family(&sim, overseas), (0, 0, 10, 25));
    let home_plot = sim.game.cities.get(home).unwrap().plot;
    sim.game.systems.geography.continents.remove(&home_plot);
    assert_eq!(family(&sim, home), (0, 0, 0, 0));
    // Shared geography can still resolve the original continent from retained knowledge.
    assert_eq!(family(&sim, overseas), (0, 0, 10, 25));
    let knowledge = sim.game.systems.geography.knowledge.remove(&A);
    assert_eq!(family(&sim, overseas), (0, 0, 0, 0));
    if let Some(knowledge) = knowledge {
        sim.game.systems.geography.knowledge.insert(A, knowledge);
    }
    sim.game
        .systems
        .geography
        .continents
        .insert(home_plot, ContinentId(1));
    let seat_plot = sim.game.cities.get(overseas).unwrap().plot;
    sim.game.systems.geography.continents.remove(&seat_plot);
    assert_eq!(family(&sim, home), (0, 0, 0, 0));
    sim.game
        .systems
        .geography
        .continents
        .insert(seat_plot, ContinentId(2));
    sim.game.players.get_mut(A).unwrap().capital = None;
    assert_eq!(family(&sim, home), (0, 0, 0, 0));
    assert_eq!(family(&sim, overseas), (0, 0, 10, 25));
}

#[test]
fn colonial_typed_sources_roundtrip_and_follow_recipient_owner() {
    let (mut sim, [home, overseas, other]) = fixture();
    slot(&mut sim, CARDS);
    let grants: Vec<_> = city_policy_modifiers(&sim.rules, &sim.game, overseas).collect();
    let [growth, loyalty, taxes] = grants.as_slice() else {
        panic!("expected two Colonial Offices rules and one Colonial Taxes rule");
    };
    assert_eq!(
        (growth.policy, growth.effect_index),
        ("colonial_offices", 0)
    );
    assert_eq!(growth.adjustments.percent.growth, 15);
    assert_eq!(
        (loyalty.policy, loyalty.effect_index),
        ("colonial_offices", 1)
    );
    assert_eq!(loyalty.adjustments.add.loyalty, 3);
    assert_eq!((taxes.policy, taxes.effect_index), ("colonial_taxes", 0));
    assert_eq!(taxes.owner, A);
    assert_eq!(taxes.adjustments.add.yields, Yields::ZERO);
    assert_eq!(taxes.adjustments.percent.yields.production, 10);
    assert_eq!(taxes.adjustments.percent.yields.gold, 25);
    assert_eq!(
        city_policy_modifiers(&sim.rules, &sim.game, home).count(),
        0
    );
    assert_eq!(
        city_policy_modifiers(&sim.rules, &sim.game, other).count(),
        0
    );
    let serialized = serde_json::to_vec(&*sim.rules).unwrap();
    let restored: Ruleset = serde_json::from_slice(&serialized).unwrap();
    assert_eq!(
        serde_json::to_value(&restored.policies["colonial_taxes"]).unwrap(),
        serde_json::to_value(&sim.rules.policies["colonial_taxes"]).unwrap()
    );
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, overseas, B).unwrap();
    assert_eq!(
        city_policy_modifiers(&sim.rules, &sim.game, overseas).count(),
        0
    );
    // B's original capital shares this continent, even when B retains the card.
    sim.game.active_player = B;
    policy_configuration::select(&mut sim, B, &["colonial_taxes"]);
    sim.game.active_player = A;
    assert_eq!(
        city_policy_modifiers(&sim.rules, &sim.game, overseas).count(),
        0
    );
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, home, B).unwrap();
    let captured: Vec<_> = city_policy_modifiers(&sim.rules, &sim.game, home).collect();
    assert_eq!(captured.len(), 1);
    assert_eq!(captured[0].owner, B);
    assert_eq!(captured[0].adjustments.percent.yields.production, 10);
}
