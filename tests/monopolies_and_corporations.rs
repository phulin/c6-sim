use c6_sim::model::DistrictKind;
#[path = "support/city_state_opening.rs"]
mod city_state_opening;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    Command, MovementPoints, Simulator,
    civilization::CivilizationSelection,
    culture::{self, Command as CultureCommand, Slot},
    engine::{complete_city_production, grant_building},
    environment::HazardMetadata,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{District, Improvement, Production, Terrain, Unit},
    policy::run_self_play,
    production, resources,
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
fn legacy_config_replays_default_disabled_games() {
    let rules = Arc::new(Ruleset::stock());
    assert!(!GameConfig::default().monopolies_and_corporations);
    let mut explicit = config(false);
    explicit.turn_limit = 3;
    let mut legacy = serde_json::to_value(&explicit).unwrap();
    legacy
        .as_object_mut()
        .unwrap()
        .remove("monopolies_and_corporations");
    let implicit = serde_json::from_value::<GameConfig>(legacy).unwrap();
    assert_eq!(implicit, explicit);
    let mut snapshots = [implicit, explicit].map(|config| {
        let game = new_game(&rules, config).unwrap();
        Simulator::new(rules.clone(), game)
            .unwrap()
            .snapshot_json()
            .unwrap()
    });
    assert_eq!(snapshots[0], snapshots[1]);
    for snapshot in &mut snapshots {
        let mut sim = Simulator::from_snapshot_json(rules.clone(), snapshot).unwrap();
        run_self_play(&mut sim).unwrap();
        assert!(!sim.game.systems.culture.corporations.enabled);
        *snapshot = sim.snapshot_json().unwrap();
    }
    assert_eq!(snapshots[0], snapshots[1]);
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
fn monopoly_uses_connected_luxuries_and_suzerainty_only_with_the_mode_enabled() {
    let mut rules = Ruleset::stock();
    rules
        .resources
        .insert("custom_luxury".into(), rules.resources["tea"].clone());
    let game = new_game(
        &rules,
        GameConfig {
            city_states: 1,
            ..config(false)
        },
    )
    .unwrap();
    let rival = PlayerId(1);
    let &city_state = game.systems.diplomacy.city_states.keys().next().unwrap();
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let city = city_state_opening::found_city_state_capital(&mut sim, city_state);
    let (rules, mut game) = (Arc::unwrap_or_clone(sim.rules), sim.game);
    let center = game.cities.get(city).unwrap().plot;
    game.players
        .get_mut(ACTOR)
        .unwrap()
        .envoys
        .insert(city_state, 3);

    for tile in &mut game.board.plots {
        tile.resource = None;
    }
    game.board.get_mut(center).unwrap().resource = Some("custom_luxury".into());
    let mut empty_plots = game.board.plots.iter_mut().enumerate().filter(|(_, tile)| {
        tile.city.is_none() && tile.district.is_none() && tile.wonder.is_none()
    });
    let mut add_deposit = |key: &str, owner| {
        let (index, tile) = empty_plots.next().unwrap();
        tile.terrain = Terrain::Grassland;
        tile.owner = owner;
        tile.resource = Some(key.into());
        tile.improvement = Some(Improvement {
            kind: "plantation".into(),
            pillaged: false,
        });
        (PlotId(index as u32), tile)
    };
    add_deposit("tea", Some(ACTOR));
    add_deposit("tea", Some(ACTOR)).1.improvement = None;
    add_deposit("tea", Some(ACTOR)).1.terrain = Terrain::Ocean;
    add_deposit("tea", Some(ACTOR))
        .1
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    let (flooded, _) = add_deposit("tea", Some(ACTOR));
    let (fallout, _) = add_deposit("tea", Some(ACTOR));
    add_deposit("tea", Some(rival));
    add_deposit("tea", None);
    add_deposit("bananas", Some(ACTOR));
    game.systems.environment.hazards.insert(
        flooded,
        HazardMetadata {
            flooded: true,
            ..Default::default()
        },
    );
    game.systems.air.fallout.insert(fallout, game.turn + 1);

    for (enabled, rival_envoys, gold) in [(false, 0, 0), (true, 0, 2500), (true, 3, 0)] {
        game.systems.culture.corporations.enabled = enabled;
        game.players
            .get_mut(rival)
            .unwrap()
            .envoys
            .insert(city_state, rival_envoys);
        assert_eq!(
            resources::connected_luxuries(&rules, &game, ACTOR),
            [("tea".into(), 1)].into()
        );
        assert_eq!(culture::monopoly_gold(&rules, &game, ACTOR), gold);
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

#[test]
fn public_industry_corporation_and_product_choices_survive_a_snapshot() {
    let (mut sim, city, [site, vacant]) = fixture(true);
    reject(&mut sim, project(city));
    reject(&mut sim, industry(vacant));
    reject(&mut sim, improve(vacant, "industry"));
    reject(&mut sim, improve(vacant, "corporation"));
    execute_offered(&mut sim, improve(vacant, "plantation"));
    execute_offered(&mut sim, industry(site));
    assert_eq!(sim.game.units.get(site.0).unwrap().charges, 1);
    reject(&mut sim, project(city));

    execute_offered(&mut sim, Command::DisbandUnit { unit: site.0 });
    let merchant = merchant_at(&mut sim, site.1);
    execute_offered(
        &mut sim,
        culture(CultureCommand::CreateCorporation {
            person: merchant,
            plot: site.1,
        }),
    );
    let person = &sim.game.systems.culture.people[merchant as usize];
    assert_eq!(person.charges, 0);
    assert!(matches!(person.location, culture::PersonLocation::Retired));
    reject(&mut sim, placement(city));
    execute_offered(&mut sim, project(city));
    production::add(
        &sim.rules,
        &mut sim.game,
        city,
        sim.rules.projects["create_product"].cost,
    )
    .unwrap();
    let mut trace = vec![];
    let set_pillaged = |sim: &mut Simulator, pillaged| {
        sim.game
            .board
            .get_mut(site.1)
            .unwrap()
            .improvement
            .as_mut()
            .unwrap()
            .pillaged = pillaged;
    };
    set_pillaged(&mut sim, true);
    assert!(!complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut trace
    ));
    assert!(
        sim.game
            .systems
            .culture
            .corporations
            .pending_products
            .is_empty()
    );
    set_pillaged(&mut sim, false);
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut trace
    ));
    assert!(sim.game.systems.culture.works.is_empty());
    let mut foreign = Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    };
    foreign.game.active_player = PlayerId(1);
    let view = foreign.player_view().unwrap();
    let order = placement(city);
    assert!(!view.allows(&order).unwrap());
    assert!(
        view.culture_options(culture::DecisionScope::City(city))
            .is_empty()
    );
    assert!(sim.player_view().unwrap().allows(&order).unwrap());

    let snapshot = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert!(resumed.game.systems.culture.corporations.enabled);
    for game in [&mut sim, &mut resumed] {
        execute_offered(game, placement(city));
        assert_eq!(
            game.game.systems.culture.works[0].kind,
            culture::WorkKind::Product
        );
        assert_eq!(culture::product_yields(&game.game, 0).science, 300);
        reject(game, placement(city));
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        resumed.snapshot_json().unwrap()
    );
}
