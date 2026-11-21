#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command, MovementPoints, Simulator, action_space,
    content::stock_ruleset,
    founding::Blocker,
    hex::{Board, Hex},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, Improvement, Plot, Production, Terrain, Unit},
    production::{ConstructionStatus, QueueEdit},
    setup::{GameConfig, StartEra, new_game},
    visibility::{self, Observation},
};
use std::collections::BTreeSet;

const ACTOR: PlayerId = PlayerId(0);
const OWNER: PlayerId = PlayerId(1);
const SITE: PlotId = PlotId(0);
const NEAR: PlotId = PlotId(3);
fn fixture() -> (Simulator, UnitId) {
    let rules = stock_ruleset();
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
    game.units = Default::default();
    game.cities = Default::default();
    game.systems.geography = Default::default();
    game.board.river_edges.clear();
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.met.clear();
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
    for tile in &mut game.board.plots {
        *tile = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    let unit = game.units.insert(Unit {
        owner: ACTOR,
        kind: "settler".into(),
        plot: SITE,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        movement_start: Some(MovementPoints::from_whole(2)),
        ..Default::default()
    });
    game.players.get_mut(ACTOR).unwrap().units.push(unit);
    visibility::refresh_visibility(&rules, &mut game);
    (
        Simulator {
            rules: rules.into(),
            game,
        },
        unit,
    )
}
fn command(unit: UnitId) -> Command {
    Command::FoundCity {
        settler: unit,
        name: "New city".into(),
    }
}
fn observe(sim: &Simulator) -> Observation {
    visibility::observe_with_rules(&sim.rules, &sim.game, ACTOR).unwrap()
}
fn city(sim: &mut Simulator, plot: PlotId) -> c6_sim::ids::CityId {
    let id = sim.game.cities.insert(City {
        owner: OWNER,
        founder: OWNER,
        name: "Hidden".into(),
        plot,
        hp: 200,
        population: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(OWNER).unwrap().cities.push(id);
    sim.game.board.get_mut(plot).unwrap().city = Some(id);
    id
}
fn reject_atomic(sim: &mut Simulator, unit: UnitId) {
    let before = sim.snapshot_json().unwrap();
    assert!(!action_space::from_observation(&sim.rules, &observe(sim)).contains(&command(unit)));
    assert!(sim.validate(ACTOR, &command(unit)).is_err());
    assert!(sim.execute(ACTOR, command(unit)).is_err());
    assert_eq!(before, sim.snapshot_json().unwrap());
}
#[test]
fn hidden_spacing_changes_only_bounded_permission_without_revealing_city() {
    let (clear, unit) = fixture();
    let (mut blocked, _) = fixture();
    assert_eq!(clear.game.board.distance(SITE, NEAR), Some(3));
    let hidden = city(&mut blocked, NEAR);
    assert!(
        !blocked
            .game
            .players
            .get(ACTOR)
            .unwrap()
            .visible
            .contains(&NEAR)
    );
    let mut a = observe(&clear);
    let mut b = observe(&blocked);
    assert_eq!(b.founding[&unit].blocker, Some(Blocker::CitySpacing));
    assert!(a.founding[&unit].allowed_at(SITE));
    assert!(!b.cities.iter().any(|(id, _)| *id == hidden));
    assert!(!b.known_tiles.contains_key(&NEAR));
    assert_eq!(a.founding.len(), 1);
    a.founding.clear();
    b.founding.clear();
    assert_eq!(
        serde_json::to_value(a).unwrap(),
        serde_json::to_value(b).unwrap()
    );
    reject_atomic(&mut blocked, unit);
}
#[test]
fn fogged_city_and_stale_memory_use_current_permission_not_live_city_views() {
    let (mut sim, unit) = fixture();
    let id = city(&mut sim, NEAR);
    let remembered = sim.game.board.get(NEAR).unwrap().clone();
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .known_plots
        .insert(NEAR, remembered);
    assert!(observe(&sim).cities.iter().all(|(c, _)| *c != id));
    reject_atomic(&mut sim, unit);
    sim.game.cities.remove(id);
    sim.game.players.get_mut(OWNER).unwrap().cities.clear();
    sim.game.board.get_mut(NEAR).unwrap().city = None;
    // Old city memory remains, but the current button permission is available.
    let o = observe(&sim);
    assert_eq!(o.known_tiles[&NEAR].city, Some(id));
    assert!(o.founding[&unit].allowed_at(SITE));
    assert!(action_space::from_observation(&sim.rules, &o).contains(&command(unit)));
    sim.execute(ACTOR, command(unit)).unwrap();
    assert!(sim.game.units.get(unit).is_none());
    assert!(sim.game.board.get(SITE).unwrap().city.is_some());
}
#[test]
fn absent_permission_is_conservative_and_transport_is_pure() {
    let (sim, unit) = fixture();
    let before = sim.snapshot_json().unwrap();
    let o = observe(&sim);
    sim.validate(ACTOR, &command(unit)).unwrap();
    let json = serde_json::to_string(&o).unwrap();
    let decoded: Observation = serde_json::from_str(&json).unwrap();
    assert!(action_space::from_observation(&sim.rules, &decoded).contains(&command(unit)));
    let mut decoded = decoded;
    decoded.founding.get_mut(&unit).unwrap().plot = NEAR;
    assert!(!action_space::from_observation(&sim.rules, &decoded).contains(&command(unit)));
    decoded.founding.clear();
    assert!(!action_space::from_observation(&sim.rules, &decoded).contains(&command(unit)));
    assert_eq!(before, sim.snapshot_json().unwrap());
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    restored.execute(ACTOR, command(unit)).unwrap();
    assert!(restored.game.board.get(SITE).unwrap().city.is_some());
}
#[test]
fn local_restrictions_and_readiness_match_admission() {
    for terrain in [Terrain::Mountain, Terrain::Ocean, Terrain::Coast] {
        let (mut sim, unit) = fixture();
        sim.game.board.get_mut(SITE).unwrap().terrain = terrain;
        assert_eq!(
            observe(&sim).founding[&unit].blocker,
            Some(Blocker::InvalidLocation)
        );
        reject_atomic(&mut sim, unit);
    }
    let (mut sim, unit) = fixture();
    sim.game.board.get_mut(SITE).unwrap().owner = Some(OWNER);
    reject_atomic(&mut sim, unit);
    let (mut sim, unit) = fixture();
    sim.game.systems.air.fallout.insert(SITE, sim.game.turn + 5);
    assert_eq!(
        observe(&sim).founding[&unit].blocker,
        Some(Blocker::Fallout)
    );
    reject_atomic(&mut sim, unit);
    let (mut sim, unit) = fixture();
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ZERO;
    assert_eq!(
        observe(&sim).founding[&unit].blocker,
        Some(Blocker::NoMovement)
    );
    reject_atomic(&mut sim, unit);
}
#[test]
fn invalid_names_and_foreign_units_are_rejected_without_changes() {
    let (mut sim, unit) = fixture();
    for name in [" ".to_string(), "x".repeat(129), "é".repeat(65)] {
        let before = sim.snapshot_json().unwrap();
        assert!(
            sim.execute(
                ACTOR,
                Command::FoundCity {
                    settler: unit,
                    name
                }
            )
            .is_err()
        );
        assert_eq!(before, sim.snapshot_json().unwrap());
    }
    sim.game.units.get_mut(unit).unwrap().owner = OWNER;
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .units
        .retain(|id| *id != unit);
    sim.game.players.get_mut(OWNER).unwrap().units.push(unit);
    assert!(!observe(&sim).founding.contains_key(&unit));
    reject_atomic(&mut sim, unit);
}
#[test]
fn four_hex_boundary_accepts_and_founding_preserves_rng() {
    let (mut sim, unit) = fixture();
    city(&mut sim, PlotId(4));
    assert_eq!(sim.game.board.distance(SITE, PlotId(4)), Some(4));
    let rng = serde_json::to_value(&sim.game.rng).unwrap();
    assert!(action_space::from_observation(&sim.rules, &observe(&sim)).contains(&command(unit)));
    sim.execute(ACTOR, command(unit)).unwrap();
    assert_eq!(rng, serde_json::to_value(&sim.game.rng).unwrap());
    assert!(sim.game.units.get(unit).is_none());
}

#[test]
fn policy_wonder_and_congress_obstructions_are_shared() {
    let (mut sim, unit) = fixture();
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .policies
        .insert("isolationism".into());
    sim.game.world.era = c6_sim::model::Era::Classical;
    sim.game
        .systems
        .environment
        .eras
        .get_mut(&ACTOR)
        .unwrap()
        .age = c6_sim::environment::Age::Dark;
    configuration_fixture::neutral_government(
        std::sync::Arc::make_mut(&mut sim.rules),
        &mut sim.game,
        ACTOR,
        [0, 0, 0, 1],
    );
    assert_eq!(observe(&sim).founding[&unit].blocker, Some(Blocker::Policy));
    reject_atomic(&mut sim, unit);
    let (mut sim, unit) = fixture();
    sim.game.systems.geography.wonders.insert(
        c6_sim::geography::WonderId(0),
        c6_sim::geography::WonderInstance {
            kind: c6_sim::geography::NaturalWonder::DelicateArch,
            tiles: [SITE].into(),
        },
    );
    assert_eq!(
        observe(&sim).founding[&unit].blocker,
        Some(Blocker::NaturalWonder)
    );
    reject_atomic(&mut sim, unit);
    let (mut sim, unit) = fixture();
    sim.game.board.get_mut(SITE).unwrap().feature = Some(c6_sim::model::Feature::Woods);
    sim.game
        .systems
        .congress
        .active
        .push(c6_sim::congress::Enactment {
            resolution: c6_sim::congress::Resolution::DeforestationTreaty,
            side: c6_sim::congress::Side::B,
            target: c6_sim::congress::Target::Feature(c6_sim::congress::ClearableFeature::Woods),
            expires: sim.game.turn + 10,
        });
    assert_eq!(
        observe(&sim).founding[&unit].blocker,
        Some(Blocker::FeatureClearingBanned)
    );
    reject_atomic(&mut sim, unit);
}

#[test]
fn separate_landmass_exception_uses_connectivity_not_shortest_water_crossing() {
    let (mut sim, unit) = fixture();
    city(&mut sim, NEAR);
    // Isolate the site with water: distance three is now permitted.
    for next in sim.game.board.neighbors(SITE) {
        sim.game.board.get_mut(next).unwrap().terrain = Terrain::Coast;
    }
    assert!(observe(&sim).founding[&unit].allowed_at(SITE));
    sim.validate(ACTOR, &command(unit)).unwrap();
    // A land bridge around the shortest route restores the same-landmass rule.
    let next = sim
        .game
        .board
        .neighbors(SITE)
        .into_iter()
        .find(|p| *p != PlotId(1))
        .unwrap();
    sim.game.board.get_mut(next).unwrap().terrain = Terrain::Mountain;
    assert_eq!(
        observe(&sim).founding[&unit].blocker,
        Some(Blocker::CitySpacing)
    );
    reject_atomic(&mut sim, unit);
}

#[test]
fn distance_two_is_blocked_even_on_separate_islands_and_wrap_bridge_counts() {
    let (mut sim, unit) = fixture();
    city(&mut sim, PlotId(2));
    for next in sim.game.board.neighbors(SITE) {
        sim.game.board.get_mut(next).unwrap().terrain = Terrain::Ocean;
    }
    reject_atomic(&mut sim, unit);
    let (mut sim, unit) = fixture();
    city(&mut sim, NEAR);
    sim.game.board.wrap_x = true;
    for next in sim.game.board.neighbors(SITE) {
        sim.game.board.get_mut(next).unwrap().terrain = Terrain::Ocean;
    }
    let west = PlotId(sim.game.board.width - 1);
    sim.game.board.get_mut(west).unwrap().terrain = Terrain::Grassland;
    assert_eq!(
        observe(&sim).founding[&unit].blocker,
        Some(Blocker::CitySpacing)
    );
    reject_atomic(&mut sim, unit);
}

fn add_donor(sim: &mut Simulator, settler: UnitId, center: PlotId) -> (CityId, UnitId) {
    let founder = sim.game.units.get(settler).unwrap().clone();
    sim.game.units.get_mut(settler).unwrap().plot = center;
    sim.execute(ACTOR, command(settler)).unwrap();
    let city = sim.game.board.get(center).unwrap().city.unwrap();
    let next = sim.game.units.insert(founder);
    sim.game.players.get_mut(ACTOR).unwrap().units.push(next);
    (city, next)
}

fn claim_for_donor(sim: &mut Simulator, donor: CityId, plot: PlotId) {
    let owner = sim.game.cities.get(donor).unwrap().owner;
    sim.game.board.get_mut(plot).unwrap().owner = Some(owner);
    sim.game
        .cities
        .get_mut(donor)
        .unwrap()
        .territory
        .insert(plot);
}

#[test]
fn founding_moves_owned_center_and_first_ring_plots_out_of_all_donor_cities() {
    let (mut sim, settler) = fixture();
    let other_center = sim.game.board.id_at(Hex { q: 0, r: 4 }).unwrap();
    let (donor, settler) = add_donor(&mut sim, settler, PlotId(4));
    let (other_donor, settler) = add_donor(&mut sim, settler, other_center);
    let first_ring = PlotId(1);
    let second_ring = PlotId(2);
    for plot in [SITE, first_ring, second_ring] {
        claim_for_donor(&mut sim, donor, plot);
    }
    // Imported state can include a tile in two same-owner territories.
    claim_for_donor(&mut sim, other_donor, first_ring);
    for plot in [SITE, first_ring] {
        sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: "farm".into(),
            pillaged: false,
        });
    }
    sim.execute(
        ACTOR,
        Command::AssignCitizen {
            city: donor,
            plot: first_ring,
            worked: true,
        },
    )
    .unwrap();
    assert!(
        sim.game
            .cities
            .get(donor)
            .unwrap()
            .worked_plots
            .contains(&first_ring)
    );
    assert!(
        sim.game.systems.city_economy.cities[&donor]
            .locked_tiles
            .contains(&first_ring)
    );

    let before = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules, &before).unwrap();
    assert!(observe(&sim).founding[&settler].allowed_at(SITE));
    sim.execute(ACTOR, command(settler)).unwrap();
    let founded = sim.game.board.get(SITE).unwrap().city.unwrap();
    let new_city = sim.game.cities.get(founded).unwrap();
    assert!(new_city.territory.contains(&SITE));
    assert!(new_city.worked_plots.contains(&first_ring));
    assert!(!new_city.territory.contains(&second_ring));
    assert!(sim.game.board.get(SITE).unwrap().improvement.is_none());
    assert_eq!(
        sim.game
            .board
            .get(first_ring)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .kind,
        "farm"
    );
    for id in [donor, other_donor] {
        let former = sim.game.cities.get(id).unwrap();
        assert!(!former.territory.contains(&SITE));
        assert!(!former.territory.contains(&first_ring));
        assert!(!former.worked_plots.contains(&first_ring));
    }
    assert!(
        sim.game.systems.city_economy.cities[&donor]
            .locked_tiles
            .is_empty()
    );

    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, donor, OWNER).unwrap();
    for plot in [SITE, first_ring] {
        assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(ACTOR));
    }
    assert_eq!(sim.game.board.get(second_ring).unwrap().owner, Some(OWNER));
    let saved = sim.snapshot_json().unwrap();
    Simulator::from_snapshot_json(sim.rules, &saved).unwrap();
}

#[test]
fn founding_leaves_placed_production_sites_and_city_specific_plots_with_the_donor() {
    let (mut sim, settler) = fixture();
    let at = |q, r| sim.game.board.id_at(Hex { q, r }).unwrap();
    let site = at(5, 5);
    let donor_center = at(9, 4);
    let campus = at(6, 5);
    let pyramids = at(6, 4);
    let museum = at(4, 5);
    let park = [at(5, 3), at(6, 3), at(6, 2), at(5, 4)];
    let neutral = at(4, 6);
    sim.game.units.get_mut(settler).unwrap().plot = site;
    let (donor, settler) = add_donor(&mut sim, settler, donor_center);
    for plot in [campus, pyramids, museum].into_iter().chain(park) {
        claim_for_donor(&mut sim, donor, plot);
    }
    sim.game.board.get_mut(pyramids).unwrap().terrain = Terrain::Desert;
    sim.game.board.get_mut(museum).unwrap().improvement = Some(Improvement {
        kind: "open_air_museum".into(),
        pillaged: true,
    });
    sim.game.systems.culture.parks.push(c6_sim::culture::Park {
        city: donor,
        plots: park,
    });
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .extend(["writing".into(), "masonry".into()]);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let district = Production::District {
        kind: "campus".into(),
        plot: campus,
        layout: Default::default(),
    };
    let wonder = Production::Wonder {
        kind: "pyramids".into(),
        plot: pyramids,
        layout: Default::default(),
    };
    sim.execute(
        ACTOR,
        Command::SetProduction {
            city: donor,
            production: district.clone(),
        },
    )
    .unwrap();
    sim.execute(
        ACTOR,
        Command::EditProductionQueue {
            city: donor,
            edit: QueueEdit::Append {
                item: wonder.clone(),
            },
        },
    )
    .unwrap();

    sim.game.units.get_mut(settler).unwrap().plot = park[3];
    assert_eq!(
        observe(&sim).founding[&settler].blocker,
        Some(Blocker::InvalidLocation)
    );
    reject_atomic(&mut sim, settler);
    sim.game.units.get_mut(settler).unwrap().plot = site;
    sim.execute(ACTOR, command(settler)).unwrap();
    let donor_state = sim.game.cities.get(donor).unwrap();
    let founded = sim.game.board.get(site).unwrap().city.unwrap();
    let territory = &sim.game.cities.get(founded).unwrap().territory;
    for plot in [campus, pyramids, museum].into_iter().chain(park) {
        assert!(donor_state.territory.contains(&plot));
        assert!(!territory.contains(&plot));
    }
    assert!(territory.contains(&neutral));
    assert_eq!(territory.len(), 3);
    assert_eq!(donor_state.production.as_ref(), Some(&district));
    assert_eq!(donor_state.production_bank.queue, [wonder]);
    let campus_id = sim.game.board.get(campus).unwrap().district.unwrap();
    assert_eq!(sim.game.districts.get(campus_id).unwrap().city, donor);
    assert_eq!(
        sim.game.districts.get(campus_id).unwrap().construction,
        ConstructionStatus::Placed
    );
    assert_eq!(sim.game.world.wonder_sites[&pyramids].city, donor);
    assert_eq!(
        sim.game.world.wonder_sites[&pyramids].status,
        ConstructionStatus::Placed
    );
    assert_eq!(sim.game.systems.culture.parks[0].city, donor);
    let saved = sim.snapshot_json().unwrap();
    Simulator::from_snapshot_json(sim.rules, &saved).unwrap();
}

#[test]
fn founding_replaces_foreign_first_ring_plots_in_distance_and_id_order() {
    let (mut sim, settler) = fixture();
    let at = |q, r| sim.game.board.id_at(Hex { q, r }).unwrap();
    let site = at(5, 5);
    let foreign_center = at(9, 5);
    let foreign_first_ring = [at(6, 5), at(6, 4)];
    let foreign_second_ring = at(5, 3);
    let replacements = [at(6, 3), at(7, 3)];
    sim.game.units.get_mut(settler).unwrap().plot = site;
    let foreign_city = city(&mut sim, foreign_center);
    for plot in foreign_first_ring
        .into_iter()
        .chain([foreign_center, foreign_second_ring])
    {
        claim_for_donor(&mut sim, foreign_city, plot);
    }
    let retained = sim.game.cities.get(foreign_city).unwrap().territory.clone();
    let expected: BTreeSet<_> = sim
        .game
        .board
        .neighbors(site)
        .into_iter()
        .filter(|plot| !foreign_first_ring.contains(plot))
        .chain([site])
        .chain(replacements)
        .collect();

    let rng = serde_json::to_value(&sim.game.rng).unwrap();
    sim.execute(ACTOR, command(settler)).unwrap();

    let founded = sim.game.board.get(site).unwrap().city.unwrap();
    assert_eq!(sim.game.cities.get(founded).unwrap().territory, expected);
    assert_eq!(
        sim.game.cities.get(foreign_city).unwrap().territory,
        retained
    );
    for plot in retained {
        assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(OWNER));
    }
    for plot in expected {
        assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(ACTOR));
    }
    assert_eq!(serde_json::to_value(&sim.game.rng).unwrap(), rng);
}

#[test]
fn founding_replaces_clipped_directions_and_applies_start_era_bonus() {
    for wrap_x in [false, true] {
        let (mut sim, settler) = fixture();
        sim.game.board.wrap_x = wrap_x;
        sim.game.world.start_era = StartEra::Classical;
        sim.game.world.era = StartEra::Classical.era();
        let width = sim.game.board.width;
        let outer = if wrap_x {
            vec![PlotId(2), PlotId(width - 2), PlotId(width + 1)]
        } else {
            vec![
                PlotId(2),
                PlotId(width + 1),
                PlotId(2 * width),
                PlotId(2 * width + 1),
                PlotId(3),
            ]
        };
        let expected: BTreeSet<_> = sim
            .game
            .board
            .neighbors(SITE)
            .into_iter()
            .chain([SITE])
            .chain(outer)
            .collect();
        assert_eq!(expected.len(), 8);

        sim.execute(ACTOR, command(settler)).unwrap();

        let founded = sim.game.board.get(SITE).unwrap().city.unwrap();
        assert_eq!(sim.game.cities.get(founded).unwrap().territory, expected);
    }
}

#[test]
fn founding_counts_a_foreign_tile_once_when_directions_wrap_to_it() {
    let (mut sim, settler) = fixture();
    sim.game.board = Board::new(
        2,
        8,
        true,
        Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        },
    );
    let site = PlotId(6);
    let foreign = PlotId(7);
    let replacement = PlotId(2);
    let foreign_center = PlotId(14);
    sim.game.units.get_mut(settler).unwrap().plot = site;
    let foreign_city = city(&mut sim, foreign_center);
    claim_for_donor(&mut sim, foreign_city, foreign_center);
    claim_for_donor(&mut sim, foreign_city, foreign);
    let expected: BTreeSet<_> = sim
        .game
        .board
        .neighbors(site)
        .into_iter()
        .filter(|&plot| plot != foreign)
        .chain([site, replacement])
        .collect();

    sim.execute(ACTOR, command(settler)).unwrap();

    let founded = sim.game.board.get(site).unwrap().city.unwrap();
    assert_eq!(sim.game.cities.get(founded).unwrap().territory, expected);
}

#[test]
fn founding_replaces_only_as_many_gaps_as_neutral_plots_within_three_hexes() {
    for available in [None, Some(PlotId(3))] {
        let (mut sim, settler) = fixture();
        sim.game.board.wrap_x = false;
        let beyond_radius = PlotId(sim.game.board.width * 4);
        let foreign_center = PlotId(4);
        let foreign_city = city(&mut sim, foreign_center);
        claim_for_donor(&mut sim, foreign_city, foreign_center);
        let occupied: Vec<_> = sim
            .game
            .board
            .ids()
            .filter(|&plot| {
                Some(plot) != available
                    && sim
                        .game
                        .board
                        .distance(SITE, plot)
                        .is_some_and(|distance| (2..=3).contains(&distance))
            })
            .collect();
        for plot in occupied {
            claim_for_donor(&mut sim, foreign_city, plot);
        }
        let expected: BTreeSet<_> = sim
            .game
            .board
            .neighbors(SITE)
            .into_iter()
            .chain([SITE])
            .chain(available)
            .collect();

        sim.execute(ACTOR, command(settler)).unwrap();

        let founded = sim.game.board.get(SITE).unwrap().city.unwrap();
        assert_eq!(sim.game.cities.get(founded).unwrap().territory, expected);
        assert_eq!(sim.game.board.get(beyond_radius).unwrap().owner, None);
    }
}
