//! Independent public-reference profile, without native parity claims.
use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    MovementPoints, Simulator, canals, district_pricing,
    engine::{self, Command},
    ids::*,
    model::*,
    production, query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game, PlayerId, CityId) {
    let rules = Ruleset::stock();
    let mut sim = Simulator::new(
        Arc::new(rules.clone()),
        new_game(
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
        .unwrap(),
    )
    .unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .unwrap();
    sim.execute(
        actor,
        Command::FoundCity {
            settler: found.settler,
            name: found.suggested_name,
        },
    )
    .unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    // A controlled owned arena preserves entity identities but replaces geography.
    let center = PlotId(6 * 20 + 8);
    let old = sim.game.cities.get(city).unwrap().plot;
    sim.game.board.get_mut(old).unwrap().city = None;
    sim.game.cities.get_mut(city).unwrap().plot = center;
    sim.game.board.clear_rivers();
    sim.game.systems.geography.river_names.clear();
    sim.game.board.cliff_edges.clear();
    for (_, player) in sim.game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut sim.game.board.plots {
        *p = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    sim.game.board.get_mut(center).unwrap().city = Some(city);
    let center_district = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .districts
        .iter()
        .copied()
        .find(|id| sim.game.districts.get(*id).unwrap().kind == DistrictKind::CityCenter)
        .unwrap();
    sim.game.districts.get_mut(center_district).unwrap().plot = center;
    sim.game.board.get_mut(center).unwrap().district = Some(center_district);
    sim.game.cities.get_mut(city).unwrap().territory.clear();
    for i in 0..sim.game.board.plots.len() {
        let p = PlotId(i as u32);
        if sim.game.board.distance(center, p).is_some_and(|d| d <= 3) {
            sim.game.cities.get_mut(city).unwrap().territory.insert(p);
            sim.game.board.get_mut(p).unwrap().owner = Some(actor);
        }
    }
    let player = sim.game.players.get_mut(actor).unwrap();
    player
        .technologies
        .extend(rules.technologies.keys().cloned());
    player.civics.extend(rules.civics.keys().cloned());
    player.research = Default::default();
    player.civic_research = Default::default();
    c6_sim::city_economy::assign_citizens(&rules, &mut sim.game, city);
    visibility::refresh_visibility(&rules, &mut sim.game);
    let p = sim.game.players.get_mut(actor).unwrap();
    p.civilization = "china".into();
    p.leader = "qin_shi_huang".into();
    p.technologies.remove("steam_power");
    configuration_fixture::repair(&mut sim, actor);
    let rules = (*sim.rules).clone();
    (rules, sim.game, actor, city)
}
fn at(game: &Game, plot: PlotId, direction: usize) -> PlotId {
    game.board
        .id_at(game.board.hex(plot).unwrap().neighbor(direction))
        .unwrap()
}
fn water(game: &mut Game, plot: PlotId) {
    game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
}
fn finish(rules: &Ruleset, game: &mut Game, city: CityId) {
    let item = game.cities.get(city).unwrap().production.clone().unwrap();
    let cost = query::production_cost_in_city(rules, game, city, &item).unwrap();
    production::add(rules, game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        rules,
        game,
        city,
        &mut vec![]
    ));
}
fn ordinary(game: &Game, plot: PlotId) -> Production {
    let ports = canals::ordinary_ports(game.board.geometry(), plot, None, |id| {
        game.board.get(id).cloned()
    })
    .unwrap();
    Production::District {
        kind: DistrictKind::Canal,
        plot,
        layout: DistrictLayout::NavalPassage { ports },
    }
}

fn arena() -> (Ruleset, Game, PlayerId, CityId, PlotId, Production) {
    let (mut rules, mut game, actor, city) = fixture();
    rules.technologies.insert(
        "custom_technology".into(),
        rules.technologies["writing"].clone(),
    );
    rules.technologies.insert(
        "custom_unlock".into(),
        rules.technologies["writing"].clone(),
    );
    rules
        .civics
        .insert("custom_civic".into(), rules.civics["code_of_laws"].clone());
    rules
        .resources
        .insert("custom_resource".into(), rules.resources["iron"].clone());
    let plot = at(&game, at(&game, game.cities.get(city).unwrap().plot, 0), 0);
    for direction in [1, 4] {
        let port = at(&game, plot, direction);
        water(&mut game, port);
    }
    let item = ordinary(&game, plot);
    visibility::refresh_visibility(&rules, &mut game);
    (rules, game, actor, city, plot, item)
}
fn command(city: CityId, item: &Production) -> Command {
    Command::SetProduction {
        city,
        production: item.clone(),
    }
}
fn simulator_with_custom_catalog(rules: Ruleset, mut game: Game) -> Simulator {
    // The arena starts with stock quotes. Refresh them for the installed district catalog.
    let owners: Vec<_> = game.players.ids().collect();
    for owner in owners {
        district_pricing::refresh(&rules, &mut game, owner);
    }
    Simulator::new(Arc::new(rules), game).unwrap()
}
fn menu(sim: &Simulator, city: CityId, item: &Production) -> bool {
    sim.player_view()
        .unwrap()
        .construction_candidates(
            city,
            c6_sim::player_view::ConstructionCategory::Districts,
            c6_sim::player_view::ConstructionMethod::Select,
        )
        .unwrap()
        .iter()
        .any(|(candidate, choice)| {
            candidate == item
                && !matches!(
                    choice.availability,
                    c6_sim::action_space::Availability::Unconfirmed { .. }
                )
        })
}
#[test]
fn early_canal_commands_pause_snapshot_complete_and_naval_traversal() {
    let (rules, game, actor, city, plot, item) = arena();
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let before = sim.snapshot_json().unwrap();
    assert!(menu(&sim, city, &item));
    assert!(menu(&sim, city, &item));
    assert_eq!(
        before,
        sim.snapshot_json().unwrap(),
        "queries preserve RNG and state"
    );
    let definition = serde_json::to_string(&sim.rules.districts[DistrictKind::Canal]).unwrap();
    sim.execute(actor, command(city, &item)).unwrap();
    production::add(&rules, &mut sim.game, city, 100).unwrap();
    let invested = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .production_bank
        .investment(&item)
        .unwrap()
        .clone();
    sim.execute(
        actor,
        command(city, &Production::Building("monument".into())),
    )
    .unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert!(menu(&sim, city, &item));
    sim.execute(actor, command(city, &item)).unwrap();
    assert_eq!(
        serde_json::to_value(
            sim.game
                .cities
                .get(city)
                .unwrap()
                .production_bank
                .investment(&item)
                .unwrap()
        )
        .unwrap(),
        serde_json::to_value(&invested).unwrap()
    );
    finish(&rules, &mut sim.game, city);
    assert!(canals::naval_passage(&rules, &sim.game, plot));
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .technologies
            .contains("steam_power")
    );
    let Production::District {
        layout: DistrictLayout::NavalPassage { ports },
        ..
    } = item
    else {
        unreachable!()
    };
    let ship = sim.game.units.insert(Unit {
        owner: actor,
        kind: "galley".into(),
        plot: ports[0],
        hp: 100,
        movement: MovementPoints::from_whole(8),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(ship);
    visibility::refresh_visibility(&rules, &mut sim.game);
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: ship,
            to: plot,
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: ship,
            to: ports[1],
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(ship).unwrap().plot, ports[1]);
    assert_eq!(
        definition,
        serde_json::to_string(&sim.rules.districts[DistrictKind::Canal]).unwrap()
    );
}
#[test]
fn missing_unlock_other_leaders_and_topology_reject_atomically() {
    for control in ["masonry", "qin_unifier", "yongle", "victoria", "hills"] {
        let (rules, mut game, actor, city, plot, item) = arena();
        match control {
            "masonry" => {
                game.players
                    .get_mut(actor)
                    .unwrap()
                    .technologies
                    .remove("masonry");
            }
            "hills" => game.board.get_mut(plot).unwrap().hills = true,
            "victoria" => {
                let player = game.players.get_mut(actor).unwrap();
                player.leader = "victoria".into();
                player.civilization = "england".into();
            }
            leader => game.players.get_mut(actor).unwrap().leader = leader.into(),
        }
        visibility::refresh_visibility(&rules, &mut game);
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        let before = sim.snapshot_json().unwrap();
        assert!(!menu(&sim, city, &item), "{control}");
        assert!(
            sim.execute(actor, command(city, &item)).is_err(),
            "{control}"
        );
        assert_eq!(before, sim.snapshot_json().unwrap(), "{control}");
    }
}
#[test]
fn installed_custom_prerequisites_and_ability_removal_remain_authoritative() {
    for control in [
        "civic",
        "resource",
        "technology",
        "ability",
        "unrelated_family",
    ] {
        let (mut rules, game, actor, city, _, item) = arena();
        match control {
            "civic" => {
                rules
                    .districts
                    .get_mut(DistrictKind::Canal)
                    .unwrap()
                    .requirements
                    .civic = Some("custom_civic".into())
            }
            "resource" => {
                rules
                    .districts
                    .get_mut(DistrictKind::Canal)
                    .unwrap()
                    .requirements
                    .resource = Some("custom_resource".into())
            }
            "technology" => {
                rules
                    .districts
                    .get_mut(DistrictKind::Canal)
                    .unwrap()
                    .requirements
                    .technology = Some("custom_technology".into())
            }
            "ability" => rules
                .leaders
                .get_mut("qin_shi_huang")
                .unwrap()
                .abilities
                .clear(),
            _ => {}
        }
        let item = if control == "unrelated_family" {
            let def = rules.districts[DistrictKind::Canal].clone();
            rules.districts.insert(DistrictKind::Aerodrome, def);
            let Production::District { plot, layout, .. } = item else {
                unreachable!()
            };
            Production::District {
                kind: DistrictKind::Aerodrome,
                plot,
                layout,
            }
        } else {
            item
        };
        let mut sim = simulator_with_custom_catalog(rules, game);
        assert!(!menu(&sim, city, &item), "{control}");
        assert!(
            sim.execute(actor, command(city, &item)).is_err(),
            "{control}"
        );
    }
}

#[test]
fn original_unlock_custom_technology_and_district_replacement_follow_definitions() {
    for control in ["original", "custom", "replacement", "no_technology"] {
        let (mut rules, mut game, actor, city, _, mut item) = arena();
        match control {
            "original" => {
                let player = game.players.get_mut(actor).unwrap();
                player.technologies.remove("masonry");
                player.technologies.insert("steam_power".into());
                player.leader = "yongle".into();
            }
            "custom" => {
                rules
                    .districts
                    .get_mut(DistrictKind::Canal)
                    .unwrap()
                    .requirements
                    .technology = Some("custom_unlock".into());
                game.players
                    .get_mut(actor)
                    .unwrap()
                    .technologies
                    .insert("custom_unlock".into());
                game.players
                    .get_mut(actor)
                    .unwrap()
                    .technologies
                    .remove("masonry");
            }
            "replacement" => {
                rules.districts.insert(
                    DistrictKind::Ikanda,
                    rules.districts[DistrictKind::Canal].clone(),
                );
                rules.unique_content.insert(
                    "ikanda".into(),
                    c6_sim::civilization::UniqueContent {
                        constructible: true,
                        kind: c6_sim::civilization::ContentKind::District,
                        civilization: Some("china".into()),
                        leader: None,
                        replaces: Some(DistrictKind::Canal.as_str().into()),
                    },
                );
                let Production::District { kind, .. } = &mut item else {
                    unreachable!()
                };
                *kind = DistrictKind::Ikanda;
            }
            _ => {
                rules
                    .districts
                    .get_mut(DistrictKind::Canal)
                    .unwrap()
                    .requirements
                    .technology = None;
                game.players
                    .get_mut(actor)
                    .unwrap()
                    .technologies
                    .remove("masonry");
            }
        }
        let mut sim = simulator_with_custom_catalog(rules, game);
        assert!(menu(&sim, city, &item), "{control}");
        sim.execute(actor, command(city, &item)).unwrap();
    }
    // The added route never removes the original route for Qin either.
    let (rules, mut game, actor, city, _, item) = arena();
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.remove("masonry");
    player.technologies.insert("steam_power".into());
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    assert!(menu(&sim, city, &item));
    sim.execute(actor, command(city, &item)).unwrap();
}

#[test]
fn paused_site_rechecks_early_unlock_and_preserves_investment_on_rejection() {
    let (rules, mut game, actor, city, _, item) = arena();
    production::select(&rules, &mut game, city, item.clone()).unwrap();
    production::add(&rules, &mut game, city, 100).unwrap();
    production::select(
        &rules,
        &mut game,
        city,
        Production::Building("monument".into()),
    )
    .unwrap();
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove("masonry");
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let before = sim.snapshot_json().unwrap();
    assert!(!menu(&sim, city, &item));
    assert!(sim.execute(actor, command(city, &item)).is_err());
    assert_eq!(before, sim.snapshot_json().unwrap());
}

#[test]
fn compiled_canal_discovery_and_admission_match_named_research() {
    let (mut rules, mut game, actor, city, _, item) = arena();
    let requirements = &mut rules
        .districts
        .get_mut(DistrictKind::Canal)
        .unwrap()
        .requirements;
    requirements.civic = Some("custom_civic".into());
    requirements.resource = Some("custom_resource".into());
    for (technology, civic, stock, expected) in [
        ("steam_power", true, 1, true),
        ("steam_power", false, 1, false),
        ("steam_power", true, 0, false),
        ("custom_unlock", true, 1, false),
    ] {
        rules
            .districts
            .get_mut(DistrictKind::Canal)
            .unwrap()
            .requirements
            .technology = Some(technology.into());
        let player = game.players.get_mut(actor).unwrap();
        if civic {
            player.civics.insert("custom_civic".into());
        } else {
            player.civics.remove("custom_civic");
        }
        player.resources.insert("custom_resource".into(), stock);
        let mut managed = simulator_with_custom_catalog(rules.clone(), game.clone());
        let mut standalone = Simulator {
            rules: managed.rules.clone(),
            game: serde_json::from_slice(&serde_json::to_vec(&managed.game).unwrap()).unwrap(),
        };
        let named_candidates = standalone
            .player_view()
            .unwrap()
            .construction_candidates(
                city,
                c6_sim::player_view::ConstructionCategory::Districts,
                c6_sim::player_view::ConstructionMethod::Select,
            )
            .unwrap();
        let mut session = managed.decision_session();
        let compiled_candidates = session
            .player_view()
            .unwrap()
            .construction_candidates(
                city,
                c6_sim::player_view::ConstructionCategory::Districts,
                c6_sim::player_view::ConstructionMethod::Select,
            )
            .unwrap();
        assert_eq!(compiled_candidates, named_candidates);
        assert_eq!(
            compiled_candidates
                .iter()
                .any(|(candidate, _)| candidate == &item),
            expected,
        );
        let result = standalone.execute(actor, command(city, &item)).map(|_| ());
        assert_eq!(result.is_ok(), expected, "{result:?}");
        assert_eq!(
            session.execute(actor, command(city, &item)).map(|_| ()),
            result
        );
    }
}

#[test]
fn masonry_route_still_requires_and_accepts_custom_civic_and_resource() {
    let (mut rules, mut game, actor, city, _, item) = arena();
    let requirements = &mut rules
        .districts
        .get_mut(DistrictKind::Canal)
        .unwrap()
        .requirements;
    requirements.civic = Some("custom_civic".into());
    requirements.resource = Some("custom_resource".into());
    let player = game.players.get_mut(actor).unwrap();
    player.civics.insert("custom_civic".into());
    player.resources.insert("custom_resource".into(), 1);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    assert!(menu(&sim, city, &item));
    sim.execute(actor, command(city, &item)).unwrap();
}
