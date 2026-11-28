//! Independent approximate public-reference government profile; no native parity claim.
use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    Command, MovementPoints, Simulator, culture, diplomacy,
    environment::Age,
    government::GovernmentPhase,
    ids::*,
    model::*,
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value, plot_policy_modifiers},
    ordinary_content::{self, PolicyEffect},
    player_view::ConstructionMethod,
    production::ProductionWork,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    validation::validate_game,
    yields::Yields,
};
use std::sync::Arc;
fn fixture(mut rules: Ruleset) -> (Simulator, CityId, Vec<PlotId>) {
    rules.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
    // A control with no inherent yield, happiness, military or slot bonus.
    rules.governments.insert(
        "neutral".into(),
        c6_sim::rules::GovernmentDef {
            economic_slots: 1,
            ..Default::default()
        },
    );
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = Simulator::new(Arc::new(rules), game).unwrap();
    let actor = s.game.active_player;
    let found = s
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    s.execute(actor, found).unwrap();
    let c = s.game.players.get(actor).unwrap().cities[0];
    let center = s.game.cities.get(c).unwrap().plot;
    let plots = s.game.board.neighbors(center);
    s.game.cities.get_mut(c).unwrap().amenities_bonus = -2;
    for &id in &plots {
        s.game.cities.get_mut(c).unwrap().territory.insert(id);
        let tile = s.game.board.get_mut(id).unwrap();
        tile.owner = Some(actor);
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        vegetation_fixture::clear_feature(tile);
        tile.resource = None;
        tile.improvement = None;
    }
    // Stabilize ordinary production and food while testing actual turn settlement.
    s.game.board.get_mut(center).unwrap().terrain = Terrain::Plains;
    s.game.board.get_mut(center).unwrap().resource = None;
    vegetation_fixture::clear_feature(s.game.board.get_mut(center).unwrap());
    for (_, p) in s.game.players.iter_mut() {
        p.met.extend([PlayerId(0), PlayerId(1)]);
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
        p.gold.set_cents(100_000);
        p.civilization = "rome".into();
        p.leader = "trajan".into();
    }
    (s, c, plots)
}
fn adopt(s: &mut Simulator, key: &str) {
    let actor = s.game.active_player;
    let civic = s.rules.governments[key].requirements.civic.clone();
    if let Some(civic) = civic {
        s.game.players.get_mut(actor).unwrap().civics.insert(civic);
    }
    // Fixture adoptions build the comparison state without settling a world turn.
    let player = s.game.players.get_mut(actor).unwrap();
    player.free_configuration = true;
    player.last_government_adoption_turn = None;
    s.execute(
        actor,
        Command::SetGovernment {
            government: key.into(),
        },
    )
    .unwrap();
    configuration_fixture::repair(s, s.game.active_player);
}
fn district(s: &mut Simulator, city: CityId, plot: PlotId, kind: DistrictKind) -> DistrictId {
    let id = s.game.districts.insert(District {
        city,
        plot,
        kind,
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().districts.push(id);
    s.game.board.get_mut(plot).unwrap().district = Some(id);
    id
}
fn order(s: &mut Simulator, city: CityId, item: Production) {
    configuration_fixture::repair(s, s.game.active_player);
    s.execute(
        s.game.active_player,
        Command::SetProduction {
            city,
            production: item,
        },
    )
    .unwrap();
}
fn end(s: &mut Simulator) {
    let actor = s.game.active_player;
    let cities = s.game.players.get(actor).unwrap().cities.clone();
    for city in cities {
        if s.game.cities.get(city).unwrap().production.is_none() {
            order(s, city, Production::Unit("scout".into()));
        }
    }
    configuration_fixture::repair(s, s.game.active_player);
    s.execute(s.game.active_player, Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(s);
}
fn neutral(s: &mut Simulator) {
    // Benefit comparisons install a fresh control fixture, not a historical return.
    let p = s.game.players.get_mut(s.game.active_player).unwrap();
    p.government = "neutral".into();
    p.government_history = c6_sim::government::initial_history("neutral");
    p.last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&s.rules, "neutral");
    p.government_phase = c6_sim::government::GovernmentPhase::Stable;
    p.policies.clear();
    configuration_fixture::repair(s, s.game.active_player);
}
fn paired(s: &Simulator) -> Simulator {
    Simulator {
        rules: s.rules.clone(),
        game: s.game.clone(),
    }
}

fn add_unit(s: &mut Simulator, owner: PlayerId, plot: PlotId, key: &str) -> UnitId {
    let id = s.game.units.insert(Unit {
        owner,
        plot,
        kind: key.into(),
        hp: 100,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    s.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn slot_collectivism(s: &mut Simulator) {
    let actor = s.game.active_player;
    Arc::make_mut(&mut s.rules)
        .governments
        .get_mut("neutral")
        .unwrap()
        .wildcard_slots = 1;
    neutral(s);
    s.game.world.era = Era::Modern;
    s.game
        .systems
        .environment
        .eras
        .entry(actor)
        .or_default()
        .age = Age::Dark;
    configuration_fixture::select(s, actor, &["collectivism"]);
}

#[test]
fn collectivism_plot_modifier_follows_operating_farms_and_the_city_owner() {
    let (mut s, city, plots) = fixture(Ruleset::stock());
    assert!(matches!(
        s.rules.policies["collectivism"].effects[0],
        PolicyEffect::PlotModifier(_)
    ));
    let (farm, mine) = (plots[0], plots[1]);
    for (plot, kind) in [(farm, "farm"), (mine, "mine")] {
        s.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: kind.into(),
            pillaged: false,
        });
    }
    let worked = |s: &Simulator, plot| query::worked_plot_yields(&s.rules, &s.game, city, plot);
    let base = worked(&s, farm);
    let mine_base = worked(&s, mine);

    slot_collectivism(&mut s);
    let bonus = Yields {
        food: 100,
        ..Yields::ZERO
    };
    let grants: Vec<_> = plot_policy_modifiers(&s.rules, &s.game, city, farm).collect();
    let [grant] = grants.as_slice() else {
        panic!("expected one plot adjustment, got {grants:?}");
    };
    assert_eq!(grant.policy, "collectivism");
    assert_eq!(grant.owner, s.game.active_player);
    assert_eq!(grant.effect_index, 0);
    assert_eq!(grant.adjustments.add.yields, bonus);
    assert_eq!(worked(&s, farm), base + bonus);
    assert_eq!(worked(&s, mine), mine_base);

    let preview = |s: &Simulator| ordinary_content::plot_yields(&s.rules, &s.game, city, farm);
    let farm_state = s
        .game
        .board
        .get_mut(farm)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap();
    farm_state.pillaged = true;
    assert_eq!(preview(&s), Yields::ZERO);
    let plot = s.game.board.get_mut(farm).unwrap();
    plot.improvement.as_mut().unwrap().pillaged = false;
    plot.owner = None;
    assert_eq!(worked(&s, farm), Yields::ZERO);
    assert_eq!(preview(&s), bonus);

    let owner = s.game.active_player;
    s.game.players.get_mut(owner).unwrap().government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 0,
    };
    assert_eq!(preview(&s), Yields::ZERO);
    s.game.players.get_mut(owner).unwrap().government_phase = GovernmentPhase::Stable;
    s.game.systems.environment.eras.get_mut(&owner).unwrap().age = Age::Normal;
    assert_eq!(preview(&s), Yields::ZERO);
}

#[test]
fn serialized_legacy_and_typed_plot_modifiers_keep_effect_order() {
    let legacy = |food| {
        serde_json::from_value::<PolicyEffect>(serde_json::json!({
            "ImprovementYields": ["farm", Yields { food, ..Yields::ZERO }]
        }))
        .unwrap()
    };
    let mut rules = Ruleset::stock();
    rules.policies.get_mut("collectivism").unwrap().effects = vec![
        legacy(i32::MAX - 40),
        PolicyEffect::PlotModifier(Rule {
            recipient: RecipientKind::Plot,
            conditions: vec![RecipientCondition::OperatingImprovement("farm".into())],
            operations: vec![Operation::Add(Value::Food(100))],
        }),
        legacy(-i32::MAX),
    ];
    let (mut s, city, plots) = fixture(rules);
    let plot = plots[0];
    s.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    let worked = |s: &Simulator| query::worked_plot_yields(&s.rules, &s.game, city, plot);
    let base = worked(&s);
    slot_collectivism(&mut s);

    assert_eq!(worked(&s), base);
    let indices = |s: &Simulator| {
        plot_policy_modifiers(&s.rules, &s.game, city, plot)
            .map(|modifier| modifier.effect_index)
            .collect::<Vec<_>>()
    };
    assert_eq!(indices(&s), [0, 1, 2]);
    s.game.cities.get_mut(city).unwrap().territory.remove(&plot);
    assert_eq!(indices(&s), [0, 2]);
    assert_eq!(
        ordinary_content::plot_yields(&s.rules, &s.game, city, plot).food,
        -40
    );
}

#[test]
fn plot_policy_modifiers_reject_unsupported_recipients_conditions_and_operations() {
    let (mut s, _, _) = fixture(Ruleset::stock());
    let rule = Rule {
        recipient: RecipientKind::PlotInCityContext,
        conditions: vec![RecipientCondition::OperatingImprovement("farm".into())],
        operations: vec![Operation::Add(Value::Food(100))],
    };
    let bad_conditions = [
        RecipientCondition::SameCity,
        RecipientCondition::WithinRadius(2),
        RecipientCondition::NoImprovement,
        RecipientCondition::OtherUnit,
    ]
    .into_iter()
    .map(|condition| {
        let mut invalid = rule.clone();
        invalid.conditions.push(condition);
        invalid
    });
    let bad_operations = [
        vec![Operation::AddPercent(Value::Food(100))],
        vec![Operation::Add(Value::Housing(1))],
        vec![],
    ]
    .into_iter()
    .map(|operations| Rule {
        operations,
        ..rule.clone()
    });
    let bad_scope = [
        Rule {
            recipient: RecipientKind::City,
            ..rule.clone()
        },
        Rule {
            conditions: vec![],
            ..rule.clone()
        },
        Rule {
            conditions: vec![RecipientCondition::OperatingImprovement("unknown".into())],
            ..rule.clone()
        },
    ];
    for invalid in bad_scope
        .into_iter()
        .chain(bad_conditions)
        .chain(bad_operations)
    {
        Arc::make_mut(&mut s.rules)
            .policies
            .get_mut("collectivism")
            .unwrap()
            .effects = vec![PolicyEffect::PlotModifier(invalid)];
        assert_eq!(
            validate_game(&s.rules, &s.game),
            Err("invalid policy effect: collectivism".into())
        );
    }
}

#[test]
fn adoption_current_slots_and_removed_placeholders() {
    for (key, slots) in [
        ("autocracy", [1, 1, 1, 1]),
        ("oligarchy", [2, 1, 0, 1]),
        ("classical_republic", [0, 2, 1, 1]),
        ("monarchy", [2, 1, 1, 2]),
        ("merchant_republic", [1, 2, 2, 1]),
        ("theocracy", [2, 2, 1, 1]),
        ("democracy", [1, 3, 2, 2]),
        ("fascism", [4, 1, 1, 2]),
        ("communism", [3, 3, 1, 1]),
    ] {
        let (mut s, c, _) = fixture(Ruleset::stock());
        let cmd = Command::SetGovernment {
            government: key.into(),
        };
        let before = s.snapshot_json().unwrap();
        assert!(s.execute(PlayerId(0), cmd).is_err());
        assert_eq!(s.snapshot_json().unwrap(), before);
        neutral(&mut s);
        let base = query::city_yields(&s.rules, &s.game, c);
        let housing = query::housing(&s.rules, &s.game, c);
        let amenities = query::amenities(&s.rules, &s.game, c);
        let capacity = query::trade_capacity(&s.rules, &s.game, PlayerId(0));
        adopt(&mut s, key);
        assert_eq!(
            ordinary_content::policy_slots(&s.rules, &s.game, PlayerId(0)).unwrap(),
            slots,
            "{key}"
        );
        assert!(
            s.execute(
                PlayerId(0),
                Command::SetGovernment {
                    government: key.into()
                }
            )
            .is_err()
        );
        if !matches!(key, "autocracy" | "communism") {
            assert_eq!(query::city_yields(&s.rules, &s.game, c), base, "{key}");
        }
        assert_eq!(
            query::trade_capacity(&s.rules, &s.game, PlayerId(0)),
            capacity,
            "{key}"
        );
        assert_eq!(query::housing(&s.rules, &s.game, c), housing, "{key}");
        assert_eq!(query::amenities(&s.rules, &s.game, c), amenities, "{key}");
        if !matches!(key, "fascism" | "theocracy") {
            assert!(s.rules.governments[key].modifiers.is_empty() || key == "communism");
        }
    }
}
#[test]
fn autocracy_counted_buildings_and_target_only_production() {
    let (mut s, c, plots) = fixture(Ruleset::stock());
    neutral(&mut s);
    s.game.cities.get_mut(c).unwrap().amenities_bonus = -1;
    let plaza = district(&mut s, c, plots[0], DistrictKind::GovernmentPlaza);
    let quarter = district(&mut s, c, plots[1], DistrictKind::DiplomaticQuarter);
    s.game
        .districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .install("ancestral_hall".into());
    s.game
        .districts
        .get_mut(quarter)
        .unwrap()
        .buildings
        .install("consulate".into());
    let baseline = query::city_yields(&s.rules, &s.game, c);
    adopt(&mut s, "autocracy");
    assert_eq!(
        query::city_yields(&s.rules, &s.game, c) - baseline,
        Yields {
            food: 300,
            production: 300,
            gold: 300,
            science: 300,
            culture: 300,
            faith: 300
        }
    );
    let unit = Production::Unit("warrior".into());
    s.game.cities.get_mut(c).unwrap().production = Some(unit);
    assert_eq!(query::production_yield(&s.rules, &s.game, c, 10000), 10000);
    s.game.cities.get_mut(c).unwrap().production = Some(Production::Building("monument".into()));
    assert_eq!(query::production_yield(&s.rules, &s.game, c, 10000), 10000);
    s.game.cities.get_mut(c).unwrap().production = Some(Production::Wonder {
        kind: WonderKind::Pyramids,
        plot: plots[2],
        layout: Default::default(),
    });
    let factor = 256 + 10 * 256 / 100;
    let expected = ProductionWork::from_raw_q8(100 * factor).hundredths();
    assert_eq!(
        query::production_yield(&s.rules, &s.game, c, 10000),
        expected
    );
    s.game.districts.get_mut(plaza).unwrap().pillaged = true;
    let mut control = paired(&s);
    neutral(&mut control);
    assert_eq!(
        (query::city_yields(&s.rules, &s.game, c)
            - query::city_yields(&control.rules, &control.game, c))
        .faith,
        200
    );
    s.game.players.get_mut(PlayerId(0)).unwrap().capital = None;
    assert_eq!(
        ordinary_content::government_building_count(&s.rules, &s.game, c),
        1
    );
}
#[test]
fn republican_non_specialty_district_and_monarchic_operating_wall_families() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    let h = query::housing(&s.rules, &s.game, c);
    let a = query::amenities(&s.rules, &s.game, c);
    adopt(&mut s, "classical_republic");
    assert_eq!(query::housing(&s.rules, &s.game, c), h);
    let d = district(&mut s, c, p[0], DistrictKind::Aqueduct);
    let mut control = paired(&s);
    neutral(&mut control);
    assert_eq!(
        query::housing(&s.rules, &s.game, c),
        query::housing(&control.rules, &control.game, c) + 1
    );
    assert_eq!(query::amenities(&s.rules, &s.game, c), a + 1);
    s.game.districts.get_mut(d).unwrap().pillaged = true;
    assert_eq!(query::housing(&s.rules, &s.game, c), h);
    adopt(&mut s, "monarchy");
    let center = district(&mut s, c, p[1], DistrictKind::CityCenter);
    for (i, wall) in ["ancient_walls", "medieval_walls", "renaissance_walls"]
        .into_iter()
        .enumerate()
    {
        s.game
            .districts
            .get_mut(center)
            .unwrap()
            .buildings
            .install(wall.into());
        let mut control = paired(&s);
        neutral(&mut control);
        assert_eq!(
            query::housing(&s.rules, &s.game, c),
            query::housing(&control.rules, &control.game, c) + i as i32 + 1
        );
    }
    s.game.districts.get_mut(center).unwrap().pillaged = true;
    assert_eq!(query::housing(&s.rules, &s.game, c), h);
}
#[test]
fn assigned_vs_established_governor_and_population_clauses() {
    for (key, expected) in [
        (
            "theocracy",
            Yields {
                faith: 150,
                ..Yields::ZERO
            },
        ),
        (
            "communism",
            Yields {
                production: ProductionWork::from_raw_q8(180 * 256 / 100).hundredths(),
                ..Yields::ZERO
            },
        ),
    ] {
        let (mut s, c, _) = fixture(Ruleset::stock());
        neutral(&mut s);
        s.game.cities.get_mut(c).unwrap().population = 3;
        s.game.cities.get_mut(c).unwrap().amenities_bonus = 0;
        // Compare inherent clauses independently of Communism's separate empire Science modifier.
        Arc::make_mut(&mut s.rules)
            .governments
            .get_mut(key)
            .unwrap()
            .modifiers
            .clear();
        adopt(&mut s, key);
        let base = query::city_yields(&s.rules, &s.game, c);
        s.game.cities.get_mut(c).unwrap().governor = Some("reyna".into());
        assert_eq!(query::city_yields(&s.rules, &s.game, c) - base, expected);
        s.game.cities.get_mut(c).unwrap().governor = None;
        assert_eq!(query::city_yields(&s.rules, &s.game, c), base);
    }
    let (mut s, c, _) = fixture(Ruleset::stock());
    neutral(&mut s);
    adopt(&mut s, "merchant_republic");
    s.game.cities.get_mut(c).unwrap().governor = Some("reyna".into());
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .governors
        .push(Governor {
            kind: "reyna".into(),
            city: Some(c),
            established_turn: s.game.turn + 5,
            promotions: Default::default(),
            ..Governor::default()
        });
    let base = query::city_yields(&s.rules, &s.game, c).gold;
    s.game.players.get_mut(PlayerId(0)).unwrap().governors[0].established_turn = s.game.turn;
    // Reyna's existing owner effects apply in both fixtures; remove only the installed government clause.
    let mut control = paired(&s);
    Arc::make_mut(&mut control.rules)
        .governments
        .get_mut("merchant_republic")
        .unwrap()
        .abilities
        .established_governor_gold_percent = 0;
    let gold = query::city_yields(&control.rules, &control.game, c).gold;
    // Merchant Republic adds 10 percentage points to the Displeased city's
    // -10% yield modifier, restoring the full 5 Gold from the Palace.
    assert_eq!(
        query::happiness(&control.rules, &control.game, c),
        c6_sim::city_economy::HappinessLevel::Displeased
    );
    assert_eq!(base, 450);
    assert_eq!(gold, base);
    assert_eq!(query::city_yields(&s.rules, &s.game, c).gold, 500);
}
#[test]
fn fascism_production_one_contribution_for_all_supported_unit_orders_and_no_price_effect() {
    let (mut s, c, _) = fixture(Ruleset::stock());
    neutral(&mut s);
    let price = query::purchase_cost(
        &s.rules,
        &s.game,
        PlayerId(0),
        c,
        &Production::Unit("warrior".into()),
        false,
    );
    adopt(&mut s, "fascism");
    assert_eq!(
        query::purchase_cost(
            &s.rules,
            &s.game,
            PlayerId(0),
            c,
            &Production::Unit("warrior".into()),
            false
        ),
        price
    );
    for key in [
        "warrior",
        "builder",
        "battering_ram",
        "missionary",
        "galley",
    ] {
        for order in c6_sim::formation_production::orders(key) {
            let rate = c6_sim::production_rules::adapter::unit_order_production_breakdown(
                &s.rules, &s.game, c, &order, 10000,
            )
            .unwrap();
            assert_eq!(rate.amount, 15000, "{order:?}");
            assert_eq!(
                rate.contributions
                    .iter()
                    .filter(|x| matches!(
                        x.source,
                        c6_sim::production_rules::ProductionRuleSource::Government(_)
                    ))
                    .count(),
                1
            );
        }
    }
    let mut alias = s.rules.governments["fascism"].clone();
    alias.name = "Installed Custom Government".into();
    alias.requirements = Default::default();
    Arc::make_mut(&mut s.rules)
        .governments
        .insert("custom".into(), alias);
    adopt(&mut s, "custom");
    assert_eq!(
        c6_sim::production_rules::adapter::unit_production_rate(
            &s.rules, &s.game, c, "warrior", 10000
        ),
        15000
    );
    Arc::make_mut(&mut s.rules)
        .governments
        .get_mut("custom")
        .unwrap()
        .abilities
        .unit_production_percent = 0;
    assert_eq!(
        c6_sim::production_rules::adapter::unit_production_rate(
            &s.rules, &s.game, c, "warrior", 10000
        ),
        10000
    );
}
#[test]
fn democracy_gold_purchase_advertisement_affordability_and_debit_and_theocracy_special_prices() {
    use c6_sim::engine::Currency;
    let (mut s, c, _) = fixture(Ruleset::stock());
    neutral(&mut s);
    s.game.units = Default::default();
    for (_, p) in s.game.players.iter_mut() {
        p.units.clear();
    }
    let item = Production::Unit("builder".into());
    let base = query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, false).unwrap();
    adopt(&mut s, "democracy");
    let cost = query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, false).unwrap();
    assert_eq!(cost, base * 85 / 100);
    let command = Command::Purchase {
        city: c,
        item: item.clone(),
        currency: Currency::Gold,
    };
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(cost - 1);
    let before = s.snapshot_json().unwrap();
    assert!(s.execute(PlayerId(0), command.clone()).is_err());
    assert_eq!(before, s.snapshot_json().unwrap());
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(cost);
    let view = s.player_view().unwrap();
    assert_eq!(
        view.assess_construction(c, &item, ConstructionMethod::Purchase(Currency::Gold))
            .unwrap()
            .purchase_cost,
        Some(cost)
    );
    assert!(view.allows(&command).unwrap());
    s.execute(PlayerId(0), command).unwrap();
    assert_eq!(s.game.players.get(PlayerId(0)).unwrap().gold.cents(), 0);
    assert!(
        s.game
            .units
            .iter()
            .any(|(_, u)| u.owner == PlayerId(0) && u.kind == "builder")
    );
    neutral(&mut s);
    let naturalist = culture::naturalist_cost(&s.rules, &s.game, PlayerId(0));
    let rock = c6_sim::rock_bands::purchase_cost(&s.rules, &s.game, PlayerId(0));
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(100_000);
    adopt(&mut s, "theocracy");
    assert_eq!(
        culture::naturalist_cost(&s.rules, &s.game, PlayerId(0)),
        naturalist * 85 / 100
    );
    assert_eq!(
        c6_sim::rock_bands::purchase_cost(&s.rules, &s.game, PlayerId(0)),
        rock * 85 / 100
    );
    assert!(!query::faith_purchase_allowed(
        &s.rules,
        &s.game,
        PlayerId(0),
        &Production::Unit("warrior".into())
    ));
    let center = s.game.cities.get(c).unwrap().plot;
    let chapel = district(&mut s, c, center, DistrictKind::GovernmentPlaza);
    s.game
        .districts
        .get_mut(chapel)
        .unwrap()
        .buildings
        .install("grand_masters_chapel".into());
    assert!(query::faith_purchase_allowed(
        &s.rules,
        &s.game,
        PlayerId(0),
        &Production::Unit("warrior".into())
    ));
    let mut control = paired(&s);
    Arc::make_mut(&mut control.rules)
        .governments
        .get_mut("theocracy")
        .unwrap()
        .abilities
        .faith_purchase_discount = 0;
    let warrior = Production::Unit("warrior".into());
    let normal = query::purchase_cost(
        &control.rules,
        &control.game,
        PlayerId(0),
        c,
        &warrior,
        true,
    )
    .unwrap();
    assert_eq!(
        query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &warrior, true).unwrap(),
        (normal * 85 / 100) / 500 * 500
    );
}
#[test]
fn grand_masters_chapel_quotes_follow_pillage_across_cities() {
    use c6_sim::engine::Currency;

    let (mut s, capital, plots) = fixture(Ruleset::stock());
    let actor = s.game.active_player;
    let other = s.game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: plots[1],
        population: 1,
        ..Default::default()
    });
    s.game.players.get_mut(actor).unwrap().cities.push(other);
    district(&mut s, other, plots[2], DistrictKind::Suguba);
    let chapel = district(&mut s, capital, plots[0], DistrictKind::GovernmentPlaza);
    s.game
        .districts
        .get_mut(chapel)
        .unwrap()
        .buildings
        .install("grand_masters_chapel".into());
    let item = Production::Unit("warrior".into());
    let base = s.rules.units["warrior"].cost * 2;
    s.game.players.get_mut(actor).unwrap().faith = base.into();

    for pillaged in [false, true] {
        s.game
            .districts
            .get_mut(chapel)
            .unwrap()
            .buildings
            .set_pillaged("grand_masters_chapel", pillaged);
        let view = s.player_view().unwrap();
        for (city, cost) in [(capital, base), (other, 6_000)] {
            let faith = view.assess_construction(
                city,
                &item,
                ConstructionMethod::Purchase(Currency::Faith),
            );
            if pillaged {
                assert!(faith.is_err());
            } else {
                assert_eq!(faith.unwrap().purchase_cost, Some(cost));
            }
            assert_eq!(
                (!pillaged).then_some(cost),
                query::purchase_cost(&s.rules, &s.game, actor, city, &item, true)
            );
            let gold = view
                .assess_construction(city, &item, ConstructionMethod::Purchase(Currency::Gold))
                .unwrap();
            assert_eq!(
                gold.purchase_cost,
                query::purchase_cost(&s.rules, &s.game, actor, city, &item, false)
            );
        }
    }
}

#[test]
fn online_stock_unit_and_building_faith_quotes_preserve_raw_remainders() {
    use c6_sim::{
        congress::{Enactment, Resolution, Side, Target},
        diplomacy::{CityState, CityStateCategory, CityStateIdentity},
        engine::Currency,
        religion::FaithBalance,
    };

    let (mut s, city, plots) = fixture(Ruleset::stock());
    let actor = s.game.active_player;
    s.game.systems.environment.speed_percent = 50;
    adopt(&mut s, "theocracy");
    let chapel = district(&mut s, city, plots[0], DistrictKind::GovernmentPlaza);
    s.game
        .districts
        .get_mut(chapel)
        .unwrap()
        .buildings
        .install("grand_masters_chapel".into());
    let state = s.game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    s.game.systems.diplomacy.city_states.insert(
        state,
        CityState {
            identity: CityStateIdentity::Other("valletta".into()),
            category: CityStateCategory::Militaristic,
            quests: Default::default(),
        },
    );
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .envoys
        .insert(state, 3);
    for (_, unit) in s.game.units.iter_mut() {
        if unit.owner == actor && unit.kind == "warrior" {
            unit.plot = plots[1];
        }
    }
    let center = s
        .game
        .cities
        .get(city)
        .unwrap()
        .districts
        .iter()
        .copied()
        .find(|&id| s.game.districts.get(id).unwrap().kind == DistrictKind::CityCenter)
        .unwrap();
    s.game
        .districts
        .get_mut(center)
        .unwrap()
        .buildings
        .remove("monument");
    s.game.systems.congress.active.push(Enactment {
        resolution: Resolution::MercenaryCompanies,
        side: Side::B,
        target: Target::Currency("faith".into()),
        expires: s.game.turn + 1,
    });
    assert_eq!(
        query::purchase_cost(
            &s.rules,
            &s.game,
            actor,
            city,
            &Production::Unit("warrior".into()),
            true,
        ),
        Some(1_500)
    );
    s.game.systems.congress.active.pop();

    for (item, expected) in [
        (Production::Unit("warrior".into()), 30),
        (Production::Building("monument".into()), 50),
    ] {
        let command = Command::Purchase {
            city,
            item: item.clone(),
            currency: Currency::Faith,
        };
        assert_eq!(
            query::purchase_cost(&s.rules, &s.game, actor, city, &item, true),
            Some(expected * 100)
        );
        s.game.players.get_mut(actor).unwrap().faith =
            FaithBalance::from_raw_q8(expected * 256 - 1);
        let before = s.snapshot_json().unwrap();
        assert!(!s.player_view().unwrap().allows(&command).unwrap());
        assert!(s.execute(actor, command.clone()).is_err());
        assert_eq!(s.snapshot_json().unwrap(), before);
        s.game.players.get_mut(actor).unwrap().faith =
            FaithBalance::from_raw_q8(expected * 256 + 1);
        assert_eq!(
            s.player_view()
                .unwrap()
                .assess_construction(city, &item, ConstructionMethod::Purchase(Currency::Faith))
                .unwrap()
                .purchase_cost,
            Some(expected * 100)
        );
        s.execute(actor, command).unwrap();
        assert_eq!(s.game.players.get(actor).unwrap().faith.raw_q8(), 1);
    }
}

#[test]
fn city_unit_prices_share_construction_and_research_progression() {
    use c6_sim::{engine::Currency, environment::Dedication, production};
    let (mut s, city, _) = fixture(Ruleset::stock());
    let actor = s.game.active_player;
    s.game.systems.environment.speed_percent = 50;
    let era = s.game.systems.environment.eras.entry(actor).or_default();
    era.age = Age::Golden;
    era.dedications.insert(Dedication::Monumentality);
    let builder = Production::Unit("builder".into());
    let cost = |s: &Simulator, item: &Production, faith| {
        query::purchase_cost(&s.rules, &s.game, actor, city, item, faith)
    };
    assert_eq!(cost(&s, &builder, true), Some(3_500));
    assert_eq!(
        cost(&s, &Production::Unit("settler".into()), true),
        Some(5_500)
    );
    s.game.players.get_mut(actor).unwrap().faith = 3_500.into();
    s.execute(
        actor,
        Command::Purchase {
            city,
            item: builder.clone(),
            currency: Currency::Faith,
        },
    )
    .unwrap();
    let unit = s
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == actor && unit.kind == "builder")
        .unwrap()
        .0;
    s.execute(actor, Command::DisbandUnit { unit }).unwrap();

    assert_eq!(cost(&s, &builder, false), Some(7_500));
    assert_eq!(
        query::production_cost_in_city(&s.rules, &s.game, city, &builder),
        Some(2_700)
    );
    s.execute(
        actor,
        Command::SetProduction {
            city,
            production: builder.clone(),
        },
    )
    .unwrap();
    production::add(&s.rules, &mut s.game, city, 2_700).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut vec![]
    ));
    assert_eq!(cost(&s, &builder, true), Some(4_000));
    assert_eq!(
        cost(&s, &Production::Unit("settler".into()), true),
        Some(5_500)
    );
    assert_eq!(
        s.game.players.get(actor).unwrap().unit_construction_counts[&"builder".into()],
        2
    );

    let technologies: Vec<_> = s
        .rules
        .technologies
        .keys()
        .take(s.rules.technologies.len().div_ceil(2))
        .cloned()
        .collect();
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(technologies);
    let trader = Production::Unit("trader".into());
    assert_eq!(
        query::production_cost_in_city(&s.rules, &s.game, city, &trader),
        Some(5_000)
    );
    assert_eq!(cost(&s, &trader, false), Some(20_000));
    assert_eq!(cost(&s, &trader, true), Some(10_000));
    assert_eq!(cost(&s, &Production::Unit("spy".into()), true), None);
}
#[test]
fn oligarchy_class_strength_installed_xp_and_real_attack() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    s.game.units = Default::default();
    for (_, player) in s.game.players.iter_mut() {
        player.units.clear();
    }
    let from = p[0];
    let to = s
        .game
        .board
        .neighbors(from)
        .into_iter()
        .find(|id| *id != s.game.cities.get(c).unwrap().plot)
        .unwrap();
    {
        let tile = s.game.board.get_mut(to).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        tile.feature = None;
    }
    s.game
        .diplomacy
        .relation_mut(PlayerId(0), PlayerId(1))
        .at_war = true;
    let attacker = add_unit(&mut s, PlayerId(0), from, "warrior");
    let defender = add_unit(&mut s, PlayerId(1), to, "warrior");
    let strength = query::unit_stats(&s.rules, &s.game, attacker)
        .unwrap()
        .melee;
    let mut control = paired(&s);
    adopt(&mut s, "oligarchy");
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, attacker)
            .unwrap()
            .melee,
        strength + 4
    );
    for (key, bonus) in [
        ("spearman", 4),
        ("galley", 4),
        ("archer", 0),
        ("horseman", 0),
    ] {
        let id = add_unit(&mut s, PlayerId(0), p[1], key);
        let stats = query::unit_stats(&s.rules, &s.game, id).unwrap().melee;
        let mut removed = paired(&s);
        Arc::make_mut(&mut removed.rules)
            .governments
            .get_mut("oligarchy")
            .unwrap()
            .abilities
            .unit_combat = None;
        assert_eq!(
            stats
                - query::unit_stats(&removed.rules, &removed.game, id)
                    .unwrap()
                    .melee,
            bonus
        );
        s.game.units.remove(id);
        s.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .units
            .retain(|u| *u != id);
    }
    // A 10 XP city encounter makes the 20% clause visible without floating-point rounding ambiguity.
    assert_eq!(
        c6_sim::tactics::experience_gain(
            &s.rules,
            &s.game,
            attacker,
            c6_sim::tactics::Experience::CityAttack {
                reduced_to_zero: true,
                already_zero: false,
                opponent: c6_sim::model::PlayerKind::Major,
            }
        ),
        12
    );
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    c6_sim::visibility::refresh_visibility(&control.rules, &mut control.game);
    let command = Command::Attack {
        mode: c6_sim::rules::AttackMode::Melee,
        attacker,
        target: c6_sim::engine::AttackTarget::Unit(defender),
    };
    s.execute(PlayerId(0), command.clone()).unwrap();
    control.execute(PlayerId(0), command).unwrap();
    assert!(s.game.units.get(defender).unwrap().hp < control.game.units.get(defender).unwrap().hp);
    Arc::make_mut(&mut s.rules)
        .governments
        .get_mut("oligarchy")
        .unwrap()
        .abilities
        .experience_percent = 0;
    assert_eq!(
        c6_sim::tactics::experience_gain(
            &s.rules,
            &s.game,
            attacker,
            c6_sim::tactics::Experience::CityAttack {
                reduced_to_zero: true,
                already_zero: false,
                opponent: c6_sim::model::PlayerKind::Major,
            }
        ),
        10
    );
}
#[test]
fn round_favor_uses_legacy_and_anarchy_through_snapshot_restore() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    let walls = district(&mut s, c, p[0], DistrictKind::CityCenter);
    s.game
        .districts
        .get_mut(walls)
        .unwrap()
        .buildings
        .install("renaissance_walls".into());
    adopt(&mut s, "monarchy");
    let initial = s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor;
    end(&mut s);
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        initial
    );
    end(&mut s);
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        initial + 4
    );
    // Legacy card preserves only wall clauses under a different government.
    adopt(&mut s, "democracy");
    s.game
        .systems
        .ordinary_content
        .legacy_cards
        .entry(PlayerId(0))
        .or_default()
        .insert("gov_monarchy".into());
    configuration_fixture::select(&mut s, PlayerId(0), &["gov_monarchy"]);
    let prior = s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor;
    end(&mut s);
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        prior
    );
    end(&mut s);
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        prior + 5
    );
    adopt(&mut s, "monarchy");
    assert!(s.game.players.get(PlayerId(0)).unwrap().in_anarchy());
    let before = s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor;
    let json = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    for _ in 0..6 {
        end(&mut s);
        end(&mut restored);
        assert_eq!(
            s.snapshot_json().unwrap(),
            restored.snapshot_json().unwrap()
        );
    }
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        before
    );
    assert!(!s.game.players.get(PlayerId(0)).unwrap().in_anarchy());
    end(&mut s);
    end(&mut s);
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        before + 4
    );
    let mut changed = (*s.rules).clone();
    changed
        .governments
        .get_mut("monarchy")
        .unwrap()
        .abilities
        .favor_per_turn = 99;
    assert!(Simulator::from_snapshot_json(Arc::new(changed), &json).is_err());
}
#[test]
fn alliance_favor_uses_round_start_level_and_active_term() {
    use c6_sim::systems::SystemCommand;

    let (mut sim, _, _) = fixture(Ruleset::stock());
    let first = PlayerId(0);
    let second = PlayerId(1);
    let key = Diplomacy::key(first, second);
    for (_, player) in sim.game.players.iter_mut() {
        player.civics.insert("civil_service".into());
        player.diplomatic_favor = 0;
    }
    sim.game.diplomacy.relation_mut(first, second).friendship = true;
    let terms = diplomacy::Terms {
        alliance: Some(diplomacy::AllianceKind::Economic),
        ..Default::default()
    };
    configuration_fixture::repair(&mut sim, first);
    sim.execute(
        first,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::Propose {
            target: second,
            give: terms.clone(),
            receive: terms,
            duration: 10,
        })),
    )
    .unwrap();
    end(&mut sim);
    configuration_fixture::repair(&mut sim, second);
    sim.execute(
        second,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::Respond {
            offer: 0,
            accept: true,
        })),
    )
    .unwrap();
    let alliance = sim.game.systems.diplomacy.alliances.get_mut(&key).unwrap();
    alliance.experience = 7_900;
    let favor = |sim: &Simulator| {
        [first, second].map(|actor| sim.game.players.get(actor).unwrap().diplomatic_favor)
    };
    assert_eq!(favor(&sim), [0, 0]);
    end(&mut sim);
    assert_eq!(favor(&sim), [2, 2]);
    let alliance = diplomacy::alliance(&sim.game, first, second).unwrap();
    assert_eq!(alliance.level(), 2);
    let expiry = alliance.until;

    end(&mut sim);
    assert_eq!(favor(&sim), [2, 2]);
    end(&mut sim);
    assert_eq!(favor(&sim), [4, 4]);
    while sim.game.turn < expiry {
        end(&mut sim);
        end(&mut sim);
    }
    assert!(diplomacy::alliance(&sim.game, first, second).is_none());
    assert_eq!(favor(&sim), [60, 60]);
    end(&mut sim);
    end(&mut sim);
    assert_eq!(favor(&sim), [60, 60]);
}
#[test]
fn installed_trade_alliance_influence_and_gpp_clauses_remove_without_fallback() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    adopt(&mut s, "democracy");
    let foreign = s.game.cities.insert(City {
        owner: PlayerId(1),
        plot: p[2],
        population: 1,
        ..Default::default()
    });
    let trader = add_unit(&mut s, PlayerId(0), p[0], "trader");
    let route = c6_sim::trade::TradeRoute {
        owner: PlayerId(0),
        origin: c,
        destination: foreign,
        trader,
        path: vec![],
        path_domains: vec![],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    };
    s.game.trade_routes.insert(route.clone());
    let ordinary = c6_sim::trade::route_yields(&s.rules, &s.game, &route);
    s.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(PlayerId(0), PlayerId(1)),
        diplomacy::Alliance {
            a: PlayerId(0),
            b: PlayerId(1),
            kind: diplomacy::AllianceKind::Military,
            experience: 0,
            until: 100,
            boost_elapsed: 0,
        },
    );
    let mut removed = paired(&s);
    Arc::make_mut(&mut removed.rules)
        .governments
        .get_mut("democracy")
        .unwrap()
        .abilities
        .friendly_trade_yields = Yields::ZERO;
    assert_eq!(
        c6_sim::trade::route_yields(&s.rules, &s.game, &route)
            - c6_sim::trade::route_yields(&removed.rules, &removed.game, &route),
        Yields {
            food: 400,
            production: 400,
            ..Yields::ZERO
        }
    );
    assert_eq!(
        c6_sim::trade::incoming_yields(&s.rules, &s.game, foreign)
            - c6_sim::trade::incoming_yields(&removed.rules, &removed.game, foreign),
        Yields {
            food: 400,
            production: 400,
            ..Yields::ZERO
        }
    );
    assert!(c6_sim::trade::route_yields(&s.rules, &s.game, &route).food >= ordinary.food + 400);
    Arc::make_mut(&mut removed.rules)
        .governments
        .get_mut("democracy")
        .unwrap()
        .abilities
        .alliance_points = 0;
    diplomacy::on_round(&s.rules, &mut s.game);
    diplomacy::on_round(&removed.rules, &mut removed.game);
    let key = Diplomacy::key(PlayerId(0), PlayerId(1));
    assert_eq!(
        s.game.systems.diplomacy.alliances[&key].experience
            - removed.game.systems.diplomacy.alliances[&key].experience,
        25
    );
    let (mut s, _, _) = fixture(Ruleset::stock());
    neutral(&mut s);
    adopt(&mut s, "monarchy");
    let mut removed = paired(&s);
    Arc::make_mut(&mut removed.rules)
        .governments
        .get_mut("monarchy")
        .unwrap()
        .abilities
        .influence_percent = 0;
    diplomacy::advance_envoy_influence(&s.rules, &mut s.game);
    diplomacy::advance_envoy_influence(&removed.rules, &mut removed.game);
    assert_eq!(s.game.systems.diplomacy.envoy_influence[&PlayerId(0)], 750);
    assert_eq!(
        removed.game.systems.diplomacy.envoy_influence[&PlayerId(0)],
        500
    );
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    let campus = district(&mut s, c, p[0], DistrictKind::Campus);
    s.game
        .districts
        .get_mut(campus)
        .unwrap()
        .buildings
        .install("library".into());
    adopt(&mut s, "classical_republic");
    let points = culture::great_people_points_per_turn(&s.rules, &s.game, PlayerId(0));
    let mut removed = paired(&s);
    Arc::make_mut(&mut removed.rules)
        .governments
        .get_mut("classical_republic")
        .unwrap()
        .abilities
        .great_people_percent = 0;
    let base = culture::great_people_points_per_turn(&removed.rules, &removed.game, PlayerId(0));
    assert_eq!(
        points[&culture::Class::Scientist],
        base[&culture::Class::Scientist] * 115 / 100
    );
}
#[test]
fn government_and_legacy_membership_stay_distinct() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    adopt(&mut s, "monarchy");
    let plaza = district(&mut s, c, p[0], DistrictKind::GovernmentPlaza);
    s.game
        .districts
        .get_mut(plaza)
        .unwrap()
        .buildings
        .install("ancestral_hall".into());
    {
        let player = s.game.players.get_mut(PlayerId(0)).unwrap();
        player.civics.insert("state_workforce".into());
        player.civics.insert("diplomatic_service".into());
    }
    Arc::make_mut(&mut s.rules)
        .buildings
        .get_mut("intelligence_agency")
        .unwrap()
        .cost = 1;
    order(
        &mut s,
        c,
        Production::Building("intelligence_agency".into()),
    );
    end(&mut s);
    end(&mut s);
    assert!(s.game.systems.ordinary_content.legacy_cards[&PlayerId(0)].contains("gov_monarchy"));
    assert!(
        s.execute(
            PlayerId(0),
            Command::SetPolicies {
                policies: vec!["gov_monarchy".into()]
            }
        )
        .is_err()
    );
    adopt(&mut s, "democracy");
    configuration_fixture::select(&mut s, PlayerId(0), &["gov_monarchy"]);
    assert!(
        s.execute(
            PlayerId(0),
            Command::SetPolicies {
                policies: vec!["gov_communism".into()]
            }
        )
        .is_err()
    );
    // A legacy definition contains no active-secondary purchase/rate clauses.
    for key in [
        "gov_theocracy",
        "gov_democracy",
        "gov_oligarchy",
        "gov_communism",
    ] {
        assert!(!s.rules.policies[key].effects.iter().any(|effect| matches!(
            effect,
            ordinary_content::PolicyEffect::BuilderPurchaseDiscount(_)
                | ordinary_content::PolicyEffect::Experience { .. }
        )));
    }
}
#[test]
fn purchase_composition_district_truth_and_debit_for_gold_and_faith() {
    use c6_sim::engine::Currency;
    for (government, governor, promotions, currency) in [
        (
            "democracy",
            "reyna",
            vec!["harbormaster", "tax_collector", "contractor"],
            Currency::Gold,
        ),
        (
            "theocracy",
            "moksha",
            vec!["grand_inquisitor", "laying_on_of_hands", "divine_architect"],
            Currency::Faith,
        ),
    ] {
        let (mut s, c, p) = fixture(Ruleset::stock());
        neutral(&mut s);
        adopt(&mut s, government);
        s.game.cities.get_mut(c).unwrap().population = 7;
        s.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .technologies
            .insert("writing".into());
        s.game.cities.get_mut(c).unwrap().governor = Some(governor.into());
        s.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .governors
            .push(Governor {
                kind: governor.into(),
                city: Some(c),
                established_turn: s.game.turn,
                promotions: promotions.into_iter().map(Into::into).collect(),
                ..Governor::default()
            });
        district(&mut s, c, p[0], DistrictKind::Suguba);
        let plot = p
            .into_iter()
            .find(|plot| {
                query::can_place_district(&s.rules, &s.game, c, *plot, DistrictKind::Campus).is_ok()
            })
            .unwrap();
        let item = Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: Default::default(),
        };
        let cost = query::purchase_cost(
            &s.rules,
            &s.game,
            PlayerId(0),
            c,
            &item,
            currency == Currency::Faith,
        )
        .unwrap();
        let construction = query::production_cost_in_city(&s.rules, &s.game, c, &item).unwrap();
        let expected = if currency == Currency::Gold {
            (construction / 100 * 4 * 65 / 100) / 5 * 500
        } else {
            (construction / 100 * 2 * 65 / 100) / 5 * 500
        };
        assert_eq!(cost, expected);
        {
            let player = s.game.players.get_mut(PlayerId(0)).unwrap();
            player.gold.set_cents(cost);
            player.faith = cost.into();
        }
        s.execute(
            PlayerId(0),
            Command::Purchase {
                city: c,
                item,
                currency,
            },
        )
        .unwrap();
        let player = s.game.players.get(PlayerId(0)).unwrap();
        assert_eq!(
            if currency == Currency::Gold {
                player.gold.cents()
            } else {
                player.faith.hundredths()
            },
            0
        );
        assert_eq!(
            s.game
                .districts
                .get(s.game.board.get(plot).unwrap().district.unwrap())
                .unwrap()
                .kind,
            DistrictKind::Campus
        );
    }
}
#[test]
fn congress_and_city_purchase_percent_stack_in_documented_stages() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    district(&mut s, c, p[0], DistrictKind::Suguba);
    let item = Production::Unit("warrior".into());
    let stock = query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, false).unwrap();
    adopt(&mut s, "democracy");
    s.game.systems.congress.active.push(Enactment {
        resolution: Resolution::MercenaryCompanies,
        side: Side::B,
        target: Target::Currency("gold".into()),
        expires: s.game.turn + 100,
    });
    let actual = query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, false).unwrap();
    // Existing Suguba 80%, then the government adds -15 percentage points;
    // Congress halves the unit base before that combined 65% stage.
    assert_eq!(actual, (stock * 100 / 80) * 50 / 100 * 65 / 100);
    let mut removed = paired(&s);
    Arc::make_mut(&mut removed.rules)
        .governments
        .get_mut("democracy")
        .unwrap()
        .abilities
        .gold_purchase_discount = 0;
    assert_eq!(
        query::purchase_cost(&removed.rules, &removed.game, PlayerId(0), c, &item, false).unwrap(),
        stock / 2
    );
}
#[test]
fn tier_favor_replaces_flat_upkeep_placeholder_including_chiefdom_and_tier_four() {
    for (key, favor) in [
        ("chiefdom", 0),
        ("digital_democracy", 4),
        ("synthetic_technocracy", 4),
        ("corporate_libertarianism", 4),
    ] {
        let (mut s, _, _) = fixture(Ruleset::stock());
        if key != "chiefdom" {
            neutral(&mut s);
            adopt(&mut s, key);
        }
        let before = s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor;
        end(&mut s);
        end(&mut s);
        assert_eq!(
            s.game.players.get(PlayerId(0)).unwrap().diplomatic_favor,
            before + favor,
            "{key}"
        );
    }
}
#[test]
fn theological_modifier_removal_has_no_named_fallback_and_fascist_weariness_is_installed() {
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(100_000);
    adopt(&mut s, "theocracy");
    s.game.units = Default::default();
    for (_, player) in s.game.players.iter_mut() {
        player.units.clear();
    }
    let from = p[0];
    let to = s
        .game
        .board
        .neighbors(from)
        .into_iter()
        .find(|id| *id != s.game.cities.get(c).unwrap().plot)
        .unwrap();
    {
        let tile = s.game.board.get_mut(to).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.hills = false;
    }
    let own = s.game.world.religions.insert(Religion {
        founder: PlayerId(0),
        name: "One".into(),
        ..Default::default()
    });
    let other = s.game.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Two".into(),
        ..Default::default()
    });
    let attacker = add_unit(&mut s, PlayerId(0), from, "apostle");
    let defender = add_unit(&mut s, PlayerId(1), to, "apostle");
    for (id, faith) in [(attacker, own), (defender, other)] {
        let u = s.game.units.get_mut(id).unwrap();
        u.religion = Some(faith);
        u.religious_strength = 110;
        u.charges = 3;
    }
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let mut removed = paired(&s);
    Arc::make_mut(&mut removed.rules)
        .governments
        .get_mut("theocracy")
        .unwrap()
        .modifiers
        .clear();
    let mut neutral_control = paired(&removed);
    neutral(&mut neutral_control);
    let command = Command::System(c6_sim::systems::SystemCommand::Religion(
        c6_sim::religion::Command::TheologicalCombat { attacker, defender },
    ));
    for sim in [&mut s, &mut removed, &mut neutral_control] {
        sim.execute(PlayerId(0), command.clone()).unwrap();
    }
    assert!(s.game.units.get(defender).unwrap().hp < removed.game.units.get(defender).unwrap().hp);
    assert_eq!(
        removed.game.units.get(defender).unwrap().hp,
        neutral_control.game.units.get(defender).unwrap().hp
    );
    assert_eq!(s.game.rng, removed.game.rng);
    let (mut s, _, _) = fixture(Ruleset::stock());
    neutral(&mut s);
    adopt(&mut s, "fascism");
    s.game
        .diplomacy
        .relation_mut(PlayerId(0), PlayerId(1))
        .at_war = true;
    let mut removed = paired(&s);
    Arc::make_mut(&mut removed.rules)
        .governments
        .get_mut("fascism")
        .unwrap()
        .abilities
        .war_weariness_percent = 0;
    diplomacy::record_combat(&s.rules, &mut s.game, PlayerId(0), PlayerId(1), true, false);
    diplomacy::record_combat(
        &removed.rules,
        &mut removed.game,
        PlayerId(0),
        PlayerId(1),
        true,
        false,
    );
    let actual: i32 = s.game.systems.diplomacy.weariness_by_war.values().sum();
    let base: i32 = removed
        .game
        .systems
        .diplomacy
        .weariness_by_war
        .values()
        .sum();
    assert_eq!(actual, base * 85 / 100);
    assert!(actual < base);
}
#[test]
fn theocracy_special_faith_purchases_debit_advertised_prices_and_preserve_rejected_rng() {
    use c6_sim::systems::SystemCommand;
    let (mut s, c, p) = fixture(Ruleset::stock());
    neutral(&mut s);
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(100_000);
    adopt(&mut s, "theocracy");
    s.game.units = Default::default();
    for (_, player) in s.game.players.iter_mut() {
        player.units.clear();
    }
    let faith = s.game.world.religions.insert(Religion {
        founder: PlayerId(0),
        name: "Faith".into(),
        ..Default::default()
    });
    c6_sim::religion::force_majority(&mut s.game, c, faith);
    s.game.players.get_mut(PlayerId(0)).unwrap().religion = Some(faith);
    let holy = district(&mut s, c, p[0], DistrictKind::HolySite);
    s.game
        .districts
        .get_mut(holy)
        .unwrap()
        .buildings
        .install("shrine".into());
    let item = Production::Unit("missionary".into());
    let cost = query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, true).unwrap();
    assert_eq!(cost, 12_500);
    s.game.players.get_mut(PlayerId(0)).unwrap().faith = cost.into();
    s.execute(
        PlayerId(0),
        Command::System(SystemCommand::Religion(
            c6_sim::religion::Command::Purchase {
                city: c,
                kind: "missionary".into(),
            },
        )),
    )
    .unwrap();
    assert_eq!(
        s.game.players.get(PlayerId(0)).unwrap().faith.hundredths(),
        0
    );
    assert!(s.game.units.iter().any(|(_, u)| u.kind == "missionary"));
    assert_eq!(
        s.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .unit_construction_counts[&"missionary".into()],
        1
    );
    assert_eq!(
        c6_sim::religion::purchase_cost(&s.rules, &s.game, c, "missionary").unwrap(),
        13_500
    );
    s.game.units = Default::default();
    s.game.players.get_mut(PlayerId(0)).unwrap().units.clear();
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .extend(["conservation".into(), "cold_war".into()]);
    district(&mut s, c, p[1], DistrictKind::Suguba);
    for rock in [false, true] {
        let item = Production::Unit(if rock { "rock_band" } else { "naturalist" }.into());
        let cost = query::purchase_cost(&s.rules, &s.game, PlayerId(0), c, &item, true).unwrap();
        assert_eq!(cost, 39_000);
        let command = if rock {
            Command::System(SystemCommand::RockBand(
                c6_sim::rock_bands::Command::Purchase {
                    city: c,
                    name: "Discounted".into(),
                },
            ))
        } else {
            Command::System(SystemCommand::Culture(
                culture::Command::PurchaseNaturalist { city: c },
            ))
        };
        s.game.players.get_mut(PlayerId(0)).unwrap().faith = (cost - 1).into();
        let before = s.snapshot_json().unwrap();
        assert!(s.execute(PlayerId(0), command.clone()).is_err());
        assert_eq!(s.snapshot_json().unwrap(), before);
        s.game.players.get_mut(PlayerId(0)).unwrap().faith = cost.into();
        s.execute(PlayerId(0), command).unwrap();
        assert_eq!(
            s.game.players.get(PlayerId(0)).unwrap().faith.hundredths(),
            0
        );
        assert!(
            s.game
                .units
                .iter()
                .any(|(_, u)| u.kind == if rock { "rock_band" } else { "naturalist" })
        );
        s.game.units = Default::default();
        s.game.players.get_mut(PlayerId(0)).unwrap().units.clear();
    }
}
