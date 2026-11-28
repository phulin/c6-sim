use c6_sim::model::UnitKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::{ProjectKind};
use c6_sim::research::membership::TechnologyId;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    Command, MovementPoints, Simulator,
    civilization::CivilizationSelection,
    culture::{self, Command as CultureCommand, Slot},
    engine::grant_building,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{District, Improvement, Production, Terrain, Unit},
    rules::Ruleset,
    setup::{GameConfig, new_game, new_game_with_roster},
    systems::SystemCommand,
    visibility::refresh_visibility,
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);

fn config(enabled: bool) -> GameConfig {
    GameConfig {
        width: 20,
        height: 14,
        major_players: 2,
        city_states: 0,
        barbarians: false,
        tribal_villages: false,
        monopolies_and_corporations: enabled,
        ..Default::default()
    }
}

fn culture(command: CultureCommand) -> Command {
    Command::System(SystemCommand::Culture(command))
}

fn execute_offered(sim: &mut Simulator, command: Command) {
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command),
        "{command:?}"
    );
    sim.execute(ACTOR, command).unwrap();
}

fn reject(sim: &mut Simulator, command: Command) {
    let before = sim.snapshot_json().unwrap();
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command),
        "{command:?}"
    );
    assert!(sim.execute(ACTOR, command).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

fn add_builder(sim: &mut Simulator, plot: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner: ACTOR,
        plot,
        kind: UnitKind::Builder,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 2,
        ..Default::default()
    });
    sim.game.players.get_mut(ACTOR).unwrap().units.push(id);
    id
}

fn fixture(enabled: bool) -> (Simulator, CityId, [(UnitId, PlotId); 2]) {
    let rules = Arc::new(Ruleset::stock());
    let roster = [
        CivilizationSelection {
            civilization: CivilizationKind::Rome,
            leader: LeaderKind::Trajan,
        },
        CivilizationSelection {
            civilization: CivilizationKind::Egypt,
            leader: LeaderKind::Cleopatra,
        },
    ];
    let game = new_game_with_roster(&rules, config(enabled), &roster).unwrap();
    assert_eq!(game.systems.culture.corporations.enabled, enabled);
    let mut sim = Simulator::new(rules, game).unwrap();
    crate::founding::found_first_city(&mut sim, ACTOR);
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.technologies.extend([
        TechnologyId::Currency,
        TechnologyId::Economics,
        TechnologyId::Irrigation,
    ]);
    player.gold.set_cents(1_000_000);
    let city = player.capital.unwrap();
    let center = sim.game.cities.get(city).unwrap().plot;
    let plots = sim.game.board.neighbors(center);
    let [site, vacant, deposit, hub] = plots[..4].try_into().unwrap();
    assert!(sim.game.board.set_river(center, site, false));
    let tile = sim.game.board.get_mut(site).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.hills = false;
    vegetation_fixture::clear_feature(tile);
    for tile in &mut sim.game.board.plots {
        if tile.resource == Some(ResourceKind::Tea) {
            tile.resource = None;
        }
    }
    for plot in [site, vacant, deposit] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.resource = Some(ResourceKind::Tea);
        tile.improvement = (plot != vacant).then(|| Improvement {
            kind: ImprovementKind::Plantation,
            pillaged: false,
        });
    }
    let hub_id = sim.game.districts.insert(District {
        city,
        kind: DistrictKind::CommercialHub,
        plot: hub,
        ..Default::default()
    });
    sim.game.board.get_mut(hub).unwrap().district = Some(hub_id);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(hub_id);
    grant_building(&sim.rules, &mut sim.game, city, BuildingKind::StockExchange).unwrap();
    let builders = [
        (add_builder(&mut sim, site), site),
        (add_builder(&mut sim, vacant), vacant),
    ];
    refresh_visibility(&sim.rules, &mut sim.game);
    (sim, city, builders)
}

fn project(city: CityId) -> Command {
    Command::SetProduction {
        city,
        production: Production::Project(ProjectKind::CreateProduct),
    }
}

fn placement(city: CityId) -> Command {
    culture(CultureCommand::PlaceProduct {
        city,
        to: Slot {
            city,
            owner: BuildingKind::StockExchange.into(),
            index: 0,
        },
    })
}

fn improve((builder, plot): (UnitId, PlotId), improvement: ImprovementKind) -> Command {
    Command::ImproveTile {
        builder,
        plot,
        improvement,
    }
}

fn industry((unit, plot): (UnitId, PlotId)) -> Command {
    culture(CultureCommand::BuildIndustry { unit, plot })
}

fn merchant_at(sim: &mut Simulator, plot: PlotId) -> u32 {
    let person = sim.game.systems.culture.people.len() as u32;
    execute_offered(
        sim,
        culture(CultureCommand::Recruit {
            class: culture::Class::Merchant,
            payment: culture::Payment::Gold,
        }),
    );
    execute_offered(
        sim,
        culture(CultureCommand::MovePerson { person, to: plot }),
    );
    person
}

#[test]
fn only_opt_in_requires_all_mode_definitions() {
    let stock = Ruleset::stock();
    for (kind, name) in [
        (Some(ImprovementKind::Industry), "Industry"),
        (Some(ImprovementKind::Corporation), "Corporation"),
        (None, "Create New Product"),
    ] {
        let mut rules = stock.clone();
        if let Some(kind) = kind {
            rules.improvements.remove(kind).unwrap();
        } else {
            rules.projects.remove(ProjectKind::CreateProduct).unwrap();
        }
        assert!(new_game(&rules, config(false)).is_ok());
        assert_eq!(
            new_game(&rules, config(true)).unwrap_err(),
            format!("Monopolies and Corporations requires {name} in the ruleset")
        );
    }
}

#[test]
fn disabled_mode_blocks_ordinary_and_dedicated_actions() {
    let (mut sim, city, [site, vacant]) = fixture(false);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&improve(vacant, ImprovementKind::Plantation))
    );
    reject(&mut sim, improve(vacant, ImprovementKind::Industry));
    reject(&mut sim, improve(vacant, ImprovementKind::Corporation));
    reject(&mut sim, industry(site));
    execute_offered(&mut sim, Command::DisbandUnit { unit: site.0 });
    let person = merchant_at(&mut sim, site.1);
    let tile = sim.game.board.get_mut(site.1).unwrap();
    tile.improvement.as_mut().unwrap().kind = ImprovementKind::Industry;
    refresh_visibility(&sim.rules, &mut sim.game);
    reject(
        &mut sim,
        culture(CultureCommand::CreateCorporation {
            person,
            plot: site.1,
        }),
    );
    sim.game
        .board
        .get_mut(site.1)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .kind = ImprovementKind::Corporation;
    sim.game
        .systems
        .culture
        .corporations
        .pending_products
        .insert(city, 1);
    refresh_visibility(&sim.rules, &mut sim.game);
    reject(&mut sim, project(city));
    reject(&mut sim, placement(city));
    assert!(
        culture::slots(&sim.game, city)
            .iter()
            .all(|to| to.owner != c6_sim::culture::SlotOwner::Building(BuildingKind::StockExchange))
    );
}
