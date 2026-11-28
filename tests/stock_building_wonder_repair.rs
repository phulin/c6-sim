use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ProjectKind;
use c6_sim::research::membership::TechnologyId;
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, GameConfig, Simulator,
    ids::{CityId, PlayerId, PlotId},
    model::{District, Production},
    production::{self, QueueEdit},
    rules::Ruleset,
    setup::new_game,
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
    crate::founding::found_first_city(&mut sim, actor);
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

fn select(sim: &mut Simulator, city: CityId, item: &Production) {
    production::select(&sim.rules, &mut sim.game, city, item.clone()).unwrap();
}

fn add(sim: &mut Simulator, city: CityId, amount: i32) {
    production::add(&sim.rules, &mut sim.game, city, amount).unwrap();
}

#[test]
fn power_projects_discard_only_the_plant_repair_they_supersede() {
    let (mut sim, actor, city) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim.game.board.neighbors(center)[0];
    claim(&mut sim, city, plot);
    let plant = BuildingKind::NuclearPowerPlant;
    let district = sim.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::IndustrialZone,
        buildings: [BuildingKind::Workshop, BuildingKind::Factory, plant].into(),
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
        .insert(TechnologyId::NuclearFission);
    let item = Production::Repair(RepairTarget::Building {
        district,
        building: plant,
    });
    let scout = Production::Unit(UnitKind::Scout.into());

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
        ProjectKind::RecommissionNuclearReactor,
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
        ProjectKind::DecommissionNuclearPowerPlant,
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
