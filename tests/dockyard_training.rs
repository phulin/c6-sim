//! Public-rule Dockyard scenarios in the approximate simulator; no native parity claim.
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
    for (_, player) in g.players.iter_mut() { player.known_cliff_edges.clear(); }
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
        kind: "city_center".into(),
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
                && query::can_place_district(&sim.rules, &sim.game, city, *p, "royal_navy_dockyard")
                    .is_ok()
        })
        .unwrap();
    let dockyard = Production::District {
        kind: "royal_navy_dockyard".into(),
        plot: site, layout: Default::default() };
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
        sim.execute(
            actor,
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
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
    assert_eq!(sim.game.districts.get(district).unwrap().kind, "harbor");
    assert_eq!(
        tactics::training_movement_bonus(&sim.rules, &sim.game, city, "galley"),
        0
    );
    let mut rules = (*sim.rules).clone();
    let mut custom = rules.districts["royal_navy_dockyard"].clone();
    custom.naval_training_movement = 2;
    rules.districts.insert("custom_port".into(), custom);
    sim.game.districts.get_mut(district).unwrap().kind = "custom_port".into();
    assert_eq!(
        tactics::training_movement_bonus(&rules, &sim.game, city, "galley"),
        2
    );
    sim.game.districts.get_mut(district).unwrap().kind = "cothon".into();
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
        kind: "city_center".into(),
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
    let mut port = rules.districts["royal_navy_dockyard"].clone();
    port.foreign_continent_loyalty = 7;
    rules.districts.insert("custom_port".into(), port);
    sim.game.districts.get_mut(district).unwrap().kind = "custom_port".into();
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
        sim.execute(
            actor,
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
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
#[test]
fn ordinary_free_grants_receive_no_instruction_and_queries_are_pure() {
    let (mut sim, city, _) = fixture();
    let history = sim.game.systems.tactics.strongest_melee.clone();
    let mut rules = (*sim.rules).clone();
    rules.wonders.insert(
        "naval_grant".into(),
        c6_sim::rules::WonderDef {
            grants: vec![c6_sim::ordinary_content::WonderGrant::Unit(
                "galley".into(),
                1,
            )],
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
                kind: "naval_grant".into(),
                plot, layout: Default::default() },
            source: engine::ProductionSource::Grant,
            plaza_legacy_resolved: false,
        },
    );
    let (id, unit) = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.kind == "galley")
        .unwrap();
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
