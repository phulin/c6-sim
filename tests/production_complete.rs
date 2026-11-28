use c6_sim::model::DistrictKind;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use super::owner_activation::next_activation;
use c6_sim::{
    engine::{Command, Simulator},
    ids::*,
    model::*,
    production::{self, ConstructionStatus, ProductionBank, ProductionInvestment},
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::{collections::BTreeMap, sync::Arc};

fn fixture() -> (Ruleset, Game, PlayerId, CityId) {
    fixture_for(Ruleset::stock())
}

fn fixture_for(rules: Ruleset) -> (Ruleset, Game, PlayerId, CityId) {
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let actor = sim.game.active_player;
    let command = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, command).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    (rules, sim.game, actor, city)
}

fn entry(item: Production, invested: i32) -> ProductionInvestment {
    ProductionInvestment {
        item,
        invested: invested.into(),
        completion_overflow: None,
        upfront_resources: BTreeMap::new(),
        pending_unit_carbon_payer: None,
        started_turn: 0,
    }
}

#[test]
fn switching_keeps_independent_investments_and_overflow_is_consumed_once() {
    let (rules, mut game, actor, city) = fixture();
    let scout = Production::Unit("scout".into());
    let builder = Production::Unit("builder".into());
    production::select(&rules, &mut game, city, scout.clone()).unwrap();
    production::add(&rules, &mut game, city, 123).unwrap();
    production::select(&rules, &mut game, city, builder.clone()).unwrap();
    production::add(&rules, &mut game, city, 456).unwrap();
    production::select(&rules, &mut game, city, scout.clone()).unwrap();
    assert_eq!(production::progress(&game, city), 123);
    assert_eq!(
        game.cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&builder),
        456
    );
    production::finish(&rules, &mut game, city, &scout, 100).unwrap();
    assert_eq!(game.cities.get(city).unwrap().production_bank.overflow, 23);
    assert!(production::finish(&rules, &mut game, city, &scout, 100).is_err());
    production::select(&rules, &mut game, city, builder.clone()).unwrap();
    assert_eq!(production::progress(&game, city), 456);
    assert!(production::select(&rules, &mut game, city, builder).is_err());
    assert_eq!(game.cities.get(city).unwrap().production_bank.overflow, 23);
    let base = c6_sim::query::city_yields(&rules, &game, city).production;
    let work = c6_sim::query::production_yield(&rules, &game, city, base + 23);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    next_activation(&mut sim, actor);
    assert_eq!(production::progress(&sim.game, city), 456 + work);
    assert_eq!(
        sim.game.cities.get(city).unwrap().production_bank.overflow,
        0
    );
}

#[test]
fn selection_reserves_stock_and_positive_work_resumes_without_charge() {
    let (rules, mut game, actor, city) = fixture();
    let key = c6_sim::civilization::replacement_for(
        &rules,
        game.players.get(actor).unwrap(),
        c6_sim::civilization::ContentKind::Unit,
        "swordsman",
    )
    .to_owned();
    // Unlock this owner's actual unit without researching its later hard stop.
    let definition = &rules.units[&key];
    let player = game.players.get_mut(actor).unwrap();
    player
        .technologies
        .extend(definition.requirements.technology.clone());
    player.civics.extend(definition.requirements.civic.clone());
    let target = Production::Unit(key.clone().into());
    game.players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("iron".into(), 0);
    let before = serde_json::to_string(&game).unwrap();
    assert!(production::select(&rules, &mut game, city, target.clone()).is_err());
    assert_eq!(serde_json::to_string(&game).unwrap(), before);
    let payment = c6_sim::unit_economy::acquisition_cost(&rules.units[&key], 100).unwrap();
    game.players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(payment.resource.clone(), payment.amount);
    let reserve = |game: &Game| {
        let player = game.players.get(actor).unwrap();
        (
            player.resources[&payment.resource],
            player.reserved_resources[&payment.resource],
        )
    };
    production::select(&rules, &mut game, city, target.clone()).unwrap();
    assert_eq!(reserve(&game), (payment.amount, payment.amount));
    production::select(&rules, &mut game, city, Production::Unit("scout".into())).unwrap();
    assert_eq!(reserve(&game), (payment.amount, 0));
    production::select(&rules, &mut game, city, target.clone()).unwrap();
    production::add(&rules, &mut game, city, 100).unwrap();
    assert_eq!(reserve(&game), (0, 0));
    production::select(&rules, &mut game, city, Production::Unit("scout".into())).unwrap();
    production::select(&rules, &mut game, city, target).unwrap();
    production::add(&rules, &mut game, city, 100).unwrap();
    assert_eq!(production::progress(&game, city), 200);
    assert_eq!(reserve(&game), (0, 0));
}

#[test]
fn placed_district_has_identity_locked_quote_and_cannot_move() {
    let (rules, mut game, actor, city) = fixture();
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("writing".into());
    let plot = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|plot| {
            c6_sim::query::can_place_district(&rules, &game, city, *plot, DistrictKind::Campus)
                .is_ok()
        })
        .unwrap();
    let target = Production::District {
        kind: DistrictKind::Campus,
        plot,
        layout: Default::default(),
    };
    let cost = c6_sim::query::production_cost_in_city(&rules, &game, city, &target).unwrap();
    production::select(&rules, &mut game, city, target.clone()).unwrap();
    let id = game.board.get(plot).unwrap().district.unwrap();
    assert_eq!(
        game.districts.get(id).unwrap().construction,
        ConstructionStatus::Placed
    );
    assert!(!production::district_operational(
        game.districts.get(id).unwrap()
    ));
    production::select(&rules, &mut game, city, Production::Unit("scout".into())).unwrap();
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(rules.technologies.keys().cloned());
    assert_eq!(
        c6_sim::query::production_cost_in_city(&rules, &game, city, &target),
        Some(cost)
    );
    production::select(&rules, &mut game, city, target.clone()).unwrap();
    assert_eq!(game.board.get(plot).unwrap().district, Some(id));
    assert_eq!(game.districts.get(id).unwrap().construction_cost, cost);
    let other = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| *p != plot && *p != game.cities.get(city).unwrap().plot)
        .unwrap();
    assert!(
        production::select(
            &rules,
            &mut game,
            city,
            Production::District {
                kind: DistrictKind::Campus,
                plot: other,
                layout: Default::default()
            }
        )
        .is_err()
    );
    production::validate_state(&rules, &game).unwrap();
    production::add(&rules, &mut game, city, cost).unwrap();
    let mut trace = Vec::new();
    assert!(c6_sim::engine::complete_city_production(
        &rules, &mut game, city, &mut trace
    ));
    assert_eq!(game.board.get(plot).unwrap().district, Some(id));
    assert!(production::district_operational(
        game.districts.get(id).unwrap()
    ));
    assert!(!c6_sim::engine::complete_city_production(
        &rules, &mut game, city, &mut trace
    ));
    game.districts.get_mut(id).unwrap().pillaged = true;
    let repair = Production::Repair(c6_sim::tactics::RepairTarget::District(id));
    let repair_cost = (cost.saturating_add(3) / 4).max(1);
    assert_eq!(
        c6_sim::query::production_cost_in_city(&rules, &game, city, &repair),
        Some(repair_cost)
    );
    production::select(&rules, &mut game, city, repair).unwrap();
    production::add(&rules, &mut game, city, repair_cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &rules, &mut game, city, &mut trace
    ));
    assert!(production::district_operational(
        game.districts.get(id).unwrap()
    ));
}

fn fallout_repair_fixture() -> (Simulator, PlayerId, CityId, DistrictId, PlotId) {
    let (rules, mut game, actor, city) = fixture();
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("writing".into());
    let plot = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            c6_sim::query::can_place_district(&rules, &game, city, plot, DistrictKind::Campus)
                .is_ok()
        })
        .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    fund_order(
        &mut sim,
        actor,
        city,
        Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: Default::default(),
        },
    );
    next_activation(&mut sim, actor);
    let district = sim.game.board.get(plot).unwrap().district.unwrap();
    fund_order(
        &mut sim,
        actor,
        city,
        Production::Building("library".into()),
    );
    next_activation(&mut sim, actor);
    (sim, actor, city, district, plot)
}

fn fund_order(sim: &mut Simulator, actor: PlayerId, city: CityId, item: Production) {
    let cost = c6_sim::query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: item,
        },
    )
    .unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
}

fn contaminate(game: &mut Game, plot: PlotId, until: u32) {
    game.systems.air.fallout.insert(plot, until);
    let hazard = game.systems.environment.hazards.entry(plot).or_default();
    hazard.fallout_until = until;
    hazard.drought_until = until;
}

#[test]
fn queued_district_repair_clears_fallout_on_completion() {
    use c6_sim::{air, environment, production::QueueEdit, query, tactics::RepairTarget};

    let (mut sim, actor, city, district, plot) = fallout_repair_fixture();
    let neighbor = sim.game.board.neighbors(plot)[0];
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    let repair = Production::Repair(RepairTarget::District(district));
    fund_order(&mut sim, actor, city, Production::Unit("scout".into()));
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append {
                item: repair.clone(),
            },
        },
    )
    .unwrap();
    let until = sim.game.turn + 30;
    contaminate(&mut sim.game, plot, until);
    contaminate(&mut sim.game, neighbor, until);
    assert!(
        sim.validate(
            actor,
            &Command::SetProduction {
                city,
                production: repair.clone(),
            },
        )
        .unwrap_err()
        .to_string()
        .contains("contaminated by fallout")
    );

    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    next_activation(&mut sim, actor);
    assert_eq!(
        sim.game.cities.get(city).unwrap().production,
        Some(repair.clone())
    );
    assert!(sim.game.districts.get(district).unwrap().pillaged);
    assert_eq!(sim.game.systems.air.fallout[&plot], until);
    assert!(environment::has_fallout(&sim.game, plot));
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &repair).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    next_activation(&mut sim, actor);

    assert!(!sim.game.districts.get(district).unwrap().pillaged);
    assert!(!air::fallout_at(&sim.game, plot));
    assert!(!sim.game.systems.air.fallout.contains_key(&plot));
    let hazards = &sim.game.systems.environment.hazards;
    assert_eq!(hazards[&plot].fallout_until, 0);
    assert_eq!(hazards[&plot].drought_until, until);
    assert_eq!(sim.game.systems.air.fallout[&neighbor], until);
    assert_eq!(hazards[&neighbor].fallout_until, until);
}

#[test]
fn fallout_pops_underfunded_and_waiting_building_repairs() {
    use c6_sim::{environment, production::QueueEdit, tactics::RepairTarget};

    let (sim, actor, city, district, plot) = fallout_repair_fixture();
    let repair = Production::Repair(RepairTarget::Building {
        district,
        building: "library".into(),
    });
    let next_order = Production::Building("monument".into());
    let append = |item| Command::EditProductionQueue {
        city,
        edit: QueueEdit::Append { item },
    };
    let until = sim.game.turn + 30;
    for waiting in [false, true] {
        let mut sim = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
        sim.game
            .districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged("library", true);
        if waiting {
            fund_order(&mut sim, actor, city, Production::Unit("scout".into()));
            sim.execute(actor, append(repair.clone())).unwrap();
        } else {
            sim.execute(
                actor,
                Command::SetProduction {
                    city,
                    production: repair.clone(),
                },
            )
            .unwrap();
            production::add(&sim.rules, &mut sim.game, city, 123).unwrap();
        }
        sim.execute(actor, append(next_order.clone())).unwrap();
        let bank = &mut sim.game.cities.get_mut(city).unwrap().production_bank;
        bank.overflow = 41.into();
        contaminate(&mut sim.game, plot, until);
        next_activation(&mut sim, actor);

        let c = sim.game.cities.get(city).unwrap();
        assert_eq!(c.production.as_ref(), Some(&next_order));
        assert!(c.production_bank.queue.is_empty());
        if !waiting {
            assert_eq!(c.production_bank.invested(&repair), 123);
            assert!(c.production_bank.invested(&next_order) > 41);
            assert_eq!(c.production_bank.overflow, 0);
        }
        assert!(
            sim.game
                .districts
                .get(district)
                .unwrap()
                .buildings
                .is_pillaged("library")
        );
        assert_eq!(sim.game.systems.air.fallout[&plot], until);
        assert!(environment::has_fallout(&sim.game, plot));
    }
}

#[test]
fn district_purchase_uses_the_advertised_placed_site_and_current_quote() {
    use c6_sim::{engine::Currency, query};

    let (rules, mut game, actor, city) = fixture();
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.insert("writing".into());
    player.governors.push(Governor {
        kind: "reyna".into(),
        city: Some(city),
        promotions: [
            "harbormaster".into(),
            "tax_collector".into(),
            "contractor".into(),
        ]
        .into(),
        established_turn: game.turn,
        ..Governor::default()
    });
    game.cities.get_mut(city).unwrap().governor = Some("reyna".into());
    c6_sim::district_pricing::refresh(&rules, &mut game, actor);
    let plot = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|plot| {
            query::can_place_district(&rules, &game, city, *plot, DistrictKind::Campus).is_ok()
        })
        .unwrap();
    let item = Production::District {
        kind: DistrictKind::Campus,
        plot,
        layout: Default::default(),
    };
    production::select(&rules, &mut game, city, item.clone()).unwrap();
    let site = game.board.get(plot).unwrap().district.unwrap();
    let locked_cost = game.districts.get(site).unwrap().construction_cost;
    let other = Production::Unit("scout".into());
    production::select(&rules, &mut game, city, other.clone()).unwrap();

    let player = game.players.get_mut(actor).unwrap();
    player
        .technologies
        .extend(rules.technologies.keys().cloned());
    // Directly completing this track also consumes any setup boost investments.
    player.research = Default::default();
    c6_sim::district_pricing::refresh(&rules, &mut game, actor);
    let current =
        c6_sim::city_economy::district_cost(&rules, &game, city, DistrictKind::Campus).unwrap();
    assert!(current > locked_cost);
    let charge = current * 4 / 500 * 500;
    game.players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(charge + 7);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let command = Command::Purchase {
        city,
        item: item.clone(),
        currency: Currency::Gold,
    };
    let view = sim.player_view().unwrap();
    assert!(view.allows(&command).unwrap());
    assert_eq!(
        view.assess_construction(
            city,
            &item,
            c6_sim::player_view::ConstructionMethod::Purchase(Currency::Gold),
        )
        .unwrap()
        .purchase_cost,
        Some(charge),
    );
    sim.execute(actor, command).unwrap();

    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 7);
    assert_eq!(sim.game.board.get(plot).unwrap().district, Some(site));
    let district = sim.game.districts.get(site).unwrap();
    assert_eq!(district.construction, ConstructionStatus::Complete);
    assert_eq!(district.construction_cost, locked_cost);
    let city = sim.game.cities.get(city).unwrap();
    assert_eq!(city.production, Some(other));
    assert!(city.production_bank.investment(&item).is_none());
}

#[test]
fn new_district_faith_purchase_uses_the_operational_suguba_discount() {
    use c6_sim::{engine::Currency, query};

    let (rules, mut game, actor, city) = fixture();
    let player = game.players.get_mut(actor).unwrap();
    player.civilization = "mali".into();
    player.leader = "mansa_musa".into();
    player
        .technologies
        .extend(["writing".into(), "currency".into()]);
    player.governors.push(Governor {
        kind: "moksha".into(),
        city: Some(city),
        promotions: [
            "laying_on_of_hands".into(),
            "citadel_of_god".into(),
            "divine_architect".into(),
        ]
        .into(),
        established_turn: game.turn,
        ..Governor::default()
    });
    let c = game.cities.get_mut(city).unwrap();
    c.governor = Some("moksha".into());
    let old_population = c.population;
    c.population = 4;
    c6_sim::religion::on_population_changed(&mut game, city, old_population);
    let open_plot = |game: &Game, kind| {
        game.cities
            .get(city)
            .unwrap()
            .territory
            .iter()
            .copied()
            .find(|plot| query::can_place_district(&rules, game, city, *plot, kind).is_ok())
            .unwrap()
    };
    let suguba_plot = open_plot(&game, DistrictKind::Suguba);
    let suguba = Production::District {
        kind: DistrictKind::Suguba,
        plot: suguba_plot,
        layout: Default::default(),
    };
    production::select(&rules, &mut game, city, suguba.clone()).unwrap();
    let cost = query::production_cost_in_city(&rules, &game, city, &suguba).unwrap();
    production::add(&rules, &mut game, city, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &rules,
        &mut game,
        city,
        &mut vec![]
    ));
    let suguba = game.board.get(suguba_plot).unwrap().district.unwrap();

    let plot = open_plot(&game, DistrictKind::Campus);
    let item = Production::District {
        kind: DistrictKind::Campus,
        plot,
        layout: Default::default(),
    };
    let construction_cost = query::production_cost_in_city(&rules, &game, city, &item).unwrap();
    let charge = (construction_cost / 100 * 2 * 80 / 100) / 5 * 500;
    game.players.get_mut(actor).unwrap().faith = charge.into();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let command = Command::Purchase {
        city,
        item,
        currency: Currency::Faith,
    };
    sim.game.districts.get_mut(suguba).unwrap().pillaged = true;
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
    assert!(sim.validate(actor, &command).is_err());
    sim.game.districts.get_mut(suguba).unwrap().pillaged = false;
    assert!(sim.player_view().unwrap().allows(&command).unwrap());
    assert!(sim.game.board.get(plot).unwrap().district.is_none());
    sim.execute(actor, command).unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().faith.hundredths(), 0);
    let id = sim.game.board.get(plot).unwrap().district.unwrap();
    let district = sim.game.districts.get(id).unwrap();
    assert_eq!(district.construction, ConstructionStatus::Complete);
    assert_eq!(district.construction_cost, construction_cost);
}

#[test]
fn unique_grants_clear_only_matching_investment_but_unit_purchase_retains_training() {
    let (_, mut game, _, city) = fixture();
    let scout = Production::Unit("scout".into());
    let monument = Production::Building("monument".into());
    let c = game.cities.get_mut(city).unwrap();
    c.production = Some(monument.clone());
    c.production_bank.investments = vec![entry(scout.clone(), 90), entry(monument.clone(), 80)];
    production::acquisition_completed(&mut game, city, &scout);
    assert_eq!(
        game.cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&scout),
        90
    );
    production::acquisition_completed(&mut game, city, &monument);
    let c = game.cities.get(city).unwrap();
    assert!(c.production.is_none());
    assert!(c.production_bank.investment(&monument).is_none());
    assert_eq!(c.production_bank.invested(&scout), 90);
}

#[test]
fn wonder_race_refund_is_once_and_includes_switched_away_target() {
    let (_, mut game, _, city) = fixture();
    let wonder = Production::Wonder {
        kind: "pyramids".into(),
        plot: PlotId(0),
        layout: Default::default(),
    };
    let c = game.cities.get_mut(city).unwrap();
    c.production = Some(Production::Unit("scout".into()));
    c.production_bank.investments = vec![
        entry(wonder.clone(), 101),
        entry(Production::Unit("scout".into()), 12),
    ];
    // Another city's completion invalidates the same wonder at a different plot.
    production::acquisition_completed(
        &mut game,
        CityId(u32::MAX),
        &Production::Wonder {
            kind: "pyramids".into(),
            plot: PlotId(1),
            layout: Default::default(),
        },
    );
    assert_eq!(game.cities.get(city).unwrap().production_bank.overflow, 50);
    assert!(
        game.cities
            .get(city)
            .unwrap()
            .production_bank
            .investment(&wonder)
            .is_none()
    );
    production::acquisition_completed(
        &mut game,
        CityId(u32::MAX),
        &Production::Wonder {
            kind: "pyramids".into(),
            plot: PlotId(1),
            layout: Default::default(),
        },
    );
    assert_eq!(game.cities.get(city).unwrap().production_bank.overflow, 50);
}

#[test]
fn authored_snapshot_preserves_investment_work_after_city_transfer() {
    let mut rules = Ruleset::stock();
    rules.id = "authored-production-transfer".into();
    let (rules, mut game, actor, city) = fixture_for(rules);
    let recipient = game.players.ids().find(|&id| id != actor).unwrap();
    production::select(&rules, &mut game, city, Production::Unit("scout".into())).unwrap();
    production::add(&rules, &mut game, city, 321).unwrap();
    c6_sim::engine::transfer_city(&rules, &mut game, city, recipient).unwrap();
    assert!(game.cities.get(city).unwrap().production.is_none());
    let sim = Simulator::new(Arc::new(rules), game).unwrap();
    let json = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    assert_eq!(
        restored
            .game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&Production::Unit("scout".into())),
        321
    );
}

#[test]
fn bank_allows_signed_unit_work_and_rejects_negative_buildings_and_duplicates() {
    let unit = Production::Unit("scout".into());
    let mut bank = ProductionBank::default();
    assert!(bank.credit(None, -1).is_err());
    bank.investments.push(entry(unit.clone(), -1));
    assert!(bank.validate().is_ok());
    bank.investments
        .push(entry(Production::Building("monument".into()), -1));
    assert!(bank.validate().is_err());
    bank.investments.pop();
    bank.investments.push(entry(unit, 2));
    assert!(bank.validate().is_err());
}

#[test]
fn authored_blocked_deployment_preserves_ready_investment_until_a_slot_opens() {
    let mut rules = Ruleset::stock();
    rules.id = "authored_deployment".into();
    let (rules, mut game, actor, city) = fixture_for(rules);
    let target = Production::Unit("scout".into());
    production::select(&rules, &mut game, city, target.clone()).unwrap();
    let cost = c6_sim::query::production_cost_in_city(&rules, &game, city, &target).unwrap();
    production::add(&rules, &mut game, city, cost + 17).unwrap();
    let center = game.cities.get(city).unwrap().plot;
    let blockers: Vec<_> = std::iter::once(center)
        .chain(game.board.neighbors(center))
        .map(|plot| {
            game.units.insert(Unit {
                owner: actor,
                kind: "warrior".into(),
                plot,
                hp: 100,
                ..Default::default()
            })
        })
        .collect();
    let mut trace = Vec::new();
    let before = serde_json::to_string(&game).unwrap();
    assert!(!c6_sim::engine::complete_city_production(
        &rules, &mut game, city, &mut trace
    ));
    assert_eq!(serde_json::to_string(&game).unwrap(), before);
    for id in blockers {
        game.units.remove(id);
    }
    assert!(c6_sim::engine::complete_city_production(
        &rules, &mut game, city, &mut trace
    ));
    assert!(!c6_sim::engine::complete_city_production(
        &rules, &mut game, city, &mut trace
    ));
    assert_eq!(game.cities.get(city).unwrap().production_bank.overflow, 17);
}

#[test]
fn continuous_process_has_no_investment_and_preserves_overflow() {
    let (mut rules, mut game, _, city) = fixture();
    rules.projects.insert(
        "test_process".into(),
        c6_sim::rules::ProjectDef {
            process: Some(c6_sim::rules::ProjectProcess::Gold),
            ..Default::default()
        },
    );
    let process = Production::Project("test_process".into());
    production::add(&rules, &mut game, city, 26).unwrap();
    production::select(&rules, &mut game, city, process.clone()).unwrap();
    let c = game.cities.get(city).unwrap();
    assert_eq!(c.production.as_ref(), Some(&process));
    assert!(c.production_bank.investments.is_empty());
    assert_eq!(c.production_bank.overflow, 26);
    production::validate_state(&rules, &game).unwrap();
}

#[test]
fn sea_rise_releases_destroyed_site_and_matching_order() {
    let (rules, mut game, actor, city) = fixture();
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("writing".into());
    let plot = game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| {
            c6_sim::query::can_place_district(&rules, &game, city, *p, DistrictKind::Campus).is_ok()
        })
        .unwrap();
    let district = Production::District {
        kind: DistrictKind::Campus,
        plot,
        layout: Default::default(),
    };
    production::select(&rules, &mut game, city, district.clone()).unwrap();
    let id = game.board.get(plot).unwrap().district.unwrap();
    production::add(&rules, &mut game, city, 100).unwrap();
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .lowland = Some(1);
    // Use the same calibrated climate scale for both sea rise thresholds.
    let climate = &mut game.systems.environment;
    climate.co2_per_point = 250_000;
    vegetation_fixture::neutral_climate(&mut game);
    game.world.co2 = 750_000;
    c6_sim::environment::on_round(&rules, &mut game);
    assert!(game.systems.environment.hazards[&plot].flooded);
    assert!(!game.districts.get(id).unwrap().pillaged);
    assert_eq!(production::progress(&game, city), 100);
    game.world.co2 = 1_250_000;
    c6_sim::environment::on_round(&rules, &mut game);
    assert!(game.systems.environment.hazards[&plot].submerged);
    assert!(!game.districts.contains(id));
    let c = game.cities.get(city).unwrap();
    assert!(c.production.is_none());
    assert!(c.production_bank.investment(&district).is_none());
    production::validate_state(&rules, &game).unwrap();
}

#[test]
fn owner_activation_migrates_an_unlocked_unit_and_pays_for_the_successor() {
    let (rules, mut game, actor, city) = fixture();
    let target = c6_sim::civilization::replacement_for(
        &rules,
        game.players.get(actor).unwrap(),
        c6_sim::civilization::ContentKind::Unit,
        "swordsman",
    )
    .to_owned();
    let payment = c6_sim::unit_economy::acquisition_cost(&rules.units[&target], 100).unwrap();
    let player = game.players.get_mut(actor).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let warrior = Production::Unit("warrior".into());
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: warrior.clone(),
        },
    )
    .unwrap();
    production::add(&sim.rules, &mut sim.game, city, 101).unwrap();
    let requirements = &sim.rules.units[&target].requirements;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.extend(requirements.technology.clone());
    player.civics.extend(requirements.civic.clone());
    player
        .resources
        .insert(payment.resource.clone(), payment.amount);
    next_activation(&mut sim, actor);
    let c = sim.game.cities.get(city).unwrap();
    let successor = Production::Unit(target.into());
    assert_eq!(c.production.as_ref(), Some(&successor));
    let source_work = c.production_bank.invested(&warrior);
    assert!(source_work < 0);
    let investment = c.production_bank.investment(&successor).unwrap();
    assert_eq!(investment.invested, 101 - source_work);
    assert_eq!(game_stock(&sim.game, actor, &payment.resource), (0, 0));
}

#[test]
fn capture_releases_the_live_quote_under_the_outgoing_governor() {
    let (rules, mut game, actor, city) = fixture();
    let recipient = game.players.ids().find(|&id| id != actor).unwrap();
    let kind = c6_sim::civilization::replacement_for(
        &rules,
        game.players.get(actor).unwrap(),
        c6_sim::civilization::ContentKind::Unit,
        "swordsman",
    );
    let definition = &rules.units[kind];
    let payment = c6_sim::unit_economy::acquisition_cost(definition, 100).unwrap();
    let discounted = c6_sim::unit_economy::acquisition_cost(definition, 20)
        .unwrap()
        .amount;
    let p = game.players.get_mut(actor).unwrap();
    p.technologies
        .extend(definition.requirements.technology.clone());
    p.civics.extend(definition.requirements.civic.clone());
    p.resources.insert(payment.resource.clone(), payment.amount);
    let unit = Production::Unit(kind.into());
    production::select(&rules, &mut game, city, unit.clone()).unwrap();
    game.players
        .get_mut(actor)
        .unwrap()
        .governors
        .push(Governor {
            kind: "magnus".into(),
            promotions: ["black_marketeer".into()].into(),
            city: Some(city),
            established_turn: game.turn,
            ..Default::default()
        });
    let recipient_balance = game_stock(&game, recipient, &payment.resource);
    c6_sim::engine::transfer_city(&rules, &mut game, city, recipient).unwrap();
    assert_eq!(
        game_stock(&game, actor, &payment.resource),
        (payment.amount, payment.amount - discounted)
    );
    assert_eq!(
        game_stock(&game, recipient, &payment.resource),
        recipient_balance
    );
    let city_state = game.cities.get(city).unwrap();
    assert!(city_state.production.is_none());
    assert_eq!(city_state.owner, recipient);
    assert_eq!(city_state.production_bank.invested(&unit), 0);
}

#[test]
fn first_updater_uses_the_live_discount_and_zero_work_can_repeat_the_charge() {
    for initially_discounted in [false, true] {
        let (rules, mut game, actor, city) = fixture();
        let kind = c6_sim::civilization::replacement_for(
            &rules,
            game.players.get(actor).unwrap(),
            c6_sim::civilization::ContentKind::Unit,
            "swordsman",
        );
        let definition = &rules.units[kind];
        let payment = c6_sim::unit_economy::acquisition_cost(definition, 100).unwrap();
        let discounted = c6_sim::unit_economy::acquisition_cost(definition, 20)
            .unwrap()
            .amount;
        let (booked, live) = if initially_discounted {
            (discounted, payment.amount)
        } else {
            (payment.amount, discounted)
        };
        let p = game.players.get_mut(actor).unwrap();
        p.technologies
            .extend(definition.requirements.technology.clone());
        p.civics.extend(definition.requirements.civic.clone());
        p.resources.insert(payment.resource.clone(), booked);
        p.governors.push(Governor {
            kind: "magnus".into(),
            promotions: ["black_marketeer".into()].into(),
            city: initially_discounted.then_some(city),
            established_turn: game.turn,
            ..Default::default()
        });
        production::select(&rules, &mut game, city, Production::Unit(kind.into())).unwrap();
        game.players.get_mut(actor).unwrap().governors[0].city =
            (!initially_discounted).then_some(city);
        assert_eq!(
            game_stock(&game, actor, &payment.resource),
            (booked, booked)
        );
        for (update, work) in [(1, 0), (2, 1), (2, 1)] {
            production::add(&rules, &mut game, city, work).unwrap();
            let remaining = (booked - update * live).max(0);
            assert_eq!(
                game_stock(&game, actor, &payment.resource),
                (remaining, remaining)
            );
        }
        assert_eq!(production::progress(&game, city), 2);
    }
}

fn game_stock(game: &Game, actor: PlayerId, resource: &str) -> (i32, i32) {
    let player = game.players.get(actor).unwrap();
    (
        player.resources.get(resource).copied().unwrap_or(0),
        player
            .reserved_resources
            .get(resource)
            .copied()
            .unwrap_or(0),
    )
}
