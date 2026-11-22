//! Public-documentation-based approximate forestry profile, not native parity.
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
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
    let found = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, found).unwrap();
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
        kind: "builder".into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 3,
        ..Default::default()
    });
    let p = sim.game.players.get_mut(actor).unwrap();
    p.units.push(builder);
    p.civilization = "rome".into();
    p.leader = "trajan".into();
    p.civics.insert("conservation".into());
    p.technologies.insert("mining".into());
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
    let view = visibility::observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
    civ::action_options(&sim.rules, &view).iter().any(|f| {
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
    for terrain in [Terrain::Grassland, Terrain::Plains, Terrain::Tundra] {
        for hills in [false, true] {
            let (mut sim, actor, _, builder, plot) = fixture();
            let t = sim.game.board.get_mut(plot).unwrap();
            t.terrain = terrain;
            t.hills = hills;
            visibility::refresh_visibility(&sim.rules, &mut sim.game);
            assert!(known(&sim, actor, builder));
            sim.execute(actor, plant(builder)).unwrap();
        }
    }
    for gate in 0..15 {
        let (mut sim, actor, _, builder, plot) = fixture();
        match gate {
            0 => {
                sim.game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .civics
                    .remove("conservation");
            }
            1 => sim.game.units.get_mut(builder).unwrap().charges = 0,
            2 => sim.game.units.get_mut(builder).unwrap().movement = MovementPoints::ZERO,
            3 => sim.game.units.get_mut(builder).unwrap().hp = 0,
            4 => sim.game.board.get_mut(plot).unwrap().owner = None,
            5 => sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Snow,
            6 => sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Woods),
            7 => sim.game.board.get_mut(plot).unwrap().resource = Some("wheat".into()),
            8 => {
                sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                    kind: "farm".into(),
                    pillaged: true,
                })
            }
            9 => sim.game.board.get_mut(plot).unwrap().wonder = Some("pyramids".into()),
            10 => sim.game.board.get_mut(plot).unwrap().city = Some(CityId(999)),
            11 => sim.game.board.get_mut(plot).unwrap().district = Some(DistrictId(999)),
            12 => {
                sim.game.players.get_mut(actor).unwrap().visible.clear();
            }
            13 => sim.game.units.get_mut(builder).unwrap().kind = "warrior".into(),
            _ => sim.game.units.get_mut(builder).unwrap().owner = PlayerId(1),
        }
        if gate != 12 {
            visibility::refresh_visibility(&sim.rules, &mut sim.game);
        }
        // Observation rebuilds a current owned-unit site even when caller's cached visibility is
        // stale; compare the remaining real permission gates, not malformed visibility fixtures.
        if gate != 12 {
            assert!(!known(&sim, actor, builder), "gate {gate}");
        }
        let before = sim.snapshot_json().unwrap();
        assert!(sim.execute(actor, plant(builder)).is_err(), "gate {gate}");
        assert_eq!(before, sim.snapshot_json().unwrap());
    }
}
#[test]
fn hidden_resources_use_revealed_policy_and_last_charge_uses_normal_lifecycle() {
    let (mut sim, actor, _, builder, plot) = fixture();
    sim.game.board.get_mut(plot).unwrap().resource = Some("uranium".into());
    sim.game.board.get_mut(plot).unwrap().road = c6_sim::RouteTier::Ancient;
    sim.game.units.get_mut(builder).unwrap().charges = 1;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = visibility::observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
    assert!(view.known_tiles[&plot].resource.is_none());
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
    assert_eq!(t.resource.as_deref(), Some("uranium"));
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
        .remove("conservation");
    assert_eq!(
        c6_sim::geography::appeal_value(&sim.game, plot),
        planted_appeal
    );
    let p = sim.game.players.get_mut(actor).unwrap();
    p.civilization = "vietnam".into();
    p.leader = "ba_trieu".into();
    p.civics.insert("medieval_faires".into());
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
    p.civilization = "rome".into();
    p.leader = "trajan".into();
    p.civics.remove("conservation");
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
        .insert("conservation".into());
    assert_eq!(
        c6_sim::geography::appeal_value(&sim.game, plot),
        planted_appeal + 1
    );
}
#[test]
fn repeated_second_growth_clears_have_no_rewards_even_with_bonuses() {
    use c6_sim::congress::{ClearableFeature, Enactment, Resolution, Side, Target};
    let (mut sim, actor, city, builder, plot) = fixture();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .governors
        .push(Governor {
            kind: "magnus".into(),
            city: Some(city),
            established_turn: sim.game.turn,
            ..Default::default()
        });
    sim.game.world.wonders.insert("pyramids".into(), city);
    sim.game.systems.congress.active.push(Enactment {
        resolution: Resolution::DeforestationTreaty,
        side: Side::A,
        target: Target::Feature(ClearableFeature::Woods),
        expires: sim.game.turn + 20,
    });
    sim.game.units.get_mut(builder).unwrap().charges = 8;
    let item = Production::Unit("warrior".into());
    c6_sim::production::select(&sim.rules, &mut sim.game, city, item.clone()).unwrap();
    let cost = c6_sim::query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, city, cost - 1).unwrap();
    for _ in 0..3 {
        ready(&mut sim, builder);
        sim.execute(actor, plant(builder)).unwrap();
        ready(&mut sim, builder);
        let c = sim.game.cities.get(city).unwrap();
        let city_before = (c.food, c.population, c.production_bank.clone());
        let gold = sim.game.players.get(actor).unwrap().gold;
        let climate = c6_sim::environment::deforestation_percent(&sim.game);
        let rng = sim.game.rng.clone();
        sim.execute(actor, Command::RemoveFeature { builder })
            .unwrap();
        let c = sim.game.cities.get(city).unwrap();
        assert_eq!(
            (
                c.food,
                c.population,
                serde_json::to_value(&c.production_bank).unwrap()
            ),
            (
                city_before.0,
                city_before.1,
                serde_json::to_value(city_before.2).unwrap()
            )
        );
        assert_eq!(sim.game.players.get(actor).unwrap().gold, gold);
        assert_eq!(sim.game.rng, rng);
        assert_eq!(
            c6_sim::environment::deforestation_percent(&sim.game),
            climate
        );
        assert_eq!(
            sim.game.board.get(plot).unwrap().original_vegetation,
            OriginalVegetation::Absent
        );
    }
}
#[test]
fn original_loss_persists_through_replant_snapshot_and_ownership() {
    let (mut sim, actor, _, builder, plot) = fixture();
    let t = sim.game.board.get_mut(plot).unwrap();
    t.feature = Some(Feature::Woods);
    t.original_vegetation = OriginalVegetation::Intact(VegetationKind::Woods);
    ready(&mut sim, builder);
    sim.execute(actor, Command::RemoveFeature { builder })
        .unwrap();
    let expected = OriginalVegetation::Removed(VegetationKind::Woods);
    assert_eq!(
        sim.game.board.get(plot).unwrap().original_vegetation,
        expected
    );
    ready(&mut sim, builder);
    sim.execute(actor, plant(builder)).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    ready(&mut sim, builder);
    ready(&mut restored, builder);
    sim.execute(actor, Command::RemoveFeature { builder })
        .unwrap();
    restored
        .execute(actor, Command::RemoveFeature { builder })
        .unwrap();
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(
        sim.game.board.get(plot).unwrap().original_vegetation,
        expected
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
        kind: "naturalist".into(),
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
    assert!(c6_sim::culture::validate(&sim.rules, &sim.game, actor, &park).is_err());
    sim.game.units.get_mut(builder).unwrap().charges = 5;
    for plot in &plots[..3] {
        sim.game.units.get_mut(builder).unwrap().plot = *plot;
        ready(&mut sim, builder);
        sim.execute(actor, plant(builder)).unwrap();
    }
    assert!(c6_sim::culture::validate(&sim.rules, &sim.game, actor, &park).is_ok());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = visibility::observe_with_rules(&sim.rules, &sim.game, actor).unwrap();
    assert!(c6_sim::culture::action_options(&sim.rules,&view).iter().any(|f| matches!(&f.choices,
        ActionFamily::Culture(cmds) if cmds.iter().any(|cmd| matches!(cmd, c6_sim::culture::Command::FoundPark { plots: found,.. } if found.iter().all(|p| plots.contains(p)))))));
    let mut missing = view.clone();
    missing.domains.derived_appeal = None;
    assert!(!c6_sim::culture::action_options(&sim.rules,&missing).iter().any(|f| matches!(&f.choices,
        ActionFamily::Culture(cmds) if cmds.iter().any(|c| matches!(c,c6_sim::culture::Command::FoundPark { .. })))));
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
            kind: "seaside_resort".into(),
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
fn explicit_profile_rejects_hazards_and_revealed_resource_but_vietnam_unlocks() {
    let (mut sim, actor, _, builder, plot) = fixture();
    sim.game.systems.air.fallout.insert(plot, sim.game.turn + 3);
    assert!(!known(&sim, actor, builder));
    assert!(sim.validate(actor, &plant(builder)).is_err());
    sim.game.systems.air.fallout.clear();
    sim.game.board.get_mut(plot).unwrap().resource = Some("uranium".into());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("combined_arms".into());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!known(&sim, actor, builder));
    assert!(sim.validate(actor, &plant(builder)).is_err());
    sim.game.board.get_mut(plot).unwrap().resource = None;
    let p = sim.game.players.get_mut(actor).unwrap();
    p.civics.remove("conservation");
    p.civilization = "vietnam".into();
    p.leader = "ba_trieu".into();
    p.civics.insert("medieval_faires".into());
    ready(&mut sim, builder);
    assert!(known(&sim, actor, builder));
    sim.execute(actor, plant(builder)).unwrap();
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
        .find(|id| game.units.get(*id).unwrap().kind == "settler")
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
    assert!(environment["deforestation"]["observed"][observer.0.to_string()].is_null());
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
    sim.game.systems.environment.co2_per_point = 1;
    sim.game.world.co2 = 1_000_000;
    environment::on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.board.get(site).unwrap().terrain, Terrain::Coast);
    assert_eq!(
        sim.game.board.get(site).unwrap().original_vegetation,
        OriginalVegetation::Removed(VegetationKind::Marsh)
    );
}
#[test]
fn builder_chop_and_plant_report_removals_and_snapshot_mismatch_rejects() {
    let (mut sim, actor, _, builder, plot) = fixture();
    // This synthetic map declares all existing vegetation second-growth and one original.
    sim.game.board.cliff_edges.clear();
    for (_, player) in sim.game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for tile in &mut sim.game.board.plots {
        tile.original_vegetation = OriginalVegetation::Absent;
    }
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.feature = Some(Feature::Woods);
    tile.original_vegetation = OriginalVegetation::Intact(VegetationKind::Woods);
    let observer = sim.game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        met: [actor].into(),
        ..Default::default()
    });
    ready(&mut sim, builder);
    sim.execute(actor, Command::RemoveFeature { builder })
        .unwrap();
    ready(&mut sim, builder);
    sim.execute(actor, plant(builder)).unwrap();
    ready(&mut sim, builder);
    sim.execute(actor, Command::RemoveFeature { builder })
        .unwrap();
    assert_eq!(c6_sim::environment::deforestation_percent(&sim.game), 100);
    let snapshot = sim.snapshot_json().unwrap();
    let mut invalid: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(
        invalid["game"]["systems"]["environment"]["deforestation"]["observed"]
            [observer.0.to_string()][actor.0.to_string()],
        serde_json::json!({"removals":5,"woods_placements":0})
    );
    invalid["game"]["board"]["plots"][plot.0 as usize]["original_vegetation"] =
        serde_json::json!({"Intact":"Woods"});
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &invalid.to_string()).is_err());
    invalid = serde_json::from_str(&snapshot).unwrap();
    invalid["version"] = serde_json::json!(c6_sim::engine::SNAPSHOT_VERSION - 1);
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &invalid.to_string()).is_err());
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
            kind: "chemamull".into(),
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
