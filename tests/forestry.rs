//! Public-documentation-based approximate forestry profile, not native parity.
use c6_sim::model::CivilizationKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::ResourceKind;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    MovementPoints, Simulator,
    action_space::ActionFamily,
    civilization::complete as civ,
    engine::Command,
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
};
use std::sync::Arc;
fn fixture() -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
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
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    crate::founding::found_first_city(&mut sim, actor);
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim.game.board.neighbors(center)[0];
    let river = sim.game.board.get(plot).unwrap().river;
    *sim.game.board.get_mut(plot).unwrap() = Plot {
        owner: Some(actor),
        river,
        ..Default::default()
    };
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(plot);
    let builder = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Builder,
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 3,
        ..Default::default()
    });
    let p = sim.game.players.get_mut(actor).unwrap();
    p.units.push(builder);
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
    p.leader = Some(LeaderKind::Trajan);
    p.civics.insert(CivicId::Conservation);
    p.technologies.insert(TechnologyId::Mining);
    configuration_fixture::repair(&mut sim, actor);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, city, builder, plot)
}
fn plant(unit: UnitId) -> Command {
    Command::System(SystemCommand::Civilization(civ::Command::PlantWoods {
        unit,
    }))
}
fn known(sim: &Simulator, actor: PlayerId, unit: UnitId) -> bool {
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), actor);
    view.civilization_unit_options(unit).iter().any(|f| {
        matches!(&f.choices,
        ActionFamily::Civilization(cmds) if cmds.contains(&civ::Command::PlantWoods { unit }))
    })
}
fn ready(sim: &mut Simulator, unit: UnitId) {
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(2);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
}
#[test]
fn planting_admission_matches_known_choices_and_rejection_is_atomic() {
    let (origin, actor, _, builder, plot) = fixture();
    let branch = || Simulator {
        rules: origin.rules.clone(),
        game: origin.game.clone(),
    };
    for terrain in [Terrain::Grassland, Terrain::Plains, Terrain::Tundra] {
        for hills in [false, true] {
            let mut sim = branch();
            let t = sim.game.board.get_mut(plot).unwrap();
            t.terrain = terrain;
            t.hills = hills;
            visibility::refresh_visibility(&sim.rules, &mut sim.game);
            assert!(known(&sim, actor, builder));
            sim.execute(actor, plant(builder)).unwrap();
        }
    }
    for gate in 0..15 {
        let mut sim = branch();
        match gate {
            0 => {
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .civics
                    .remove(&CivicId::Conservation);
            }
            1 => sim.game.units.get_mut(builder).unwrap().charges = 0,
            2 => sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::ZERO,
            3 => sim.game.units.get_mut(builder).unwrap().hp = 0,
            4 => sim.game.board.get_mut(plot).unwrap().owner = None,
            5 => sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Snow,
            6 => sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Woods),
            7 => sim.game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Wheat),
            8 => {
                sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                    kind: ImprovementKind::Farm,
                    pillaged: true,
                })
            }
            9 => sim.game.board.get_mut(plot).unwrap().wonder = Some(WonderKind::Pyramids),
            10 => sim.game.board.get_mut(plot).unwrap().city = Some(CityId(999)),
            11 => sim.game.board.get_mut(plot).unwrap().district = Some(DistrictId(999)),
            12 => {
                sim.game.players.get_mut(actor).unwrap().visible.clear();
            }
            13 => sim.game.units.get_mut(builder).unwrap().kind = UnitKind::Warrior,
            _ => sim.game.units.get_mut(builder).unwrap().owner = PlayerId(1),
        }
        if gate != 12 {
            visibility::refresh_visibility(&sim.rules, &mut sim.game);
        }
        // PlayerView derives a current owned-unit site even when caller's cached visibility is
        // stale; compare the remaining real permission gates, not malformed visibility fixtures.
        if gate != 12 {
            assert!(!known(&sim, actor, builder), "gate {gate}");
        }
        let before = serde_json::to_vec(&sim.game).unwrap();
        assert!(sim.execute(actor, plant(builder)).is_err(), "gate {gate}");
        assert_eq!(before, serde_json::to_vec(&sim.game).unwrap());
    }
}
#[test]
fn hidden_resources_use_revealed_policy_and_last_charge_uses_normal_lifecycle() {
    let (mut sim, actor, _, builder, plot) = fixture();
    sim.game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Uranium);
    sim.game.board.get_mut(plot).unwrap().road = c6_sim::RouteTier::Ancient;
    sim.game.units.get_mut(builder).unwrap().charges = 1;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    assert!(view.known_plot(plot).unwrap().resource.is_none());
    assert!(known(&sim, actor, builder));
    let rng = sim.game.rng.clone();
    sim.execute(actor, plant(builder)).unwrap();
    assert_eq!(sim.game.rng, rng);
    assert!(!sim.game.units.contains(builder));
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .units
            .contains(&builder)
    );
    let t = sim.game.board.get(plot).unwrap();
    assert_eq!(t.resource, Some(ResourceKind::Uranium));
    assert_eq!(t.road, c6_sim::RouteTier::Ancient);
    assert_eq!(t.feature, Some(Feature::Woods));
    assert_eq!(t.original_vegetation, OriginalVegetation::Absent);
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(snapshot, restored.snapshot_json().unwrap());
}
#[test]
fn old_growth_appeal_depends_on_owner_unlock_and_history_only() {
    let (mut sim, actor, _, builder, plot) = fixture();
    sim.execute(actor, plant(builder)).unwrap();
    let neighboring = sim.game.board.neighbors(plot)[0];
    let planted_yield = c6_sim::query::tile_yields(&sim.rules, &sim.game, plot);
    let planted_appeal = c6_sim::geography::appeal_value(&sim.game, plot);
    let neighbor_appeal = c6_sim::geography::appeal_value(&sim.game, neighboring);
    sim.game.board.get_mut(plot).unwrap().original_vegetation =
        OriginalVegetation::Intact(VegetationKind::Woods);
    assert_eq!(
        c6_sim::query::tile_yields(&sim.rules, &sim.game, plot),
        planted_yield
    );
    assert_eq!(
        c6_sim::geography::appeal_value(&sim.game, plot),
        planted_appeal + 1
    );
    assert_eq!(
        c6_sim::geography::appeal_value(&sim.game, neighboring),
        neighbor_appeal
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .remove(&CivicId::Conservation);
    assert_eq!(
        c6_sim::geography::appeal_value(&sim.game, plot),
        planted_appeal
    );
    let p = sim.game.players.get_mut(actor).unwrap();
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Vietnam));
    p.leader = Some(LeaderKind::BaTrieu);
    p.civics.insert(CivicId::MedievalFaires);
    assert_eq!(
        c6_sim::geography::appeal_value(&sim.game, plot),
        planted_appeal + 1
    );
    sim.game.board.get_mut(plot).unwrap().owner = None;
    assert_eq!(
        c6_sim::geography::appeal_value(&sim.game, plot),
        planted_appeal
    );
    let other = PlayerId(1);
    let p = sim.game.players.get_mut(other).unwrap();
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
    p.leader = Some(LeaderKind::Trajan);
    p.civics.remove(&CivicId::Conservation);
    sim.game.board.get_mut(plot).unwrap().owner = Some(other);
    assert_eq!(
        c6_sim::geography::appeal_value(&sim.game, plot),
        planted_appeal
    );
    sim.game
        .players
        .get_mut(other)
        .unwrap()
        .civics
        .insert(CivicId::Conservation);
    assert_eq!(
        c6_sim::geography::appeal_value(&sim.game, plot),
        planted_appeal + 1
    );
}
#[test]
fn planting_enables_actual_park_and_updates_park_and_seaside_tourism() {
    let (mut sim, actor, city, builder, _) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let plots = sim
        .game
        .board
        .ids()
        .find_map(|left| {
            let h = sim.game.board.hex(left)?;
            let a = sim
                .game
                .board
                .id_at(c6_sim::hex::Hex { q: h.q + 1, r: h.r })?;
            let b = sim.game.board.id_at(c6_sim::hex::Hex {
                q: h.q + 1,
                r: h.r - 1,
            })?;
            let c = sim
                .game
                .board
                .id_at(c6_sim::hex::Hex { q: h.q, r: h.r + 1 })?;
            let shape = [left, a, b, c];
            shape
                .iter()
                .all(|p| {
                    sim.game.board.distance(center, *p).is_some_and(|n| n <= 3)
                        && sim
                            .game
                            .board
                            .get(*p)
                            .is_some_and(|t| t.city.is_none() && t.district.is_none())
                        && c6_sim::geography::natural_wonder_at(&sim.game, *p).is_none()
                })
                .then_some(shape)
        })
        .unwrap();
    for plot in plots {
        let river = sim.game.board.get(plot).unwrap().river;
        *sim.game.board.get_mut(plot).unwrap() = Plot {
            owner: Some(actor),
            river,
            ..Default::default()
        };
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(plot);
    }
    // Pin each initial total to 1 while keeping Plot.appeal a local modifier.
    for plot in plots {
        let score = c6_sim::geography::appeal_value(&sim.game, plot);
        sim.game.board.get_mut(plot).unwrap().appeal = 1 - score;
    }
    let raw = plots.map(|p| sim.game.board.get(p).unwrap().appeal);
    let naturalist = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Naturalist,
        plot: plots[0],
        hp: 100,
        charges: 1,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .units
        .push(naturalist);
    let park = c6_sim::culture::Command::FoundPark {
        unit: naturalist,
        city,
        plots,
    };
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(c6_sim::culture::validate(&sim.rules, &sim.game, actor, &park).is_err());
    assert_eq!(sim.player_view().unwrap().culture_availability(&park), None);
    sim.game.units.get_mut(builder).unwrap().charges = 5;
    for plot in &plots[..3] {
        sim.game.units.get_mut(builder).unwrap().plot = *plot;
        ready(&mut sim, builder);
        sim.execute(actor, plant(builder)).unwrap();
    }
    assert!(c6_sim::culture::validate(&sim.rules, &sim.game, actor, &park).is_ok());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.player_view().unwrap().culture_availability(&park),
        Some(c6_sim::action_space::Availability::Known)
    );
    sim.execute(actor, Command::System(SystemCommand::Culture(park)))
        .unwrap();
    let park_before = c6_sim::culture::tourism_sources(&sim.rules, &sim.game, actor).secular;
    let fourth = plots[3];
    let resort = sim
        .game
        .board
        .neighbors(fourth)
        .into_iter()
        .find(|p| {
            !plots.contains(p)
                && sim
                    .game
                    .board
                    .get(*p)
                    .is_some_and(|t| t.city.is_none() && t.district.is_none())
        })
        .unwrap();
    let river = sim.game.board.get(resort).unwrap().river;
    *sim.game.board.get_mut(resort).unwrap() = Plot {
        owner: Some(actor),
        river,
        appeal: 4,
        improvement: Some(Improvement {
            kind: ImprovementKind::SeasideResort,
            pillaged: false,
        }),
        ..Default::default()
    };
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(resort);
    let before = c6_sim::culture::tourism_sources(&sim.rules, &sim.game, actor).secular;
    assert!(before > park_before);
    sim.game.units.get_mut(builder).unwrap().plot = fourth;
    ready(&mut sim, builder);
    assert!(known(&sim, actor, builder)); // National Park membership permits planting.
    let resort_appeal = c6_sim::geography::appeal_value(&sim.game, resort);
    sim.execute(actor, plant(builder)).unwrap();
    assert_eq!(
        c6_sim::geography::appeal_value(&sim.game, resort),
        resort_appeal + 1
    );
    let after = c6_sim::culture::tourism_sources(&sim.rules, &sim.game, actor).secular;
    assert_eq!(after - before, 300); // Two park neighbors and one seaside resort.
    assert_eq!(plots.map(|p| sim.game.board.get(p).unwrap().appeal), raw);
}
#[test]
fn original_destruction_by_founding_volcano_and_sea_rise_is_durable() {
    use c6_sim::environment::{self, DisasterKind};
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = game.active_player;
    let settler = game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| game.units.get(*id).unwrap().kind == UnitKind::Settler)
        .unwrap();
    let plot = game.units.get(settler).unwrap().plot;
    assert_eq!(game.board.get(plot).unwrap().owner, None);
    game.board.get_mut(plot).unwrap().feature = Some(Feature::Woods);
    game.board.get_mut(plot).unwrap().original_vegetation =
        OriginalVegetation::Intact(VegetationKind::Woods);
    let mut sim = Simulator::new(rules, game).unwrap();
    let observer = sim.game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        met: [actor].into(),
        ..Default::default()
    });
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Origin".into(),
        },
    )
    .unwrap();
    let environment = serde_json::to_value(&sim.game.systems.environment).unwrap();
    assert_eq!(
        environment["deforestation"]["observed"][observer.0.to_string()][actor.0.to_string()],
        serde_json::json!({"removals": 1, "woods_placements": 0})
    );
    assert_eq!(
        sim.game.board.get(plot).unwrap().original_vegetation,
        OriginalVegetation::Removed(VegetationKind::Woods)
    );
    let site = sim.game.board.neighbors(plot)[0];
    let tile = sim.game.board.get_mut(site).unwrap();
    tile.feature = Some(Feature::Rainforest);
    tile.original_vegetation = OriginalVegetation::Intact(VegetationKind::Rainforest);
    environment::resolve_disaster(&sim.rules, &mut sim.game, DisasterKind::ForestFire, site, 3);
    assert_eq!(
        sim.game.board.get(site).unwrap().original_vegetation,
        OriginalVegetation::Intact(VegetationKind::Rainforest)
    );
    environment::resolve_disaster(&sim.rules, &mut sim.game, DisasterKind::Volcano, site, 3);
    assert_eq!(sim.game.board.get(site).unwrap().feature, None);
    assert_eq!(
        sim.game.board.get(site).unwrap().original_vegetation,
        OriginalVegetation::Removed(VegetationKind::Rainforest)
    );
    let tile = sim.game.board.get_mut(site).unwrap();
    tile.feature = Some(Feature::Marsh);
    tile.original_vegetation = OriginalVegetation::Intact(VegetationKind::Marsh);
    sim.game
        .systems
        .environment
        .hazards
        .entry(site)
        .or_default()
        .lowland = Some(1);

    vegetation_fixture::advance_climate_to(&sim.rules, &mut sim.game, 7);
    assert_eq!(sim.game.board.get(site).unwrap().terrain, Terrain::Coast);
    assert_eq!(
        sim.game.board.get(site).unwrap().original_vegetation,
        OriginalVegetation::Removed(VegetationKind::Marsh)
    );
}
#[test]
fn actual_appeal_yield_consumer_and_natural_wonder_permission_use_current_facts() {
    let (mut sim, actor, city, builder, plot) = fixture();
    let target = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| {
            sim.game
                .board
                .get(*p)
                .is_some_and(|t| t.city.is_none() && t.district.is_none())
        })
        .unwrap();
    let river = sim.game.board.get(target).unwrap().river;
    *sim.game.board.get_mut(target).unwrap() = Plot {
        owner: Some(actor),
        river,
        improvement: Some(Improvement {
            kind: ImprovementKind::Chemamull,
            pillaged: false,
        }),
        ..Default::default()
    };
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(target);
    let appeal = c6_sim::geography::appeal_value(&sim.game, target);
    sim.game.board.get_mut(target).unwrap().appeal = 3 - appeal;
    let before = c6_sim::query::tile_yields(&sim.rules, &sim.game, target).culture;
    sim.execute(actor, plant(builder)).unwrap();
    assert_eq!(
        c6_sim::query::tile_yields(&sim.rules, &sim.game, target).culture,
        before + 100
    );
    let (mut sim, actor, city, builder, plot) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    sim.game.units.get_mut(builder).unwrap().plot = center;
    sim.game.board.get_mut(plot).unwrap().owner = None;
    sim.game.systems.geography.wonders.clear();
    c6_sim::geography::place_wonder(
        &mut sim.game,
        c6_sim::geography::NaturalWonder::FountainOfYouth,
        [plot].into(),
    )
    .unwrap();
    sim.game.board.get_mut(plot).unwrap().owner = Some(actor);
    sim.game.units.get_mut(builder).unwrap().plot = plot;
    ready(&mut sim, builder);
    assert!(!known(&sim, actor, builder));
    assert!(sim.validate(actor, &plant(builder)).is_err());
}
