//! Ownership normalization is an approximate public-prose profile, not native parity.
use c6_sim::diplomacy::GovernorKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::ResourceKind;
use c6_sim::research::membership::TechnologyId;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    civilization::UniqueDistrict,
    culture::{self, Slot, Work, WorkKind},
    diplomacy,
    engine::{self, AttackMode, AttackTarget, Command, Simulator},
    hex::Board,
    ids::*,
    model::*,
    production::{ConstructionStatus, ProductionInvestment},
    rules::Ruleset,
    setup::{self, GameConfig},
    systems::{CaptureDisposition, SystemCommand},
    tactics::RepairTarget,
};
use std::sync::Arc;
const OLD: PlayerId = PlayerId(0);
const NEW: PlayerId = PlayerId(1);
fn fixture(
    old: CivilizationKind,
    new: CivilizationKind,
    kind: DistrictKind,
) -> (Ruleset, Game, CityId, DistrictId) {
    let r = Ruleset::stock();
    let mut g = setup::new_game(
        &r,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.board = Board::new(
        12,
        12,
        false,
        Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        },
    );
    g.turn = 10;
    g.units = Default::default();
    g.systems.geography = Default::default();
    for (id, p) in g.players.iter_mut() {
        if p.kind == PlayerKind::Major {
            let civilization = if id == OLD { old } else { new };
            p.civilization = Some(PlayerCivilization::Major(civilization));
            p.leader = r.civilizations[civilization].default_leader;
            p.met.insert(if id == OLD { NEW } else { OLD });
        }
        p.units.clear();
        p.known_cliff_edges.clear();
        p.visible.extend((0..144).map(PlotId));
        p.discovered.extend((0..144).map(PlotId));
    }
    let city = add_city(&mut g, OLD, PlotId(65));
    // Keep a distinct original capital; this city can be traded/liberated.
    let capital = add_city(&mut g, OLD, PlotId(0));
    g.players.get_mut(OLD).unwrap().capital = Some(capital);
    let other = add_city(&mut g, NEW, PlotId(143));
    g.players.get_mut(NEW).unwrap().capital = Some(other);
    let d = g.districts.insert(District {
        city,
        kind,
        plot: PlotId(66),
        construction_cost: 237,
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(d);
    c6_sim::fortifications::initialize_district(&r, &mut g, d);
    g.cities.get_mut(city).unwrap().territory.insert(PlotId(66));
    let tile = g.board.get_mut(PlotId(66)).unwrap();
    tile.district = Some(d);
    tile.owner = Some(OLD);
    (r, g, city, d)
}
fn free_cities(game: &Game) -> PlayerId {
    game.players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0
}
fn configured_transfer_fixture(
    old: CivilizationKind,
    new: CivilizationKind,
    kind: DistrictKind,
) -> (Ruleset, Game, CityId, DistrictId) {
    let (mut rules, mut game, city, district) = fixture(old, new, kind);
    (rules, game, city, district)
}
fn add_city(g: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let city = g.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 4,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    let d = g.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(d);
    g.players.get_mut(owner).unwrap().cities.push(city);
    let tile = g.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.district = Some(d);
    tile.owner = Some(owner);
    city
}
fn work(
    g: &mut Game,
    city: CityId,
    building: c6_sim::culture::SlotOwner,
    index: u8,
    kind: WorkKind,
) {
    g.systems.culture.works.push(Work {
        name: format!("work {index}"),
        creator: "homer".into(),
        kind,
        era: Era::Ancient,
        origin: OLD,
        location: Slot {
            city,
            owner: building,
            index,
        }
        .into(),
    });
}
fn bank(g: &mut Game, city: CityId, item: Production, invested: i32) {
    g.cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .investments
        .push(ProductionInvestment {
            item,
            invested: invested.into(),
            started_turn: 3,
            completion_overflow: None,
            upfront_resources: Default::default(),
            pending_unit_carbon_payer: None,
        });
}
#[test]
fn foreign_unique_to_different_unique_removes_site_and_old_production() {
    let (r, mut g, city, d) = configured_transfer_fixture(
        CivilizationKind::Vietnam,
        CivilizationKind::Zulu,
        DistrictKind::Thanh,
    );
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install(BuildingKind::Barracks);
    bank(
        &mut g,
        city,
        Production::Building(BuildingKind::Barracks),
        51,
    );
    bank(
        &mut g,
        city,
        Production::Repair(RepairTarget::District(d)),
        41,
    );
    bank(&mut g, city, Production::Unit(UnitKind::Warrior.into()), 31);
    g.systems.environment.reactor_age.insert(d, 4);
    engine::transfer_city(&r, &mut g, city, NEW).unwrap();
    assert!(!g.districts.contains(d));
    assert_eq!(g.board.get(PlotId(66)).unwrap().district, None);
    assert!(!g.cities.get(city).unwrap().districts.contains(&d));
    assert!(!g.systems.environment.reactor_age.contains_key(&d));
    let bank = &g.cities.get(city).unwrap().production_bank;
    assert!(bank.investments.is_empty());
}

#[test]
fn invalid_graph_and_installed_inventory_collisions_reject_without_mutation() {
    for scenario in 0..3 {
        let (mut r, mut g, city, d) = configured_transfer_fixture(
            CivilizationKind::Mongolia,
            CivilizationKind::Rome,
            DistrictKind::Encampment,
        );
        match scenario {
            0 => {
                r.unique_content
                    .buildings
                    .get_mut(BuildingKind::Ordu)
                    .unwrap()
                    .replaces = Some(BuildingKind::Ordu);
            }
            1 => {
                g.districts
                    .get_mut(d)
                    .unwrap()
                    .buildings
                    .install(BuildingKind::Ordu);
                g.districts
                    .get_mut(d)
                    .unwrap()
                    .buildings
                    .install(BuildingKind::Stable);
            }
            _ => {
                r.buildings.insert(
                    BuildingKind::Armory,
                    r.buildings[BuildingKind::Stable].clone(),
                );
                r.unique_content.buildings.insert(
                    BuildingKind::Armory,
                    c6_sim::civilization::UniqueBuilding {
                        constructible: true,
                        civilization: Some(CivilizationKind::Rome),
                        leader: None,
                        replaces: Some(BuildingKind::Stable),
                    },
                );
                r.unique_content.buildings.insert(
                    BuildingKind::Stable,
                    c6_sim::civilization::UniqueBuilding {
                        constructible: true,
                        civilization: Some(CivilizationKind::Rome),
                        leader: None,
                        replaces: None,
                    },
                );
                r.buildings.insert(
                    BuildingKind::MilitaryAcademy,
                    r.buildings[BuildingKind::Stable].clone(),
                );
                let declaration = r.unique_content.buildings[BuildingKind::Armory].clone();
                r.unique_content
                    .buildings
                    .insert(BuildingKind::MilitaryAcademy, declaration);
                g.districts
                    .get_mut(d)
                    .unwrap()
                    .buildings
                    .install(BuildingKind::Ordu);
            }
        }
        let before = serde_json::to_value(&g).unwrap();
        assert!(
            engine::transfer_city(&r, &mut g, city, NEW).is_err(),
            "scenario {scenario}"
        );
        assert_eq!(serde_json::to_value(&g).unwrap(), before);
    }
}
#[test]
fn actual_combat_keep_and_liberation_normalize_each_owner_without_completion_rewards() {
    for disposition in [CaptureDisposition::Keep, CaptureDisposition::Liberate] {
        let (mut r, mut g, city, d) = configured_transfer_fixture(
            CivilizationKind::Greece,
            CivilizationKind::Rome,
            DistrictKind::Acropolis,
        );
        crate::disable_domination(&mut g);
        g.active_player = NEW;
        let state = g.cities.get_mut(city).unwrap();
        state.hp = 1;
        state.liberator = Some(NEW);
        let district_order = |kind: DistrictKind| Production::District {
            kind,
            plot: PlotId(66),
            layout: Default::default(),
        };
        bank(&mut g, city, district_order(DistrictKind::Acropolis), 97);
        g.cities.get_mut(city).unwrap().production = Some(district_order(DistrictKind::Acropolis));
        let from = g
            .board
            .neighbors(PlotId(65))
            .into_iter()
            .find(|p| *p != PlotId(66))
            .unwrap();
        let attacker = g.units.insert(Unit {
            owner: NEW,
            kind: UnitKind::Warrior,
            plot: from,
            hp: 100,
            movement: c6_sim::MovementPoints::from_whole(4),
            attacks_remaining: 1,
            ..Default::default()
        });
        g.players.get_mut(NEW).unwrap().units.push(attacker);
        g.diplomacy.relation_mut(OLD, NEW).at_war = true;
        configuration_fixture::repair_state(&mut r, &mut g, NEW);
        let mut sim = Simulator {
            rules: Arc::new(r),
            game: g,
        };
        let envoys = sim.game.players.get(NEW).unwrap().unassigned_envoys;
        let mut rng = sim.game.rng.clone();
        rng.gameplay.below(12).unwrap();
        rng.gameplay.below(12).unwrap();
        rng.gameplay.below(12).unwrap();
        sim.execute(
            NEW,
            Command::Attack {
                attacker,
                target: AttackTarget::City(city),
                mode: AttackMode::Melee,
            },
        )
        .unwrap();
        assert_eq!(sim.game.rng, rng);
        assert_eq!(
            sim.game.districts.get(d).unwrap().kind,
            DistrictKind::TheaterSquare
        );
        let captured = sim.game.cities.get(city).unwrap();
        assert!(captured.production.is_none());
        assert_eq!(captured.liberator, None);
        let bank = &captured.production_bank;
        assert!(bank.investments.is_empty());
        assert_eq!(sim.game.players.get(NEW).unwrap().unassigned_envoys, envoys);
        sim.execute(
            NEW,
            Command::System(SystemCommand::ResolveCapturedCity { city, disposition }),
        )
        .unwrap();
        let expected = if disposition == CaptureDisposition::Keep {
            DistrictKind::TheaterSquare
        } else {
            DistrictKind::Acropolis
        };
        let site = sim.game.districts.get(d).unwrap();
        assert_eq!(site.kind, expected);
        assert_eq!(site.construction, ConstructionStatus::Complete);
        assert_eq!(site.construction_cost, 237);
        let city = sim.game.cities.get(city).unwrap();
        assert_eq!(
            city.liberator,
            (disposition == CaptureDisposition::Liberate).then_some(NEW)
        );
        assert!(city.production_bank.investments.is_empty());
    }
}

#[test]
fn custom_unique_removal_uses_existing_work_tombstones_and_cleanup() {
    let (mut r, mut g, city, district) = fixture(
        CivilizationKind::Greece,
        CivilizationKind::Rome,
        DistrictKind::Acropolis,
    );
    r.districts.insert(
        DistrictKind::Aerodrome,
        r.districts[DistrictKind::TheaterSquare].clone(),
    );
    r.unique_districts.insert(
        DistrictKind::Aerodrome,
        UniqueDistrict {
            constructible: true,
            civilization: Some(CivilizationKind::Rome),
            leader: None,
            replaces: Some(DistrictKind::TheaterSquare),
        },
    );
    g.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install(BuildingKind::Amphitheater);
    work(
        &mut g,
        city,
        BuildingKind::Amphitheater.into(),
        0,
        WorkKind::Writing,
    );
    g.systems
        .city_economy
        .cities
        .entry(city)
        .or_default()
        .specialists
        .insert(district, 1);
    g.systems
        .culture
        .people_effects
        .districts
        .insert(district, [(culture::DistrictBonusKind::AirSlots, 2)].into());
    engine::transfer_city(&r, &mut g, city, NEW).unwrap();
    assert!(!g.districts.contains(district));
    assert!(g.systems.culture.destroyed_works.contains(&0));
    assert!(
        !g.systems
            .culture
            .people_effects
            .districts
            .contains_key(&district)
    );
    assert!(
        !g.systems.city_economy.cities[&city]
            .specialists
            .contains_key(&district)
    );
    g.active_player = NEW;
    let sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    assert_eq!(sim.player_view().unwrap().culture_work_ids().next(), None);
}
#[test]
fn nested_owned_aliases_select_the_leaf_without_destroying_the_ancestor_site() {
    let (mut rules, mut game, city, district) = configured_transfer_fixture(
        CivilizationKind::England,
        CivilizationKind::England,
        DistrictKind::RoyalNavyDockyard,
    );
    for (key, parent) in [
        (DistrictKind::Aerodrome, DistrictKind::RoyalNavyDockyard),
        (DistrictKind::Aqueduct, DistrictKind::Aerodrome),
    ] {
        rules.districts.insert(key, rules.districts[parent].clone());
        rules.unique_districts.insert(
            key,
            UniqueDistrict {
                constructible: true,
                civilization: Some(CivilizationKind::England),
                leader: None,
                replaces: Some(parent),
            },
        );
    }
    bank(
        &mut game,
        city,
        Production::District {
            kind: DistrictKind::RoyalNavyDockyard,
            plot: PlotId(66),
            layout: Default::default(),
        },
        117,
    );
    engine::transfer_city(&rules, &mut game, city, NEW).unwrap();
    let site = game.districts.get(district).unwrap();
    assert_eq!(site.kind, DistrictKind::Aqueduct);
    assert_eq!(site.construction_cost, 237);
    assert_eq!(site.construction, ConstructionStatus::Complete);
    assert!(
        game.cities
            .get(city)
            .unwrap()
            .production_bank
            .investments
            .is_empty()
    );
    let (mut rules, mut game, city, district) = configured_transfer_fixture(
        CivilizationKind::Rome,
        CivilizationKind::Rome,
        DistrictKind::Encampment,
    );
    for (key, parent) in [
        (BuildingKind::Armory, BuildingKind::Stable),
        (BuildingKind::MilitaryAcademy, BuildingKind::Armory),
    ] {
        rules
            .buildings
            .insert(key.into(), rules.buildings[parent].clone());
        rules.unique_content.buildings.insert(
            key.into(),
            c6_sim::civilization::UniqueBuilding {
                constructible: true,
                civilization: Some(CivilizationKind::Rome),
                leader: None,
                replaces: Some(parent.into()),
            },
        );
    }
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .install(BuildingKind::Armory);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Armory, true);
    bank(
        &mut game,
        city,
        Production::Repair(RepairTarget::Building {
            district,
            building: BuildingKind::Armory,
        }),
        19,
    );
    engine::transfer_city(&rules, &mut game, city, NEW).unwrap();
    assert!(
        game.districts
            .get(district)
            .unwrap()
            .buildings
            .is_pillaged(BuildingKind::MilitaryAcademy)
    );
    assert!(
        game.cities
            .get(city)
            .unwrap()
            .production_bank
            .investments
            .is_empty()
    );
}

fn inherited_improvement(
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    kind: ImprovementKind,
    pillaged: bool,
) {
    let city = game.cities.get_mut(city).unwrap();
    city.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(city.owner);
    tile.improvement = Some(Improvement { kind, pillaged });
}

#[test]
fn resolving_raze_removes_only_stock_improvements_assigned_to_the_destroyed_city() {
    {
        let (mut rules, mut game, city, _) = {
            fixture(
                CivilizationKind::Rome,
                CivilizationKind::Rome,
                DistrictKind::Encampment,
            )
        };
        let [mine, mill, nearby_center, nearby_farm] = [53, 67, 62, 64].map(PlotId);
        let nearby = add_city(&mut game, NEW, nearby_center);
        let center = game.cities.get(city).unwrap().plot;
        assert_eq!(game.board.distance(center, nearby_farm), Some(1));

        let from = game
            .board
            .neighbors(center)
            .into_iter()
            .find(|&plot| plot != nearby_farm && game.board.get(plot).unwrap().district.is_none())
            .unwrap();
        game.cities.get_mut(city).unwrap().hp = 1;
        let attacker = game.units.insert(Unit {
            owner: NEW,
            kind: UnitKind::Warrior,
            plot: from,
            hp: 100,
            movement: c6_sim::MovementPoints::from_whole(4),
            attacks_remaining: 1,
            ..Default::default()
        });
        game.players.get_mut(NEW).unwrap().units.push(attacker);
        game.diplomacy.relation_mut(OLD, NEW).at_war = true;
        crate::disable_domination(&mut game);
        game.active_player = NEW;
        game.systems.district_pricing = Default::default();
        configuration_fixture::repair_state(&mut rules, &mut game, OLD);
        configuration_fixture::repair_state(&mut rules, &mut game, NEW);
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        sim.execute(
            NEW,
            Command::Attack {
                attacker,
                target: AttackTarget::City(city),
                mode: AttackMode::Melee,
            },
        )
        .unwrap();

        // Set up the plot assignments after combat, which can claim adjacent land.
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .remove(&nearby_farm);
        inherited_improvement(
            &mut sim.game,
            nearby,
            nearby_farm,
            ImprovementKind::Farm,
            false,
        );
        inherited_improvement(&mut sim.game, city, mine, ImprovementKind::Mine, true);
        let tile = sim.game.board.get_mut(mine).unwrap();
        tile.hills = true;
        tile.resource = Some(ResourceKind::Iron);
        tile.road = c6_sim::RouteTier::Railroad;
        tile.route_pillaged = true;
        inherited_improvement(
            &mut sim.game,
            city,
            mill,
            ImprovementKind::LumberMill,
            false,
        );
        sim.game.board.get_mut(mill).unwrap().feature = Some(Feature::Woods);
        let third_party = free_cities(&sim.game);
        sim.game.systems.improvement_ownership.insert(
            mill,
            ImprovementOwnership {
                kind: ImprovementKind::LumberMill,
                owner: Some(third_party),
                original_builder: Some(third_party),
            },
        );
        assert_eq!(sim.game.improvement_owner(mine), Some(NEW));
        assert_eq!(sim.game.improvement_owner(mill), Some(third_party));

        sim.execute(
            NEW,
            Command::System(SystemCommand::ResolveCapturedCity {
                city,
                disposition: CaptureDisposition::Raze,
            }),
        )
        .unwrap();

        let snapshot = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        for game in [&sim.game, &restored.game] {
            assert!(!game.cities.contains(city));
            for (plot, kind, pillaged) in [
                (mine, ImprovementKind::Mine, true),
                (mill, ImprovementKind::LumberMill, false),
            ] {
                let tile = game.board.get(plot).unwrap();
                assert_eq!(tile.owner, None);
                assert_eq!(
                    tile.improvement,
                    (!true).then(|| Improvement { kind, pillaged })
                );
                assert_eq!(
                    game.improvement_owner(plot),
                    (!true && plot == mill).then_some(third_party)
                );
            }
            assert_eq!(
                game.systems.improvement_ownership.contains_key(&mill),
                !true
            );
            let tile = game.board.get(mine).unwrap();
            assert_eq!(tile.resource, Some(ResourceKind::Iron));
            assert_eq!(tile.road, c6_sim::RouteTier::Railroad);
            assert!(tile.route_is_pillaged());
            assert_eq!(game.board.get(mill).unwrap().feature, Some(Feature::Woods));
            let tile = game.board.get(nearby_farm).unwrap();
            assert_eq!(tile.owner, Some(NEW));
            assert_eq!(
                tile.improvement.as_ref().unwrap().kind,
                ImprovementKind::Farm
            );
            assert!(
                game.cities
                    .get(nearby)
                    .unwrap()
                    .territory
                    .contains(&nearby_farm)
            );
        }
    }
}

#[test]
fn stock_combat_recreates_owned_improvements_before_restoring_damage() {
    let (mut rules, mut game, city, _) = fixture(
        CivilizationKind::Inca,
        CivilizationKind::Rome,
        DistrictKind::Encampment,
    );
    let [
        farm,
        mine,
        unique,
        foreign,
        unowned,
        tunnel,
        old_strip,
        foreign_strip,
    ] = [53, 54, 55, 67, 77, 78, 79, 80].map(PlotId);
    for (plot, kind, pillaged) in [
        (farm, ImprovementKind::Farm, true),
        (mine, ImprovementKind::Mine, true),
        (unique, ImprovementKind::QhapaqNan, false),
        (foreign, ImprovementKind::Mine, false),
        (unowned, ImprovementKind::Farm, false),
        (tunnel, ImprovementKind::MountainTunnel, true),
        (old_strip, ImprovementKind::Airstrip, true),
        (foreign_strip, ImprovementKind::Airstrip, false),
    ] {
        inherited_improvement(&mut game, city, plot, kind, pillaged);
    }
    for (plot, kind, owner) in [
        (foreign, ImprovementKind::Mine, Some(NEW)),
        (unowned, ImprovementKind::Farm, None),
    ] {
        game.systems.improvement_ownership.insert(
            plot,
            ImprovementOwnership {
                kind,
                owner,
                original_builder: Some(NEW),
            },
        );
    }
    game.systems.air.airstrip_owners.insert(foreign_strip, NEW);
    game.systems.air.airstrip_owners.insert(old_strip, OLD);
    game.board.get_mut(tunnel).unwrap().terrain = Terrain::Mountain;
    rules
        .improvements
        .get_mut(ImprovementKind::Farm)
        .unwrap()
        .can_pillage = false;
    let mine_tile = game.board.get_mut(mine).unwrap();
    mine_tile.resource = Some(ResourceKind::Iron);
    mine_tile.road = c6_sim::RouteTier::Railroad;
    mine_tile.route_pillaged = true;
    game.board.get_mut(farm).unwrap().resource = Some(ResourceKind::Wheat);
    let center = game.cities.get(city).unwrap().plot;
    game.cities.get_mut(city).unwrap().hp = 1;
    let attacker = game.units.insert(Unit {
        owner: NEW,
        kind: UnitKind::Warrior,
        plot: PlotId(64),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        ..Default::default()
    });
    crate::disable_domination(&mut game);
    game.active_player = NEW;
    game.diplomacy.relation_mut(OLD, NEW).at_war = true;
    configuration_fixture::repair_state(&mut rules, &mut game, NEW);
    let player = game.players.get_mut(NEW).unwrap();
    player.units.push(attacker);
    player.technologies.insert(TechnologyId::BronzeWorking);
    for plot in [farm, mine] {
        player
            .known_plots
            .insert(plot, game.board.get(plot).unwrap().clone());
    }
    let resources = player.resources.clone();
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game: serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap(),
    };

    let result = sim
        .execute(
            NEW,
            Command::Attack {
                attacker,
                target: AttackTarget::City(city),
                mode: AttackMode::Melee,
            },
        )
        .unwrap();

    assert_eq!(sim.game.cities.get(city).unwrap().owner, NEW);
    assert_eq!(sim.game.units.get(attacker).unwrap().plot, center);
    for (plot, kind, pillaged) in [
        (farm, ImprovementKind::Farm, true),
        (mine, ImprovementKind::Mine, true),
        (tunnel, ImprovementKind::MountainTunnel, false),
        (old_strip, ImprovementKind::Airstrip, true),
    ] {
        let improvement = sim
            .game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap();
        assert_eq!(improvement.kind, kind);
        assert_eq!(improvement.pillaged, pillaged);
        assert_eq!(sim.game.improvement_owner(plot), Some(NEW));
        assert_eq!(
            sim.game.systems.improvement_ownership[&plot].original_builder,
            Some(NEW)
        );
    }
    for plot in [unique, foreign, unowned, foreign_strip] {
        assert!(sim.game.board.get(plot).unwrap().improvement.is_none());
        assert!(!sim.game.systems.improvement_ownership.contains_key(&plot));
    }
    assert!(
        !sim.game
            .systems
            .air
            .airstrip_owners
            .contains_key(&foreign_strip)
    );
    let tile = sim.game.board.get(mine).unwrap();
    assert_eq!(tile.resource, Some(ResourceKind::Iron));
    assert_eq!(tile.road, c6_sim::RouteTier::Railroad);
    assert!(tile.route_is_pillaged());
    assert_eq!(sim.game.players.get(NEW).unwrap().resources, resources);
    let improvement_boosts: Vec<_> = result
        .events
        .iter()
        .filter_map(|event| event.strip_prefix("Research boost: "))
        .filter(|key| matches!(*key, "irrigation" | "wheel" | "iron_working"))
        .collect();
    assert_eq!(improvement_boosts, ["wheel", "iron_working", "irrigation"]);

    let restored: Game = serde_json::from_slice(&serde_json::to_vec(&sim.game).unwrap()).unwrap();
    assert_eq!(
        restored.systems.improvement_ownership,
        sim.game.systems.improvement_ownership
    );
    assert_eq!(restored.improvement_owner(old_strip), Some(NEW));
}

#[test]
fn stock_transfer_uses_improvement_allowance_from_another_recipient_city() {
    let (rules, mut game, city, _) = fixture(
        CivilizationKind::Rome,
        CivilizationKind::Rome,
        DistrictKind::Encampment,
    );
    let other = game.players.get(NEW).unwrap().capital.unwrap();
    let [fishery, park] = [67, 68].map(PlotId);
    inherited_improvement(&mut game, city, fishery, ImprovementKind::Fishery, false);
    inherited_improvement(&mut game, city, park, ImprovementKind::CityPark, false);
    game.board.get_mut(fishery).unwrap().terrain = Terrain::Coast;
    let mut liang = Governor {
        city: Some(other),
        established_turn: game.turn,
        ..Governor::new(GovernorKind::Liang)
    };
    liang
        .promotions
        .insert_id(diplomacy::Promotion::Aquaculture);
    game.players.get_mut(NEW).unwrap().governors.push(liang);
    game.cities.get_mut(other).unwrap().governor = Some(GovernorKind::Liang);

    engine::transfer_city(&rules, &mut game, city, NEW).unwrap();

    assert_eq!(game.improvement_owner(fishery), Some(NEW));
    assert!(game.board.get(park).unwrap().improvement.is_none());
}
