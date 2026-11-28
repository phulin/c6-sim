//! Military Engineer work and recruitment through the external-policy contract.
use c6_sim::model::UnitKind;
use c6_sim::model::ResourceKind;
use crate::adjacent_worker::adjacent_worker;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    MovementPoints, Simulator, city_economy,
    engine::{Command, Currency, complete_city_production, grant_building},
    ids::{CityId, DistrictId, PlayerId, PlotId, UnitId},
    model::{District, Feature, Improvement, Plot, Production, Terrain},
    production::{self, QueueEdit},
    query,
    tactics::RepairTarget,
    visibility,
};
use std::sync::Arc;

#[path = "support/owner_activation.rs"]
mod owner_activation;

fn fixture(resource: ResourceKind) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    fixture_with_worker(resource, UnitKind::MilitaryEngineer)
}

fn fixture_with_worker(
    resource: ResourceKind,
    kind: UnitKind,
) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    let (mut sim, actor, city, builder, plot) = adjacent_worker(
        kind,
        2,
        Plot {
            terrain: Terrain::Grassland,
            resource: Some(resource),
            ..Default::default()
        },
    );
    if let Some(harvest) = sim.rules.resources[resource].harvest.as_ref() {
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .insert(harvest.technology.clone());
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, city, builder, plot)
}

fn command(builder: UnitId, city: CityId) -> Command {
    Command::HarvestResource {
        builder,
        city: Some(city),
    }
}

fn amount(sim: &Simulator, actor: PlayerId, resource: ResourceKind) -> i32 {
    let progress =
        city_economy::research_progress_percent(&sim.rules, sim.game.players.get(actor).unwrap());
    sim.rules.resources[resource]
        .harvest
        .as_ref()
        .unwrap()
        .base_yield
        * (100 + 9 * progress)
        / 10_000
        * 100
}

fn assert_rejected(sim: &mut Simulator, actor: PlayerId, command: Command) {
    let before = serde_json::to_string(&sim.game).unwrap();
    assert!(sim.validate(actor, &command).is_err());
    assert!(sim.execute(actor, command).is_err());
    assert_eq!(serde_json::to_string(&sim.game).unwrap(), before);
}

#[test]
fn stock_military_engineer_can_clear_features_but_cannot_harvest_resources() {
    let (mut sim, actor, city, engineer, plot) = fixture(ResourceKind::Rice);
    let harvest = command(engineer, city);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.feature = Some(Feature::Marsh);
    tile.original_vegetation =
        c6_sim::model::OriginalVegetation::Intact(c6_sim::model::VegetationKind::Marsh);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Irrigation);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let clear = Command::RemoveFeature { builder: engineer };
    let view = sim.player_view().unwrap();
    let options = view.worker_options(engineer);
    assert!(!options.contains(&harvest));
    assert!(options.contains(&clear));
    assert_rejected(&mut sim, actor, harvest);
    sim.execute(actor, clear).unwrap();
    assert_eq!(sim.game.units.get(engineer).unwrap().charges, 1);
    assert!(sim.game.board.get(plot).unwrap().feature.is_none());
    assert_eq!(
        sim.game.board.get(plot).unwrap().resource,
        Some(ResourceKind::Rice)
    );
}

#[test]
fn builder_last_charge_completes_production_and_removes_unit_from_lifecycle() {
    let (mut sim, actor, city, builder, _) =
        fixture_with_worker(ResourceKind::Stone, UnitKind::Builder);
    sim.game.units.get_mut(builder).unwrap().charges = 1;
    sim.game.systems.tactics.units.entry(builder).or_default();
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Scout.into()),
        },
    )
    .unwrap();
    let item = Production::Unit(UnitKind::Scout.into());
    let cost = c6_sim::query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost - 100).unwrap();
    let grant = amount(&sim, actor, ResourceKind::Stone);
    sim.execute(actor, command(builder, city)).unwrap();
    assert!(sim.game.units.get(builder).is_none());
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .units
            .contains(&builder)
    );
    assert!(!sim.game.systems.tactics.units.contains_key(&builder));
    assert!(sim.game.cities.get(city).unwrap().production.is_none());
    assert_eq!(
        sim.game.cities.get(city).unwrap().production_bank.overflow,
        grant - 100
    );
    assert!(
        sim.game
            .units
            .iter()
            .any(|(_, u)| u.kind == UnitKind::Scout && u.owner == actor)
    );
}

#[test]
fn builder_harvest_gates_match_observed_choices_and_rejections_are_atomic() {
    let (base, actor, city, builder, plot) =
        fixture_with_worker(ResourceKind::Rice, UnitKind::Builder);
    for case in (0..12).filter(|&case| case != 4) {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        match case {
            0 => {
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .technologies
                    .remove(&TechnologyId::Pottery);
            }
            1 => {
                sim.game.units.get_mut(builder).unwrap().charges = 0;
            }
            2 => {
                sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::ZERO;
            }
            3 => {
                sim.game.board.get_mut(plot).unwrap().owner = None;
            }
            5 => {
                sim.game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Silver);
            }
            6 => {
                sim.game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Iron);
            }
            7 => {
                sim.game.board.get_mut(plot).unwrap().resource = None;
            }
            8 | 9 => {
                sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                    kind: ImprovementKind::Farm,
                    pillaged: case == 9,
                });
            }
            10 => {
                let p = sim.game.players.get_mut(actor).unwrap();
                p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Maori));
                p.leader = Some(LeaderKind::Kupe);
            }
            11 => {
                let mut rules = (*sim.rules).clone();
                rules
                    .resources
                    .get_mut(ResourceKind::Rice)
                    .unwrap()
                    .reveal_technology = Some(TechnologyId::FutureTech);
                sim.rules = Arc::new(rules);
            }
            _ => unreachable!(),
        }
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let action = command(builder, city);
        let view = sim.player_view().unwrap();
        assert!(
            !view.worker_options(builder).contains(&action),
            "case {case}"
        );
        assert_rejected(&mut sim, actor, action);
    }
}

fn recruitment_fixture() -> (Simulator, PlayerId, CityId, DistrictId) {
    let (mut sim, actor, city, _, plot) = fixture(ResourceKind::Rice);
    let district = sim.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::Encampment,
        construction_cost: sim.rules.districts[DistrictKind::Encampment].cost,
        ..Default::default()
    });
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.district = Some(district);
    tile.resource = None;
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    let player = sim.game.players.get_mut(actor).unwrap();
    player
        .technologies
        .insert(TechnologyId::MilitaryEngineering);
    player.research.selected = Some(ResearchKey::Technology(TechnologyId::Mining));
    player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    player.gold.set_cents(100_000);
    assert!(grant_building(&sim.rules, &mut sim.game, city, BuildingKind::Barracks).unwrap());
    (sim, actor, city, district)
}

fn select(city: CityId, production: &Production) -> Command {
    Command::SetProduction {
        city,
        production: production.clone(),
    }
}

fn append(city: CityId, item: &Production) -> Command {
    Command::EditProductionQueue {
        city,
        edit: QueueEdit::Append { item: item.clone() },
    }
}

fn set_armory_pillaged(sim: &mut Simulator, district: DistrictId, pillaged: bool) {
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Armory, pillaged);
}

fn credit_remaining(sim: &mut Simulator, city: CityId, item: &Production) {
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, item).unwrap();
    let remaining = cost.saturating_sub(production::progress(&sim.game, city));
    production::add(&sim.rules, &mut sim.game, city, remaining).unwrap();
}

#[test]
fn recruitment_choices_and_commands_require_an_intact_local_armory() {
    let (mut sim, actor, city, district) = recruitment_fixture();
    let engineer = Production::Unit(UnitKind::MilitaryEngineer.into());
    let purchase = Command::Purchase {
        city,
        item: engineer.clone(),
        currency: Currency::Gold,
    };
    let commands = [
        select(city, &engineer),
        append(city, &engineer),
        purchase.clone(),
    ];
    sim.execute(
        actor,
        select(city, &Production::Unit(UnitKind::Scout.into())),
    )
    .unwrap();

    let check = |sim: &mut Simulator, error: Option<&str>| {
        let view = sim.player_view().unwrap();
        let choices = view.action_space().unwrap();
        for result in [
            query::can_produce(&sim.rules, &sim.game, city, &engineer),
            query::can_purchase(&sim.rules, &sim.game, city, &engineer, false),
        ] {
            assert_eq!(result.is_ok(), error.is_none(), "{result:?}");
        }
        for command in &commands {
            assert_eq!(choices.contains(command), error.is_none(), "{command:?}");
            if let Some(reason) = error {
                assert!(
                    sim.validate(actor, command)
                        .unwrap_err()
                        .to_string()
                        .contains(reason)
                );
                assert_rejected(sim, actor, command.clone());
            } else {
                sim.validate(actor, command).unwrap();
            }
        }
    };
    check(&mut sim, Some("intact Armory in this city"));
    assert!(grant_building(&sim.rules, &mut sim.game, city, BuildingKind::Armory).unwrap());
    set_armory_pillaged(&mut sim, district, true);
    check(&mut sim, Some("intact Armory in this city"));
    set_armory_pillaged(&mut sim, district, false);
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    check(&mut sim, None);
    sim.game.districts.get_mut(district).unwrap().pillaged = false;

    let player = sim.game.players.get_mut(actor).unwrap();
    player
        .technologies
        .remove(&TechnologyId::MilitaryEngineering);
    check(&mut sim, Some("research requirements missing"));
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::MilitaryEngineering);
    check(&mut sim, None);

    let other = sim.game.cities.insert(c6_sim::model::City {
        owner: actor,
        ..Default::default()
    });
    assert!(
        query::can_produce(&sim.rules, &sim.game, other, &engineer)
            .unwrap_err()
            .contains("Armory")
    );
    sim.game.cities.remove(other);

    let rules = Arc::make_mut(&mut sim.rules);
    rules.buildings.insert(
        BuildingKind::MilitaryAcademy,
        rules.buildings[BuildingKind::Armory].clone(),
    );
    rules.unique_content.buildings.insert(
        BuildingKind::MilitaryAcademy,
        c6_sim::civilization::UniqueBuilding {
            constructible: true,
            civilization: None,
            leader: None,
            replaces: Some(BuildingKind::Armory),
        },
    );
    let buildings = &mut sim.game.districts.get_mut(district).unwrap().buildings;
    buildings.remove(BuildingKind::Armory);
    buildings.install(BuildingKind::MilitaryAcademy);
    check(&mut sim, Some("intact Armory in this city"));
    let buildings = &mut sim.game.districts.get_mut(district).unwrap().buildings;
    buildings.remove(BuildingKind::MilitaryAcademy);
    buildings.install(BuildingKind::Armory);
    check(&mut sim, None);
    let existing = sim.game.players.get(actor).unwrap().units.clone();
    let gold = sim.game.players.get(actor).unwrap().gold.cents();
    let price = query::purchase_cost(&sim.rules, &sim.game, actor, city, &engineer, false).unwrap();
    sim.execute(actor, purchase).unwrap();
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents(),
        gold - price
    );
    let recruits: Vec<_> = sim
        .game
        .units
        .iter()
        .filter(|(id, unit)| !existing.contains(id) && unit.owner == actor)
        .map(|(_, unit)| (unit.kind, unit.charges))
        .collect();
    assert_eq!(recruits, [(UnitKind::MilitaryEngineer, 2)]);
}

#[test]
fn queued_engineer_is_dropped_when_the_armory_is_pillaged() {
    let (mut sim, actor, city, district) = recruitment_fixture();
    let scout = Production::Unit(UnitKind::Scout.into());
    let engineer = Production::Unit(UnitKind::MilitaryEngineer.into());
    let repair = Production::Repair(RepairTarget::Building {
        district,
        building: BuildingKind::Armory,
    });
    let complete = |sim: &mut Simulator| {
        complete_city_production(&sim.rules, &mut sim.game, city, &mut Vec::new())
    };
    assert!(grant_building(&sim.rules, &mut sim.game, city, BuildingKind::Armory).unwrap());
    sim.execute(actor, select(city, &engineer)).unwrap();
    let invested = 1_000;
    production::add(&sim.rules, &mut sim.game, city, invested).unwrap();
    sim.execute(actor, select(city, &scout)).unwrap();
    sim.execute(actor, append(city, &engineer)).unwrap();
    set_armory_pillaged(&mut sim, district, true);
    credit_remaining(&mut sim, city, &scout);
    assert!(complete(&mut sim));
    let c = sim.game.cities.get(city).unwrap();
    assert!(c.production.is_none());
    assert!(c.production_bank.queue.is_empty());
    assert_eq!(c.production_bank.invested(&engineer), invested);
    let retry = Command::EditProductionQueue {
        city,
        edit: QueueEdit::Retry,
    };
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&retry)
    );
    assert_rejected(&mut sim, actor, retry);

    sim.execute(actor, select(city, &repair)).unwrap();
    credit_remaining(&mut sim, city, &repair);
    assert!(complete(&mut sim));
    assert!(sim.game.cities.get(city).unwrap().production.is_none());
    sim.execute(actor, select(city, &engineer)).unwrap();
    assert_eq!(production::progress(&sim.game, city), invested);
}

#[test]
fn selected_engineer_work_is_banked_when_the_armory_becomes_unavailable() {
    let complete = |sim: &mut Simulator, city| {
        complete_city_production(&sim.rules, &mut sim.game, city, &mut Vec::new())
    };
    for armory_removed in [false, true] {
        let (mut sim, actor, city, district) = recruitment_fixture();
        let engineer = Production::Unit(UnitKind::MilitaryEngineer.into());
        assert!(grant_building(&sim.rules, &mut sim.game, city, BuildingKind::Armory).unwrap());
        sim.execute(actor, select(city, &engineer)).unwrap();

        // A separately pillaged Encampment does not prevent training work.
        sim.game.districts.get_mut(district).unwrap().pillaged = true;
        let invested = 1_000;
        production::add(&sim.rules, &mut sim.game, city, invested).unwrap();
        assert_eq!(production::progress(&sim.game, city), invested);
        sim.game.districts.get_mut(district).unwrap().pillaged = false;
        if armory_removed {
            sim.game
                .districts
                .get_mut(district)
                .unwrap()
                .buildings
                .remove(BuildingKind::Armory);
        } else {
            set_armory_pillaged(&mut sim, district, true);
        }

        let assert_suspended = |sim: &Simulator| {
            let c = sim.game.cities.get(city).unwrap();
            assert!(c.production.is_none());
            assert!(c.production_bank.queue.is_empty());
            assert_eq!(c.production_bank.invested(&engineer), invested);
        };
        let mut upkeep = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        owner_activation::next_activation(&mut upkeep, actor);
        assert_suspended(&upkeep);

        credit_remaining(&mut sim, city, &engineer);
        assert_suspended(&sim);
        assert!(!complete(&mut sim, city));

        if armory_removed {
            assert!(grant_building(&sim.rules, &mut sim.game, city, BuildingKind::Armory).unwrap());
        } else {
            let repair = Production::Repair(RepairTarget::Building {
                district,
                building: BuildingKind::Armory,
            });
            sim.execute(actor, select(city, &repair)).unwrap();
            credit_remaining(&mut sim, city, &repair);
            assert!(complete(&mut sim, city));
        }
        assert_suspended(&sim);
        sim.execute(actor, select(city, &engineer)).unwrap();
        assert_eq!(production::progress(&sim.game, city), invested);
        credit_remaining(&mut sim, city, &engineer);
        assert!(complete(&mut sim, city));
        assert_eq!(
            sim.game
                .units
                .iter()
                .filter(|(_, unit)| unit.owner == actor && unit.kind == UnitKind::MilitaryEngineer)
                .map(|(_, unit)| unit.charges)
                .collect::<Vec<_>>(),
            [2, 2]
        );
    }
}
