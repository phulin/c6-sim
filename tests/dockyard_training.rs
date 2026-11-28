//! Public-rule Dockyard scenarios in the approximate simulator; no native parity claim.
use c6_sim::tactics::PromotionId;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::ResourceKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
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
    production::{self},
    query,
    rules::Ruleset,
    setup::{self, GameConfig},
    systems::SystemCommand,
    tactics,
};
use std::sync::Arc;

fn fixture() -> (Simulator, CityId, DistrictId) {
    fixture_for(LeaderKind::Eleanor)
}
fn fixture_for(leader: LeaderKind) -> (Simulator, CityId, DistrictId) {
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
                civilization: CivilizationKind::England,
                leader: leader,
            },
            civilization::CivilizationSelection {
                civilization: CivilizationKind::Rome,
                leader: LeaderKind::Trajan,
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
    p.technologies.extend([
        TechnologyId::Sailing,
        TechnologyId::CelestialNavigation,
        TechnologyId::Shipbuilding,
    ]);
    p.resources.insert(ResourceKind::Horses, 1000);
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
    if leader == LeaderKind::Victoria {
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
                technology: TechnologyId::Pottery,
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
fn train(sim: &mut Simulator, city: CityId, kind: UnitKind, purchase: bool) -> UnitId {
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
        for kind in [
            UnitKind::Galley,
            UnitKind::AircraftCarrier,
            UnitKind::Warrior,
        ] {
            let (mut sim, city, _) = fixture();
            let mut rules = (*sim.rules).clone();
            rules.units.get_mut(kind).unwrap().requirements = Default::default();
            sim.rules = Arc::new(rules);
            let id = train(&mut sim, city, kind, purchased);
            let bonus = i32::from(kind != UnitKind::Warrior);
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
    use c6_sim::diplomacy::{self, Alliance, AllianceKind, GovernorKind, Promotion};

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
            city: Some(city),
            promotions: [Promotion::GarrisonCommander, Promotion::Embrasure]
                .into_iter()
                .collect(),
            ..Governor::new(GovernorKind::Victor)
        });
    sim.game.cities.get_mut(city).unwrap().governor = Some(GovernorKind::Victor);
    assert!(diplomacy::alliance_free_promotion(&sim.game, actor));
    assert_eq!(diplomacy::trained_unit_experience(&sim.game, city), 15);
    (sim, city, dockyard)
}

#[test]
fn stock_ship_keeps_dockyard_training_when_production_cannot_place_it() {
    let (mut sim, city, dockyard) = dockyard_with_promotion_sources();
    let actor = sim.game.active_player;
    let site = sim.game.districts.get(dockyard).unwrap().plot;
    let first = train(&mut sim, city, UnitKind::Galley, false);
    let base_movement = sim.rules.units[UnitKind::Galley].movement;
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
    player.technologies.remove(&TechnologyId::Shipbuilding);
    let harbor = sim.game.districts.get_mut(dockyard).unwrap();
    for building in [
        BuildingKind::Lighthouse,
        BuildingKind::Shipyard,
        BuildingKind::Seaport,
    ] {
        harbor.buildings.install(building);
    }
    let item = Production::Unit(UnitKind::Galley.into());
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    let next = Production::Building(BuildingKind::Monument);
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
    assert!(player.boosted_techs.contains(&TechnologyId::Shipbuilding));

    let view = sim.player_view().unwrap();
    let (id, registration) = view.owned_unplaced_units().next().unwrap();
    assert_eq!(registration.kind, UnitKind::Galley);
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
        promotion: PromotionId::Helmsman,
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
    let placed = train(&mut sim, city, UnitKind::Galley, true);
    let unit = sim.game.units.get(placed).unwrap();
    assert_eq!(unit.experience, 15);
    assert_eq!(unit.movement, c6_sim::MovementPoints::ZERO);
    assert_eq!(unit.attacks_remaining, 1);

    let site = sim.game.districts.get(dockyard).unwrap().plot;
    let city_center = sim.game.cities.get(city).unwrap().plot;
    sim.game.units.get_mut(placed).unwrap().plot = city_center;
    sim.game.board.get_mut(site).unwrap().feature = Some(Feature::Ice);
    let district = sim.game.districts.get_mut(dockyard).unwrap();
    district.buildings.install(BuildingKind::Lighthouse);
    let item = Production::Unit(UnitKind::Galley.into());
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
    assert_eq!(unit.kind, UnitKind::Galley);
    assert_eq!(unit.movement, Some(c6_sim::MovementPoints::ZERO));
    assert_eq!(unit.attacks_remaining, Some(1));
    let saved = serde_json::to_value(&sim.game).unwrap();
    assert_eq!(
        saved["units"]["unplaced"][id.0.to_string()]["training"]["permanent_abilities"]["LighthouseExperience"],
        25
    );
    let promote = Command::System(SystemCommand::Tactics(tactics::Command::Promote {
        unit: id,
        promotion: PromotionId::Helmsman,
    }));
    assert!(!view.allows(&promote).unwrap());
    assert!(sim.validate(actor, &promote).is_err());
    next_activation(&mut sim, actor);
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.owned_unplaced_unit(id).unwrap().movement,
        Some(c6_sim::MovementPoints::from_whole(
            sim.rules.units[UnitKind::Galley].movement + 1
        ))
    );
    assert!(view.allows(&promote).unwrap());
    sim.execute(actor, promote).unwrap();
}

#[test]
fn instruction_survives_upgrade_merge_and_activation_without_stacking() {
    let (mut sim, city, district) = fixture();
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    let survivor = train(&mut sim, city, UnitKind::Galley, false);
    sim.game.districts.get_mut(district).unwrap().pillaged = false;
    let consumed = train(&mut sim, city, UnitKind::Galley, true);
    let site = sim.game.districts.get(district).unwrap().plot;
    sim.game.units.get_mut(survivor).unwrap().plot = site;
    sim.game.units.get_mut(consumed).unwrap().plot = sim.game.board.neighbors(site)[0];
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .insert(CivicId::Nationalism);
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
        .insert(TechnologyId::Cartography);
    sim.game.units.get_mut(survivor).unwrap().movement = c6_sim::MovementPoints::from_whole(5);
    let survivor = upgrade_replacement::upgrade(&mut sim, PlayerId(0), survivor);
    assert_eq!(
        sim.game.units.get(survivor).unwrap().kind,
        UnitKind::Caravel
    );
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
            production: Production::Unit(UnitKind::Caravel.into()),
        },
    )
    .unwrap();
    for actor in [PlayerId(0), PlayerId(1)] {
        sim.execute(
            actor,
            Command::ChooseResearch {
                technology: TechnologyId::Pottery,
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
fn grant_unit(sim: &mut Simulator, city: CityId, kind: UnitKind) -> UnitId {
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
        (UnitKind::Galley, 15),
        (UnitKind::Fighter, 15),
        (UnitKind::WarriorMonk, 15),
        (UnitKind::Builder, 0),
        (UnitKind::BatteringRam, 0),
        (UnitKind::GiantDeathRobot, 0),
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
    for kind in [
        UnitKind::Okihtcitaw,
        UnitKind::Hetairoi,
        UnitKind::Janissary,
        UnitKind::Nau,
    ] {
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
            player.civilization = Some(PlayerCivilization::Major(CivilizationKind::France));
            player.leader = Some(LeaderKind::CatherineDeMedici);
            if blocked {
                player.governors[0].promotions.clear();
            }
        }
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert(CivicId::DiplomaticService);
        configuration_fixture::repair(&mut sim, actor);
        let item = Production::Unit(UnitKind::Spy.into());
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
                .find(|(_, unit)| unit.kind == UnitKind::Spy)
                .unwrap()
                .0
        } else {
            sim.game
                .units
                .iter()
                .find(|(_, unit)| unit.kind == UnitKind::Spy)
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
fn victoria_district_completion_grant_has_movement_but_no_city_experience() {
    let (sim, city, district) = fixture_for(LeaderKind::Victoria);
    assert_eq!(sim.game.active_player, PlayerId(0));
    assert!(sim.game.flow.pending_events.is_empty());
    assert_eq!(sim.game.flow.phase, engine::ResolutionPhase::Decisions);
    let (id, unit) = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.kind == UnitKind::Galley)
        .expect("Dockyard completion grants Victoria a naval unit");
    assert_eq!(unit.training_movement_bonus(), 1);
    assert_eq!(unit.training_experience_bonus(), 0);
    assert_eq!(
        sim.game.systems.tactics.strongest_melee[&PlayerId(0)],
        sim.rules.units[UnitKind::Galley].melee,
    );
    assert_eq!(unit.plot, sim.game.districts.get(district).unwrap().plot);
    assert_eq!(unit.movement, movement(&sim, id));
    assert_eq!(sim.game.cities.get(city).unwrap().production, None);
    assert_eq!(sim.game.units.len(), 1);
}
