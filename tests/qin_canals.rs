//! Independent public-reference profile, without native parity claims.
use crate::{configuration_fixture, flat_owned_city::flat_owned_city};
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    MovementPoints, Simulator, canals, district_pricing,
    engine::{self, Command},
    ids::*,
    model::*,
    production, query,
    rules::Ruleset,
    visibility,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game, PlayerId, CityId) {
    let (mut sim, actor, city) = flat_owned_city();
    c6_sim::city_economy::assign_citizens(&sim.rules, &mut sim.game, city);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let p = sim.game.players.get_mut(actor).unwrap();
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::China));
    p.leader = Some(LeaderKind::QinShiHuang);
    p.technologies.remove(&TechnologyId::SteamPower);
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
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.remove(&TechnologyId::Apprenticeship);
    player.technologies.remove(&TechnologyId::Machinery);
    player.civics.remove(&CivicId::FutureCivic);
    rules.technologies.insert(
        TechnologyId::Apprenticeship.into(),
        rules.technologies[&ResearchKey::Technology(TechnologyId::Writing)].clone(),
    );
    rules.technologies.insert(
        TechnologyId::Machinery.into(),
        rules.technologies[&ResearchKey::Technology(TechnologyId::Writing)].clone(),
    );
    rules.civics.insert(
        CivicId::FutureCivic.into(),
        rules.civics[&ResearchKey::Civic(CivicId::CodeOfLaws)].clone(),
    );
    rules.resources.insert(
        ResourceKind::Coal,
        rules.resources[ResourceKind::Iron].clone(),
    );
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
        command(
            city,
            &Production::Building(c6_sim::model::BuildingKind::Monument),
        ),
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
            .contains(&TechnologyId::SteamPower)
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
    #[derive(Clone, Copy, Debug)]
    enum Control {
        Masonry,
        Leader(LeaderKind),
        Hills,
    }
    for control in [
        Control::Masonry,
        Control::Leader(LeaderKind::QinUnifier),
        Control::Leader(LeaderKind::Yongle),
        Control::Leader(LeaderKind::Victoria),
        Control::Hills,
    ] {
        let (rules, mut game, actor, city, plot, item) = arena();
        match control {
            Control::Masonry => {
                game.players
                    .get_mut(actor)
                    .unwrap()
                    .technologies
                    .remove(&TechnologyId::Masonry);
            }
            Control::Hills => game.board.get_mut(plot).unwrap().hills = true,
            Control::Leader(LeaderKind::Victoria) => {
                let player = game.players.get_mut(actor).unwrap();
                player.leader = Some(LeaderKind::Victoria);
                player.civilization = Some(PlayerCivilization::Major(CivilizationKind::England));
            }
            Control::Leader(leader) => game.players.get_mut(actor).unwrap().leader = Some(leader),
        }
        visibility::refresh_visibility(&rules, &mut game);
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        let before = sim.snapshot_json().unwrap();
        assert!(!menu(&sim, city, &item), "{control:?}");
        assert!(
            sim.execute(actor, command(city, &item)).is_err(),
            "{control:?}"
        );
        assert_eq!(before, sim.snapshot_json().unwrap(), "{control:?}");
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
                    .civic = Some(CivicId::FutureCivic)
            }
            "resource" => {
                rules
                    .districts
                    .get_mut(DistrictKind::Canal)
                    .unwrap()
                    .requirements
                    .resource = Some(ResourceKind::Coal)
            }
            "technology" => {
                rules
                    .districts
                    .get_mut(DistrictKind::Canal)
                    .unwrap()
                    .requirements
                    .technology = Some(TechnologyId::Apprenticeship)
            }
            "ability" => rules
                .leaders
                .get_mut(LeaderKind::QinShiHuang)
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
        assert!(!menu(&sim, city, &item), "{control:?}");
        assert!(
            sim.execute(actor, command(city, &item)).is_err(),
            "{control:?}"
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
                player.technologies.remove(&TechnologyId::Masonry);
                player.technologies.insert(TechnologyId::SteamPower);
                player.leader = Some(LeaderKind::Yongle);
            }
            "custom" => {
                rules
                    .districts
                    .get_mut(DistrictKind::Canal)
                    .unwrap()
                    .requirements
                    .technology = Some(TechnologyId::Machinery);
                game.players
                    .get_mut(actor)
                    .unwrap()
                    .technologies
                    .insert(TechnologyId::Machinery);
                game.players
                    .get_mut(actor)
                    .unwrap()
                    .technologies
                    .remove(&TechnologyId::Masonry);
            }
            "replacement" => {
                rules.districts.insert(
                    DistrictKind::Ikanda,
                    rules.districts[DistrictKind::Canal].clone(),
                );
                rules.unique_districts.insert(
                    DistrictKind::Ikanda,
                    c6_sim::civilization::UniqueDistrict {
                        constructible: true,
                        civilization: Some(CivilizationKind::China),
                        leader: None,
                        replaces: Some(DistrictKind::Canal),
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
                    .remove(&TechnologyId::Masonry);
            }
        }
        let mut sim = simulator_with_custom_catalog(rules, game);
        assert!(menu(&sim, city, &item), "{control:?}");
        sim.execute(actor, command(city, &item)).unwrap();
    }
    // The added route never removes the original route for Qin either.
    let (rules, mut game, actor, city, _, item) = arena();
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.remove(&TechnologyId::Masonry);
    player.technologies.insert(TechnologyId::SteamPower);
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
        Production::Building(c6_sim::model::BuildingKind::Monument),
    )
    .unwrap();
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .remove(&TechnologyId::Masonry);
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
    requirements.civic = Some(CivicId::FutureCivic);
    requirements.resource = Some(ResourceKind::Coal);
    for (technology, civic, stock, expected) in [
        (TechnologyId::SteamPower, true, 1, true),
        (TechnologyId::SteamPower, false, 1, false),
        (TechnologyId::SteamPower, true, 0, false),
        (TechnologyId::Machinery, true, 1, false),
    ] {
        rules
            .districts
            .get_mut(DistrictKind::Canal)
            .unwrap()
            .requirements
            .technology = Some(technology);
        let player = game.players.get_mut(actor).unwrap();
        if civic {
            player.civics.insert(CivicId::FutureCivic);
        } else {
            player.civics.remove(&CivicId::FutureCivic);
        }
        player.resources.insert(ResourceKind::Coal, stock);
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
    requirements.civic = Some(CivicId::FutureCivic);
    requirements.resource = Some(ResourceKind::Coal);
    let player = game.players.get_mut(actor).unwrap();
    player.civics.insert(CivicId::FutureCivic);
    player.resources.insert(ResourceKind::Coal, 1);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    assert!(menu(&sim, city, &item));
    sim.execute(actor, command(city, &item)).unwrap();
}
