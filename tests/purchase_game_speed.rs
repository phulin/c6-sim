//! Focused approximate currency-price regressions; no native-parity claim.
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::UnitKind;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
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
    rules.units.get_mut(UnitKind::Scout).unwrap().gold_cost = 6_001;
    rules.units.get_mut(UnitKind::Scout).unwrap().faith_cost = 3_001;
    rules
        .buildings
        .get_mut(BuildingKind::Market)
        .unwrap()
        .gold_cost = 12_001;
    rules.buildings.get_mut(BuildingKind::Market).unwrap().cost = 5_001;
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
        &[CivilizationKind::Mali, CivilizationKind::America].map(|key| CivilizationSelection {
            civilization: key,
            leader: rules.civilizations[key].default_leader.unwrap(),
        }),
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let actor = sim.game.active_player;
    crate::founding::found_first_city(&mut sim, actor);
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
        .insert(TechnologyId::Currency);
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
fn discovery_and_checked_execution_use_the_scaled_quote_for_both_currencies() {
    for speed in [50, 67, 150, 300] {
        for faith in [false, true] {
            for item in [
                Production::Unit(UnitKind::Scout.into()),
                Production::Building(BuildingKind::Market),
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
                    if unit.owner == actor
                        && unit.kind == UnitKind::Warrior
                        && unit.plot == home.plot
                    {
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
    assert!(
        c6_sim::religion::purchase_cost(&sim.rules, &sim.game, city, UnitKind::Missionary)
            .is_some()
    );
    for (speed, expected) in [
        (50, [24_000, 24_000, 5_500]),
        (67, [32_000, 32_000, 8_000]),
        (150, [72_000, 72_000, 17_500]),
        (300, [144_000, 144_000, 36_000]),
    ] {
        sim.game.systems.environment.speed_percent = speed;
        for (kind, price) in [
            UnitKind::Naturalist,
            UnitKind::RockBand,
            UnitKind::Missionary,
        ]
        .into_iter()
        .zip(expected)
        {
            assert_eq!(
                quoted(&sim, actor, city, &Production::Unit(kind.into()), true),
                Some(price),
                "{kind}/{speed}"
            );
        }
    }
}

#[test]
fn policy_modifiers_keep_their_order_with_congress_formations_and_speed() {
    use c6_sim::{
        congress::{Enactment, Resolution, Side, Target},
        modifier::recipient::{Modifier, UnitModifier},
    };
    let (mut sim, actor, city) = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    rules.units.get_mut(UnitKind::Warrior).unwrap().gold_cost = 6_001;
    rules.units.get_mut(UnitKind::Warrior).unwrap().faith_cost = 3_001;
    rules
        .policies
        .get_mut(PolicyKind::GodKing)
        .unwrap()
        .modifiers
        .push(Modifier::Unit(UnitModifier::LandProductionCostPercent(50)));
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civics.insert(CivicId::CodeOfLaws);
    player.policies = [PolicyKind::GodKing].into();
    sim.game.systems.environment.speed_percent = 67;
    for currency in [Currency::Gold, Currency::Faith] {
        sim.game.systems.congress.active.push(Enactment {
            resolution: Resolution::MercenaryCompanies,
            side: Side::B,
            target: Target::Currency(currency.into()),
            expires: 100,
        });
    }
    let corps = Production::Unit(UnitOrder::new(
        UnitKind::Warrior,
        UnitFormation::CorpsOrFleet,
    ));
    assert_eq!(
        query::purchase_percent(&sim.rules, &sim.game, city, &corps, false),
        120
    );
    assert_eq!(quoted(&sim, actor, city, &corps, false), Some(12_500));
    assert_eq!(quoted(&sim, actor, city, &corps, true), Some(8_000));
}

#[test]
fn faith_building_permission_ignores_unrelated_custom_policy_amounts() {
    use c6_sim::modifier::recipient::{Modifier, PlayerModifier, UnitModifier};
    let (mut sim, actor, city) = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    rules
        .policies
        .get_mut(PolicyKind::GodKing)
        .unwrap()
        .modifiers
        .extend([
            Modifier::Unit(UnitModifier::BuilderPurchaseDiscountPercent(i32::MIN)),
            Modifier::Unit(UnitModifier::LandProductionCostPercent(i32::MAX)),
            Modifier::Unit(UnitModifier::LandProductionCostPercent(1)),
            Modifier::Player(PlayerModifier::FaithEntertainmentPurchase),
        ]);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civics.insert(CivicId::CodeOfLaws);
    player.policies.insert(PolicyKind::GodKing);
    let arena = Production::Building(BuildingKind::Arena);
    assert!(query::faith_purchase_allowed(
        &sim.rules, &sim.game, actor, &arena
    ));
    assert_eq!(
        quoted(&sim, actor, city, &arena, true),
        Some(sim.rules.buildings[BuildingKind::Arena].cost * 2 * 80 / 100)
    );
}

#[test]
fn building_candidates_match_stock_and_authored_prices_in_both_catalog_modes() {
    use c6_sim::player_view::{ConstructionCategory, PlayerView};

    for key in [BuildingKind::Market, BuildingKind::Granary] {
        let (mut sim, actor, city) = fixture();
        let rules = Arc::make_mut(&mut sim.rules);
        if key == BuildingKind::Market {
            rules
                .buildings
                .insert(key.into(), Ruleset::stock().buildings[key].clone());
        } else {
            rules
                .buildings
                .insert(key.into(), rules.buildings[BuildingKind::Market].clone());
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
