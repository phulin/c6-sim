//! Focused approximate currency-price regressions; no native-parity claim.
use c6_sim::model::DistrictKind;
use c6_sim::{
    civilization::CivilizationSelection,
    engine::{Command, Currency, Simulator},
    ids::{CityId, PlayerId},
    model::{District, Production, UnitFormation, UnitOrder},
    player_view::ConstructionMethod,
    production::ConstructionStatus,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game_with_roster},
};
use std::sync::Arc;

fn fixture() -> (Simulator, PlayerId, CityId) {
    fixture_with_city_states(0)
}

fn fixture_with_city_states(city_states: u32) -> (Simulator, PlayerId, CityId) {
    let mut rules = Ruleset::stock();
    rules.id = "authored_purchase_speed".into();
    rules.units.get_mut("scout").unwrap().gold_cost = 6_001;
    rules.units.get_mut("scout").unwrap().faith_cost = 3_001;
    rules.buildings.get_mut("market").unwrap().gold_cost = 12_001;
    rules.buildings.get_mut("market").unwrap().cost = 5_001;
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
        &["mali", "america"].map(|key| CivilizationSelection {
            civilization: key.into(),
            leader: rules.civilizations[key].default_leader.clone(),
        }),
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, found).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let plot = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|plot| sim.game.board.get(*plot).unwrap().district.is_none())
        .unwrap();
    let district = sim.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::Suguba,
        construction: ConstructionStatus::Complete,
        ..Default::default()
    });
    sim.game.board.get_mut(plot).unwrap().district = Some(district);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("currency".into());
    (sim, actor, city)
}

fn quoted(
    sim: &Simulator,
    actor: PlayerId,
    city: CityId,
    item: &Production,
    faith: bool,
) -> Option<i32> {
    query::purchase_cost(&sim.rules, &sim.game, actor, city, item, faith)
}

#[test]
fn ordinary_currencies_scale_after_existing_discounts_and_formation_rounding() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};
    let (mut sim, actor, city) = fixture();
    let scout = Production::Unit("scout".into());
    let corps = Production::Unit(UnitOrder::new("warrior", UnitFormation::CorpsOrFleet));
    let market = Production::Building("market".into());
    for currency in ["gold", "faith"] {
        sim.game.systems.congress.active.push(Enactment {
            resolution: Resolution::MercenaryCompanies,
            side: Side::B,
            target: Target::Currency(currency.into()),
            expires: 100,
        });
    }
    // Suguba is applied to every item; Congress also halves the military price
    // before formation multiplication and the city purchase modifier.
    let standard = [
        (scout.clone(), false, 2_400),
        (scout.clone(), true, 1_200),
        (market.clone(), false, 9_600),
        (market.clone(), true, 8_001),
        (
            corps.clone(),
            false,
            sim.rules.units["warrior"].gold_cost * 80 / 100,
        ),
    ];
    for speed in [0, 50, 67, 100, 150, 300] {
        sim.game.systems.environment.speed_percent = speed;
        let percent = if speed == 0 { 100 } else { speed as i32 };
        for (item, faith, price) in &standard {
            assert_eq!(
                quoted(&sim, actor, city, item, *faith),
                Some(price * percent / 100),
                "{speed}: {item:?}/{faith}"
            );
        }
    }
    // Unsupported currency paths remain unavailable at every speed.
    assert_eq!(
        quoted(
            &sim,
            actor,
            city,
            &Production::Building("monument".into()),
            true
        ),
        None
    );
    assert_eq!(
        quoted(
            &sim,
            actor,
            city,
            &Production::Project("campus_research_grants".into()),
            false
        ),
        None
    );
}

#[test]
fn discovery_and_checked_execution_use_the_scaled_quote_for_both_currencies() {
    for speed in [50, 67, 150, 300] {
        for faith in [false, true] {
            for item in [
                Production::Unit("scout".into()),
                Production::Building("market".into()),
            ] {
                let (mut sim, actor, city) = fixture();
                let home = sim.game.cities.get(city).unwrap();
                let reserve = home
                    .territory
                    .iter()
                    .copied()
                    .find(|&plot| {
                        plot != home.plot
                            && sim
                                .game
                                .board
                                .get(plot)
                                .is_some_and(c6_sim::query::is_passable_land)
                    })
                    .unwrap();
                for (_, unit) in sim.game.units.iter_mut() {
                    if unit.owner == actor && unit.kind == "warrior" && unit.plot == home.plot {
                        unit.plot = reserve;
                    }
                }
                sim.game.systems.environment.speed_percent = speed;
                let cost = quoted(&sim, actor, city, &item, faith).unwrap();
                let currency = if faith {
                    Currency::Faith
                } else {
                    Currency::Gold
                };
                let command = Command::Purchase {
                    city,
                    item: item.clone(),
                    currency,
                };
                let set_balance = |sim: &mut Simulator, amount| {
                    let player = sim.game.players.get_mut(actor).unwrap();
                    player.gold.set_cents(if faith { 0 } else { amount });
                    player.faith = (if faith { amount } else { 0 }).into();
                };
                let advertised =
                    |sim: &Simulator| sim.player_view().unwrap().allows(&command).unwrap();
                set_balance(&mut sim, cost - 1);
                assert!(!advertised(&sim), "{speed}/{faith}/{item:?}");
                let before = sim.snapshot_json().unwrap();
                assert!(sim.execute(actor, command.clone()).is_err());
                assert_eq!(sim.snapshot_json().unwrap(), before);
                set_balance(&mut sim, cost);
                assert!(
                    advertised(&sim),
                    "{speed}/{faith}/{item:?}: {:?}",
                    sim.validate(actor, &command)
                );
                let view = sim.player_view().unwrap();
                let purchase = view
                    .assess_construction(city, &item, ConstructionMethod::Purchase(currency))
                    .unwrap();
                assert_eq!(purchase.purchase_cost, Some(cost));
                sim.execute(actor, command).unwrap();
                let player = sim.game.players.get(actor).unwrap();
                assert_eq!(
                    if faith {
                        player.faith.hundredths()
                    } else {
                        player.gold.cents()
                    },
                    0
                );
            }
        }
    }
}

#[test]
fn special_faith_units_retain_their_dedicated_quotes() {
    let (mut sim, actor, city) = fixture();
    let religion = sim.game.world.religions.insert(c6_sim::model::Religion {
        founder: actor,
        name: "Purchase faith".into(),
        holy_city: Some(city),
        ..Default::default()
    });
    c6_sim::religion::force_majority(&mut sim.game, city, religion);
    assert!(c6_sim::religion::purchase_cost(&sim.rules, &sim.game, city, "missionary").is_some());
    for speed in [50, 67, 150, 300] {
        sim.game.systems.environment.speed_percent = speed;
        assert_eq!(
            quoted(
                &sim,
                actor,
                city,
                &Production::Unit("naturalist".into()),
                true
            ),
            Some(c6_sim::culture::naturalist_cost(
                &sim.rules, &sim.game, actor
            ))
        );
        assert_eq!(
            quoted(
                &sim,
                actor,
                city,
                &Production::Unit("rock_band".into()),
                true
            ),
            Some(c6_sim::rock_bands::purchase_cost(
                &sim.rules, &sim.game, actor
            ))
        );
        assert_eq!(
            quoted(
                &sim,
                actor,
                city,
                &Production::Unit("missionary".into()),
                true
            ),
            c6_sim::religion::purchase_cost(&sim.rules, &sim.game, city, "missionary")
        );
    }
}

#[test]
fn policy_modifiers_keep_their_order_with_congress_formations_and_speed() {
    use c6_sim::{
        congress::{Enactment, Resolution, Side, Target},
        ordinary_content::PolicyEffect,
    };
    let (mut sim, actor, city) = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    rules.units.get_mut("warrior").unwrap().gold_cost = 6_001;
    rules.units.get_mut("warrior").unwrap().faith_cost = 3_001;
    rules
        .policies
        .get_mut("god_king")
        .unwrap()
        .effects
        .push(PolicyEffect::UnitProductionCostPercent(50));
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civics.insert("code_of_laws".into());
    player.policies = ["god_king".into()].into();
    sim.game.systems.environment.speed_percent = 67;
    for currency in ["gold", "faith"] {
        sim.game.systems.congress.active.push(Enactment {
            resolution: Resolution::MercenaryCompanies,
            side: Side::B,
            target: Target::Currency(currency.into()),
            expires: 100,
        });
    }
    let corps = Production::Unit(UnitOrder::new("warrior", UnitFormation::CorpsOrFleet));
    assert_eq!(
        query::purchase_percent(&sim.rules, &sim.game, city, &corps, false),
        120
    );
    assert_eq!(quoted(&sim, actor, city, &corps, false), Some(4_824));
    assert_eq!(quoted(&sim, actor, city, &corps, true), Some(2_412));
}

#[test]
fn purchase_quotes_share_owner_terms_and_keep_each_city_discount() {
    use c6_sim::{
        congress::{Enactment, Resolution, Side, Target},
        diplomacy::{CityStateIdentity, city_state_definition},
        government::GovernmentPhase,
        ordinary_content::PolicyEffect,
    };
    let (mut sim, actor, city) = fixture_with_city_states(1);
    let (settler, previous) = sim
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.kind == "settler" && unit.owner != actor)
        .map(|(id, unit)| (id, unit.owner))
        .unwrap();
    sim.game
        .players
        .get_mut(previous)
        .unwrap()
        .units
        .retain(|id| *id != settler);
    sim.game.players.get_mut(actor).unwrap().units.push(settler);
    sim.game.units.get_mut(settler).unwrap().owner = actor;
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Second city".into(),
        },
    )
    .unwrap();
    let second = sim.game.players.get(actor).unwrap().cities[1];

    let city_state = *sim
        .game
        .systems
        .diplomacy
        .city_states
        .keys()
        .next()
        .unwrap();
    let definition = city_state_definition("ngazargamu").unwrap();
    let state = sim
        .game
        .systems
        .diplomacy
        .city_states
        .get_mut(&city_state)
        .unwrap();
    state.identity = CityStateIdentity::Other(definition.key.into());
    state.category = definition.category;
    let plot = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|plot| sim.game.board.get(*plot).unwrap().district.is_none())
        .unwrap();
    let mut encampment = District {
        city,
        plot,
        kind: DistrictKind::Encampment,
        ..Default::default()
    };
    encampment.buildings.install("barracks".into());
    let district = sim.game.districts.insert(encampment);
    sim.game.board.get_mut(plot).unwrap().district = Some(district);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);

    let rules = Arc::make_mut(&mut sim.rules);
    let government = &mut rules.governments.get_mut("chiefdom").unwrap().abilities;
    government.gold_purchase_discount = 15;
    government.faith_purchase_discount = 25;
    rules.policies.get_mut("god_king").unwrap().effects.extend([
        PolicyEffect::BuilderPurchaseDiscount(30),
        PolicyEffect::UnitProductionCostPercent(50),
        PolicyEffect::FaithCivilianPurchase,
    ]);
    let warrior = rules.units.get_mut("warrior").unwrap();
    warrior.gold_cost = 6_001;
    warrior.faith_cost = 3_001;
    let builder = rules.units.get_mut("builder").unwrap();
    builder.gold_cost = 6_001;
    builder.faith_cost = 0;
    builder.cost = 3_001;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.envoys.insert(city_state, 3);
    player.civics.insert("code_of_laws".into());
    player.policies.insert("god_king".into());
    sim.game.systems.environment.speed_percent = 67;
    for currency in ["gold", "faith"] {
        sim.game.systems.congress.active.push(Enactment {
            resolution: Resolution::MercenaryCompanies,
            side: Side::B,
            target: Target::Currency(currency.into()),
            expires: 100,
        });
    }

    let warrior = UnitOrder::from("warrior");
    let builder = UnitOrder::from("builder");
    let cases = [
        (
            Production::Unit(warrior),
            [
                (Some(1346), Some(522)),
                (Some(2552), Some(1125)),
                (Some(1206), Some(603)),
                (Some(2010), Some(1005)),
            ],
        ),
        (
            Production::Unit(builder),
            [
                (Some(2090), Some(1487)),
                (Some(3296), Some(2694)),
                (Some(3216), None),
                (Some(4020), None),
            ],
        ),
        (
            Production::Building("market".into()),
            [
                (Some(5226), Some(3685)),
                (Some(6834), Some(5025)),
                (Some(6432), Some(5360)),
                (Some(8040), Some(6701)),
            ],
        ),
    ];
    for (phase, anarchy) in [false, true].into_iter().enumerate() {
        if anarchy {
            sim.game.players.get_mut(actor).unwrap().government_phase = GovernmentPhase::Anarchy {
                remaining_owner_settlements: 1,
            };
        }
        for (location, city) in [city, second].into_iter().enumerate() {
            for (item, expected) in &cases {
                assert_eq!(
                    (
                        quoted(&sim, actor, city, item, false),
                        quoted(&sim, actor, city, item, true)
                    ),
                    expected[phase * 2 + location],
                    "{city:?} {item:?} {anarchy}"
                );
            }
        }
    }
}

#[test]
fn faith_building_permission_ignores_unrelated_custom_policy_amounts() {
    use c6_sim::ordinary_content::PolicyEffect;
    let (mut sim, actor, city) = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    rules.policies.get_mut("god_king").unwrap().effects.extend([
        PolicyEffect::BuilderPurchaseDiscount(i32::MIN),
        PolicyEffect::UnitProductionCostPercent(i32::MAX),
        PolicyEffect::UnitProductionCostPercent(1),
        PolicyEffect::FaithEntertainmentPurchase,
    ]);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civics.insert("code_of_laws".into());
    player.policies.insert("god_king".into());
    let arena = Production::Building("arena".into());
    assert!(query::faith_purchase_allowed(
        &sim.rules, &sim.game, actor, &arena
    ));
    assert_eq!(
        quoted(&sim, actor, city, &arena, true),
        Some(sim.rules.buildings["arena"].cost * 2 * 80 / 100)
    );
}

#[test]
fn scaled_quotes_clamp_safely_and_preserve_zero_discounts() {
    let (mut sim, actor, city) = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    rules.units.get_mut("scout").unwrap().gold_cost = i32::MAX;
    rules.buildings.get_mut("market").unwrap().gold_cost = i32::MAX;
    sim.game.systems.environment.speed_percent = 300;
    for item in [
        Production::Unit("scout".into()),
        Production::Building("market".into()),
    ] {
        assert_eq!(quoted(&sim, actor, city, &item, false), Some(i32::MAX));
    }
    // A full configured city purchase discount remains free at every speed.
    let rules = Arc::make_mut(&mut sim.rules);
    rules
        .policies
        .get_mut("god_king")
        .unwrap()
        .effects
        .push(c6_sim::ordinary_content::PolicyEffect::BuilderPurchaseDiscount(100));
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civics.insert("code_of_laws".into());
    player.policies = ["god_king".into()].into();
    assert_eq!(
        quoted(
            &sim,
            actor,
            city,
            &Production::Unit("builder".into()),
            false
        ),
        Some(0)
    );
}

#[test]
fn building_candidates_match_stock_and_authored_prices_in_both_catalog_modes() {
    use c6_sim::player_view::{ConstructionCategory, PlayerView};

    for key in ["market", "custom_quote_market"] {
        let (mut sim, actor, city) = fixture();
        let rules = Arc::make_mut(&mut sim.rules);
        if key == "market" {
            rules
                .buildings
                .insert(key.into(), Ruleset::stock().buildings[key].clone());
        } else {
            rules
                .buildings
                .insert(key.into(), rules.buildings["market"].clone());
        }
        let item = Production::Building(key.into());
        let gold = quoted(&sim, actor, city, &item, false).unwrap();
        let faith = quoted(&sim, actor, city, &item, true).unwrap();
        for balances in [(gold - 1, faith), (gold, faith - 1), (gold, faith)] {
            let player = sim.game.players.get_mut(actor).unwrap();
            player.gold.set_cents(balances.0);
            player.faith = balances.1.into();
            let offers = |view: &PlayerView<'_>| {
                [Currency::Gold, Currency::Faith].map(|currency| {
                    let method = ConstructionMethod::Purchase(currency);
                    let candidates = view
                        .construction_candidates(city, ConstructionCategory::Buildings, method)
                        .unwrap();
                    assert!(candidates.windows(2).all(|pair| matches!(
                        (&pair[0].0, &pair[1].0),
                        (Production::Building(a), Production::Building(b)) if a < b
                    )));
                    let offer = candidates.iter().find(|(candidate, _)| candidate == &item);
                    assert_eq!(
                        offer.map(|(_, choice)| choice.clone()),
                        view.assess_construction(city, &item, method).ok(),
                    );
                    offer.and_then(|(_, choice)| choice.purchase_cost)
                })
            };
            let expected = [
                (balances.0 == gold).then_some(gold),
                (balances.1 == faith).then_some(faith),
            ];
            assert_eq!(offers(&sim.player_view().unwrap()), expected);
            assert_eq!(
                offers(&sim.decision_session().player_view().unwrap()),
                expected
            );
        }
    }
}
