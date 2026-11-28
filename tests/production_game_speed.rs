use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::BuildingKind;
use c6_sim::model::ProjectKind;
use c6_sim::model::UnitKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{ResearchKey, membership::TechnologyId};
use c6_sim::{
    city_economy,
    engine::{Command, Simulator, complete_city_production, grant_research},
    ids::{CityId, PlayerId},
    model::{Governor, Production, UnitFormation, UnitOrder},
    production::{self, ConstructionStatus},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    tactics::RepairTarget,
};
use std::sync::Arc;

fn fixture(rules: Ruleset, speed_percent: u32) -> (Simulator, PlayerId, CityId) {
    let mut game = new_game(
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
    game.systems.environment.speed_percent = speed_percent;
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let actor = sim.game.active_player;
    let settler = sim
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == actor && unit.kind == UnitKind::Settler)
        .unwrap()
        .0;
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Production".into(),
        },
    )
    .unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    (sim, actor, city)
}

#[test]
fn game_speed_rounds_formation_cost_before_multiplying_and_floors_projects() {
    let mut rules = Ruleset::stock();
    rules.units.get_mut(UnitKind::Warrior).unwrap().cost = 3_001;
    rules.units.get_mut(UnitKind::Scout).unwrap().cost = 1;
    rules
        .buildings
        .get_mut(BuildingKind::Monument)
        .unwrap()
        .cost = i32::MAX;
    rules
        .projects
        .get_mut(ProjectKind::CampusResearchGrants)
        .unwrap()
        .cost = 10_001;
    let (mut sim, _, city) = fixture(rules, 0);
    let warrior = Production::Unit(UnitKind::Warrior.into());
    let corps = Production::Unit(UnitOrder::new(
        UnitKind::Warrior,
        UnitFormation::CorpsOrFleet,
    ));
    let scout = Production::Unit(UnitKind::Scout.into());
    let monument = Production::Building(BuildingKind::Monument);
    let city_center = sim.game.cities.get(city).unwrap().plot;
    let wonder = Production::Wonder {
        kind: WonderKind::Pyramids,
        plot: city_center,
        layout: Default::default(),
    };
    sim.game
        .systems
        .environment
        .hazards
        .entry(city_center)
        .or_default()
        .lowland = Some(1);
    let flood_barrier = Production::Building(BuildingKind::FloodBarrier);
    let project = Production::Project(ProjectKind::CampusResearchGrants);
    let satellite = Production::Project(ProjectKind::LaunchEarthSatellite);
    let process = Production::Project(ProjectKind::LijiaGold);
    let outer_defenses = Production::Project(ProjectKind::RepairOuterDefenses);
    let center_district = sim.game.board.get(city_center).unwrap().district.unwrap();
    sim.game
        .districts
        .get_mut(center_district)
        .unwrap()
        .buildings
        .install(BuildingKind::AncientWalls);
    sim.game.cities.get_mut(city).unwrap().outer_defense.damage = 9;
    assert_eq!(
        query::production_cost_in_city(&sim.rules, &sim.game, city, &outer_defenses),
        Some(0)
    );
    sim.game.cities.get_mut(city).unwrap().outer_defense.damage = 39;
    let price = |sim: &Simulator, item: &Production| {
        query::production_cost_in_city(&sim.rules, &sim.game, city, item)
    };
    let base_wonder = price(&sim, &wonder).unwrap();
    let barrier_cost = price(&sim, &flood_barrier).unwrap();
    let satellite_basis = sim.rules.projects[ProjectKind::LaunchEarthSatellite].cost;
    assert_eq!(query::production_cost(&sim.rules, &project), Some(10_001));
    assert!(barrier_cost > 0);
    for (percent, warrior_cost, corps_cost) in [
        (0, 3_001, 6_000),
        (50, 1_500, 3_000),
        (67, 2_010, 4_000),
        (100, 3_001, 6_000),
        (150, 4_501, 9_000),
        (300, 9_003, 18_000),
    ] {
        sim.game.systems.environment.speed_percent = percent;
        assert_eq!(price(&sim, &warrior), Some(warrior_cost));
        assert_eq!(price(&sim, &corps), Some(corps_cost));
        let resolved = if percent == 0 { 100 } else { percent as i32 };
        assert_eq!(price(&sim, &wonder), Some(base_wonder * resolved / 100));
        assert_eq!(
            price(&sim, &monument),
            Some((i64::from(i32::MAX) * i64::from(resolved) / 100).min(i64::from(i32::MAX)) as i32)
        );
        assert_eq!(price(&sim, &scout), Some((resolved / 100).max(1)));
        assert_eq!(price(&sim, &flood_barrier), Some(barrier_cost));
        let whole_project_cost = 100 * resolved / 100;
        assert_eq!(price(&sim, &project), Some(whole_project_cost * 100));
        assert_eq!(
            price(&sim, &satellite),
            Some(satellite_basis * resolved / 100)
        );
        assert_eq!(price(&sim, &process), None);
        assert_eq!(price(&sim, &outer_defenses), Some(3 * resolved / 100 * 100));
    }
}

#[test]
fn completion_uses_the_quote_and_keeps_investments_and_overflow_in_production_units() {
    let (mut sim, actor, city) = fixture(Ruleset::stock(), 150);
    let scout = Production::Unit(UnitKind::Scout.into());
    let monument = Production::Building(BuildingKind::Monument);
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &scout).unwrap();
    assert_eq!(cost, sim.rules.units[UnitKind::Scout].cost * 150 / 100);
    let select = |sim: &mut Simulator, production| {
        sim.execute(actor, Command::SetProduction { city, production })
            .unwrap();
    };

    select(&mut sim, scout.clone());
    let production_rate = query::production_yield(&sim.rules, &sim.game, city, 325);
    let mut standard = sim.game.clone();
    standard.systems.environment.speed_percent = 100;
    assert_eq!(
        production_rate,
        query::production_yield(&sim.rules, &standard, city, 325)
    );
    production::add(&sim.rules, &mut sim.game, city, cost - 1).unwrap();
    assert!(!complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    select(&mut sim, monument.clone());
    production::add(&sim.rules, &mut sim.game, city, 75).unwrap();
    select(&mut sim, scout.clone());
    assert_eq!(production::progress(&sim.game, city), cost - 1);
    production::add(&sim.rules, &mut sim.game, city, 8).unwrap();
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    let bank = &sim.game.cities.get(city).unwrap().production_bank;
    assert!(bank.investment(&scout).is_none());
    assert_eq!(bank.invested(&monument), 75);
    assert_eq!(bank.overflow, 7);
    select(&mut sim, monument);
    assert_eq!(production::progress(&sim.game, city), 75);
    assert_eq!(
        sim.game.cities.get(city).unwrap().production_bank.overflow,
        7
    );
}

#[test]
fn progressive_project_uses_the_saved_speed_on_resume_and_completion() {
    let (mut sim, actor, city) = fixture(Ruleset::stock(), 67);
    let select = |sim: &mut Simulator, production| {
        sim.execute(actor, Command::SetProduction { city, production })
            .unwrap();
    };
    grant_research(
        &sim.rules,
        &mut sim.game,
        actor,
        &ResearchKey::Technology(TechnologyId::Writing),
        false,
    )
    .unwrap();
    let plot = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|plot| {
            query::can_place_district(&sim.rules, &sim.game, city, *plot, DistrictKind::Campus)
                .is_ok()
        })
        .unwrap();
    let campus = Production::District {
        kind: DistrictKind::Campus,
        plot,
        layout: Default::default(),
    };
    let campus_cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &campus).unwrap();
    select(&mut sim, campus);
    production::add(&sim.rules, &mut sim.game, city, campus_cost).unwrap();
    let mut trace = vec![];
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut trace
    ));

    let key = ProjectKind::CampusResearchGrants;
    let project = Production::Project(key);
    // One percent research progress raises the basis to 28 whole Production.
    // Quick Game Speed then floors that basis to 18.
    let cost = 1_800;
    select(&mut sim, project.clone());
    production::add(&sim.rules, &mut sim.game, city, cost - 1).unwrap();
    select(&mut sim, Production::Building(BuildingKind::Monument));
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();

    for sim in [&mut sim, &mut restored] {
        assert_eq!(
            query::production_cost_in_city(&sim.rules, &sim.game, city, &project),
            Some(cost)
        );
        select(sim, project.clone());
        assert_eq!(production::progress(&sim.game, city), cost - 1);
        assert!(!complete_city_production(
            &sim.rules,
            &mut sim.game,
            city,
            &mut trace
        ));
        production::add(&sim.rules, &mut sim.game, city, 8).unwrap();
        assert!(complete_city_production(
            &sim.rules,
            &mut sim.game,
            city,
            &mut trace
        ));
        let completed_city = sim.game.cities.get(city).unwrap();
        assert_eq!(completed_city.completed_projects[&key], 1);
        assert!(
            completed_city
                .production_bank
                .investment(&project)
                .is_none()
        );
        assert_eq!(completed_city.production_bank.overflow, 7);
        let player = sim.game.players.get(actor).unwrap();
        assert_eq!(
            player.great_people_points[c6_sim::culture::Class::Scientist],
            1_000
        );
        select(sim, project.clone());
        assert_eq!(production::progress(&sim.game, city), 0);
        assert_eq!(
            sim.game.cities.get(city).unwrap().production_bank.overflow,
            7
        );
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
}

#[test]
fn district_reservation_survives_research_and_restore_with_current_purchase_prices() {
    let speed_percent = 67;
    let (mut sim, actor, city) = fixture(Ruleset::stock(), speed_percent);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert(TechnologyId::Writing);
    player.governors.push(Governor {
        city: Some(city),
        promotions: [
            Promotion::Harbormaster,
            Promotion::TaxCollector,
            Promotion::Contractor,
        ]
        .into(),
        established_turn: sim.game.turn,
        ..Governor::new(GovernorKind::Reyna)
    });
    sim.game.cities.get_mut(city).unwrap().governor = Some(GovernorKind::Reyna);
    let plot = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|plot| {
            query::can_place_district(&sim.rules, &sim.game, city, *plot, DistrictKind::Campus)
                .is_ok()
        })
        .unwrap();
    let item = Production::District {
        kind: DistrictKind::Campus,
        plot,
        layout: Default::default(),
    };
    c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, actor);
    let cost_basis =
        city_economy::district_cost(&sim.rules, &sim.game, city, DistrictKind::Campus).unwrap();
    let cost = cost_basis;
    let expected_purchase_price = |production| production * 4 / 500 * 500;
    let price =
        |sim: &Simulator, item| query::production_cost_in_city(&sim.rules, &sim.game, city, item);
    let purchase_price =
        |sim: &Simulator| query::purchase_cost(&sim.rules, &sim.game, actor, city, &item, false);
    assert_eq!(price(&sim, &item), Some(cost));
    assert_eq!(
        purchase_price(&sim),
        Some(expected_purchase_price(cost_basis))
    );
    production::select(&sim.rules, &mut sim.game, city, item.clone()).unwrap();
    let district_id = sim.game.board.get(plot).unwrap().district.unwrap();
    assert_eq!(
        sim.game
            .districts
            .get(district_id)
            .unwrap()
            .construction_cost,
        cost_basis
    );
    production::add(&sim.rules, &mut sim.game, city, cost - 1).unwrap();
    production::select(
        &sim.rules,
        &mut sim.game,
        city,
        Production::Unit(UnitKind::Scout.into()),
    )
    .unwrap();

    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.extend(
        sim.rules
            .technologies
            .keys()
            .filter_map(|key| key.technology()),
    );
    player.research = Default::default();
    c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, actor);
    let new_basis =
        city_economy::district_cost(&sim.rules, &sim.game, city, DistrictKind::Campus).unwrap();
    assert!(new_basis > cost_basis);
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
    assert_eq!(price(&sim, &item), Some(cost));
    assert_eq!(
        purchase_price(&sim),
        Some(expected_purchase_price(new_basis))
    );
    production::select(&sim.rules, &mut sim.game, city, item.clone()).unwrap();
    assert_eq!(production::progress(&sim.game, city), cost - 1);
    assert!(!complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    production::add(&sim.rules, &mut sim.game, city, 1).unwrap();
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    let district = sim.game.districts.get_mut(district_id).unwrap();
    assert_eq!(district.construction, ConstructionStatus::Complete);
    assert_eq!(district.construction_cost, cost_basis);
    district.pillaged = true;
    let repair = Production::Repair(RepairTarget::District(district_id));
    assert_eq!(price(&sim, &repair), Some((cost_basis + 3) / 4));

    sim.game
        .districts
        .get_mut(district_id)
        .unwrap()
        .construction_cost = 0;
    assert_eq!(price(&sim, &repair), Some((new_basis + 3) / 4));
}
