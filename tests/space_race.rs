use c6_sim::model::UnitKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::{ProjectKind};
use c6_sim::research::membership::TechnologyId;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command, MovementPoints, Simulator, diplomacy,
    engine::{
        AttackMode, AttackTarget, Error, Obligation, Report, complete_city_production,
        transfer_city,
    },
    environment,
    geography::{self, Discovery, NaturalWonder},
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{
        District, Phase, PlayerKind, Production, Religion, Terrain, Unit, Victory,
        VictoryConditions, VictoryKind,
    },
    production, query, religion,
    research_boosts::Historical,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    space_race::{self, EXPEDITION_DESTINATION, Expedition, SpaceProject, SpaceRacePhase},
    systems::{CaptureDisposition, SystemCommand},
    visibility,
};
use std::sync::Arc;

fn fixture(natural_wonder_pool: Option<Vec<String>>) -> (Simulator, PlayerId, CityId, DistrictId) {
    fixture_with_config(GameConfig {
        natural_wonder_pool,
        ..Default::default()
    })
}

fn fixture_with_config(config: GameConfig) -> (Simulator, PlayerId, CityId, DistrictId) {
    fixture_with_players(config, 2)
}

fn fixture_with_players(
    config: GameConfig,
    major_players: u32,
) -> (Simulator, PlayerId, CityId, DistrictId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..config
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    crate::founding::found_first_city(&mut sim, actor);
    let player = sim.game.players.get_mut(actor).unwrap();
    // The fixture starts with a vacant civic track so Moon Landing Culture can bank.
    player.civic_research.selected = None;
    player.technologies.extend([
        TechnologyId::Rocketry,
        TechnologyId::Satellites,
        TechnologyId::Nanotechnology,
        TechnologyId::SmartMaterials,
        TechnologyId::OffworldMission,
    ]);
    let city = player.cities[0];
    let c = sim.game.cities.get(city).unwrap();
    let plot = c.territory.iter().copied().find(|p| *p != c.plot).unwrap();
    let site = sim.game.board.get_mut(plot).unwrap();
    site.terrain = Terrain::Grassland;
    site.resource = None;
    site.feature = None;
    site.hills = true;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let item = Production::District {
        kind: DistrictKind::Spaceport,
        plot,
        layout: Default::default(),
    };
    let command = Command::SetProduction {
        city,
        production: item.clone(),
    };
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command)
    );
    assert!(sim.execute(actor, command.clone()).is_err());
    sim.game.board.get_mut(plot).unwrap().hills = false;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command)
    );
    sim.execute(actor, command).unwrap();
    assert!(query::can_produce(&sim.rules, &sim.game, city, &item).is_ok());
    assert!(
        sim.execute(actor, project_order(city, SpaceProject::EarthSatellite))
            .is_err()
    );
    complete(&mut sim, city);
    let spaceport = sim.game.board.get(plot).unwrap().district.unwrap();
    (sim, actor, city, spaceport)
}

fn project_order(city: CityId, project: SpaceProject) -> Command {
    Command::SetProduction {
        city,
        production: Production::Project(project.kind()),
    }
}

fn fund_active_order(sim: &mut Simulator, city: CityId) {
    let item = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .production
        .clone()
        .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    let remaining = cost - production::progress(&sim.game, city);
    production::add(&sim.rules, &mut sim.game, city, remaining.max(0)).unwrap();
}

fn complete(sim: &mut Simulator, city: CityId) {
    fund_active_order(sim, city);
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
}

fn launch_to_mars(sim: &mut Simulator, actor: PlayerId, city: CityId) {
    for project in [
        SpaceProject::EarthSatellite,
        SpaceProject::MoonLanding,
        SpaceProject::MarsColony,
    ] {
        sim.execute(actor, project_order(city, project)).unwrap();
        complete(sim, city);
    }
}

fn expedition(sim: &Simulator, actor: PlayerId) -> Expedition {
    let SpaceRacePhase::Expedition(expedition) = sim.game.players.get(actor).unwrap().space_race
    else {
        panic!("expedition has not launched");
    };
    expedition
}

fn end_turn(sim: &mut Simulator, actor: PlayerId) -> Report {
    loop {
        let view = sim.player_view().unwrap();
        let Some(obligation) = view.obligations().first() else {
            break;
        };
        if *obligation == Obligation::PolicyLoadout {
            configuration_fixture::repair(sim, actor);
            continue;
        }
        let command = view
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|command| match (obligation, command) {
                (Obligation::Research, Command::ChooseResearch { .. })
                | (Obligation::Civic, Command::ChooseCivic { .. }) => true,
                (
                    Obligation::Production(owed),
                    Command::SetProduction {
                        city,
                        production: Production::Unit(key),
                    },
                ) => owed == city && key.kind == UnitKind::Scout,
                _ => false,
            })
            .unwrap_or_else(|| panic!("missing test choice for {obligation:?}"));
        sim.execute(actor, command).unwrap();
    }
    let report = sim.execute(actor, Command::EndTurn).unwrap();
    if let Some(free_cities) = report
        .next_player
        .filter(|&id| sim.game.players.get(id).unwrap().kind == PlayerKind::FreeCities)
    {
        return sim.execute(free_cities, Command::EndTurn).unwrap();
    }
    report
}

fn found_additional_city(sim: &mut Simulator, actor: PlayerId) -> CityId {
    found_city_near(sim, actor, None)
}

fn found_city_near(sim: &mut Simulator, actor: PlayerId, near: Option<(PlotId, u32)>) -> CityId {
    let game = &mut sim.game;
    let plot = game
        .board
        .ids()
        .find(|&plot| {
            let tile = game.board.get(plot).unwrap();
            query::is_passable_land(tile)
                && tile.owner.is_none()
                && c6_sim::geography::natural_wonder_at(game, plot).is_none()
                && near.is_none_or(|(origin, radius)| {
                    game.board.distance(origin, plot).unwrap() <= radius
                })
                && !game.units.iter().any(|(_, unit)| unit.plot == plot)
                && game
                    .cities
                    .iter()
                    .all(|(_, city)| game.board.distance(city.plot, plot).unwrap() >= 4)
        })
        .unwrap();
    let settler = game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Settler,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(settler);
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Second city".into(),
        },
    )
    .unwrap();
    sim.game.board.get(plot).unwrap().city.unwrap()
}

fn install_district(
    sim: &mut Simulator,
    city: CityId,
    kind: DistrictKind,
    buildings: &[BuildingKind],
) -> DistrictId {
    let c = sim.game.cities.get(city).unwrap();
    let plot = c
        .territory
        .iter()
        .copied()
        .find(|&plot| plot != c.plot && sim.game.board.get(plot).unwrap().district.is_none())
        .unwrap();
    let district = sim.game.districts.insert(District {
        city,
        plot,
        kind,
        buildings: buildings.iter().copied().collect(),
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(plot).unwrap().district = Some(district);
    district
}

#[test]
fn satellite_discovers_hidden_natural_wonders_once_without_sight() {
    let (mut sim, actor, city, _) = fixture(Some(Vec::new()));
    let player = sim.game.players.get(actor).unwrap();
    let visible = player.visible.clone();
    let met = player.met.clone();
    let continents = sim.game.systems.geography.knowledge[&actor]
        .continents
        .clone();
    let board = &sim.game.board;
    let open_land = |plot| {
        let tile = board.get(plot).unwrap();
        tile.owner.is_none()
            && query::is_passable_land(tile)
            && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
    };
    let (plot, site) = board
        .ids()
        .filter(|&plot| {
            open_land(plot)
                && sim
                    .game
                    .players
                    .iter()
                    .all(|(_, player)| !player.discovered.contains(&plot))
        })
        .find_map(|plot| {
            board
                .neighbors(plot)
                .into_iter()
                .find(|&p| open_land(p))
                .map(|site| (plot, site))
        })
        .expect("unexplored land next to a Scout site");
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Desert;
    tile.resource = None;
    let kind = NaturalWonder::DelicateArch;
    let wonder = geography::place_wonder(&mut sim.game, kind, [plot].into()).unwrap();
    let other = sim.game.players.ids().find(|&id| id != actor).unwrap();
    let rng = sim.game.rng.clone();

    sim.execute(actor, project_order(city, SpaceProject::EarthSatellite))
        .unwrap();
    complete(&mut sim, city);

    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), actor);
    assert_eq!(view.known_plot(plot).unwrap().terrain, Terrain::Desert);
    assert!(!view.is_visible(plot));
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.visible, visible);
    assert_eq!(player.met, met);
    let geography = &sim.game.systems.geography;
    assert!(geography.knowledge[&actor].wonders.contains(&wonder));
    assert_eq!(
        geography::natural_wonder_at(&sim.game, plot),
        Some((wonder, kind))
    );
    assert_eq!(geography.wonders[&wonder].tiles, [plot].into());
    assert_eq!(geography.knowledge[&actor].continents, continents);
    assert_eq!(geography.first_discoverers[&wonder], actor);
    assert!(geography.knowledge[&other].wonders.is_empty());
    assert!(geography.discoveries.contains(&Discovery::NaturalWonder {
        player: actor,
        wonder,
        first: true,
    }));
    let counters = &sim.game.systems.research_boosts.players[&actor].counters;
    let discovery_count = counters[&Historical::NaturalWonderDiscovered];
    assert_eq!(discovery_count, 1);
    assert!(sim.game.systems.environment.events.iter().any(|event| {
        matches!(event, environment::Event::HistoricMoment {
            player,
            moment: environment::HistoricMoment::NaturalWonder { key },
            points,
        } if *player == actor && key == geography::definition(kind).key && *points > 0)
    }));
    assert_eq!(sim.game.rng, rng);

    let scout = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Scout,
        hp: 100,
        plot: site,
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(scout);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(sim.game.players.get(actor).unwrap().visible.contains(&plot));
    assert_eq!(sim.game.units.get(scout).unwrap().experience, 0);
    assert_eq!(
        sim.game.systems.research_boosts.players[&actor].counters
            [&Historical::NaturalWonderDiscovered],
        discovery_count
    );
}

#[test]
fn sequence_satellite_fog_moon_culture_and_arrival_use_real_lifecycle() {
    let (mut sim, actor, city, _) = fixture(None);
    let moon = project_order(city, SpaceProject::MoonLanding);
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&moon)
    );
    assert!(sim.execute(actor, moon.clone()).is_err());
    let laser = project_order(city, SpaceProject::TerrestrialLaser);
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&laser)
    );

    let before = sim.player_view().unwrap();
    let unseen = sim
        .game
        .board
        .ids()
        .find(|&plot| before.known_plot(plot).is_none())
        .unwrap();
    let player = sim.game.players.get(actor).unwrap();
    let visible = player.visible.clone();
    let met = before.known_players().map(|(id, _)| id).collect::<Vec<_>>();
    let own_units = before.owned_units().map(|(id, _)| id).collect::<Vec<_>>();
    let sightings = before.entity_knowledge().map(|facts| facts.units.clone());
    sim.game.board.get_mut(unseen).unwrap().resource = Some(ResourceKind::Aluminum);
    sim.execute(actor, project_order(city, SpaceProject::EarthSatellite))
        .unwrap();
    complete(&mut sim, city);
    let after = sim.player_view().unwrap();
    assert_eq!(after.known_plots().count(), sim.game.board.plots.len());
    assert_eq!(sim.game.players.get(actor).unwrap().visible, visible);
    assert_eq!(
        after.known_players().map(|(id, _)| id).collect::<Vec<_>>(),
        met
    );
    assert_eq!(after.known_plot(unseen).unwrap().resource, None);
    assert_eq!(
        after.owned_units().map(|(id, _)| id).collect::<Vec<_>>(),
        own_units
    );
    assert_eq!(
        after.entity_knowledge().map(|facts| &facts.units),
        sightings.as_ref()
    );
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&project_order(city, SpaceProject::EarthSatellite))
    );

    let other_city = found_additional_city(&mut sim, actor);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&moon)
    );
    sim.execute(actor, moon).unwrap();
    let other_science = query::city_yields(&sim.rules, &sim.game, other_city).science;
    assert!(other_science > 0);
    let science = query::city_yields(&sim.rules, &sim.game, city).science + other_science;
    let culture = sim.game.players.get(actor).unwrap().civic_research.overflow;
    complete(&mut sim, city);
    assert_eq!(
        sim.game
            .players
            .get(actor)
            .unwrap()
            .civic_research
            .overflow
            .hundredths(),
        culture.hundredths() + 10 * science
    );
    sim.execute(actor, project_order(city, SpaceProject::MarsColony))
        .unwrap();
    complete(&mut sim, city);
    let launch = project_order(city, SpaceProject::ExoplanetExpedition);
    sim.execute(actor, launch).unwrap();
    fund_active_order(&mut sim, city);
    end_turn(&mut sim, actor);
    assert_eq!(
        sim.game.players.get(actor).unwrap().space_race,
        SpaceRacePhase::MarsColony
    );
    let other = sim.game.active_player;
    assert_eq!(sim.player_view().unwrap().expedition_speed(), None);
    end_turn(&mut sim, other);
    assert_eq!(
        sim.game.players.get(actor).unwrap().space_race,
        SpaceRacePhase::Expedition(Expedition::default())
    );
    assert_eq!(sim.player_view().unwrap().expedition_speed(), Some(1));
    sim.game.players.get_mut(actor).unwrap().space_race = SpaceRacePhase::Expedition(Expedition {
        light_years: EXPEDITION_DESTINATION - 1,
        lagrange_stations: 0,
    });
    end_turn(&mut sim, actor);
    assert_eq!(sim.game.phase, Phase::Decisions);
    end_turn(&mut sim, other);
    assert_eq!(sim.game.phase, Phase::Finished);
    let winner = sim.game.world.winner.as_ref().unwrap();
    assert_eq!(winner.player, actor);
    assert_eq!(winner.kind, VictoryKind::Science);
}

#[test]
fn expedition_destination_tracks_game_speed_through_end_turn_and_snapshots() {
    for (game_speed, hundredths, threshold) in [
        (GameSpeed::Online, 2500, 25),
        (GameSpeed::Quick, 3350, 34),
        (GameSpeed::Standard, 5000, EXPEDITION_DESTINATION),
        (GameSpeed::Epic, 7500, 75),
        (GameSpeed::Marathon, 15000, 150),
    ] {
        let (mut sim, actor, city, _) = fixture_with_config(GameConfig {
            game_speed,
            turn_limit: 200,
            ..Default::default()
        });
        let other = sim.game.players.ids().find(|&id| id != actor).unwrap();
        launch_to_mars(&mut sim, actor, city);
        let before = sim.player_view().unwrap();
        assert_eq!(before.expedition_destination(), None);
        assert_eq!(before.expedition_speed(), None);
        sim.execute(
            actor,
            project_order(city, SpaceProject::ExoplanetExpedition),
        )
        .unwrap();
        complete(&mut sim, city);
        let view = sim.player_view().unwrap();
        let destination = view.expedition_destination().unwrap();
        assert_eq!(destination.hundredths(), hundredths);
        assert_eq!(destination.whole_light_years(), threshold);
        assert_eq!(view.expedition_speed(), Some(1));

        let near_arrival = Expedition {
            light_years: threshold - 2,
            lagrange_stations: 0,
        };
        sim.game.players.get_mut(actor).unwrap().space_race =
            SpaceRacePhase::Expedition(near_arrival);
        let serialized = sim.snapshot_json().unwrap();
        sim = Simulator::from_snapshot_json(sim.rules.clone(), &serialized).unwrap();
        assert_eq!(
            sim.player_view().unwrap().expedition_destination(),
            Some(destination)
        );
        end_turn(&mut sim, actor);
        assert_eq!(
            sim.game.players.get(actor).unwrap().space_race,
            SpaceRacePhase::Expedition(near_arrival)
        );
        let rival = sim.player_view().unwrap();
        assert_eq!(rival.player(), other);
        assert_eq!(rival.expedition_destination(), None);
        assert_eq!(rival.expedition_speed(), None);
        assert_eq!(
            sim.game.players.get(other).unwrap().space_race,
            SpaceRacePhase::BeforeLaunch
        );
        end_turn(&mut sim, other);
        assert_eq!(sim.game.phase, Phase::Decisions, "{game_speed:?}");
        assert_eq!(
            sim.game.players.get(actor).unwrap().space_race,
            SpaceRacePhase::Expedition(Expedition {
                light_years: threshold - 1,
                ..near_arrival
            })
        );

        // Three light-years of travel cross the destination in a single settlement.
        configuration_fixture::repair(&mut sim, actor);
        sim.game
            .systems
            .congress
            .bonuses
            .entry(actor)
            .or_default()
            .expedition_speed = 2;
        sim.execute(actor, project_order(city, SpaceProject::TerrestrialLaser))
            .unwrap();
        fund_active_order(&mut sim, city);
        end_turn(&mut sim, actor);
        assert_eq!(sim.game.phase, Phase::Decisions, "{game_speed:?}");
        end_turn(&mut sim, other);
        assert_eq!(sim.game.phase, Phase::Finished, "{game_speed:?}");
        let winner = sim.game.world.winner.as_ref().unwrap();
        assert_eq!(winner.player, actor);
        assert_eq!(winner.kind, VictoryKind::Science);
        assert_eq!(
            sim.game.cities.get(city).unwrap().completed_projects
                [&SpaceProject::TerrestrialLaser.kind()],
            1
        );
        let arrived = Expedition {
            light_years: threshold + 2,
            lagrange_stations: 0,
        };
        assert_eq!(
            sim.game.players.get(actor).unwrap().space_race,
            SpaceRacePhase::Expedition(arrived)
        );

        let serialized = sim.snapshot_json().unwrap();
        sim = Simulator::from_snapshot_json(sim.rules.clone(), &serialized).unwrap();
        assert_eq!(
            sim.game.players.get(actor).unwrap().space_race,
            SpaceRacePhase::Expedition(arrived)
        );
    }
}

fn victory_details(victory: &Victory) -> (PlayerId, VictoryKind, u32) {
    (victory.player, victory.kind, victory.turn)
}

fn restore_legacy_victory_snapshot(sim: Simulator) -> Simulator {
    let mut legacy: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    legacy["game"]["world"]
        .as_object_mut()
        .unwrap()
        .remove("stock_activation_victory");
    Simulator::from_snapshot_json(sim.rules, &legacy.to_string()).unwrap()
}

#[test]
fn the_first_arriving_teammate_wins_for_the_team_after_opening_readiness() {
    let (mut sim, representative, _, _) = fixture_with_config(GameConfig {
        victory_conditions: VictoryConditions::from_enabled([VictoryKind::Science]),
        ..Default::default()
    });
    let teammate = sim
        .game
        .players
        .ids()
        .find(|&id| id != representative)
        .unwrap();
    for member in [representative, teammate] {
        sim.game.players.get_mut(member).unwrap().team = Some(7);
    }
    let player = sim.game.players.get_mut(teammate).unwrap();
    player.space_race = SpaceRacePhase::Expedition(Expedition {
        light_years: EXPEDITION_DESTINATION - 1,
        lagrange_stations: 0,
    });
    let unit = *player
        .units
        .iter()
        .find(|&&id| sim.game.units.get(id).unwrap().kind == UnitKind::Warrior)
        .unwrap();
    let state = sim.game.units.get_mut(unit).unwrap();
    state.movement = MovementPoints::ZERO;
    state.attacks_remaining = 0;
    let turn = sim.game.turn;
    let mut sim = restore_legacy_victory_snapshot(sim);

    assert!(c6_sim::systems::victories(&sim.rules, &sim.game).is_empty());
    end_turn(&mut sim, representative);

    assert_eq!(sim.game.active_player, teammate);
    assert_eq!(sim.game.phase, Phase::Finished);
    let victory = (representative, VictoryKind::Science, turn);
    assert_eq!(
        sim.game.world.winner.as_ref().map(victory_details),
        Some(victory)
    );
    let eligible = c6_sim::systems::victories(&sim.rules, &sim.game);
    assert_eq!(eligible.len(), 1);
    assert_eq!(victory_details(&eligible[0]), victory);
    assert_eq!(
        expedition(&sim, teammate).light_years,
        EXPEDITION_DESTINATION
    );
    let state = sim.game.units.get(unit).unwrap();
    assert!(state.movement > MovementPoints::ZERO);
    assert!(state.attacks_remaining > 0);
}

#[test]
fn a_legacy_arrival_is_silent_and_keeps_its_team_requirement_satisfied() {
    let (mut sim, representative, _, _) = fixture_with_config(GameConfig {
        victory_conditions: VictoryConditions::from_enabled([VictoryKind::Science]),
        ..Default::default()
    });
    let teammate = sim
        .game
        .players
        .ids()
        .find(|&id| id != representative)
        .unwrap();
    for (member, light_years) in [
        (representative, EXPEDITION_DESTINATION),
        (teammate, EXPEDITION_DESTINATION - 1),
    ] {
        let player = sim.game.players.get_mut(member).unwrap();
        player.team = Some(7);
        player.space_race = SpaceRacePhase::Expedition(Expedition {
            light_years,
            lagrange_stations: 0,
        });
    }
    let sim = restore_legacy_victory_snapshot(sim);
    let mut legacy: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let requirements = legacy["game"]["world"]["stock_activation_victory"]["requirements"]
        .as_array_mut()
        .unwrap();
    let registered = requirements.len();
    requirements.retain(|requirement| requirement.pointer("/Roster/Science").is_none());
    assert_eq!(requirements.len() + 1, registered);
    let mut sim = Simulator::from_snapshot_json(sim.rules, &legacy.to_string()).unwrap();
    let migrated: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let requirements = migrated["game"]["world"]["stock_activation_victory"]["requirements"]
        .as_array()
        .unwrap();
    assert!(requirements.iter().any(|requirement| {
        requirement
            .pointer("/Roster/Science/satisfied")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
    }));

    end_turn(&mut sim, representative);
    assert_eq!(sim.game.active_player, teammate);
    assert_eq!(sim.game.phase, Phase::Decisions);
    assert_eq!(
        expedition(&sim, teammate).light_years,
        EXPEDITION_DESTINATION
    );

    end_turn(&mut sim, teammate);
    assert_eq!(sim.game.active_player, representative);
    assert_eq!(sim.game.phase, Phase::Decisions);
    assert!(sim.game.world.winner.is_none());
    assert_eq!(
        expedition(&sim, representative).light_years,
        EXPEDITION_DESTINATION + 1
    );
    let eligible = c6_sim::systems::victories(&sim.rules, &sim.game);
    assert_eq!(eligible.len(), 1);
    assert_eq!(eligible[0].player, representative);
}

#[test]
fn liberation_of_an_arrived_expedition_only_retests_an_existing_team_requirement() {
    for has_living_teammate in [false, true] {
        let (mut sim, founder, city, _) = fixture_with_players(
            GameConfig {
                victory_conditions: VictoryConditions::from_enabled([VictoryKind::Science]),
                ..Default::default()
            },
            3,
        );
        let (liberator, teammate) = {
            let mut rivals = sim.game.players.ids().filter(|&id| id != founder);
            (rivals.next().unwrap(), rivals.next().unwrap())
        };
        if has_living_teammate {
            for member in [founder, teammate] {
                sim.game.players.get_mut(member).unwrap().team = Some(7);
            }
        }
        sim.game.players.get_mut(founder).unwrap().space_race =
            SpaceRacePhase::Expedition(Expedition {
                light_years: EXPEDITION_DESTINATION,
                lagrange_stations: 0,
            });
        let mut sim = restore_legacy_victory_snapshot(sim);
        end_turn(&mut sim, founder);
        assert_eq!(sim.game.active_player, liberator);

        let center = sim.game.cities.get_mut(city).unwrap();
        center.hp = 1;
        let from = sim
            .game
            .board
            .neighbors(center.plot)
            .into_iter()
            .find(|&plot| {
                query::is_passable_land(sim.game.board.get(plot).unwrap())
                    && !sim.game.units.iter().any(|(_, unit)| unit.plot == plot)
            })
            .unwrap();
        let attacker = sim.game.units.insert(Unit {
            owner: liberator,
            kind: UnitKind::Warrior,
            plot: from,
            hp: 100,
            movement: MovementPoints::from_whole(2),
            attacks_remaining: 1,
            ..Default::default()
        });
        sim.game
            .players
            .get_mut(liberator)
            .unwrap()
            .units
            .push(attacker);
        sim.game.diplomacy.relation_mut(liberator, founder).at_war = true;
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        sim.execute(
            liberator,
            Command::Attack {
                attacker,
                target: AttackTarget::City(city),
                mode: AttackMode::Melee,
            },
        )
        .unwrap();
        assert!(!sim.game.players.get(founder).unwrap().alive);
        assert!(sim.game.world.winner.is_none());

        sim.execute(
            liberator,
            Command::System(SystemCommand::ResolveCapturedCity {
                city,
                disposition: CaptureDisposition::Liberate,
            }),
        )
        .unwrap();
        assert!(sim.game.players.get(founder).unwrap().alive);
        assert_eq!(sim.game.cities.get(city).unwrap().owner, founder);
        assert_eq!(
            sim.game.world.winner.as_ref().map(victory_details),
            has_living_teammate.then_some((founder, VictoryKind::Science, sim.game.turn))
        );
    }
}

#[test]
fn passive_religious_victory_precedes_expedition_arrival_in_the_same_activation() {
    let (mut sim, actor, city, _) = fixture_with_config(GameConfig {
        victory_conditions: VictoryConditions::from_enabled([
            VictoryKind::Science,
            VictoryKind::Religion,
        ]),
        ..Default::default()
    });
    end_turn(&mut sim, actor);
    let rival = sim.game.active_player;
    let origin = sim.game.cities.get(city).unwrap().plot;
    let rival_city = found_city_near(&mut sim, rival, Some((origin, 8)));
    let religion = sim.game.world.religions.insert(Religion {
        founder: actor,
        name: "Test faith".into(),
        holy_city: Some(city),
        ..Default::default()
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.religion = Some(religion);
    player.space_race = SpaceRacePhase::Expedition(Expedition {
        light_years: EXPEDITION_DESTINATION - 1,
        lagrange_stations: 0,
    });
    religion::force_majority(&mut sim.game, city, religion);
    let secular = sim.game.systems.religion.secular_pressure[&rival_city];
    religion::add_pressure(&mut sim.game, rival_city, religion, secular - 1);
    assert_eq!(
        religion::majority(sim.game.cities.get(rival_city).unwrap()),
        None
    );

    end_turn(&mut sim, rival);

    assert_eq!(
        religion::majority(sim.game.cities.get(rival_city).unwrap()),
        Some(religion)
    );
    assert_eq!(sim.game.phase, Phase::Finished);
    assert_eq!(
        sim.game.world.winner.as_ref().map(victory_details),
        Some((actor, VictoryKind::Religion, sim.game.turn))
    );
    assert_eq!(expedition(&sim, actor).light_years, EXPEDITION_DESTINATION);
}

#[test]
fn science_victory_survives_losing_the_final_city_to_loyalty_during_activation() {
    let (mut sim, actor, city, _) = fixture_with_config(GameConfig {
        victory_conditions: VictoryConditions::from_enabled([VictoryKind::Science]),
        ..Default::default()
    });
    launch_to_mars(&mut sim, actor, city);
    sim.execute(
        actor,
        project_order(city, SpaceProject::ExoplanetExpedition),
    )
    .unwrap();
    complete(&mut sim, city);
    sim.game.players.get_mut(actor).unwrap().space_race = SpaceRacePhase::Expedition(Expedition {
        light_years: EXPEDITION_DESTINATION - 1,
        lagrange_stations: 0,
    });

    end_turn(&mut sim, actor);
    let rival = sim.game.active_player;
    let origin = sim.game.cities.get(city).unwrap().plot;
    let rival_city = found_city_near(&mut sim, rival, Some((origin, 8)));
    let city_state = sim.game.cities.get_mut(rival_city).unwrap();
    let old_population = city_state.population;
    city_state.population = 20;
    religion::on_population_changed(&mut sim.game, rival_city, old_population);
    c6_sim::city_economy::assign_citizens(&sim.rules, &mut sim.game, rival_city);
    for (observer, other) in [(actor, rival), (rival, actor)] {
        sim.game
            .players
            .get_mut(observer)
            .unwrap()
            .met
            .insert(other);
    }
    sim.game.cities.get_mut(city).unwrap().set_loyalty(1);
    assert!(c6_sim::diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).total_units() < 0);

    end_turn(&mut sim, rival);

    assert!(!sim.game.players.get(actor).unwrap().alive);
    let city_owner = sim.game.cities.get(city).unwrap().owner;
    assert_eq!(
        sim.game.players.get(city_owner).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert_eq!(sim.game.phase, Phase::Finished);
    assert_eq!(sim.game.active_player, actor);
    assert_eq!(
        sim.game.world.winner.as_ref().map(victory_details),
        Some((actor, VictoryKind::Science, sim.game.turn))
    );
    assert_eq!(expedition(&sim, actor).light_years, EXPEDITION_DESTINATION);
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
}

#[test]
fn laser_projects_continue_after_arrival_when_science_victory_is_disabled() {
    for game_speed in [GameSpeed::Online, GameSpeed::Marathon] {
        let (mut sim, actor, city, _) = fixture_with_config(GameConfig {
            game_speed,
            no_turn_limit: true,
            victory_conditions: VictoryConditions::from_enabled([]),
            ..Default::default()
        });
        launch_to_mars(&mut sim, actor, city);
        sim.execute(
            actor,
            project_order(city, SpaceProject::ExoplanetExpedition),
        )
        .unwrap();
        complete(&mut sim, city);
        let boundary = space_race::expedition_destination(&sim.game).whole_light_years();
        sim.game.players.get_mut(actor).unwrap().space_race =
            SpaceRacePhase::Expedition(Expedition {
                light_years: boundary - 1,
                lagrange_stations: 0,
            });

        let laser = project_order(city, SpaceProject::TerrestrialLaser);
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&laser)
        );
        sim.execute(actor, laser.clone()).unwrap();
        fund_active_order(&mut sim, city);
        end_turn(&mut sim, actor);
        let other = sim.game.active_player;
        end_turn(&mut sim, other);
        assert_eq!(sim.game.phase, Phase::Decisions);
        assert!(sim.game.world.winner.is_none());
        assert_eq!(
            sim.game.cities.get(city).unwrap().completed_projects
                [&SpaceProject::TerrestrialLaser.kind()],
            1
        );
        configuration_fixture::repair(&mut sim, actor);
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&laser)
        );
        sim.execute(actor, laser).unwrap();

        end_turn(&mut sim, actor);
        end_turn(&mut sim, other);
        assert_eq!(
            sim.game.players.get(actor).unwrap().space_race,
            SpaceRacePhase::Expedition(Expedition {
                light_years: boundary + 1,
                lagrange_stations: 0,
            })
        );
    }
}

#[test]
fn standard_lagrange_expedition_replays_native_trajectory_after_snapshot() {
    let (mut sim, actor, city, _) = fixture_with_config(GameConfig {
        game_speed: GameSpeed::Standard,
        victory_conditions: VictoryConditions::from_enabled([VictoryKind::Science]),
        ..Default::default()
    });
    // Supply enough ordinary city Production to finish from the staged investment.
    install_district(
        &mut sim,
        city,
        DistrictKind::IndustrialZone,
        &[BuildingKind::Workshop, BuildingKind::Factory],
    );
    launch_to_mars(&mut sim, actor, city);
    sim.execute(
        actor,
        project_order(city, SpaceProject::ExoplanetExpedition),
    )
    .unwrap();
    complete(&mut sim, city);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(ResourceKind::Aluminum, 40);
    let aluminum = |sim: &Simulator| {
        let player = sim.game.players.get(actor).unwrap();
        (
            player.resources[ResourceKind::Aluminum],
            player
                .reserved_resources
                .get(ResourceKind::Aluminum)
                .copied()
                .unwrap_or(0),
        )
    };
    let laser = Production::Project(SpaceProject::LagrangeLaser.kind());
    let laser_work = |run: &Simulator| {
        run.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .exact_investment(&laser)
    };
    let check_expedition = |run: &Simulator, light_years, speed| {
        assert_eq!(
            expedition(run, actor),
            Expedition {
                light_years,
                lagrange_stations: speed - 1,
            }
        );
        assert_eq!(
            space_race::expedition_speed(&run.rules, &run.game, actor),
            Some(speed)
        );
    };
    let rival = sim.game.players.ids().find(|&id| id != actor).unwrap();
    let advance_owner = |run: &mut Simulator| {
        let previous_turn = run.game.turn;
        let previous_expedition = expedition(run, actor);
        let previous_aluminum = aluminum(run);
        assert_eq!(end_turn(run, actor).next_player, Some(rival));
        assert_eq!(run.game.turn, previous_turn);
        assert_eq!(expedition(run, actor), previous_expedition);
        assert_eq!(aluminum(run), previous_aluminum);
        assert!(run.game.world.winner.is_none());
        let report = end_turn(run, rival);
        assert_eq!(run.game.active_player, actor);
        assert_eq!(run.game.turn, previous_turn + 1);
        report
    };

    // Use the order turn as the anchor for the native T421–T447 sequence.
    let order_turn = sim.game.turn;
    assert_eq!(
        query::production_cost_in_city(&sim.rules, &sim.game, city, &laser),
        Some(60_000)
    );
    sim.execute(actor, project_order(city, SpaceProject::LagrangeLaser))
        .unwrap();
    check_expedition(&sim, 0, 1);
    assert_eq!(
        sim.game.cities.get(city).unwrap().production.as_ref(),
        Some(&laser)
    );
    assert_eq!(laser_work(&sim), production::ProductionWork::ZERO);
    assert_eq!(aluminum(&sim), (40, 30));

    assert_eq!(advance_owner(&mut sim).next_player, Some(actor));
    check_expedition(&sim, 1, 1);
    assert_eq!(aluminum(&sim), (10, 0));
    assert!(sim.game.world.winner.is_none());
    let city_state = sim.game.cities.get_mut(city).unwrap();
    assert_eq!(city_state.production.as_ref(), Some(&laser));
    assert!(
        !city_state
            .completed_projects
            .contains_key(&SpaceProject::LagrangeLaser.kind())
    );
    let power_required = city_state.power.required;
    let investment = city_state
        .production_bank
        .investments
        .iter_mut()
        .find(|investment| investment.item == laser)
        .unwrap();
    // The first work came from the fixture city. Stage only its laser investment at
    // the exact Q8 value used between native T422 and T423.
    let staged_work = production::ProductionWork::from_raw_q8(151_468);
    assert!(investment.invested > production::ProductionWork::ZERO);
    assert!(investment.invested < staged_work);
    investment.invested = staged_work;

    let prior = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(sim.rules.clone(), &prior).unwrap();
    assert_eq!(resumed.snapshot_json().unwrap(), prior);
    for run in [&mut sim, &mut resumed] {
        assert_eq!(laser_work(run), staged_work);
        assert_eq!(advance_owner(run).next_player, Some(actor));
        assert_eq!(run.game.phase, Phase::Decisions);
        check_expedition(run, 2, 2);
        assert!(run.game.world.winner.is_none());
        assert!(c6_sim::systems::victories(&run.rules, &run.game).is_empty());
        let completed_city = run.game.cities.get(city).unwrap();
        for project in [
            SpaceProject::EarthSatellite,
            SpaceProject::MoonLanding,
            SpaceProject::MarsColony,
            SpaceProject::ExoplanetExpedition,
            SpaceProject::LagrangeLaser,
        ] {
            assert_eq!(completed_city.completed_projects[&project.kind()], 1);
        }
        assert!(completed_city.production.is_none());
        assert!(completed_city.production_bank.queue.is_empty());
        assert!(completed_city.production_bank.investment(&laser).is_none());
        assert_eq!(completed_city.power.required, power_required);
        assert_eq!(aluminum(run), (10, 0));

        for distance in (4..=48).step_by(2) {
            assert_eq!(advance_owner(run).next_player, Some(actor));
            assert_eq!(run.game.phase, Phase::Decisions);
            check_expedition(run, distance, 2);
            assert!(run.game.world.winner.is_none());
        }
        assert_eq!(run.game.turn, order_turn + 25);

        // Start a fresh build so the last activation's work is visible in the bank.
        run.execute(
            actor,
            Command::SetProduction {
                city,
                production: Production::Building(BuildingKind::Monument),
            },
        )
        .unwrap();
        let progress = production::progress(&run.game, city);
        let report = advance_owner(run);
        assert_eq!(report.next_player, None);
        assert_eq!(report.round, order_turn + 26);
        assert_eq!(run.game.phase, Phase::Finished);
        check_expedition(run, 50, 2);
        assert_eq!(
            run.game.world.winner.as_ref().map(victory_details),
            Some((actor, VictoryKind::Science, order_turn + 26))
        );
        assert!(production::progress(&run.game, city) > progress);
        assert_eq!(aluminum(run), (10, 0));
    }
    let finished = sim.snapshot_json().unwrap();
    assert_eq!(resumed.snapshot_json().unwrap(), finished);
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &finished).unwrap();
    assert!(matches!(restored.player_view(), Err(Error::GameOver)));
    assert!(matches!(
        restored.execute(actor, Command::EndTurn),
        Err(Error::GameOver)
    ));
    assert_eq!(restored.snapshot_json().unwrap(), finished);
}

#[test]
fn transferred_launch_and_lagrange_sources_stop_without_erasing_distance() {
    let (mut sim, actor, city, _) = fixture_with_config(GameConfig {
        victory_conditions: VictoryConditions::from_enabled([VictoryKind::Science]),
        ..Default::default()
    });
    launch_to_mars(&mut sim, actor, city);
    sim.execute(
        actor,
        project_order(city, SpaceProject::ExoplanetExpedition),
    )
    .unwrap();
    complete(&mut sim, city);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(ResourceKind::Aluminum, 30);
    sim.execute(actor, project_order(city, SpaceProject::LagrangeLaser))
        .unwrap();
    complete(&mut sim, city);
    end_turn(&mut sim, actor);
    let rival = sim.game.active_player;
    end_turn(&mut sim, rival);
    assert_eq!(expedition(&sim, actor).light_years, 2);

    transfer_city(&sim.rules, &mut sim.game, city, rival).unwrap();
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, actor),
        Some(0)
    );
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, rival),
        None
    );
    assert_eq!(expedition(&sim, actor).light_years, 2);
    assert_eq!(expedition(&sim, actor).lagrange_stations, 1);

    transfer_city(&sim.rules, &mut sim.game, city, actor).unwrap();
    let saved = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    assert_eq!(sim.player_view().unwrap().expedition_speed(), Some(0));
    end_turn(&mut sim, actor);
    end_turn(&mut sim, rival);
    assert_eq!(expedition(&sim, actor).light_years, 2);
}

#[test]
fn city_transfer_between_activations_stalls_only_the_former_owners_expedition() {
    let (mut sim, rival, rival_capital, _) = fixture_with_config(GameConfig {
        victory_conditions: VictoryConditions::from_enabled([VictoryKind::Science]),
        ..Default::default()
    });
    let launch = SpaceProject::ExoplanetExpedition;
    let lagrange = SpaceProject::LagrangeLaser;
    let terrestrial = SpaceProject::TerrestrialLaser;
    launch_to_mars(&mut sim, rival, rival_capital);
    sim.execute(rival, project_order(rival_capital, launch))
        .unwrap();
    complete(&mut sim, rival_capital);
    let technologies = sim.game.players.get(rival).unwrap().technologies.clone();
    let actor = end_turn(&mut sim, rival).next_player.unwrap();
    let capital = found_additional_city(&mut sim, actor);
    // The capital supplies Power so the laser is the transferred city's only load.
    let industrial_zone = install_district(
        &mut sim,
        capital,
        DistrictKind::IndustrialZone,
        &[
            BuildingKind::Workshop,
            BuildingKind::Factory,
            BuildingKind::CoalPowerPlant,
        ],
    );
    let power_plant = sim.game.districts.get(industrial_zone).unwrap().plot;
    let city = found_city_near(&mut sim, actor, Some((power_plant, 6)));
    for id in [capital, city] {
        install_district(&mut sim, id, DistrictKind::Spaceport, &[]);
    }
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civic_research.selected = None;
    player.technologies = technologies;
    player.resources.insert(ResourceKind::Aluminum, 60);
    player.resources.insert(ResourceKind::Coal, 12);
    for (from, to) in [(actor, rival), (rival, actor)] {
        if sim.game.players.get_mut(from).unwrap().met.insert(to) {
            diplomacy::on_players_met(&sim.rules, &mut sim.game, from, to);
        }
    }
    launch_to_mars(&mut sim, actor, city);
    for project in [launch, lagrange, terrestrial] {
        sim.execute(actor, project_order(city, project)).unwrap();
        complete(&mut sim, city);
    }

    let speed =
        |run: &Simulator, player| space_race::expedition_speed(&run.rules, &run.game, player);
    let distance = |run: &Simulator, player| expedition(run, player).light_years;
    let offer_city = |run: &mut Simulator, from, target| {
        configuration_fixture::repair(run, from);
        let offer = run.game.systems.diplomacy.offers.len() as u32;
        run.execute(
            from,
            Command::System(SystemCommand::Diplomacy(diplomacy::Command::Propose {
                target,
                give: diplomacy::Terms {
                    cities: vec![city],
                    ..Default::default()
                },
                receive: Default::default(),
                duration: 30,
            })),
        )
        .unwrap();
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::Respond {
            offer,
            accept: true,
        }))
    };

    end_turn(&mut sim, actor);
    end_turn(&mut sim, rival);
    let power = environment::effective_power(&sim.rules, &sim.game, city);
    assert_eq!(power.demand, 5);
    assert!(power.is_powered());
    assert_eq!(speed(&sim, actor), Some(3));
    let accept = offer_city(&mut sim, actor, rival);
    let actor_before = expedition(&sim, actor);
    assert_eq!(actor_before.lagrange_stations, 1);
    assert!(actor_before.light_years > 0);
    let rival_before = distance(&sim, rival);
    assert_eq!(end_turn(&mut sim, actor).next_player, Some(rival));
    assert_eq!(distance(&sim, rival), rival_before + 1);
    assert_eq!(speed(&sim, rival), Some(1));
    assert_eq!(expedition(&sim, actor), actor_before);
    assert_eq!(speed(&sim, actor), Some(3));

    configuration_fixture::repair(&mut sim, rival);
    let saved = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    for run in [&mut sim, &mut replay] {
        run.execute(rival, accept.clone()).unwrap();
        let transferred = run.game.cities.get(city).unwrap();
        assert_eq!(transferred.owner, rival);
        for project in [launch, lagrange, terrestrial] {
            assert!(!transferred.completed_projects.contains_key(&project.kind()));
        }
        assert_eq!(
            environment::effective_power(&run.rules, &run.game, city).demand,
            0
        );
        assert_eq!(expedition(run, actor), actor_before);
        assert_eq!(speed(run, actor), Some(0));
        assert_eq!(distance(run, rival), rival_before + 1);
        assert_eq!(speed(run, rival), Some(1));

        assert_eq!(end_turn(run, rival).next_player, Some(actor));
        assert_eq!(expedition(run, actor), actor_before);
        assert_eq!(end_turn(run, actor).next_player, Some(rival));
        assert_eq!(distance(run, rival), rival_before + 2);
        let accept_return = offer_city(run, rival, actor);
        assert_eq!(end_turn(run, rival).next_player, Some(actor));
        configuration_fixture::repair(run, actor);
        run.execute(actor, accept_return).unwrap();
        assert_eq!(run.game.cities.get(city).unwrap().owner, actor);
        assert_eq!(
            environment::effective_power(&run.rules, &run.game, city).demand,
            0
        );
        assert_eq!(expedition(run, actor), actor_before);
        assert_eq!(speed(run, actor), Some(0));
        assert_eq!(distance(run, rival), rival_before + 2);
        assert_eq!(speed(run, rival), Some(1));

        assert!(run.execute(actor, project_order(capital, launch)).is_err());
        run.execute(actor, project_order(capital, lagrange))
            .unwrap();
        fund_active_order(run, capital);
        end_turn(run, actor);
        end_turn(run, rival);
        assert_eq!(
            expedition(run, actor),
            Expedition {
                lagrange_stations: 2,
                ..actor_before
            }
        );
        assert_eq!(speed(run, actor), Some(1));
        end_turn(run, actor);
        end_turn(run, rival);
        assert_eq!(distance(run, actor), actor_before.light_years + 1);
        assert!(run.game.world.winner.is_none());
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

#[test]
fn unattributed_old_speed_is_preserved_when_new_city_sources_are_added() {
    let (mut sim, actor, city, _) = fixture(None);
    let rival = sim.game.players.ids().find(|&id| id != actor).unwrap();
    let old_expedition = Expedition {
        light_years: 10,
        lagrange_stations: 2,
    };
    let player = sim.game.players.get_mut(actor).unwrap();
    player.space_race = SpaceRacePhase::Expedition(old_expedition);
    player.resources.insert(ResourceKind::Aluminum, 30);
    let completed = &mut sim.game.cities.get_mut(city).unwrap().completed_projects;
    completed.insert(SpaceProject::ExoplanetExpedition.kind(), 1);
    completed.insert(SpaceProject::LagrangeLaser.kind(), 3);
    let old_snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &old_snapshot).unwrap();
    assert_eq!(sim.player_view().unwrap().expedition_speed(), Some(3));

    sim.execute(actor, project_order(city, SpaceProject::LagrangeLaser))
        .unwrap();
    complete(&mut sim, city);
    assert_eq!(sim.player_view().unwrap().expedition_speed(), Some(4));
    let completed = Expedition {
        lagrange_stations: 3,
        ..old_expedition
    };
    assert_eq!(expedition(&sim, actor), completed);
    transfer_city(&sim.rules, &mut sim.game, city, rival).unwrap();
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, actor),
        Some(3)
    );
    assert_eq!(expedition(&sim, actor), completed);
}

#[test]
fn lagrange_payment_is_atomic_and_receipts_round_trip_and_resume() {
    for (speed, aluminum) in [
        (GameSpeed::Online, 15),
        (GameSpeed::Quick, 20),
        (GameSpeed::Standard, 30),
        (GameSpeed::Epic, 45),
        (GameSpeed::Marathon, 90),
    ] {
        check_lagrange_payment(speed, aluminum);
    }
}

fn check_lagrange_payment(game_speed: GameSpeed, aluminum: i32) {
    let (mut sim, actor, city, _) = fixture_with_config(GameConfig {
        game_speed,
        ..Default::default()
    });
    launch_to_mars(&mut sim, actor, city);
    sim.execute(
        actor,
        project_order(city, SpaceProject::ExoplanetExpedition),
    )
    .unwrap();
    complete(&mut sim, city);
    let laser = project_order(city, SpaceProject::LagrangeLaser);
    let item = Production::Project(SpaceProject::LagrangeLaser.kind());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(ResourceKind::Aluminum, aluminum - 1);
    let before = sim.snapshot_json().unwrap();
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&laser)
    );
    assert!(sim.execute(actor, laser.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(ResourceKind::Aluminum, aluminum);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&laser)
    );
    sim.execute(actor, laser.clone()).unwrap();
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.resources[ResourceKind::Aluminum], aluminum);
    assert_eq!(player.reserved_resources[ResourceKind::Aluminum], aluminum);

    let with_receipt = |amount| {
        let mut game = sim.game.clone();
        let player = game.players.get_mut(actor).unwrap();
        player.resources.insert(ResourceKind::Aluminum, 0);
        player.reserved_resources.clear();
        game.cities
            .get_mut(city)
            .unwrap()
            .production_bank
            .investments
            .iter_mut()
            .find(|investment| investment.item == item)
            .unwrap()
            .upfront_resources
            .insert(ResourceKind::Aluminum, amount);
        Simulator::new(sim.rules.clone(), game)
    };
    assert!(with_receipt(aluminum - 1).is_err());
    if game_speed == GameSpeed::Quick {
        let mut legacy = with_receipt(30).unwrap();
        legacy
            .execute(
                actor,
                Command::EditProductionQueue {
                    city,
                    edit: production::QueueEdit::RemoveActive,
                },
            )
            .unwrap();
        let serialized = legacy.snapshot_json().unwrap();
        legacy = Simulator::from_snapshot_json(legacy.rules.clone(), &serialized).unwrap();
        legacy.execute(actor, laser.clone()).unwrap();
        let c = legacy.game.cities.get(city).unwrap();
        assert_eq!(
            c.production_bank
                .investment(&item)
                .unwrap()
                .upfront_resources[&ResourceKind::Aluminum],
            30
        );
        assert_eq!(
            legacy.game.players.get(actor).unwrap().resources[ResourceKind::Aluminum],
            0
        );
    }

    production::add(&sim.rules, &mut sim.game, city, 100).unwrap();
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Scout.into()),
        },
    )
    .unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&laser)
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(ResourceKind::Aluminum, aluminum);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&laser)
    );
    sim.execute(actor, laser.clone()).unwrap();
    assert_eq!(production::progress(&sim.game, city), 100);
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.resources[ResourceKind::Aluminum], aluminum);
    assert_eq!(player.reserved_resources[ResourceKind::Aluminum], aluminum);
    complete(&mut sim, city);
    let player = sim.game.players.get_mut(actor).unwrap();
    assert_eq!(player.resources[ResourceKind::Aluminum], aluminum);
    assert_eq!(player.reserved_resources[ResourceKind::Aluminum], 0);
    player.resources.insert(ResourceKind::Aluminum, 0);
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, actor),
        Some(2)
    );
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&laser)
    );
    assert!(sim.execute(actor, laser.clone()).is_err());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(ResourceKind::Aluminum, aluminum);
    sim.execute(actor, laser).unwrap();
    complete(&mut sim, city);
    assert_eq!(
        sim.game.players.get(actor).unwrap().resources[ResourceKind::Aluminum],
        0
    );
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, actor),
        Some(3)
    );
}

#[test]
fn new_terrestrial_lasers_contribute_from_their_own_powered_cities() {
    let (mut sim, actor, city, _) = fixture(None);
    let other_city = found_additional_city(&mut sim, actor);
    install_district(&mut sim, other_city, DistrictKind::Spaceport, &[]);
    install_district(
        &mut sim,
        city,
        DistrictKind::IndustrialZone,
        &[BuildingKind::Factory, BuildingKind::CoalPowerPlant],
    );
    launch_to_mars(&mut sim, actor, city);
    sim.execute(
        actor,
        project_order(city, SpaceProject::ExoplanetExpedition),
    )
    .unwrap();
    complete(&mut sim, city);
    for id in [city, other_city] {
        sim.execute(actor, project_order(id, SpaceProject::TerrestrialLaser))
            .unwrap();
        fund_active_order(&mut sim, id);
    }
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(ResourceKind::Coal, 2);

    end_turn(&mut sim, actor);
    let rival = sim.game.active_player;
    end_turn(&mut sim, rival);
    assert_eq!(expedition(&sim, actor).light_years, 1);
    assert!(environment::effective_power(&sim.rules, &sim.game, city).is_powered());
    assert!(!environment::effective_power(&sim.rules, &sim.game, other_city).is_powered());
    assert_eq!(sim.player_view().unwrap().expedition_speed(), Some(2));
    end_turn(&mut sim, actor);
    end_turn(&mut sim, rival);
    assert_eq!(expedition(&sim, actor).light_years, 3);
}

#[test]
fn terrestrial_lasers_depend_on_paid_power_and_are_lost_on_city_transfer() {
    let (mut sim, actor, city, spaceport) = fixture(None);
    launch_to_mars(&mut sim, actor, city);
    sim.execute(
        actor,
        project_order(city, SpaceProject::ExoplanetExpedition),
    )
    .unwrap();
    complete(&mut sim, city);
    let order = project_order(city, SpaceProject::TerrestrialLaser);
    for _ in 0..2 {
        sim.execute(actor, order.clone()).unwrap();
        complete(&mut sim, city);
    }
    let bonus = sim.game.systems.congress.bonuses.entry(actor).or_default();
    bonus.expedition_speed = 3;
    bonus.space_production_percent = 40;
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, actor),
        Some(4)
    );
    let power = environment::effective_power(&sim.rules, &sim.game, city);
    assert_eq!(power.demand, 10);
    assert!(!power.is_powered());
    sim.execute(actor, order.clone()).unwrap();
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, 100),
        139
    );
    install_district(
        &mut sim,
        city,
        DistrictKind::IndustrialZone,
        &[BuildingKind::Factory, BuildingKind::CoalPowerPlant],
    );
    environment::refresh_city_power(&sim.rules, &mut sim.game, city);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Apprenticeship);
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Project(ProjectKind::IndustrialZoneLogistics),
        },
    )
    .unwrap();
    let logistics = environment::power_breakdown(&sim.rules, &sim.game, city);
    assert_eq!(
        (
            logistics.project_power,
            logistics.fuel_power,
            logistics.renewable
        ),
        (12, 0, 0)
    );
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, actor),
        Some(4)
    );
    environment::refresh_city_power(&sim.rules, &mut sim.game, city);
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, actor),
        Some(6)
    );
    sim.execute(actor, order).unwrap();
    assert_eq!(
        environment::power_breakdown(&sim.rules, &sim.game, city).project_power,
        0
    );
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, actor),
        Some(6)
    );

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(ResourceKind::Coal, 2);
    environment::on_player_turn(&sim.rules, &mut sim.game, actor);
    let power = environment::effective_power(&sim.rules, &sim.game, city);
    assert_eq!((power.demand, power.supplied), (12, 8));
    assert!(!power.is_powered());
    assert!(
        environment::power_breakdown(&sim.rules, &sim.game, city)
            .unpowered_buildings
            .contains(&BuildingKind::Factory)
    );
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, actor),
        Some(4)
    );

    end_turn(&mut sim, actor);
    let next = sim.game.active_player;
    end_turn(&mut sim, next);
    assert!(matches!(
        sim.game.players.get(actor).unwrap().space_race,
        SpaceRacePhase::Expedition(Expedition { light_years: 4, .. })
    ));
    end_turn(&mut sim, actor);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert(ResourceKind::Coal, 3);
    end_turn(&mut sim, next);
    assert!(environment::effective_power(&sim.rules, &sim.game, city).is_powered());
    assert!(
        environment::power_breakdown(&sim.rules, &sim.game, city)
            .powered_buildings
            .contains(&BuildingKind::Factory)
    );
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, actor),
        Some(6)
    );

    sim.game.districts.get_mut(spaceport).unwrap().pillaged = true;
    assert_eq!(
        environment::effective_power(&sim.rules, &sim.game, city).demand,
        12
    );
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, actor),
        Some(6)
    );
    let laser = Production::Project(SpaceProject::TerrestrialLaser.kind());
    let progress = production::progress(&sim.game, city);
    assert!(
        progress < query::production_cost_in_city(&sim.rules, &sim.game, city, &laser).unwrap()
    );
    production::add(&sim.rules, &mut sim.game, city, 111).unwrap();
    assert_eq!(production::progress(&sim.game, city), progress + 111);
    end_turn(&mut sim, actor);
    end_turn(&mut sim, next);
    let c = sim.game.cities.get(city).unwrap();
    assert_eq!(c.production.as_ref(), Some(&laser));
    assert_eq!(c.power.required, 12);
    assert!(c.production_bank.invested(&laser) > progress + 111);
    assert!(!environment::effective_power(&sim.rules, &sim.game, city).is_powered());
    assert_eq!(expedition(&sim, actor).light_years, 14);
    assert_eq!(sim.player_view().unwrap().expedition_speed(), Some(6));

    let saved = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    assert_eq!(sim.player_view().unwrap().expedition_speed(), Some(6));
    end_turn(&mut sim, actor);
    end_turn(&mut sim, next);
    assert_eq!(expedition(&sim, actor).light_years, 20);
    assert_eq!(sim.player_view().unwrap().expedition_speed(), Some(4));

    let repair = Command::SetProduction {
        city,
        production: Production::Repair(c6_sim::tactics::RepairTarget::District(spaceport)),
    };
    let progress = production::progress(&sim.game, city);
    sim.execute(actor, repair).unwrap();
    complete(&mut sim, city);
    sim.execute(actor, project_order(city, SpaceProject::TerrestrialLaser))
        .unwrap();
    assert_eq!(production::progress(&sim.game, city), progress);

    let other = sim.game.players.ids().find(|p| *p != actor).unwrap();
    transfer_city(&sim.rules, &mut sim.game, city, other).unwrap();
    assert!(
        !sim.game
            .cities
            .get(city)
            .unwrap()
            .completed_projects
            .contains_key(&SpaceProject::TerrestrialLaser.kind())
    );
    assert_eq!(
        environment::effective_power(&sim.rules, &sim.game, city).demand,
        0
    );
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, actor),
        Some(3)
    );
    assert_eq!(
        space_race::expedition_speed(&sim.rules, &sim.game, other),
        None
    );
}
