use c6_sim::model::DistrictKind;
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
        kind: "builder".into(),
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
            civilization: "rome".into(),
            leader: "trajan".into(),
        },
        CivilizationSelection {
            civilization: "egypt".into(),
            leader: "cleopatra".into(),
        },
    ];
    let game = new_game_with_roster(&rules, config(enabled), &roster).unwrap();
    assert_eq!(game.systems.culture.corporations.enabled, enabled);
    let mut sim = Simulator::new(rules, game).unwrap();
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(ACTOR, found).unwrap();
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player
        .technologies
        .extend(["currency", "economics", "irrigation"].map(String::from));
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
        if tile.resource.as_deref() == Some("tea") {
            tile.resource = None;
        }
    }
    for plot in [site, vacant, deposit] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.resource = Some("tea".into());
        tile.improvement = (plot != vacant).then(|| Improvement {
            kind: "plantation".into(),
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
    grant_building(&sim.rules, &mut sim.game, city, "stock_exchange").unwrap();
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
        production: Production::Project("create_product".into()),
    }
}

fn placement(city: CityId) -> Command {
    culture(CultureCommand::PlaceProduct {
        city,
        to: Slot {
            city,
            building: "stock_exchange".into(),
            index: 0,
        },
    })
}

fn improve((builder, plot): (UnitId, PlotId), improvement: &str) -> Command {
    Command::ImproveTile {
        builder,
        plot,
        improvement: improvement.into(),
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
    for (key, name) in [
        ("industry", "Industry"),
        ("corporation", "Corporation"),
        ("create_product", "Create New Product"),
    ] {
        let mut rules = stock.clone();
        if key == "create_product" {
            rules.projects.remove(key).unwrap();
        } else {
            rules.improvements.remove(key).unwrap();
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
            .contains(&improve(vacant, "plantation"))
    );
    reject(&mut sim, improve(vacant, "industry"));
    reject(&mut sim, improve(vacant, "corporation"));
    reject(&mut sim, industry(site));
    execute_offered(&mut sim, Command::DisbandUnit { unit: site.0 });
    let person = merchant_at(&mut sim, site.1);
    let tile = sim.game.board.get_mut(site.1).unwrap();
    tile.improvement.as_mut().unwrap().kind = "industry".into();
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
        .kind = "corporation".into();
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
            .all(|to| to.building != "stock_exchange")
    );
}
