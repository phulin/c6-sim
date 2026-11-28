//! Public-rule Dockyard scenarios in the approximate simulator; no native parity claim.
use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use super::owner_activation::next_activation;
use c6_sim::{
    civilization::{self},
    engine::{self, Command, Currency, Simulator},
    hex::Board,
    ids::*,
    model::*,
    production::{self, ConstructionStatus},
    query,
    rules::Ruleset,
    setup::{self, GameConfig},
    systems::SystemCommand,
    tactics,
};
use std::sync::Arc;

fn fixture() -> (Simulator, CityId, DistrictId) {
    fixture_for("eleanor")
}
fn fixture_for(leader: &str) -> (Simulator, CityId, DistrictId) {
    let rules = Ruleset::stock();
    let mut g = setup::new_game_with_roster(
        &rules,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
        &[
            civilization::CivilizationSelection {
                civilization: "england".into(),
                leader: leader.into(),
            },
            civilization::CivilizationSelection {
                civilization: "rome".into(),
                leader: "trajan".into(),
            },
        ],
    )
    .unwrap();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    g.board = Board::new(
        12,
        12,
        false,
        Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        },
    );
    g.units = Default::default();
    g.systems.geography = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
    }
    let actor = PlayerId(0);
    let plot = PlotId(65);
    let city = g.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        population: 6,
        hp: 200,
        loyalty: 100,
        ..Default::default()
    });
    let center = g.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::CityCenter,
        ..Default::default()
    });
    let territory: std::collections::BTreeSet<_> = (0..g.board.plots.len())
        .map(|p| PlotId(p as u32))
        .filter(|p| g.board.distance(plot, *p).is_some_and(|d| d <= 3))
        .collect();
    for id in &territory {
        g.board.get_mut(*id).unwrap().owner = Some(actor);
    }
    g.board.get_mut(plot).unwrap().city = Some(city);
    g.board.get_mut(plot).unwrap().district = Some(center);
    let c = g.cities.get_mut(city).unwrap();
    c.territory = territory;
    c.districts.push(center);
    let p = g.players.get_mut(actor).unwrap();
    p.cities.push(city);
    p.capital = Some(city);
    p.gold.set_cents(10_000_000);
    p.technologies
        .extend(["sailing", "celestial_navigation", "shipbuilding"].map(str::to_owned));
    p.resources.insert("horses".into(), 1000);
    p.visible.extend((0..144).map(PlotId));
    p.discovered.extend((0..144).map(PlotId));
    c6_sim::visibility::refresh_visibility(&rules, &mut g);
    let water = g.board.neighbors(plot);
    for id in water {
        g.board.get_mut(id).unwrap().terrain = Terrain::Coast;
    }
    c6_sim::visibility::refresh_visibility(&rules, &mut g);
    let mut sim = Simulator::new(Arc::new(rules), g).unwrap();
    let site = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| {
            sim.game.players.get(actor).unwrap().visible.contains(p)
                && query::can_place_district(
                    &sim.rules,
                    &sim.game,
                    city,
                    *p,
                    DistrictKind::RoyalNavyDockyard,
                )
                .is_ok()
        })
        .unwrap();
    let dockyard = Production::District {
        kind: DistrictKind::RoyalNavyDockyard,
        plot: site,
        layout: Default::default(),
    };
    if leader == "victoria" {
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: dockyard,
            },
        )
        .unwrap();
        // Preseed the construction investment; normal activation settlement owns completion.
        production::add(&sim.rules, &mut sim.game, city, 1_000_000).unwrap();
        sim.execute(
            actor,
            Command::ChooseResearch {
                technology: "pottery".into(),
            },
        )
        .unwrap();
        next_activation(&mut sim, actor);
    } else {
        build(&mut sim, city, dockyard);
    }
    let district = sim.game.board.get(site).unwrap().district.unwrap();
    (sim, city, district)
}
fn build(sim: &mut Simulator, city: CityId, item: Production) {
    sim.execute(
        PlayerId(0),
        Command::SetProduction {
            city,
            production: item,
        },
    )
    .unwrap();
    production::add(&sim.rules, &mut sim.game, city, 1_000_000).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
}
fn train(sim: &mut Simulator, city: CityId, kind: &str, purchase: bool) -> UnitId {
    let old: std::collections::BTreeSet<_> = sim.game.units.ids().collect();
    if purchase {
        sim.execute(
            PlayerId(0),
            Command::Purchase {
                city,
                item: Production::Unit(kind.into()),
                currency: Currency::Gold,
            },
        )
        .unwrap();
    } else {
        build(sim, city, Production::Unit(kind.into()));
    }
    sim.game.units.ids().find(|id| !old.contains(id)).unwrap()
}
fn movement(sim: &Simulator, id: UnitId) -> c6_sim::MovementPoints {
    query::unit_stats(&sim.rules, &sim.game, id)
        .unwrap()
        .movement
}
#[test]
fn ships_train_from_production_and_purchase_including_carriers_not_land() {
    for purchased in [false, true] {
        for kind in ["galley", "aircraft_carrier", "warrior"] {
            let (mut sim, city, _) = fixture();
            let mut rules = (*sim.rules).clone();
            rules.units.get_mut(kind).unwrap().requirements = Default::default();
            sim.rules = Arc::new(rules);
            let id = train(&mut sim, city, kind, purchased);
            let bonus = i32::from(kind != "warrior");
            assert_eq!(
                sim.game.units.get(id).unwrap().training_movement_bonus(),
                bonus
            );
            assert_eq!(
                movement(&sim, id),
                c6_sim::MovementPoints::from_whole(sim.rules.units[kind].movement + bonus)
            );
        }
    }
}

fn dockyard_with_promotion_sources() -> (Simulator, CityId, DistrictId) {
    use c6_sim::diplomacy::{self, Alliance, AllianceKind, GovernorKind};

    let (mut sim, city, dockyard) = fixture();
    let actor = sim.game.active_player;
    let ally = PlayerId(1);
    sim.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(actor, ally),
        Alliance {
            a: actor,
            b: ally,
            kind: AllianceKind::Military,
            experience: 24_000,
            until: sim.game.turn + 30,
            boost_elapsed: 0,
        },
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .governors
        .push(Governor {
            kind: GovernorKind::Victor.into(),
            city: Some(city),
            promotions: ["garrison_commander".into(), "embrasure".into()]
                .into_iter()
                .collect(),
            ..Default::default()
        });
    sim.game.cities.get_mut(city).unwrap().governor = Some("victor".into());
    assert!(diplomacy::alliance_free_promotion(&sim.game, actor));
    assert_eq!(diplomacy::trained_unit_experience(&sim.game, city), 15);
    (sim, city, dockyard)
}

#[test]
fn stock_ship_keeps_dockyard_training_when_production_cannot_place_it() {
    let (mut sim, city, dockyard) = dockyard_with_promotion_sources();
    let actor = sim.game.active_player;
    let site = sim.game.districts.get(dockyard).unwrap().plot;
    let first = train(&mut sim, city, "galley", false);
    let base_movement = sim.rules.units["galley"].movement;
    let first_ship = sim.game.units.get(first).unwrap();
    assert_eq!(first_ship.experience, 15);
    assert_eq!(first_ship.training_movement_bonus(), 1);
    let placed_initial_movement = first_ship.movement;
    assert_eq!(tactics::free_promotion_count(&sim.game, first), 0);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .overflow = 0.into();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.remove("shipbuilding");
    let harbor = sim.game.districts.get_mut(dockyard).unwrap();
    for building in ["lighthouse", "shipyard", "seaport"] {
        harbor.buildings.install(building.into());
    }
    let item = Production::Unit("galley".into());
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    let next = Production::Building("monument".into());
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: production::QueueEdit::Append { item: next.clone() },
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost + 100).unwrap();
    // Keep the Dockyard as the factory's selected site, then make it impassable.
    let city_center = sim.game.cities.get(city).unwrap().plot;
    sim.game.units.get_mut(first).unwrap().plot = city_center;
    sim.game.board.get_mut(site).unwrap().feature = Some(Feature::Ice);
    let mut events = Vec::new();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut events,
    ));
    assert!(
        events
            .iter()
            .any(|event| event.contains("completed galley"))
    );
    let home = sim.game.cities.get(city).unwrap();
    assert_eq!(home.production.as_ref(), Some(&next));
    assert!(home.production_bank.investment(&item).is_none());
    assert_eq!(home.production_bank.overflow, 100);
    let player = sim.game.players.get(actor).unwrap();
    assert!(player.boosted_techs.contains("shipbuilding"));

    let view = sim.player_view().unwrap();
    let (id, registration) = view.owned_unplaced_units().next().unwrap();
    assert_eq!(registration.kind, "galley");
    assert_eq!(
        registration.movement,
        Some(c6_sim::MovementPoints::from_whole(base_movement))
    );
    assert_eq!(registration.attacks_remaining, Some(1));
    assert_eq!(view.owned_unplaced_units().count(), 1);
    assert!(view.owned_unit(id).is_none());
    sim.game.board.get_mut(site).unwrap().feature = None;
    let saved: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let unit = &saved["game"]["units"]["unplaced"][id.0.to_string()];
    assert!(unit.get("plot").is_none());
    assert_eq!(unit["training"]["promotion_progress"]["experience"], 15);
    assert_eq!(unit["training"]["promotion_progress"]["promotion_level"], 0);
    assert_eq!(
        unit["training"]["permanent_abilities"],
        serde_json::json!({
            "LighthouseExperience": 25,
            "ShipyardExperience": 25,
            "SeaportExperience": 25,
            "RoyalNavyDockyardMovement": 1,
        }),
    );
    let mut restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &saved.to_string()).unwrap();
    let promote = Command::System(SystemCommand::Tactics(tactics::Command::Promote {
        unit: id,
        promotion: "helmsman".into(),
    }));
    let view = restored.player_view().unwrap();
    assert!(view.allows(&promote).unwrap());
    assert!(view.action_space().unwrap().contains(&promote));
    restored.execute(actor, promote).unwrap();
    let view = restored.player_view().unwrap();
    assert_eq!(
        view.owned_unplaced_unit(id).unwrap().movement,
        Some(c6_sim::MovementPoints::ZERO)
    );
    assert_eq!(view.promotion_options(id).count(), 0);
    restored.game.districts.get_mut(dockyard).unwrap().pillaged = true;
    next_activation(&mut restored, actor);
    let view = restored.player_view().unwrap();
    assert_eq!(
        view.owned_unplaced_unit(id).unwrap().movement,
        Some(c6_sim::MovementPoints::from_whole(base_movement + 2))
    );
    assert_eq!(view.promotion_options(id).count(), 0);
    assert_eq!(
        placed_initial_movement,
        c6_sim::MovementPoints::from_whole(base_movement)
    );
    assert_eq!(
        restored.game.units.get(first).unwrap().movement,
        c6_sim::MovementPoints::from_whole(base_movement + 1)
    );
}

#[test]
fn stock_ship_keeps_dockyard_training_when_purchase_cannot_place_it() {
    let (mut sim, city, dockyard) = dockyard_with_promotion_sources();
    let actor = sim.game.active_player;
    let placed = train(&mut sim, city, "galley", true);
    let unit = sim.game.units.get(placed).unwrap();
    assert_eq!(unit.experience, 15);
    assert_eq!(unit.movement, c6_sim::MovementPoints::ZERO);
    assert_eq!(unit.attacks_remaining, 1);

    let site = sim.game.districts.get(dockyard).unwrap().plot;
    let city_center = sim.game.cities.get(city).unwrap().plot;
    sim.game.units.get_mut(placed).unwrap().plot = city_center;
    sim.game.board.get_mut(site).unwrap().feature = Some(Feature::Ice);
    let district = sim.game.districts.get_mut(dockyard).unwrap();
    district.buildings.install("lighthouse".into());
    let item = Production::Unit("galley".into());
    let gold = sim.game.players.get(actor).unwrap().gold.cents();
    let cost = query::purchase_cost(&sim.rules, &sim.game, actor, city, &item, false).unwrap();
    sim.execute(
        actor,
        Command::Purchase {
            city,
            item,
            currency: Currency::Gold,
        },
    )
    .unwrap();
    sim.game.board.get_mut(site).unwrap().feature = None;
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents(),
        gold - cost
    );

    let view = sim.player_view().unwrap();
    let (id, unit) = view.owned_unplaced_units().next().unwrap();
    assert_eq!(unit.kind, "galley");
    assert_eq!(unit.movement, Some(c6_sim::MovementPoints::ZERO));
    assert_eq!(unit.attacks_remaining, Some(1));
    let saved = serde_json::to_value(&sim.game).unwrap();
    assert_eq!(
        saved["units"]["unplaced"][id.0.to_string()]["training"]["permanent_abilities"]["LighthouseExperience"],
        25
    );
    let promote = Command::System(SystemCommand::Tactics(tactics::Command::Promote {
        unit: id,
        promotion: "helmsman".into(),
    }));
    assert!(!view.allows(&promote).unwrap());
    assert!(sim.validate(actor, &promote).is_err());
    next_activation(&mut sim, actor);
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.owned_unplaced_unit(id).unwrap().movement,
        Some(c6_sim::MovementPoints::from_whole(
            sim.rules.units["galley"].movement + 1
        ))
    );
    assert!(view.allows(&promote).unwrap());
    sim.execute(actor, promote).unwrap();
}

#[test]
fn operation_conversion_and_custom_definition_control_future_training() {
    let (mut sim, city, district) = fixture();
    let trained = train(&mut sim, city, "galley", false);
    for (pillaged, construction) in [
        (true, ConstructionStatus::Complete),
        (false, ConstructionStatus::Placed),
    ] {
        let d = sim.game.districts.get_mut(district).unwrap();
        d.pillaged = pillaged;
        d.construction = construction;
        assert_eq!(
            tactics::training_movement_bonus(&sim.rules, &sim.game, city, "galley"),
            0
        );
        assert_eq!(
            sim.game
                .units
                .get(trained)
                .unwrap()
                .training_movement_bonus(),
            1
        );
    }
    let d = sim.game.districts.get_mut(district).unwrap();
    d.pillaged = true;
    d.construction = ConstructionStatus::Complete;
    build(
        &mut sim,
        city,
        Production::Repair(tactics::RepairTarget::District(district)),
    );
    assert_eq!(
        tactics::training_movement_bonus(&sim.rules, &sim.game, city, "galley"),
        1
    );
    engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(1)).unwrap();
    engine::transfer_unit(&sim.rules, &mut sim.game, trained, PlayerId(1)).unwrap();
    assert_eq!(
        sim.game.districts.get(district).unwrap().kind,
        DistrictKind::Harbor
    );
    assert_eq!(
        tactics::training_movement_bonus(&sim.rules, &sim.game, city, "galley"),
        0
    );
    let mut rules = (*sim.rules).clone();
    let mut custom = rules.districts[DistrictKind::RoyalNavyDockyard].clone();
    custom.naval_training_movement = 2;
    rules.districts.insert(DistrictKind::Harbor, custom);
    sim.game.districts.get_mut(district).unwrap().kind = DistrictKind::Harbor;
    assert_eq!(
        tactics::training_movement_bonus(&rules, &sim.game, city, "galley"),
        2
    );
    sim.game.districts.get_mut(district).unwrap().kind = DistrictKind::Cothon;
    assert_eq!(
        tactics::training_movement_bonus(&rules, &sim.game, city, "galley"),
        0
    );
    assert_eq!(
        sim.game
            .units
            .get(trained)
            .unwrap()
            .training_movement_bonus(),
        1
    );
}
#[test]
fn loyalty_uses_city_continent_current_capital_operation_capture_and_snapshot() {
    use c6_sim::{diplomacy, geography::ContinentId};
    let (mut sim, city, district) = fixture();
    let capital_plot = PlotId(0);
    let capital = sim.game.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: capital_plot,
        population: 1,
        hp: 200,
        loyalty: 100,
        ..Default::default()
    });
    let center = sim.game.districts.insert(District {
        city: capital,
        plot: capital_plot,
        kind: DistrictKind::CityCenter,
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(capital)
        .unwrap()
        .districts
        .push(center);
    sim.game
        .cities
        .get_mut(capital)
        .unwrap()
        .territory
        .insert(capital_plot);
    let tile = sim.game.board.get_mut(capital_plot).unwrap();
    tile.owner = Some(PlayerId(0));
    tile.city = Some(capital);
    tile.district = Some(center);
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .cities
        .push(capital);
    sim.game.players.get_mut(PlayerId(0)).unwrap().capital = Some(capital);
    let city_plot = sim.game.cities.get(city).unwrap().plot;
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .capital_identity = Some(c6_sim::capital::CapitalIdentity {
        first_founded_plot: city_plot,
        domination_city: city,
    });
    sim.game
        .systems
        .geography
        .continents
        .insert(capital_plot, ContinentId(0));
    sim.game
        .systems
        .geography
        .continents
        .insert(city_plot, ContinentId(1));
    sim.game
        .systems
        .geography
        .continent_names
        .insert(ContinentId(0), "Home".into());
    sim.game
        .systems
        .geography
        .continent_names
        .insert(ContinentId(1), "Colony".into());
    // A water district can have no continent; the physical city determines loyalty.
    let before = sim.snapshot_json().unwrap();
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).districts,
        4
    );
    assert_eq!(before, sim.snapshot_json().unwrap());
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    assert_eq!(
        diplomacy::loyalty_breakdown(&restored.rules, &restored.game, city).districts,
        4
    );
    let mut control = sim.game.clone();
    control.districts.get_mut(district).unwrap().pillaged = true;
    sim.game.cities.get_mut(city).unwrap().loyalty = 40;
    control.cities.get_mut(city).unwrap().loyalty = 40;
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    diplomacy::settle_city_loyalty(&sim.rules, &mut control, city);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty,
        control.cities.get(city).unwrap().loyalty + 4
    );
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).districts,
        0
    );
    sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Complete;
    sim.game.players.get_mut(PlayerId(0)).unwrap().capital = Some(city);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).districts,
        0
    );
    engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(1)).unwrap();
    engine::transfer_city(&sim.rules, &mut sim.game, capital, PlayerId(1)).unwrap();
    sim.game.players.get_mut(PlayerId(1)).unwrap().capital = Some(capital);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).districts,
        0
    );
    let mut rules = (*sim.rules).clone();
    let mut port = rules.districts[DistrictKind::RoyalNavyDockyard].clone();
    port.foreign_continent_loyalty = 7;
    rules.districts.insert(DistrictKind::Harbor, port);
    sim.game.districts.get_mut(district).unwrap().kind = DistrictKind::Harbor;
    assert_eq!(
        diplomacy::loyalty_breakdown(&rules, &sim.game, city).districts,
        7
    );
    sim.game.systems.geography.continents.remove(&city_plot);
    assert_eq!(
        diplomacy::loyalty_breakdown(&rules, &sim.game, city).districts,
        0
    );
}
#[test]
fn instruction_survives_upgrade_merge_and_activation_without_stacking() {
    let (mut sim, city, district) = fixture();
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    let survivor = train(&mut sim, city, "galley", false);
    sim.game.districts.get_mut(district).unwrap().pillaged = false;
    let consumed = train(&mut sim, city, "galley", true);
    let site = sim.game.districts.get(district).unwrap().plot;
    sim.game.units.get_mut(survivor).unwrap().plot = site;
    sim.game.units.get_mut(consumed).unwrap().plot = sim.game.board.neighbors(site)[0];
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .insert("nationalism".into());
    configuration_fixture::repair(&mut sim, PlayerId(0));
    sim.execute(
        PlayerId(0),
        Command::System(SystemCommand::Tactics(tactics::Command::FormFormation {
            unit: survivor,
            other: consumed,
        })),
    )
    .unwrap();
    assert_eq!(
        sim.game
            .units
            .get(survivor)
            .unwrap()
            .training_movement_bonus(),
        1
    );
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("cartography".into());
    sim.game.units.get_mut(survivor).unwrap().movement = c6_sim::MovementPoints::from_whole(5);
    let survivor = upgrade_replacement::upgrade(&mut sim, PlayerId(0), survivor);
    assert_eq!(sim.game.units.get(survivor).unwrap().kind, "caravel");
    assert_eq!(
        sim.game
            .units
            .get(survivor)
            .unwrap()
            .training_movement_bonus(),
        1
    );
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(movement(&sim, survivor), movement(&restored, survivor));
    sim.game.units.get_mut(survivor).unwrap().movement = c6_sim::MovementPoints::ZERO;
    sim.execute(
        PlayerId(0),
        Command::SetProduction {
            city,
            production: Production::Unit("caravel".into()),
        },
    )
    .unwrap();
    for actor in [PlayerId(0), PlayerId(1)] {
        sim.execute(
            actor,
            Command::ChooseResearch {
                technology: "pottery".into(),
            },
        )
        .unwrap();
        sim.execute(actor, Command::EndTurn).unwrap();
    }
    let free_cities = sim
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(
        sim.game.units.get(survivor).unwrap().movement,
        movement(&sim, survivor)
    );
}
fn grant_unit(sim: &mut Simulator, city: CityId, kind: &str) -> UnitId {
    let mut rules = (*sim.rules).clone();
    rules.wonders.insert(
        WonderKind::GreatLibrary,
        c6_sim::rules::WonderDef {
            grants: vec![c6_sim::ordinary_content::WonderGrant::Unit(kind.into(), 1)],
            ..Default::default()
        },
    );
    let plot = sim.game.cities.get(city).unwrap().plot;
    c6_sim::ordinary_content::on_event(
        &rules,
        &mut sim.game,
        &engine::GameEvent::ProductionCompleted {
            actor: PlayerId(0),
            city,
            item: Production::Wonder {
                kind: WonderKind::GreatLibrary,
                plot,
                layout: Default::default(),
            },
            source: engine::ProductionSource::Grant,
            plaza_legacy_resolved: false,
        },
    );
    sim.game
        .units
        .iter()
        .find(|(_, unit)| unit.kind == kind)
        .unwrap()
        .0
}

#[test]
fn military_alliance_awards_experience_to_eligible_free_unit_grants() {
    for (kind, expected) in [
        ("galley", 15),
        ("fighter", 15),
        ("warrior_monk", 15),
        ("builder", 0),
        ("battering_ram", 0),
        ("giant_death_robot", 0),
    ] {
        let (mut sim, city, _) = dockyard_with_promotion_sources();
        let id = grant_unit(&mut sim, city, kind);
        let unit = sim.game.units.get(id).unwrap();
        assert_eq!(unit.experience, expected, "{kind}");
        assert_eq!(unit.training_movement_bonus(), 0);
        assert_eq!(tactics::free_promotion_count(&sim.game, id), 0);
    }
}

#[test]
fn starting_promotion_abilities_use_earned_experience_without_an_alliance() {
    for kind in ["okihtcitaw", "hetairoi", "janissary", "nau"] {
        let (mut sim, city, _) = fixture();
        let id = grant_unit(&mut sim, city, kind);
        assert_eq!(sim.game.units.get(id).unwrap().experience, 15, "{kind}");
        assert_eq!(tactics::free_promotion_count(&sim.game, id), 0);
    }
}

#[test]
fn military_alliance_and_embrasure_offer_one_spy_promotion() {
    use c6_sim::{action_space::ActionFamily, espionage};

    let mut expected_rng = None;
    for (blocked, catherine) in [(false, false), (true, false), (false, true), (true, true)] {
        let (mut sim, city, _) = dockyard_with_promotion_sources();
        let actor = sim.game.active_player;
        if catherine {
            let player = sim.game.players.get_mut(actor).unwrap();
            player.civilization = "france".into();
            player.leader = "catherine_de_medici".into();
            if blocked {
                player.governors[0].promotions.clear();
            }
        }
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("diplomatic_service".into());
        configuration_fixture::repair(&mut sim, actor);
        let item = Production::Unit("spy".into());
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: item.clone(),
            },
        )
        .unwrap();
        production::add(&sim.rules, &mut sim.game, city, 1_000_000).unwrap();
        let plot = sim.game.cities.get(city).unwrap().plot;
        if blocked {
            sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Ice);
            // Exercise Embrasure and Flying Squadron independently on failed deployments.
            sim.game.systems.diplomacy.alliances.clear();
        }
        assert!(engine::complete_city_production(
            &sim.rules,
            &mut sim.game,
            city,
            &mut vec![],
        ));
        sim.game.board.get_mut(plot).unwrap().feature = None;
        if let Some(expected) = &expected_rng {
            assert_eq!(&sim.game.rng.gameplay, expected);
        } else {
            expected_rng = Some(sim.game.rng.gameplay.clone());
        }
        let view = sim.player_view().unwrap();
        let id = if blocked {
            view.owned_unplaced_units()
                .find(|(_, unit)| unit.kind == "spy")
                .unwrap()
                .0
        } else {
            sim.game
                .units
                .iter()
                .find(|(_, unit)| unit.kind == "spy")
                .unwrap()
                .0
        };
        assert!(!espionage::can_produce_spy(&sim.game, actor));
        let mut restored =
            Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap())
                .unwrap();
        let view = restored.player_view().unwrap();
        if blocked {
            let recall = Command::System(SystemCommand::Espionage(espionage::Command::Recall {
                spy: id,
            }));
            assert!(!view.allows(&recall).unwrap());
            assert!(restored.validate(actor, &recall).is_err());
        }
        let mut choices = view
            .espionage_options(id)
            .into_iter()
            .flat_map(|family| match family.choices {
                ActionFamily::Espionage(orders) => orders,
                _ => unreachable!(),
            })
            .filter(|command| matches!(command, espionage::Command::Promote { .. }));
        let promotion = choices.next().unwrap();
        assert_eq!(choices.count(), 2);
        let command = Command::System(SystemCommand::Espionage(promotion));
        assert!(view.action_space().unwrap().contains(&command));
        if catherine && !blocked {
            restored.game.units.get_mut(id).unwrap().movement = c6_sim::MovementPoints::ZERO;
            let view = restored.player_view().unwrap();
            assert!(!view.allows(&command).unwrap());
            assert!(!view.action_space().unwrap().contains(&command));
            assert!(restored.validate(actor, &command).is_err());
            next_activation(&mut restored, actor);
        }
        restored.execute(actor, command).unwrap();
        let spy = &restored.game.systems.espionage.spies[&id];
        assert_eq!(spy.level, 1);
        assert!(!spy.promotion_pending);
        assert_eq!(spy.promotions.len(), 1);
        let movement = if blocked {
            restored
                .player_view()
                .unwrap()
                .owned_unplaced_unit(id)
                .unwrap()
                .movement
                .unwrap()
        } else {
            restored.game.units.get(id).unwrap().movement
        };
        assert!(movement.is_empty());
    }
}

#[test]
fn military_alliance_registration_preserves_pending_upgrade_promotion() {
    for blocked in [false, true] {
        let (mut sim, city, _) = dockyard_with_promotion_sources();
        let actor = sim.game.active_player;
        let old = train(&mut sim, city, "galley", false);
        sim.execute(
            actor,
            Command::System(SystemCommand::Tactics(tactics::Command::Promote {
                unit: old,
                promotion: "helmsman".into(),
            })),
        )
        .unwrap();
        let unit = sim.game.units.get_mut(old).unwrap();
        unit.experience = 23;
        unit.movement = c6_sim::MovementPoints::from_whole(4);
        let plot = unit.plot;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert("cartography".into());

        let id = if blocked {
            sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Ice);
            sim.execute(actor, Command::UpgradeUnit { unit: old })
                .unwrap();
            sim.game.board.get_mut(plot).unwrap().feature = None;
            c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
            let view = sim.player_view().unwrap();
            let (id, unit) = view.owned_unplaced_units().next().unwrap();
            assert_eq!(unit.kind, "caravel");
            let state = serde_json::to_value(&sim.game).unwrap();
            let progress = &state["units"]["unplaced"][id.0.to_string()]["upgrade"];
            assert_eq!(progress["experience"], 15);
            assert_eq!(progress["promotion_ready"], true);
            assert_eq!(progress["promotion_level"], 1);
            assert_eq!(progress["promotions"], serde_json::json!(["helmsman"]));
            id
        } else {
            let id = upgrade_replacement::upgrade(&mut sim, actor, old);
            let unit = sim.game.units.get(id).unwrap();
            assert_eq!(unit.kind, "caravel");
            assert_eq!(unit.experience, 15);
            assert!(unit.promotion_ready);
            assert_eq!(tactics::promotion_level(&sim.game, id), 1);
            assert!(unit.promotions.contains("helmsman"));
            id
        };
        assert!(!sim.game.units.contains(old));
        assert_eq!(tactics::free_promotion_count(&sim.game, id), 0);

        let mut restored =
            Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap())
                .unwrap();
        next_activation(&mut restored, actor);
        assert!(
            restored
                .player_view()
                .unwrap()
                .promotion_options(id)
                .count()
                > 0
        );
    }
}

#[test]
fn ordinary_free_grants_receive_no_instruction_and_queries_are_pure() {
    let (mut sim, city, _) = fixture();
    let history = sim.game.systems.tactics.strongest_melee.clone();
    let id = grant_unit(&mut sim, city, "galley");
    let unit = sim.game.units.get(id).unwrap();
    assert_eq!(unit.experience, 0);
    assert_eq!(unit.training_movement_bonus(), 0);
    assert_eq!(sim.game.systems.tactics.strongest_melee, history);
    let before = sim.snapshot_json().unwrap();
    assert_eq!(
        tactics::training_movement_bonus(&sim.rules, &sim.game, city, "warrior"),
        0
    );
    let _ = movement(&sim, id);
    assert_eq!(before, sim.snapshot_json().unwrap());
}

#[test]
fn victoria_district_completion_grant_has_movement_but_no_city_experience() {
    let (sim, city, district) = fixture_for("victoria");
    assert_eq!(sim.game.active_player, PlayerId(0));
    assert!(sim.game.flow.pending_events.is_empty());
    assert_eq!(sim.game.flow.phase, engine::ResolutionPhase::Decisions);
    let (id, unit) = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.kind == "galley")
        .expect("Dockyard completion grants Victoria a naval unit");
    assert_eq!(unit.training_movement_bonus(), 1);
    assert_eq!(unit.training_experience_bonus(), 0);
    assert_eq!(
        sim.game.systems.tactics.strongest_melee[&PlayerId(0)],
        sim.rules.units["galley"].melee,
    );
    assert_eq!(unit.plot, sim.game.districts.get(district).unwrap().plot);
    assert_eq!(unit.movement, movement(&sim, id));
    assert_eq!(sim.game.cities.get(city).unwrap().production, None);
    assert_eq!(sim.game.units.len(), 1);
}
