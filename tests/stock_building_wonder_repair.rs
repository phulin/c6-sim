use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::{
    Command, GameConfig, Simulator,
    air::{self, Command as Air, Device, Launcher},
    congress::{Enactment, Resolution, Side, Target},
    engine::{Currency, GameEvent, complete_city_production},
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{District, Era, Improvement, Production, WonderLayout, WonderSite},
    ordinary_content::policy_slots,
    player_view::{ConstructionCategory, ConstructionMethod},
    production::{self, ConstructionStatus, QueueEdit},
    query,
    rules::Ruleset,
    setup::{StartEra, new_game},
    tactics::RepairTarget,
};
use std::sync::Arc;

fn fixture() -> (Simulator, PlayerId, CityId) {
    let rules = Arc::new(Ruleset::stock());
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
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let option = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .unwrap();
    sim.execute(
        actor,
        Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        },
    )
    .unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    (sim, actor, city)
}

fn claim(sim: &mut Simulator, city: CityId, plot: PlotId) {
    let state = sim.game.cities.get_mut(city).unwrap();
    state.territory.insert(plot);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.owner = Some(state.owner);
    tile.improvement = None;
}

fn campus(sim: &mut Simulator, city: CityId, plot: PlotId) -> DistrictId {
    claim(sim, city, plot);
    let id = sim.game.districts.insert(District {
        kind: DistrictKind::Campus,
        city,
        plot,
        buildings: ["library".to_owned()].into(),
        ..Default::default()
    });
    sim.game.cities.get_mut(city).unwrap().districts.push(id);
    sim.game.board.get_mut(plot).unwrap().district = Some(id);
    let owner = sim.game.cities.get(city).unwrap().owner;
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("writing".into());
    id
}

fn wonder(sim: &mut Simulator, city: CityId, plot: PlotId, kind: WonderKind) {
    claim(sim, city, plot);
    sim.game.board.get_mut(plot).unwrap().wonder = Some(kind);
    sim.game.world.wonders.insert(kind, city);
    sim.game.world.wonder_sites.insert(
        plot,
        WonderSite {
            city,
            kind: kind,
            layout: WonderLayout::SinglePlot,
            status: ConstructionStatus::Complete,
            admitted_feature: None,
        },
    );
}

fn has_choice(
    sim: &Simulator,
    city: CityId,
    item: &Production,
    method: ConstructionMethod,
) -> bool {
    sim.player_view()
        .unwrap()
        .construction_candidates(city, ConstructionCategory::Repairs, method)
        .unwrap()
        .iter()
        .any(|(candidate, _)| candidate == item)
}

fn select(sim: &mut Simulator, city: CityId, item: &Production) {
    production::select(&sim.rules, &mut sim.game, city, item.clone()).unwrap();
}

fn add(sim: &mut Simulator, city: CityId, amount: i32) {
    production::add(&sim.rules, &mut sim.game, city, amount).unwrap();
}

fn complete(sim: &mut Simulator, city: CityId) -> bool {
    complete_city_production(&sim.rules, &mut sim.game, city, &mut Vec::new())
}

fn cost(sim: &Simulator, city: CityId, item: &Production) -> Option<i32> {
    query::production_cost_in_city(&sim.rules, &sim.game, city, item)
}

#[test]
fn ordinary_repair_scales_and_retains_progress_through_switches_and_snapshot() {
    let (mut sim, _, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim.game.board.neighbors(center)[0];
    let district = campus(&mut sim, city, plot);
    let item = Production::Repair(RepairTarget::Building {
        district,
        building: "library".into(),
    });
    sim.game.systems.environment.speed_percent = 67;
    sim.game.world.start_era = StartEra::Medieval;
    sim.game.world.era = Era::Medieval;
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("library", true);

    // Floor(90×0.67) is 60, floor(60×230/256) is 53, and floor(53×0.75) is 39.
    assert_eq!(cost(&sim, city, &item), Some(1_400));
    assert!(has_choice(&sim, city, &item, ConstructionMethod::Select));
    select(&mut sim, city, &item);
    add(&mut sim, city, 525);
    select(&mut sim, city, &Production::Unit("scout".into()));

    let saved = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    select(&mut sim, city, &item);
    assert_eq!(production::progress(&sim.game, city), 525);
    add(&mut sim, city, 874);
    assert!(!complete(&mut sim, city));
    add(&mut sim, city, 1);
    assert!(complete(&mut sim, city));
    assert!(
        sim.game
            .districts
            .get(district)
            .unwrap()
            .building_operational("library")
    );
    assert!(!has_choice(&sim, city, &item, ConstructionMethod::Select));
}

#[test]
fn wonder_prerequisite_building_is_city_wide_and_invalidity_retires_the_order() {
    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let neighbors = sim.game.board.neighbors(center);
    let plot = neighbors[0];
    let campus_plot = neighbors
        .iter()
        .copied()
        .find(|&other| sim.game.board.distance(plot, other) == Some(2))
        .unwrap();
    let district = campus(&mut sim, city, campus_plot);
    wonder(&mut sim, city, plot, WonderKind::GreatLibrary);
    sim.game
        .world
        .pillaged_wonders
        .insert(WonderKind::GreatLibrary);
    let repair = Production::Repair(RepairTarget::Wonder(plot));

    assert!(!has_choice(&sim, city, &repair, ConstructionMethod::Select));
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("recorded_history".into());
    assert!(has_choice(&sim, city, &repair, ConstructionMethod::Select));
    select(&mut sim, city, &repair);
    let before_policy = query::production_yield(&sim.rules, &sim.game, city, 100);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civics.insert("state_workforce".into());
    player.policies.insert("corvee".into());
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, 100),
        before_policy + 14,
    );
    add(&mut sim, city, 137);
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("library", true);
    add(&mut sim, city, 55);
    let city_state = sim.game.cities.get(city).unwrap();
    assert_eq!(city_state.production, None);
    assert_eq!(city_state.production_bank.invested(&repair), 137);
    assert!(!has_choice(&sim, city, &repair, ConstructionMethod::Select));

    let library = Production::Repair(RepairTarget::Building {
        district,
        building: "library".into(),
    });
    assert!(has_choice(&sim, city, &library, ConstructionMethod::Select));
    sim.game.systems.congress.active.push(Enactment {
        resolution: Resolution::UrbanDevelopment,
        side: Side::B,
        target: Target::District(DistrictKind::Campus),
        expires: sim.game.turn + 30,
    });
    assert!(!has_choice(
        &sim,
        city,
        &library,
        ConstructionMethod::Select
    ));
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("library", false);
    assert!(has_choice(&sim, city, &repair, ConstructionMethod::Select));

    sim.game.world.wonder_sites.remove(&plot);
    production::wonder_site_removed(&sim.rules, &mut sim.game, plot);
    assert!(
        !sim.game
            .world
            .wonders
            .contains_key(&WonderKind::GreatLibrary)
    );
    assert!(
        !sim.game
            .world
            .pillaged_wonders
            .contains(&WonderKind::GreatLibrary)
    );
    assert!(sim.game.board.get(plot).unwrap().wonder.is_none());
    assert!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .investment(&repair)
            .is_none()
    );
}

#[test]
fn a_second_blast_clears_repair_work_and_installed_wonder_repairs_in_fallout() {
    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .board
        .ids()
        .find(|&plot| sim.game.board.distance(center, plot) == Some(2))
        .unwrap();
    let campus_plot = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|&other| sim.game.board.distance(center, other) == Some(1))
        .unwrap();
    let district = campus(&mut sim, city, campus_plot);
    wonder(&mut sim, city, plot, WonderKind::PotalaPalace);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert("astronomy".into());
    player.discovered.insert(plot);
    player.resources.insert("uranium".into(), 100);
    let starting_slots = policy_slots(&sim.rules, &sim.game, actor).unwrap();

    let origin = sim
        .game
        .board
        .ids()
        .find(|&origin| {
            sim.game.board.distance(plot, origin) == Some(3)
                && sim.game.board.get(origin).unwrap().owner.is_none()
        })
        .unwrap();
    let silo = sim.game.board.get_mut(origin).unwrap();
    silo.owner = Some(actor);
    silo.improvement = Some(Improvement {
        kind: "missile_silo".into(),
        pillaged: false,
    });
    air::on_project_completed(&mut sim.game, actor, "manhattan_project");
    for _ in 0..2 {
        air::on_project_completed(&mut sim.game, actor, "build_nuclear_device");
    }
    let launch = Air::Launch {
        launcher: Launcher::MissileSilo(origin),
        device: Device::Nuclear,
        plot,
    };
    let blast = |sim: &mut Simulator| {
        air::validate(&sim.rules, &sim.game, actor, &launch).unwrap();
        air::apply(&sim.rules, &mut sim.game, actor, launch.clone());
    };

    let building = Production::Repair(RepairTarget::Building {
        district,
        building: "library".into(),
    });
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("library", true);
    select(&mut sim, city, &building);
    add(&mut sim, city, 200);
    blast(&mut sim);
    assert_eq!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .invested(&building),
        0
    );
    assert_eq!(
        policy_slots(&sim.rules, &sim.game, actor)
            .unwrap()
            .iter()
            .sum::<u32>()
            + 1,
        starting_slots.iter().sum::<u32>()
    );

    let repair = Production::Repair(RepairTarget::Wonder(plot));
    let scout = Production::Unit("scout".into());
    assert!(air::fallout_at(&sim.game, plot));
    assert!(has_choice(&sim, city, &repair, ConstructionMethod::Select));
    assert!(
        sim.player_view()
            .unwrap()
            .assess_construction(city, &repair, ConstructionMethod::Purchase(Currency::Gold))
            .is_err()
    );
    select(&mut sim, city, &repair);
    add(&mut sim, city, 413);
    select(&mut sim, city, &scout);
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
    blast(&mut sim);
    let city_state = sim.game.cities.get(city).unwrap();
    assert_eq!(city_state.production.as_ref(), Some(&scout));
    assert!(city_state.production_bank.queue.is_empty());
    assert_eq!(city_state.production_bank.invested(&repair), 0);

    let saved = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    assert_eq!(cost(&sim, city, &repair), Some(106_000));
    select(&mut sim, city, &repair);
    add(&mut sim, city, 106_000);
    assert!(complete(&mut sim, city));
    assert!(air::fallout_at(&sim.game, plot));
    assert_eq!(
        sim.game.world.operational_wonder(WonderKind::PotalaPalace),
        Some(city)
    );
    assert_eq!(
        sim.game.world.wonder_sites[&plot].status,
        ConstructionStatus::Complete
    );
    assert_eq!(
        policy_slots(&sim.rules, &sim.game, actor).unwrap(),
        starting_slots
    );
    assert!(sim.game.flow.pending_events.iter().any(|event| {
        matches!(event, GameEvent::ProductionCompleted { item, .. } if item == &repair)
    }));
    assert!(!sim.game.flow.pending_events.iter().any(|event| {
        matches!(
            event,
            GameEvent::ProductionCompleted {
                item: Production::Wonder { .. },
                ..
            }
        )
    }));

    sim.game.districts.get_mut(district).unwrap().pillaged = false;
    assert_eq!(cost(&sim, city, &building), Some(9_000));
    sim.game.systems.air.fallout.remove(&campus_plot);
    select(&mut sim, city, &building);
    add(&mut sim, city, 8_999);
    assert!(!complete(&mut sim, city));
    add(&mut sim, city, 1);
    assert!(complete(&mut sim, city));
    assert!(
        sim.game
            .districts
            .get(district)
            .unwrap()
            .building_operational("library")
    );
}

#[test]
fn power_projects_discard_only_the_plant_repair_they_supersede() {
    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim.game.board.neighbors(center)[0];
    claim(&mut sim, city, plot);
    let plant = "nuclear_power_plant";
    let district = sim.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::IndustrialZone,
        buildings: ["workshop".into(), "factory".into(), plant.into()].into(),
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(plot).unwrap().district = Some(district);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("nuclear_fission".into());
    let item = Production::Repair(RepairTarget::Building {
        district,
        building: plant.into(),
    });
    let scout = Production::Unit("scout".into());

    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(plant, true);
    select(&mut sim, city, &item);
    add(&mut sim, city, 100);
    select(&mut sim, city, &scout);
    add(&mut sim, city, 190);
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append { item: item.clone() },
        },
    )
    .unwrap();
    c6_sim::environment::project_completed(
        &mut sim.game,
        actor,
        city,
        "recommission_nuclear_reactor",
    );
    let state = sim.game.cities.get(city).unwrap();
    assert!(state.production_bank.investment(&item).is_none());
    assert!(state.production_bank.queue.is_empty());
    assert_eq!(state.production.as_ref(), Some(&scout));
    assert_eq!(state.production_bank.invested(&scout), 190);
    assert!(
        sim.game
            .districts
            .get(district)
            .unwrap()
            .building_operational(plant)
    );

    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(plant, true);
    select(&mut sim, city, &item);
    assert_eq!(production::progress(&sim.game, city), 0);
    add(&mut sim, city, 250);
    c6_sim::environment::project_completed(
        &mut sim.game,
        actor,
        city,
        "decommission_nuclear_power_plant",
    );
    let state = sim.game.cities.get(city).unwrap();
    assert_eq!(state.production, None);
    assert!(state.production_bank.investment(&item).is_none());
    assert_eq!(state.production_bank.invested(&scout), 190);
    assert!(
        !sim.game
            .districts
            .get(district)
            .unwrap()
            .buildings
            .is_installed(plant)
    );
}
