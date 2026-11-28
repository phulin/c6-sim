//! Public-rule approximation: typed revelation and ordinary water archaeology.
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::{CivilizationKind, PlayerCivilization};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    culture::{self, Command as Dig, Site, SiteKind},
    engine::{self, Command, Simulator},
    environment::{self, Dedication},
    ids::*,
    model::*,
    ordinary_content,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;
fn fixture() -> (Simulator, CityId, UnitId, PlayerId) {
    fixture_with_major_players(2)
}

fn fixture_with_major_players(major_players: u32) -> (Simulator, CityId, UnitId, PlayerId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            major_players,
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
    let center = sim.game.cities.get(city).unwrap().plot;
    let district_plot = *sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .find(|p| **p != center)
        .unwrap();
    let district = sim.game.districts.insert(District {
        city,
        plot: district_plot,
        kind: DistrictKind::TheaterSquare,
        buildings: [
            BuildingKind::Amphitheater,
            BuildingKind::ArchaeologicalMuseum,
        ]
        .into(),
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(district_plot).unwrap().district = Some(district);
    let unit = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Archaeologist,
        hp: 100,
        plot: center,
        charges: 3,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(unit);
    sim.game
        .systems
        .culture
        .archaeologist_museum
        .insert(unit, city);
    (sim, city, unit, actor)
}
fn site(sim: &mut Simulator, plot: PlotId, kind: SiteKind) {
    let state = &mut sim.game.systems.culture;
    state.generated_site_kinds.insert(kind);
    state.sites.insert(
        plot,
        Site {
            kind,
            era: Era::Classical,
            civilizations: vec![PlayerId(0), PlayerId(1)],
            provenance: None,
        },
    );
}
fn dig(unit: UnitId, plot: PlotId) -> Dig {
    Dig::Dig { unit, site: plot }
}
fn choose(sim: &mut Simulator, actor: PlayerId, origin: PlayerId) {
    let command = Dig::ChooseArtifactOrigin { origin };
    culture::validate(&sim.rules, &sim.game, actor, &command).unwrap();
    culture::apply(&sim.rules, &mut sim.game, actor, command);
}
fn has_choice(sim: &Simulator, command: &Dig) -> bool {
    let Dig::Dig { unit, .. } = command else {
        panic!("expected an excavation");
    };
    sim.player_view()
        .unwrap()
        .culture_options(culture::DecisionScope::Unit(*unit))
        .iter()
        .any(|choice| choice.command == *command)
}
fn nearby(sim: &Simulator, unit: UnitId) -> PlotId {
    let from = sim.game.units.get(unit).unwrap().plot;
    sim.game
        .board
        .neighbors(from)
        .into_iter()
        .find(|p| !sim.game.units.iter().any(|(_, u)| u.plot == *p))
        .unwrap()
}
#[test]
fn real_water_navigation_uses_technology_and_civilization_capabilities() {
    for (civilization, shipbuilding, cartography, coast_ok, ocean_ok) in [
        (CivilizationKind::Rome, false, false, false, false),
        (CivilizationKind::Rome, true, false, true, false),
        (CivilizationKind::Rome, true, true, true, true),
        (CivilizationKind::Maori, false, false, true, true),
        (CivilizationKind::Norway, true, false, true, true),
    ] {
        for (terrain, allowed) in [(Terrain::Coast, coast_ok), (Terrain::Ocean, ocean_ok)] {
            let (mut sim, _, unit, actor) = fixture();
            let plot = nearby(&sim, unit);
            let p = sim.game.players.get_mut(actor).unwrap();
            p.civilization = Some(PlayerCivilization::Major(civilization));
            p.technologies.remove(&TechnologyId::Shipbuilding);
            p.technologies.remove(&TechnologyId::Cartography);
            if shipbuilding {
                p.technologies.insert(TechnologyId::Shipbuilding);
            }
            if cartography {
                p.technologies.insert(TechnologyId::Cartography);
            }
            p.civics.insert(CivicId::CulturalHeritage);
            configuration_fixture::repair(&mut sim, actor);
            *sim.game.board.get_mut(plot).unwrap() = Plot {
                terrain,
                ..Default::default()
            };
            site(&mut sim, plot, SiteKind::Shipwreck);
            let moved = sim.execute(actor, Command::MoveUnit { unit, to: plot });
            assert_eq!(
                moved.is_ok(),
                allowed,
                "{civilization} {terrain:?}: {moved:?}"
            );
            if allowed {
                sim.game.units.get_mut(unit).unwrap().movement =
                    c6_sim::MovementPoints::from_whole(2);
                let command = dig(unit, plot);
                assert!(culture::validate(&sim.rules, &sim.game, actor, &command).is_ok());
                assert!(has_choice(&sim, &command));
                culture::apply(&sim.rules, &mut sim.game, actor, command);
                assert!(sim.game.systems.culture.exhausted_sites.contains(&plot));
            }
        }
    }
}
#[test]
fn shipwreck_firsts_dedication_artifact_boost_charges_and_rng_resume() {
    let (mut sim, _, unit, actor) = fixture();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::CulturalHeritage);
    sim.game
        .systems
        .environment
        .eras
        .entry(actor)
        .or_default()
        .dedications
        .insert(Dedication::WishYouWereHere);
    sim.game.board.get_mut(PlotId(150)).unwrap().terrain = Terrain::Coast;
    site(&mut sim, PlotId(150), SiteKind::Shipwreck);
    let old_score = sim.game.players.get(actor).unwrap().era_score;
    let mut expected_rng = sim.game.rng.clone();
    for index in 0..3u8 {
        let plot = PlotId(100 + u32::from(index));
        *sim.game.board.get_mut(plot).unwrap() = Plot {
            terrain: Terrain::Coast,
            ..Default::default()
        };
        site(&mut sim, plot, SiteKind::Shipwreck);
        sim.game.units.get_mut(unit).unwrap().plot = plot;
        sim.game.units.get_mut(unit).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .insert(plot);
        let cmd = dig(unit, plot);
        assert!(culture::validate(&sim.rules, &sim.game, actor, &cmd).is_ok());
        culture::apply(&sim.rules, &mut sim.game, actor, cmd.clone());
        assert!(culture::validate(&sim.rules, &sim.game, actor, &cmd).is_err());
        assert!(!sim.game.systems.culture.sites.contains_key(&plot));
        expected_rng.gameplay.below(5 - u32::from(index)).unwrap();
        assert_eq!(sim.game.rng, expected_rng);
        choose(&mut sim, actor, PlayerId(1));
        assert_eq!(sim.game.rng, expected_rng);
        assert_eq!(
            sim.game.systems.culture.works[index as usize].origin,
            PlayerId(1)
        );
        assert_eq!(
            sim.game.systems.culture.works[index as usize].era,
            Era::Classical
        );
        assert_eq!(
            sim.game.players.get(actor).unwrap().era_score,
            old_score + 3 + i32::from(index) + 1
        );
        if index < 2 {
            assert_eq!(
                sim.game.units.get(unit).unwrap().charges,
                2 - u32::from(index)
            );
        }
        c6_sim::cliffs::reconcile(&mut sim.game.board);
        let snapshot = sim.snapshot_json().unwrap();
        let replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        assert_eq!(snapshot, replay.snapshot_json().unwrap());
        assert_eq!(
            replay.game.systems.culture.sites[&PlotId(150)].kind,
            SiteKind::Shipwreck
        );
        sim = replay;
    }
    assert!(!sim.game.units.contains(unit));
    assert_eq!(
        sim.game.systems.research_boosts.players[&actor].counters
            [&c6_sim::research_boosts::Historical::ArtifactExtracted],
        3
    );
    let other = PlayerId(1);
    let before = sim.game.players.get(other).unwrap().era_score;
    let plot = PlotId(151);
    *sim.game.board.get_mut(plot).unwrap() = Plot {
        terrain: Terrain::Ocean,
        ..Default::default()
    };
    let home = sim.game.cities.insert(City {
        owner: other,
        founder: other,
        plot: PlotId(152),
        ..Default::default()
    });
    let district = sim.game.districts.insert(District {
        city: home,
        plot: PlotId(153),
        kind: DistrictKind::TheaterSquare,
        buildings: [BuildingKind::ArchaeologicalMuseum].into(),
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(home)
        .unwrap()
        .districts
        .push(district);
    sim.game.players.get_mut(other).unwrap().cities.push(home);
    sim.game
        .players
        .get_mut(other)
        .unwrap()
        .civics
        .insert(CivicId::CulturalHeritage);
    sim.game
        .players
        .get_mut(other)
        .unwrap()
        .visible
        .insert(plot);
    let other_unit = sim.game.units.insert(Unit {
        owner: other,
        kind: UnitKind::Archaeologist,
        hp: 100,
        plot,
        charges: 3,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(other)
        .unwrap()
        .units
        .push(other_unit);
    sim.game
        .systems
        .culture
        .archaeologist_museum
        .insert(other_unit, home);
    site(&mut sim, plot, SiteKind::Shipwreck);
    let command = dig(other_unit, plot);
    assert!(culture::validate(&sim.rules, &sim.game, other, &command).is_ok());
    culture::apply(&sim.rules, &mut sim.game, other, command.clone());
    assert!(culture::validate(&sim.rules, &sim.game, other, &command).is_err());
    assert_eq!(sim.game.players.get(other).unwrap().era_score, before + 2);
    environment::historic_moment(
        &mut sim.game,
        other,
        environment::HistoricMoment::FirstShipwreck,
    );
    assert_eq!(sim.game.players.get(other).unwrap().era_score, before + 2);
    assert!(
        sim.game
            .systems
            .environment
            .world_firsts
            .contains("first-shipwreck")
    );
    for who in [actor, other] {
        assert!(sim.game.systems.environment.historic_moments[&who].contains("first-shipwreck"));
    }
}
#[test]
fn aquarium_and_stave_church_use_revealed_owned_typed_sites_and_intact_buildings() {
    let (mut sim, city, unit, actor) = fixture();
    let district = sim.game.cities.get(city).unwrap().districts[0];
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install(BuildingKind::Aquarium);
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install(BuildingKind::StaveChurch);
    let plot = nearby(&sim, unit);
    *sim.game.board.get_mut(plot).unwrap() = Plot {
        terrain: Terrain::Coast,
        owner: Some(actor),
        ..Default::default()
    };
    site(&mut sim, plot, SiteKind::Shipwreck);
    let yields = |sim: &Simulator| {
        ordinary_content::ordinary_building_plot_yields(&sim.rules, &sim.game, city, plot)
    };
    assert_eq!(yields(&sim).science, 0);
    assert_eq!(yields(&sim).production, 0);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::CulturalHeritage);
    assert_eq!(yields(&sim).science, 100);
    assert_eq!(yields(&sim).production, 100);
    sim.game.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    assert_eq!(yields(&sim).science, 0);
    assert_eq!(yields(&sim).production, 0);
    sim.game.board.get_mut(plot).unwrap().owner = Some(actor);
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Aquarium, true);
    assert_eq!(yields(&sim).science, 0);
    assert_eq!(yields(&sim).production, 100);
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Aquarium, false);
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::StaveChurch, true);
    assert_eq!(yields(&sim).science, 100);
    assert_eq!(yields(&sim).production, 0);
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::StaveChurch, false);
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(yields(&sim).science, 100);
    assert_eq!(yields(&sim).production, 100);
    sim.game.districts.get_mut(district).unwrap().pillaged = false;
    sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Ocean;
    assert_eq!(yields(&sim).science, 100);
    assert_eq!(yields(&sim).production, 100);
    sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    sim.game.units.get_mut(unit).unwrap().plot = plot;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(plot);
    culture::apply(&sim.rules, &mut sim.game, actor, dig(unit, plot));
    assert_eq!(yields(&sim).science, 0);
    assert_eq!(yields(&sim).production, 0);
    site(&mut sim, plot, SiteKind::Antiquity);
    assert_eq!(yields(&sim).science, 0);
    assert_eq!(yields(&sim).production, 0);
    sim.game.systems.culture.sites.remove(&plot);
    sim.game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Fish);
    assert_eq!(yields(&sim).science, 100);
    assert_eq!(yields(&sim).production, 100);
    sim.game.board.get_mut(plot).unwrap().resource = None;
    sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Reef);
    assert_eq!(yields(&sim).science, 100);
    assert_eq!(yields(&sim).production, 0);
}
#[test]
fn typed_generation_is_civic_bounded_and_malformed_kinds_are_rejected() {
    let (mut sim, _, _, actor) = fixture();
    sim.game.systems.geography = Default::default();
    sim.game.systems.environment.hazards.clear();
    sim.game.systems.npc.villages.clear();
    for tile in &mut sim.game.board.plots {
        *tile = Plot {
            terrain: Terrain::Mountain,
            ..Default::default()
        };
    }
    for plot in (36..=55).map(PlotId) {
        *sim.game.board.get_mut(plot).unwrap() = Plot {
            terrain: Terrain::Coast,
            feature: Some(Feature::Ice),
            ..Default::default()
        };
    }
    for (plot, terrain) in [
        (11, Terrain::Grassland),
        (48, Terrain::Coast),
        (87, Terrain::Ocean),
        (233, Terrain::Coast),
    ] {
        *sim.game.board.get_mut(PlotId(plot)).unwrap() = Plot {
            terrain,
            ..Default::default()
        };
    }
    culture::on_round(&sim.rules, &mut sim.game);
    assert!(sim.game.systems.culture.sites.is_empty());
    assert!(
        engine::grant_research(
            &sim.rules,
            &mut sim.game,
            actor,
            &ResearchKey::Civic(CivicId::NaturalHistory),
            true
        )
        .unwrap()
    );
    assert_eq!(
        sim.game.systems.culture.sites[&PlotId(11)].kind,
        SiteKind::Antiquity
    );
    assert!(!sim.game.systems.culture.sites.contains_key(&PlotId(48)));
    assert!(
        engine::grant_research(
            &sim.rules,
            &mut sim.game,
            actor,
            &ResearchKey::Civic(CivicId::CulturalHeritage),
            true
        )
        .unwrap()
    );
    for plot in [48, 87] {
        assert_eq!(
            sim.game.systems.culture.sites[&PlotId(plot)].kind,
            SiteKind::Shipwreck
        );
    }
    for plot in [47, 122, 233] {
        assert!(!sim.game.systems.culture.sites.contains_key(&PlotId(plot)));
    }
    sim.game
        .systems
        .culture
        .sites
        .get_mut(&PlotId(48))
        .unwrap()
        .kind = SiteKind::Antiquity;
    assert!(
        culture::validate_state(&sim.game)
            .iter()
            .any(|e| e.contains("site kind"))
    );
    let raw = r#"{"era":"Ancient","civilizations":[0]}"#;
    assert!(serde_json::from_str::<Site>(raw).is_err());
    assert!(serde_json::from_str::<Site>(&raw.replace("{", "{\"kind\":\"Unknown\", ")).is_err());
}

#[test]
fn submergence_removes_site_without_rewards_or_replacement_and_replays() {
    let (mut sim, _, unit, actor) = fixture();
    let plot = PlotId(11);
    sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    site(&mut sim, plot, SiteKind::Antiquity);
    // Only this explicit lowland participates; neutral climate gives known thresholds.
    for hazard in sim.game.systems.environment.hazards.values_mut() {
        hazard.lowland = None;
    }
    sim.game
        .systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .lowland = Some(1);
    vegetation_fixture::neutral_climate(&mut sim.game);

    c6_sim::cliffs::reconcile(&mut sim.game.board);
    let score = sim.game.players.get(actor).unwrap().era_score;
    vegetation_fixture::advance_climate_to(&sim.rules, &mut sim.game, 2);
    assert!(sim.game.systems.environment.hazards[&plot].flooded);
    assert!(!sim.game.systems.environment.hazards[&plot].submerged);
    assert_eq!(
        sim.game.systems.culture.sites[&plot].kind,
        SiteKind::Antiquity
    );
    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for next in [&mut sim, &mut replay] {
        vegetation_fixture::advance_climate_to(&next.rules, &mut next.game, 4);
        assert!(next.game.systems.environment.hazards[&plot].submerged);
        assert!(!next.game.systems.culture.sites.contains_key(&plot));
        assert!(next.game.systems.culture.exhausted_sites.contains(&plot));
        assert!(next.game.systems.culture.works.is_empty());
        assert_eq!(next.game.players.get(actor).unwrap().era_score, score);
        assert!(
            !next
                .game
                .systems
                .environment
                .world_firsts
                .contains("first-shipwreck")
        );
        assert_eq!(next.game.units.get(unit).unwrap().charges, 3);
        assert!(
            engine::grant_research(
                &next.rules,
                &mut next.game,
                actor,
                &ResearchKey::Civic(CivicId::CulturalHeritage),
                true
            )
            .unwrap()
        );
        assert!(!next.game.systems.culture.sites.contains_key(&plot));
        assert!(culture::validate_state(&next.game).is_empty());
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn malformed_typed_site_snapshots_and_legacy_ledger_are_rejected() {
    let (mut sim, _, unit, _) = fixture();
    let plot = sim.game.units.get(unit).unwrap().plot;
    site(&mut sim, plot, SiteKind::Antiquity);
    let snapshot = sim.snapshot_json().unwrap();
    Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for kind in [None, Some("Unknown"), Some("Shipwreck")] {
        let mut value: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
        let entry = &mut value["game"]["systems"]["culture"]["sites"][plot.0.to_string()];
        if let Some(kind) = kind {
            entry["kind"] = kind.into();
        } else {
            entry.as_object_mut().unwrap().remove("kind");
        }
        assert!(Simulator::from_snapshot_json(sim.rules.clone(), &value.to_string()).is_err());
    }
    let mut legacy: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let culture = legacy["game"]["systems"]["culture"]
        .as_object_mut()
        .unwrap();
    let depleted = culture.remove("exhausted_sites").unwrap();
    culture.insert("excavated".into(), depleted);
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &legacy.to_string()).is_err());
    sim.game.systems.culture.exhausted_sites.insert(plot);
    assert!(!culture::validate_state(&sim.game).is_empty());
}
