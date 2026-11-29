use super::*;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::model::UnitKind;
use crate::research::membership::CivicId;
use crate::{
    Command, Simulator,
    ids::{PlotId, UnitId},
    model::{City, District, Era, Improvement, Production, Terrain, Unit},
    policy::{Policy, RandomPolicy},
    production::ConstructionStatus,
    rules::{DecisionRules, LeaderKind, ResearchDef},
    setup::{GameConfig, GameDifficulty, StartEra, new_game},
};
use std::collections::BTreeSet;
use std::sync::Arc;

const OWNER: PlayerId = PlayerId(2);
const MAJOR: PlayerId = PlayerId(0);

fn game(rules: &Ruleset) -> Game {
    new_game(
        rules,
        GameConfig {
            start_era: StartEra::Ancient,
            difficulty: Some(GameDifficulty::Prince),
            major_players: 2,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap()
}

fn value(rules: &Ruleset, game: &Game, resource: ResourceKind) -> i32 {
    strategic_capture_value_q8(rules, game, OWNER, resource)
}

fn add_unit(game: &mut Game, kind: UnitKind, plot: PlotId) -> UnitId {
    crate::lifecycle::insert_unit(
        game,
        Unit {
            owner: OWNER,
            kind,
            plot,
            hp: 100,
            ..Unit::default()
        },
    )
}

fn advance(sim: &mut Simulator) {
    let owner = sim.game.active_player;
    let mut policy = RandomPolicy::new(1);
    loop {
        let view = sim.player_view().unwrap();
        if view.obligations().is_empty() {
            break;
        }
        let command = policy.choose_view(&view).unwrap().unwrap();
        sim.execute(owner, command).unwrap();
    }
    sim.execute(owner, Command::EndTurn).unwrap();
}

#[test]
fn forecast_matches_uncached_prerequisites_and_serialized_order() {
    fn reachable(
        rules: &Ruleset,
        game: &Game,
        player: &Player,
        technology: TechnologyId,
        layers: usize,
    ) -> bool {
        player.technologies.contains(&technology)
            || (layers > 0
                && layout::resolve(rules, game, ResearchKind::Technology, &technology.into())
                    .is_some_and(|node| {
                        node.prerequisites.iter().all(|key| {
                            key.technology().is_some_and(|technology| {
                                reachable(rules, game, player, technology, layers - 1)
                            })
                        })
                    }))
    }

    let mut rules = Ruleset::stock();
    rules
        .units
        .get_mut(UnitKind::Swordsman)
        .unwrap()
        .requirements
        .technology = Some(TechnologyId::FutureTech);
    let mut game = game(&rules);
    let compiled = Compiled::new(&rules, &game);
    let decision = DecisionRules::new(&rules);
    assert!(
        game.research_layout
            .technologies
            .contains_key(&TechnologyId::FutureTech.into())
    );
    for technology in TechnologyId::ALL {
        sample_research(&rules, &mut game, OWNER, None);
        let player = game.players.get(OWNER).unwrap();
        let content = ContentAccess::new(&rules, player);
        let expected: BTreeSet<_> = rules
            .units
            .iter()
            .filter(|(kind, unit)| {
                unit.resource_cost.is_some()
                    && unit.acquisition == UnitAcquisition::Trainable
                    && content.available(ContentKind::Unit, *kind)
            })
            .filter_map(|(_, unit)| unit.requirements.technology)
            .filter(|tech| !player.technologies.contains(tech))
            .filter(|&tech| reachable(&rules, &game, player, tech, FORECAST_LAYERS))
            .collect();
        let snapshots = &game.systems.npc.city_state_assault_strategics;
        let actual = snapshots
            .0
            .get(&OWNER)
            .map(|snapshot| &snapshot.pending_research);
        assert_eq!(
            actual.into_iter().flatten().copied().collect::<Vec<_>>(),
            expected.iter().copied().collect::<Vec<_>>()
        );
        let snapshots = snapshots.clone();
        sample_research(&rules, &mut game, OWNER, Some((&compiled, &decision.units)));
        assert_eq!(game.systems.npc.city_state_assault_strategics, snapshots);
        let json = serde_json::to_string(&expected).unwrap();
        let loaded: Technologies = serde_json::from_str(&json).unwrap();
        assert_eq!(serde_json::to_string(&loaded).unwrap(), json);
        game.players
            .get_mut(OWNER)
            .unwrap()
            .technologies
            .insert(*technology);
    }
}

#[test]
fn forecast_uses_seeded_future_prerequisites_and_owned_missing_parents() {
    for seed in [101, 122] {
        let mut rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                seed,
                major_players: 2,
                city_states: 1,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let technology = TechnologyId::FutureTech;
        let layout = &game.research_layout.technologies[&technology.into()];
        let parent = layout.prerequisites[0].technology().unwrap();
        // An owned prerequisite satisfies the forecast even if there is no definition.
        rules.technologies.remove(&parent.into());
        rules
            .technologies
            .get_mut(&technology.into())
            .unwrap()
            .prerequisites = vec![CivicId::CodeOfLaws.into()];
        rules
            .units
            .get_mut(UnitKind::Swordsman)
            .unwrap()
            .requirements
            .technology = Some(technology);

        let compiled = Compiled::new(&rules, &game);
        let decision = DecisionRules::new(&rules);
        let forecast_contains = |game: &Game| {
            game.systems
                .npc
                .city_state_assault_strategics
                .0
                .get(&OWNER)
                .is_some_and(|owner| owner.pending_research.contains(&technology))
        };
        let player = game.players.get_mut(OWNER).unwrap();
        player
            .technologies
            .extend(TechnologyId::ALL.iter().copied());
        player.technologies.remove(&technology);
        player.technologies.remove(&parent);
        for sources in [None, Some((&compiled, &decision.units))] {
            sample_research(&rules, &mut game, OWNER, sources);
            assert!(!forecast_contains(&game));
        }

        game.players
            .get_mut(OWNER)
            .unwrap()
            .technologies
            .insert(parent);
        for sources in [None, Some((&compiled, &decision.units))] {
            sample_research(&rules, &mut game, OWNER, sources);
            assert!(forecast_contains(&game));
        }
        finish_activation(&mut game, OWNER);
        let snapshot = &game.systems.npc.city_state_assault_strategics.0[&OWNER];
        assert!(snapshot.prior_research.contains(&technology));
        assert!(snapshot.pending_research.is_empty());
    }
}

#[test]
fn forecast_sources_follow_edited_definitions_and_live_replacements() {
    let mut rules = Ruleset::stock();
    let mut game = game(&rules);
    let sword = rules.units[UnitKind::Swordsman].clone();
    let technology = sword.requirements.technology.unwrap();
    let replacement_technology = TechnologyId::AnimalHusbandry;
    rules.units = [
        (UnitKind::Swordsman, sword.clone()),
        (
            UnitKind::Legion,
            crate::rules::UnitDef {
                requirements: crate::rules::Requirements {
                    technology: Some(replacement_technology),
                    ..Default::default()
                },
                ..sword.clone()
            },
        ),
        (
            UnitKind::Archer,
            crate::rules::UnitDef {
                acquisition: UnitAcquisition::PurchaseOnly,
                ..sword.clone()
            },
        ),
    ]
    .into();
    let leader = LeaderKind::Trajan;
    let legion = rules
        .unique_content
        .items
        .get_mut(UnitKind::Legion)
        .unwrap();
    legion.civilization = None;
    legion.leader = Some(leader);
    assert_eq!(legion.replaces, Some(UnitKind::Swordsman));

    let graph = Compiled::new(&rules, &game);
    let decision = DecisionRules::new(&rules);
    assert_eq!(
        decision.units.strategic_research_sources(),
        &[
            (UnitKind::Legion, replacement_technology),
            (UnitKind::Swordsman, technology)
        ],
    );
    for (owner_leader, expected) in [(None, technology), (Some(leader), replacement_technology)] {
        game.players.get_mut(OWNER).unwrap().leader = owner_leader;
        for sources in [None, Some((&graph, &decision.units))] {
            sample_research(&rules, &mut game, OWNER, sources);
            let pending =
                &game.systems.npc.city_state_assault_strategics.0[&OWNER].pending_research;
            assert_eq!(pending.iter().copied().collect::<Vec<_>>(), [expected]);
        }
    }

    // An owned replacement declaration suppresses its base even if the replacement has no definition.
    rules.units.remove(UnitKind::Legion);
    let graph = Compiled::new(&rules, &game);
    let decision = DecisionRules::new(&rules);
    for sources in [None, Some((&graph, &decision.units))] {
        sample_research(&rules, &mut game, OWNER, sources);
        assert!(game.systems.npc.city_state_assault_strategics.is_empty());
    }
}

#[test]
fn forecast_is_sampled_after_research_and_promoted_only_at_deactivation() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = game(&rules);
    game.active_player = OWNER;
    let mut sim = Simulator::new(Arc::clone(&rules), game).unwrap();
    crate::engine::initialize_first_activation(&rules, &mut sim.game);
    let snapshots = &sim.game.systems.npc.city_state_assault_strategics;
    assert!(snapshots.0[&OWNER].prior_research.is_empty());
    assert!(
        snapshots.0[&OWNER]
            .pending_research
            .contains(&TechnologyId::IronWorking)
    );
    assert_eq!(value(&rules, &sim.game, ResourceKind::Iron), 0);

    let saved = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(Arc::clone(&rules), &saved).unwrap();
    assert_eq!(
        resumed.game.systems.npc.city_state_assault_strategics,
        sim.game.systems.npc.city_state_assault_strategics,
    );
    assert_eq!(value(&rules, &resumed.game, ResourceKind::Iron), 0);
    advance(&mut resumed);
    let snapshot = &resumed.game.systems.npc.city_state_assault_strategics.0[&OWNER];
    assert!(snapshot.prior_research.contains(&TechnologyId::IronWorking));
    assert!(snapshot.pending_research.is_empty());
    assert_eq!(value(&rules, &resumed.game, ResourceKind::Iron), 960);

    let mut legacy: serde_json::Value = serde_json::from_str(&saved).unwrap();
    legacy["game"]["systems"]["npc"]
        .as_object_mut()
        .unwrap()
        .remove("city_state_assault_strategics");
    let legacy = Simulator::from_snapshot_json(rules, &legacy.to_string()).unwrap();
    assert!(
        legacy
            .game
            .systems
            .npc
            .city_state_assault_strategics
            .is_empty()
    );
    assert!(
        !legacy
            .snapshot_json()
            .unwrap()
            .contains("city_state_assault_strategics")
    );
}

#[test]
fn production_boost_enters_forecast_at_deactivation() {
    let mut rules = Ruleset::stock();
    for (key, prerequisite) in [
        (TechnologyId::Archery, TechnologyId::Engineering),
        (TechnologyId::Irrigation, TechnologyId::Archery),
        (TechnologyId::HorsebackRiding, TechnologyId::Irrigation),
    ] {
        rules.technologies.insert(
            key.into(),
            ResearchDef {
                cost: 100,
                prerequisites: vec![prerequisite.into()],
                ..Default::default()
            },
        );
    }
    rules
        .units
        .get_mut(UnitKind::Swordsman)
        .unwrap()
        .requirements
        .technology = Some(TechnologyId::HorsebackRiding);
    let mut game = game(&rules);
    game.active_player = OWNER;

    let plot = game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == OWNER)
        .unwrap()
        .1
        .plot;
    let city = game.cities.insert(City {
        owner: OWNER,
        founder: OWNER,
        plot,
        population: 2,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    let district = game.insert_district(District {
        city,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(OWNER);
    tile.city = Some(city);
    tile.district = Some(district);
    let price = crate::research::full_cost(
        &rules,
        &game,
        ResearchKind::Technology,
        &ResearchKey::Technology(TechnologyId::Engineering),
    )
    .unwrap();
    let player = game.players.get_mut(OWNER).unwrap();
    player.cities.push(city);
    player.capital = Some(city);
    player
        .technologies
        .extend([TechnologyId::Masonry, TechnologyId::Wheel]);
    player.research.selected = Some(ResearchKey::Technology(TechnologyId::Engineering));
    player.research.investments.insert(
        ResearchKey::Technology(TechnologyId::Engineering),
        price - 2_000,
    );

    let walls = Production::Building(crate::model::BuildingKind::AncientWalls);
    crate::production::select(&rules, &mut game, city, walls.clone()).unwrap();
    let cost = crate::query::production_cost_in_city(&rules, &game, city, &walls).unwrap();
    crate::production::add(&rules, &mut game, city, cost).unwrap();
    sample_research(&rules, &mut game, OWNER, None);
    finish_activation(&mut game, OWNER);
    assert_eq!(value(&rules, &game, ResourceKind::Iron), 0);

    let rules = Arc::new(rules);
    let mut sim = Simulator::new(Arc::clone(&rules), game).unwrap();
    crate::engine::initialize_first_activation(&rules, &mut sim.game);
    let player = sim.game.players.get(OWNER).unwrap();
    assert!(player.boosted_techs.contains(&TechnologyId::Engineering));
    assert!(player.technologies.contains(&TechnologyId::Engineering));

    let snapshot = &sim.game.systems.npc.city_state_assault_strategics.0[&OWNER];
    assert!(
        !snapshot
            .prior_research
            .contains(&TechnologyId::HorsebackRiding)
    );
    assert!(
        snapshot
            .pending_research
            .contains(&TechnologyId::HorsebackRiding)
    );
    assert_eq!(value(&rules, &sim.game, ResourceKind::Iron), 0);
    advance(&mut sim);
    assert!(value(&rules, &sim.game, ResourceKind::Iron) > 0);
}

#[test]
fn current_unlock_and_cutoff_do_not_rebuild_the_prior_forecast() {
    let mut rules = Ruleset::stock();
    for (key, prerequisites) in [
        (TechnologyId::Astrology, vec![]),
        (TechnologyId::Archery, vec![TechnologyId::Astrology.into()]),
        (TechnologyId::Irrigation, vec![TechnologyId::Archery.into()]),
        (
            TechnologyId::HorsebackRiding,
            vec![TechnologyId::Irrigation.into()],
        ),
    ] {
        rules.technologies.insert(
            key.into(),
            ResearchDef {
                prerequisites,
                ..Default::default()
            },
        );
    }
    let swordsman = rules.units.get_mut(UnitKind::Swordsman).unwrap();
    swordsman.requirements.technology = Some(TechnologyId::HorsebackRiding);
    let mut game = game(&rules);
    sample_research(&rules, &mut game, OWNER, None);
    finish_activation(&mut game, OWNER);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert(TechnologyId::Astrology);
    sample_research(&rules, &mut game, OWNER, None);
    assert_eq!(value(&rules, &game, ResourceKind::Iron), 0);
    finish_activation(&mut game, OWNER);
    assert_eq!(value(&rules, &game, ResourceKind::Iron), 960);

    game.systems.npc.city_state_assault_strategics = StrategicSnapshots::default();
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert(TechnologyId::HorsebackRiding);
    assert_eq!(value(&rules, &game, ResourceKind::Iron), 960);
    add_unit(&mut game, UnitKind::Swordsman, PlotId(0));
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert(TechnologyId::ReplaceableParts);
    assert_eq!(value(&rules, &game, ResourceKind::Iron), 0);
}

#[test]
fn captures_use_current_spendable_stock_and_apply_project_value_after_doubling() {
    let rules = Ruleset::stock();
    let mut game = game(&rules);
    assert_eq!(value(&rules, &game, ResourceKind::Uranium), 0);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .resources
        .insert(ResourceKind::Uranium, -1);
    assert_eq!(value(&rules, &game, ResourceKind::Uranium), 0);
    game.systems
        .npc
        .city_state_assault_strategics
        .set_demand(OWNER, [(ResourceKind::Uranium, 2)].into());
    assert_eq!(value(&rules, &game, ResourceKind::Uranium), 24_000);
    game.systems
        .npc
        .city_state_assault_strategics
        .set_demand(OWNER, BTreeMap::new());

    let player = game.players.get_mut(OWNER).unwrap();
    player.technologies.insert(TechnologyId::Robotics);
    player.era = Era::Ancient;
    player.resources.insert(ResourceKind::Uranium, 62);
    assert_eq!(value(&rules, &game, ResourceKind::Uranium), 0);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .reserved_resources
        .insert(ResourceKind::Uranium, 62);
    assert_eq!(value(&rules, &game, ResourceKind::Uranium), 19_818);

    game.players
        .get_mut(OWNER)
        .unwrap()
        .reserved_resources
        .insert(ResourceKind::Uranium, 32);
    assert_eq!(value(&rules, &game, ResourceKind::Uranium), 13_006);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .reserved_resources
        .insert(ResourceKind::Uranium, 33);
    assert_eq!(value(&rules, &game, ResourceKind::Uranium), 19_509);
    assert_eq!(
        strategic_capture_value_q8(&rules, &game, MAJOR, ResourceKind::Uranium),
        0
    );
}

#[test]
fn shortfall_can_raise_the_unit_requirement_at_fractional_half_stock() {
    let rules = Ruleset::stock();
    let mut game = game(&rules);
    let owner = game.players.get_mut(OWNER).unwrap();
    owner.technologies.insert(TechnologyId::Combustion);
    owner.resources.insert(ResourceKind::Oil, 5);
    assert_eq!(value(&rules, &game, ResourceKind::Oil), 871);

    let snapshots = &mut game.systems.npc.city_state_assault_strategics;
    snapshots.set_demand(OWNER, [(ResourceKind::Oil, 24)].into());
    snapshots.set_accumulation(OWNER, [(ResourceKind::Oil, 3 * ONE + ONE / 2)].into());
    assert_eq!(value(&rules, &game, ResourceKind::Oil), 480);

    game.players
        .get_mut(OWNER)
        .unwrap()
        .resources
        .insert(ResourceKind::Oil, 6);
    assert_eq!(value(&rules, &game, ResourceKind::Oil), 871);
}

#[test]
fn rate_samples_purchased_deposits_independently_of_other_income() {
    let rules = Ruleset::stock();
    let mut game = game(&rules);
    let center = PlotId(0);
    let covered = PlotId(1);
    let pillaged_district = PlotId(2);
    let covered_by_wonder = PlotId(3);
    let improved = PlotId(4);
    let no_owning_city = PlotId(5);
    let city = game.cities.insert(City {
        owner: OWNER,
        plot: center,
        territory: [
            center,
            covered,
            pillaged_district,
            covered_by_wonder,
            improved,
        ]
        .into(),
        ..Default::default()
    });
    game.players.get_mut(OWNER).unwrap().cities.push(city);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert(TechnologyId::Refining);
    for plot in [
        center,
        covered,
        pillaged_district,
        covered_by_wonder,
        improved,
        no_owning_city,
    ] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.owner = Some(OWNER);
        tile.resource = Some(ResourceKind::Oil);
    }
    for (plot, kind, pillaged) in [
        (center, DistrictKind::CityCenter, false),
        (covered, DistrictKind::Campus, false),
        (pillaged_district, DistrictKind::Campus, true),
    ] {
        let district = game.insert_district(District {
            city,
            plot,
            kind: kind.into(),
            pillaged,
            construction: if plot == covered {
                ConstructionStatus::Placed
            } else {
                ConstructionStatus::Complete
            },
            ..Default::default()
        });
        game.board.get_mut(plot).unwrap().district = Some(district);
    }
    game.board.get_mut(center).unwrap().city = Some(city);
    game.board.get_mut(covered_by_wonder).unwrap().wonder =
        Some(crate::model::WonderKind::Pyramids);
    for plot in [improved, no_owning_city] {
        game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: ImprovementKind::OilWell,
            pillaged: false,
        });
    }
    game.systems
        .culture
        .people_effects
        .resource_income
        .entry(OWNER)
        .or_default()
        .insert(ResourceKind::Oil, 6);
    game.systems.air.fallout.insert(improved, game.turn + 1);

    unit_economy::collect_resources(&rules, &mut game, OWNER);
    let snapshot = &game.systems.npc.city_state_assault_strategics.0[&OWNER];
    assert_eq!(
        snapshot.accumulation_q8.get(&ResourceKind::Oil),
        Some(&(9 * ONE))
    );
    assert_eq!(
        game.players
            .get(OWNER)
            .unwrap()
            .available_resource(ResourceKind::Oil),
        18
    );

    game.board
        .get_mut(improved)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(
        game.systems.npc.city_state_assault_strategics.0[&OWNER].accumulation_q8
            [&ResourceKind::Oil],
        9 * ONE
    );
}

#[test]
fn upkeep_snapshots_include_held_units_but_do_not_charge_city_states() {
    let mut rules = Ruleset::stock();
    rules
        .units
        .get_mut(UnitKind::Tank)
        .unwrap()
        .resource_cost
        .as_mut()
        .unwrap()
        .upkeep = 20;
    let mut game = game(&rules);
    let plot = PlotId(0);
    let tank = add_unit(&mut game, UnitKind::Tank, plot);
    let exempt = add_unit(&mut game, UnitKind::Tank, plot);
    let held = add_unit(&mut game, UnitKind::Tank, plot);
    crate::tactics::set_formation(&rules, &mut game, tank, 3);
    game.systems
        .civilization
        .units
        .entry(exempt)
        .or_default()
        .resource_exempt = true;
    crate::lifecycle::remove_unit_with_delayed_owner_slot(&rules, &mut game, held);
    assert!(
        game.units
            .owner_roster(OWNER)
            .find(|(id, _)| *id == held)
            .unwrap()
            .1
            .held()
            .is_some_and(|facts| !facts.resource_exempt)
    );
    game.players
        .get_mut(OWNER)
        .unwrap()
        .resources
        .insert(ResourceKind::Oil, 10);

    unit_economy::pay_upkeep(&rules, &mut game, OWNER);
    assert_eq!(
        game.systems.npc.city_state_assault_strategics.0[&OWNER].demand[&ResourceKind::Oil],
        40
    );
    assert_eq!(
        game.players
            .get(OWNER)
            .unwrap()
            .available_resource(ResourceKind::Oil),
        10
    );
    assert_eq!(unit_economy::shortage_strength(&rules, &game, tank), 0);
    assert!(!game.systems.unit_economy.upkeep.contains_key(&OWNER));

    crate::lifecycle::remove_unit(&rules, &mut game, tank);
    add_unit(&mut game, UnitKind::Tank, plot);
    add_unit(&mut game, UnitKind::Tank, plot);
    game.players
        .get_mut(OWNER)
        .unwrap()
        .resources
        .insert(ResourceKind::Oil, -1);
    assert_eq!(
        game.systems.npc.city_state_assault_strategics.0[&OWNER].demand[&ResourceKind::Oil],
        40
    );
    // With no currently trainable Oil unit, only signed negative stock can open the
    // deficit override. The amount here comes from the sampled 40-unit demand.
    assert_eq!(value(&rules, &game, ResourceKind::Oil), 240);
}
