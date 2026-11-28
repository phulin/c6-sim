use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command, MovementPoints, Simulator,
    content::stock_ruleset,
    environment::{Age, Dedication, Event, HistoricMoment},
    geography::ContinentId,
    hex::{Board, Hex},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{
        City, Era, Feature, Improvement, Plot, Production, Religion, Terrain, Unit,
        VictoryConditions, VictoryKind,
    },
    production::{ConstructionStatus, QueueEdit},
    setup::{GameConfig, StartEra, new_game},
    visibility,
};
use std::collections::BTreeSet;

const ACTOR: PlayerId = PlayerId(0);
const OWNER: PlayerId = PlayerId(1);
const SITE: PlotId = PlotId(0);
const SIGHT_HILL: PlotId = PlotId(1);
const NEAR: PlotId = PlotId(3);
fn fixture() -> (Simulator, UnitId) {
    fixture_with_rules(stock_ruleset(), None)
}

fn hidden_city_fixture() -> (Simulator, UnitId) {
    // A hill screens the flat city site three hexes east of the Settler.
    fixture_with_rules(stock_ruleset(), Some(SIGHT_HILL))
}

fn configured_founding_fixture() -> (Simulator, UnitId) {
    let mut rules = stock_ruleset();
    fixture_with_rules(rules, None)
}

fn fixture_with_rules(rules: c6_sim::rules::Ruleset, hill: Option<PlotId>) -> (Simulator, UnitId) {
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
    game.board.clear_rivers();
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
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for tile in &mut game.board.plots {
        *tile = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    if let Some(hill) = hill {
        game.board.get_mut(hill).unwrap().hills = true;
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
fn founding_offered(sim: &Simulator, settler: UnitId) -> bool {
    sim.player_view()
        .unwrap()
        .founding_options()
        .any(|options| options.settler == settler)
}
fn assert_founding_blocker(sim: &Simulator, settler: UnitId, reason: &str) {
    let error = sim.validate(ACTOR, &command(settler)).unwrap_err();
    assert!(error.to_string().contains(reason), "{error}");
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
    assert!(!founding_offered(sim, unit));
    assert!(!sim.player_view().unwrap().allows(&command(unit)).unwrap());
    assert!(sim.validate(ACTOR, &command(unit)).is_err());
    assert!(sim.execute(ACTOR, command(unit)).is_err());
    assert_eq!(before, sim.snapshot_json().unwrap());
}

fn authored_trader_fixture() -> (Simulator, UnitId) {
    let mut rules = stock_ruleset();
    rules.units.get_mut("trader").unwrap().can_found = true;
    let (mut sim, unit) = fixture_with_rules(rules, None);
    let trader = sim.game.units.get_mut(unit).unwrap();
    trader.kind = "trader".into();
    trader.movement = MovementPoints::from_quarters(1);
    (sim, unit)
}

#[test]
fn explicitly_authored_trader_founder_is_offered_and_can_found() {
    let (sim, unit) = authored_trader_fixture();
    let founding = command(unit);
    sim.validate(ACTOR, &founding).unwrap();

    let mut sim = Simulator::new(sim.rules, sim.game).unwrap();
    let view = sim.player_view().unwrap();
    assert!(founding_offered(&sim, unit));
    assert!(view.allows(&founding).unwrap());
    assert!(view.action_space().unwrap().contains(&founding));
    sim.execute(ACTOR, founding).unwrap();
    assert!(sim.game.units.get(unit).is_none());
    assert!(sim.game.board.get(SITE).unwrap().city.is_some());
}

#[test]
fn active_trader_with_founding_permission_is_unavailable() {
    let (mut sim, trader) = authored_trader_fixture();
    let path: Vec<_> = (1..=9)
        .map(|q| sim.game.board.id_at(Hex { q, r: 5 }).unwrap())
        .collect();
    sim.game.units.get_mut(trader).unwrap().plot = path[4];
    let (origin, trader) = add_donor(&mut sim, trader, path[0]);
    let (destination, trader) = add_donor(&mut sim, trader, path[8]);
    sim.validate(ACTOR, &command(trader)).unwrap();

    sim.game.trade_routes.insert(c6_sim::trade::TradeRoute {
        owner: ACTOR,
        origin,
        destination,
        trader,
        path,
        path_domains: Vec::new(),
        path_index: 4,
        returning: false,
        elapsed_turns: 4,
        started_turn: None,
    });
    let mut sim = Simulator::new(sim.rules, sim.game).unwrap();
    let view = sim.player_view().unwrap();
    assert!(!view.action_space().unwrap().contains(&command(trader)));
    assert_founding_blocker(&sim, trader, "unit is not owned");
    reject_atomic(&mut sim, trader);
}

#[test]
fn stock_nonfounder_is_absent_from_discovery_and_rejected() {
    let (mut sim, unit) = fixture();
    sim.game.units.get_mut(unit).unwrap().kind = "warrior".into();
    let view = sim.player_view().unwrap();
    assert!(!view.action_space().unwrap().contains(&command(unit)));
    assert_founding_blocker(&sim, unit, "unit cannot found a city");
    reject_atomic(&mut sim, unit);
}

#[test]
fn hidden_spacing_changes_only_bounded_permission_without_revealing_city() {
    let (clear, unit) = hidden_city_fixture();
    let (mut blocked, _) = hidden_city_fixture();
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
    visibility::refresh_visibility(&blocked.rules, &mut blocked.game);
    let a = clear.player_view().unwrap();
    let b = blocked.player_view().unwrap();
    assert!(founding_offered(&clear, unit));
    assert!(!founding_offered(&blocked, unit));
    assert_founding_blocker(&blocked, unit, "cities must be four hexes apart");
    assert!(
        b.entity_knowledge()
            .unwrap()
            .cities
            .last_seen(hidden)
            .is_none()
    );
    assert!(b.known_plot(NEAR).is_none());
    assert_eq!(
        a.known_plots().collect::<Vec<_>>(),
        b.known_plots().collect::<Vec<_>>()
    );
    reject_atomic(&mut blocked, unit);
}
#[test]
fn fogged_city_and_stale_memory_use_current_permission_not_live_city_views() {
    let (mut sim, unit) = hidden_city_fixture();
    let id = city(&mut sim, NEAR);
    sim.game.units.get_mut(unit).unwrap().plot = SIGHT_HILL;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(sim.player_view().unwrap().is_visible(NEAR));
    sim.game.units.get_mut(unit).unwrap().plot = SITE;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    assert!(!view.is_visible(NEAR));
    let knowledge = view.entity_knowledge().unwrap();
    assert!(knowledge.cities.last_seen(id).is_some());
    assert!(knowledge.cities.current(id).is_none());
    reject_atomic(&mut sim, unit);
    sim.game.cities.remove(id);
    sim.game.players.get_mut(OWNER).unwrap().cities.clear();
    sim.game.board.get_mut(NEAR).unwrap().city = None;
    // Old city memory remains, but the current button permission is available.
    assert_eq!(
        sim.player_view().unwrap().known_plot(NEAR).unwrap().city,
        Some(id)
    );
    assert!(founding_offered(&sim, unit));
    sim.execute(ACTOR, command(unit)).unwrap();
    assert!(sim.game.units.get(unit).is_none());
    assert!(sim.game.board.get(SITE).unwrap().city.is_some());
}
#[test]
fn founding_queries_are_pure_and_survive_game_snapshot_roundtrip() {
    let (sim, unit) = fixture();
    let before = sim.snapshot_json().unwrap();
    let view = sim.player_view().unwrap();
    assert!(founding_offered(&sim, unit));
    assert!(view.allows(&command(unit)).unwrap());
    sim.validate(ACTOR, &command(unit)).unwrap();
    assert_eq!(before, sim.snapshot_json().unwrap());

    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    assert!(founding_offered(&restored, unit));
    restored.execute(ACTOR, command(unit)).unwrap();
    assert!(restored.game.board.get(SITE).unwrap().city.is_some());
    assert!(!founding_offered(&restored, unit));
}
#[test]
fn local_restrictions_and_readiness_match_admission() {
    for terrain in [Terrain::Mountain, Terrain::Ocean, Terrain::Coast] {
        let (mut sim, unit) = fixture();
        sim.game.board.get_mut(SITE).unwrap().terrain = terrain;
        assert_founding_blocker(&sim, unit, "invalid city location");
        reject_atomic(&mut sim, unit);
    }
    let (mut sim, unit) = fixture();
    sim.game.board.get_mut(SITE).unwrap().owner = Some(OWNER);
    reject_atomic(&mut sim, unit);
    for feature in [
        Feature::Oasis,
        Feature::BurningWoods,
        Feature::BurntRainforest,
    ] {
        let (mut sim, unit) = fixture();
        sim.game.board.get_mut(SITE).unwrap().feature = Some(feature);
        reject_atomic(&mut sim, unit);
    }
    let (mut sim, unit) = fixture();
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ZERO;
    assert_founding_blocker(&sim, unit, "unit cannot found a city without movement");
    reject_atomic(&mut sim, unit);

    let (mut sim, unit) = fixture();
    sim.game.units.get_mut(unit).unwrap().hp = 0;
    assert_founding_blocker(&sim, unit, "unit cannot found a city");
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
    assert!(!founding_offered(&sim, unit));
    reject_atomic(&mut sim, unit);
}
#[test]
fn four_hex_boundary_accepts_and_founding_preserves_rng() {
    let (mut sim, unit) = fixture();
    let site = sim.game.board.id_at(Hex { q: 5, r: 5 }).unwrap();
    let other = sim.game.board.id_at(Hex { q: 9, r: 5 }).unwrap();
    sim.game.units.get_mut(unit).unwrap().plot = site;
    city(&mut sim, other);
    assert_eq!(sim.game.board.distance(site, other), Some(4));
    let rng = serde_json::to_value(&sim.game.rng).unwrap();
    assert!(founding_offered(&sim, unit));
    sim.execute(ACTOR, command(unit)).unwrap();
    assert_eq!(rng, serde_json::to_value(&sim.game.rng).unwrap());
    assert!(sim.game.units.get(unit).is_none());
}

#[test]
fn policy_and_natural_wonder_obstructions_are_shared() {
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
    assert_founding_blocker(&sim, unit, "current policy forbids founding");
    reject_atomic(&mut sim, unit);
    let (mut sim, unit) = fixture();
    sim.game.systems.geography.wonders.insert(
        c6_sim::geography::WonderId(0),
        c6_sim::geography::WonderInstance {
            kind: c6_sim::geography::NaturalWonder::DelicateArch,
            tiles: [SITE].into(),
        },
    );
    assert_founding_blocker(&sim, unit, "natural wonder cannot host a city");
    reject_atomic(&mut sim, unit);
}

#[test]
fn stock_founding_accepts_fallout_and_clears_woods_under_deforestation_treaty() {
    let (mut sim, unit) = fixture();
    sim.game.board.get_mut(SITE).unwrap().feature = Some(Feature::Woods);
    sim.game.systems.air.fallout.insert(SITE, sim.game.turn + 5);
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
    assert!(founding_offered(&sim, unit));
    sim.execute(ACTOR, command(unit)).unwrap();
    assert_eq!(sim.game.board.get(SITE).unwrap().feature, None);
    assert!(c6_sim::air::fallout_at(&sim.game, SITE));
}

#[test]
fn separate_landmass_exception_uses_connectivity_not_shortest_water_crossing() {
    let (mut sim, unit) = fixture();
    city(&mut sim, NEAR);
    // Isolate the site with water: distance three is now permitted.
    for next in sim.game.board.neighbors(SITE) {
        sim.game.board.get_mut(next).unwrap().terrain = Terrain::Coast;
    }
    assert!(founding_offered(&sim, unit));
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
    assert_founding_blocker(&sim, unit, "cities must be four hexes apart");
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
    assert_founding_blocker(&sim, unit, "cities must be four hexes apart");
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

fn place_unit(sim: &mut Simulator, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let unit = sim.game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(unit);
    unit
}

fn set_continents(sim: &mut Simulator, sites: &[(PlotId, ContinentId)]) {
    let geography = &mut sim.game.systems.geography;
    for &(plot, continent) in sites {
        geography.continents.insert(plot, continent);
        geography
            .continent_names
            .entry(continent)
            .or_insert_with(|| format!("Continent {}", continent.0));
    }
}

fn select_hic_sunt_dracones(sim: &mut Simulator, age: Age) {
    sim.game.world.era = Era::Renaissance;
    let state = sim.game.systems.environment.eras.get_mut(&ACTOR).unwrap();
    state.age = age;
    state.dedications.insert(Dedication::HicSuntDracones);
}

fn new_continent_moments(sim: &Simulator) -> Vec<(CityId, i32)> {
    sim.game
        .systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            Event::HistoricMoment {
                player: ACTOR,
                moment: HistoricMoment::CityOnNewContinent { city },
                points,
            } => Some((*city, *points)),
            _ => None,
        })
        .collect()
}

fn assert_placement_population(sim: &Simulator, city: CityId, expected: u32) {
    let founded = sim.game.cities.get(city).unwrap();
    assert_eq!(founded.population, expected);
    let workforce = founded.workforce.as_ref().unwrap();
    assert_eq!(
        founded.worked_plots.len() as u32
            + workforce.ordinary_specialists.values().sum::<u32>()
            + workforce.unassigned,
        expected,
    );
    assert_eq!(sim.game.systems.religion.population[&city], expected);
    assert_eq!(
        sim.game.systems.religion.secular_pressure[&city],
        expected as i32 * 50
    );
}

#[test]
fn stock_founding_hic_sunt_dracones_uses_city_home_with_religious_colonization() {
    let (home, overseas) = (ContinentId(0), ContinentId(1));
    for (age, discovery_home) in [(Age::Golden, overseas), (Age::Heroic, home)] {
        let (mut sim, settler) = fixture();
        let geometry = sim.game.board.geometry();
        let former = geometry.id_at(Hex { q: 5, r: 5 }).unwrap();
        let capital = geometry.id_at(Hex { q: 10, r: 5 }).unwrap();
        let site = geometry.id_at(Hex { q: 10, r: 10 }).unwrap();
        set_continents(
            &mut sim,
            &[(former, home), (capital, overseas), (site, overseas)],
        );
        let (former, settler) = add_donor(&mut sim, settler, former);
        let (capital, settler) = add_donor(&mut sim, settler, capital);
        c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, former, OWNER).unwrap();
        assert_eq!(sim.game.players.get(ACTOR).unwrap().capital, Some(capital));
        assert_eq!(
            sim.game.systems.geography.city_home_continents[&ACTOR],
            Some(home)
        );
        sim.game
            .systems
            .geography
            .knowledge
            .get_mut(&ACTOR)
            .unwrap()
            .home_continent = Some(discovery_home);
        select_hic_sunt_dracones(&mut sim, age);

        let founder = if age == Age::Golden { ACTOR } else { OWNER };
        let faith = sim.game.world.religions.insert(Religion {
            founder,
            name: "Buddhism".into(),
            beliefs: ["religious_colonization".into()].into(),
            holy_city: Some(if founder == ACTOR { capital } else { former }),
        });
        sim.game.players.get_mut(founder).unwrap().religion = Some(faith);
        c6_sim::religion::force_majority(&mut sim.game, capital, faith);
        sim.game.units.get_mut(settler).unwrap().plot = site;
        let mut managed = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        let moments = new_continent_moments(&sim);
        let standalone = sim.execute(ACTOR, command(settler)).unwrap();
        let managed_report = managed
            .decision_session()
            .execute(ACTOR, command(settler))
            .unwrap();
        assert_eq!(
            serde_json::to_value(standalone).unwrap(),
            serde_json::to_value(managed_report).unwrap()
        );
        assert_eq!(
            sim.snapshot_json().unwrap(),
            managed.snapshot_json().unwrap()
        );

        let founded = sim.game.board.get(site).unwrap().city.unwrap();
        assert_placement_population(&sim, founded, 4);
        let city = sim.game.cities.get(founded).unwrap();
        assert_eq!(c6_sim::religion::majority(city), Some(faith));
        assert_eq!(city.religious_pressure[&faith], 402);
        assert!(city.religious_pressure_subunits.is_empty());
        assert_eq!(new_continent_moments(&sim), moments);
    }
}

#[test]
fn stock_founding_first_current_city_uses_capital_profile_and_prior_home() {
    let (mut sim, settler) = fixture();
    sim.game.world.start_era = StartEra::Classical;
    let former = PlotId(5);
    let (home, overseas) = (ContinentId(0), ContinentId(1));
    set_continents(&mut sim, &[(former, home), (SITE, overseas)]);
    let (former, settler) = add_donor(&mut sim, settler, former);
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, former, OWNER).unwrap();
    let identity = sim
        .game
        .players
        .get(ACTOR)
        .unwrap()
        .capital_identity
        .unwrap();
    assert!(sim.game.players.get(ACTOR).unwrap().cities.is_empty());
    assert_eq!(
        sim.game.systems.geography.city_home_continents[&ACTOR],
        Some(home)
    );

    select_hic_sunt_dracones(&mut sim, Age::Golden);
    sim.execute(ACTOR, command(settler)).unwrap();
    let founded = sim.game.board.get(SITE).unwrap().city.unwrap();
    assert_placement_population(&sim, founded, 7);
    let state = sim.game.cities.get(founded).unwrap();
    assert_eq!((state.housing_bonus, state.amenities_bonus), (2, 1));
    assert_eq!(
        sim.game.players.get(ACTOR).unwrap().capital_identity,
        Some(identity)
    );
    assert_eq!(
        sim.game.systems.geography.city_home_continents[&ACTOR],
        Some(overseas)
    );
    assert!(new_continent_moments(&sim).is_empty());
}

#[test]
fn stock_founding_new_continent_moment_repeats_after_losing_all_local_cities() {
    let (mut sim, settler) = fixture();
    // The transfer recipient starts without an original capital in this fixture.
    sim.game.world.victory_conditions = VictoryConditions::from_enabled(
        VictoryKind::ALL
            .into_iter()
            .filter(|kind| *kind != VictoryKind::Domination),
    );
    let geometry = sim.game.board.geometry();
    let first = geometry.id_at(Hex { q: 5, r: 5 }).unwrap();
    let second = geometry.id_at(Hex { q: 10, r: 5 }).unwrap();
    let third = geometry.id_at(Hex { q: 10, r: 10 }).unwrap();
    let overseas = ContinentId(1);
    set_continents(
        &mut sim,
        &[(first, overseas), (second, overseas), (third, overseas)],
    );
    // The first city has no continent, but still counts toward the owned roster.
    let (_, settler) = add_donor(&mut sim, settler, SITE);
    sim.game.board.get_mut(first).unwrap().terrain = Terrain::Desert;
    let (first, settler) = add_donor(&mut sim, settler, first);
    let (second, settler) = add_donor(&mut sim, settler, second);
    assert_eq!(new_continent_moments(&sim), [(first, 2)]);
    assert!(sim.game.systems.environment.events.iter().any(|event| matches!(event,
        Event::HistoricMoment { player: ACTOR, moment: HistoricMoment::CityFounded { city, desert: true, .. }, points: 1 } if *city == first
    )));
    for former in [first, second] {
        c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, former, OWNER).unwrap();
    }
    select_hic_sunt_dracones(&mut sim, Age::Heroic);
    let (third, settler) = add_donor(&mut sim, settler, third);
    assert_placement_population(&sim, third, 1);
    assert_eq!(new_continent_moments(&sim), [(first, 2), (third, 2)]);

    // Without a continent at the destination, neither bonus applies.
    sim.game
        .systems
        .geography
        .city_home_continents
        .insert(ACTOR, Some(overseas));
    let unknown = geometry.id_at(Hex { q: 5, r: 10 }).unwrap();
    let (unknown, _) = add_donor(&mut sim, settler, unknown);
    assert_placement_population(&sim, unknown, 1);
    assert_eq!(new_continent_moments(&sim), [(first, 2), (third, 2)]);
}

fn close_borders(sim: &mut Simulator) {
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .civics
        .insert("early_empire".into());
    configuration_fixture::repair(sim, ACTOR);
}

fn saved_owner_slots(sim: &Simulator, owner: PlayerId) -> Vec<serde_json::Value> {
    let units = serde_json::to_value(&sim.game.units).unwrap();
    units["owner_rosters"][owner.0.to_string()]["slots"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn stock_founding_displaces_center_units_to_first_revealed_legal_landing() {
    let (mut sim, settler) = fixture();
    let geometry = sim.game.board.geometry();
    let at = |q, r| geometry.id_at(Hex { q, r }).unwrap();
    let center = at(5, 5);
    let first = at(3, 7);
    let second = at(7, 3);
    sim.game.units.get_mut(settler).unwrap().plot = center;
    close_borders(&mut sim);
    let visitor = place_unit(&mut sim, OWNER, "warrior", center);
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .discovered
        .extend([first, second]);
    assert!(second < first);
    assert!(founding_offered(&sim, settler));
    sim.execute(ACTOR, command(settler)).unwrap();
    assert_eq!(sim.game.units.get(visitor).unwrap().plot, first);
    assert!(sim.game.units.get(settler).is_none());
}

#[test]
fn stock_foundation_removes_trapped_center_units_and_leaves_trapped_ring_units() {
    for (kind, has_ring_unit) in [
        ("warrior", true),
        ("settler", true),
        ("warrior", false),
        ("settler", false),
    ] {
        let (mut sim, settler) = fixture();
        let geometry = sim.game.board.geometry();
        let center = geometry.id_at(Hex { q: 5, r: 5 }).unwrap();
        let ring = geometry.id_at(Hex { q: 5, r: 6 }).unwrap();
        sim.game.units.get_mut(settler).unwrap().plot = center;
        close_borders(&mut sim);
        let at_center = place_unit(&mut sim, OWNER, kind, center);
        let at_ring = has_ring_unit.then(|| place_unit(&mut sim, OWNER, "warrior", ring));
        sim.execute(ACTOR, command(settler)).unwrap();
        assert!(sim.game.units.get(at_center).is_none());
        assert_eq!(sim.game.players.get(OWNER).unwrap().alive, has_ring_unit);
        let foreign_slots = saved_owner_slots(&sim, OWNER);
        assert_eq!(foreign_slots[0]["id"], serde_json::json!(at_center));
        if let Some(at_ring) = at_ring {
            assert_eq!(foreign_slots[1], serde_json::json!(at_ring));
            assert_eq!(sim.game.units.get(at_ring).unwrap().plot, ring);
        }
        assert_eq!(sim.game.board.get(ring).unwrap().owner, Some(ACTOR));
    }
}

#[test]
fn stock_founding_retains_the_settler_slot_through_the_opening_builder_grant() {
    let (mut sim, settler) = fixture();
    sim.game.world.start_era = StartEra::Classical;
    sim.game.world.era = StartEra::Classical.era();
    sim.game.units.get_mut(settler).unwrap().opening_settler_for = Some(ACTOR);
    let warrior = place_unit(&mut sim, ACTOR, "warrior", SITE);
    sim.execute(ACTOR, command(settler)).unwrap();
    assert!(sim.game.units.get(settler).is_none());
    let builder = sim
        .game
        .units
        .iter()
        .find_map(|(id, unit)| (unit.owner == ACTOR && unit.kind == "builder").then_some(id))
        .unwrap();
    let slots = saved_owner_slots(&sim, ACTOR);
    assert_eq!(slots[0]["id"], serde_json::json!(settler));
    assert_eq!(slots[1], serde_json::json!(warrior));
    assert_eq!(slots[2], serde_json::json!(builder));
    let saved = sim.snapshot_json().unwrap();
    let replay = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    assert_eq!(saved_owner_slots(&replay, ACTOR), slots);
}

#[test]
fn stock_founding_displaces_an_escort_from_the_first_ring_together() {
    use c6_sim::tactics;

    let (mut sim, settler) = fixture();
    let geometry = sim.game.board.geometry();
    let center = geometry.id_at(Hex { q: 5, r: 5 }).unwrap();
    let ring = geometry.id_at(Hex { q: 5, r: 6 }).unwrap();
    let destination = geometry.id_at(Hex { q: 5, r: 7 }).unwrap();
    sim.game.units.get_mut(settler).unwrap().plot = center;
    close_borders(&mut sim);
    let military = place_unit(&mut sim, OWNER, "warrior", ring);
    let civilian = place_unit(&mut sim, OWNER, "builder", ring);
    tactics::apply(
        &sim.rules,
        &mut sim.game,
        OWNER,
        tactics::Command::LinkEscort { military, civilian },
    );
    assert_eq!(tactics::escort(&sim.game, military), Some(civilian));
    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .discovered
        .insert(destination);
    sim.execute(ACTOR, command(settler)).unwrap();
    assert_eq!(sim.game.units.get(military).unwrap().plot, destination);
    assert_eq!(sim.game.units.get(civilian).unwrap().plot, destination);
    assert_eq!(tactics::escort(&sim.game, military), Some(civilian));
}

#[test]
fn stock_city_center_keeps_fissures_and_resources_but_clears_improvements() {
    let (mut sim, settler) = fixture();
    let tile = sim.game.board.get_mut(SITE).unwrap();
    tile.feature = Some(Feature::Geothermal);
    tile.resource = Some("iron".into());
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    sim.execute(ACTOR, command(settler)).unwrap();
    let tile = sim.game.board.get(SITE).unwrap();
    assert_eq!(tile.feature, Some(Feature::Geothermal));
    assert_eq!(tile.resource.as_deref(), Some("iron"));
    assert!(tile.improvement.is_none());
}

#[test]
fn stock_first_ring_resolves_villages_in_direction_order_and_clears_the_center() {
    use c6_sim::environment::{Event, HistoricMoment};

    let (mut sim, settler) = fixture();
    let center = sim.game.board.id_at(Hex { q: 5, r: 5 }).unwrap();
    let first = sim.game.board.id_at(Hex { q: 5, r: 6 }).unwrap();
    let second = sim.game.board.id_at(Hex { q: 4, r: 5 }).unwrap();
    assert!(second < first);
    for plot in [center, first, second] {
        c6_sim::npc::place_village(&mut sim.game, plot).unwrap();
    }
    sim.game.units.get_mut(settler).unwrap().plot = center;
    sim.execute(ACTOR, command(settler)).unwrap();
    let village_moments: Vec<_> = sim
        .game
        .systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            Event::HistoricMoment {
                moment: HistoricMoment::TribalVillage { plot },
                ..
            } => Some(*plot),
            _ => None,
        })
        .collect();
    assert_eq!(village_moments, [first, second]);
    assert!(sim.game.systems.npc.villages.is_empty());
}

#[test]
fn stock_extra_claim_ties_follow_axial_scan_order() {
    let (mut sim, settler) = fixture();
    let geometry = sim.game.board.geometry();
    let at = |q, r| geometry.id_at(Hex { q, r }).unwrap();
    let site = at(5, 5);
    let first = at(3, 7);
    let second = at(7, 3);
    assert!(second < first);
    let foreign = city(&mut sim, at(10, 5));
    sim.game.world.start_era = StartEra::Classical;
    sim.game.world.era = StartEra::Classical.era();
    sim.game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(0);
    sim.game.units.get_mut(settler).unwrap().plot = site;
    let excluded: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&plot| plot != first && plot != second && geometry.distance(site, plot) == Some(2))
        .collect();
    for plot in excluded {
        claim_for_donor(&mut sim, foreign, plot);
    }
    let ring = sim.game.board.neighbors(site);
    sim.execute(ACTOR, command(settler)).unwrap();
    let city = sim.game.board.get(site).unwrap().city.unwrap();
    let expected = ring.into_iter().chain([site, first]).collect();
    assert_eq!(sim.game.cities.get(city).unwrap().territory, expected);
    assert_eq!(sim.game.board.get(second).unwrap().owner, None);
    assert_eq!(sim.game.rng.gameplay.state, 12345);
}

#[test]
fn stock_extra_claims_rebuild_the_frontier_and_draw_for_singletons() {
    let (mut sim, settler) = fixture();
    let geometry = sim.game.board.geometry();
    let at = |q, r| geometry.id_at(Hex { q, r }).unwrap();
    let site = at(5, 5);
    let foreign = city(&mut sim, at(5, 10));
    let chain: BTreeSet<_> = (6..=11).map(|q| at(q, 5)).collect();
    let blocked: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&plot| {
            plot != site && !chain.contains(&plot) && geometry.distance(site, plot).unwrap() <= 5
        })
        .collect();
    for plot in blocked {
        claim_for_donor(&mut sim, foreign, plot);
    }
    sim.game.units.get_mut(settler).unwrap().plot = site;
    sim.game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(0);
    let mut expected_rng = sim.game.rng.clone();
    for _ in 0..4 {
        expected_rng.gameplay.below(1).unwrap();
    }
    sim.execute(ACTOR, command(settler)).unwrap();
    let city = sim.game.board.get(site).unwrap().city.unwrap();
    let expected = (5..=10).map(|q| at(q, 5)).collect();
    assert_eq!(sim.game.cities.get(city).unwrap().territory, expected);
    assert_eq!(sim.game.board.get(at(11, 5)).unwrap().owner, None);
    assert_eq!(sim.game.rng, expected_rng);
    assert!(
        sim.game
            .systems
            .city_economy
            .cities
            .get(&city)
            .is_none_or(|state| state.culture_tiles == 0)
    );
}

#[test]
fn stock_russian_claim_quota_stacks_with_start_era_bonus() {
    let (mut sim, settler) = fixture();
    let site = sim.game.board.id_at(Hex { q: 5, r: 5 }).unwrap();
    sim.game.units.get_mut(settler).unwrap().plot = site;
    sim.game.players.get_mut(ACTOR).unwrap().civilization = "russia".into();
    sim.game.world.start_era = StartEra::Information;
    sim.game.world.era = StartEra::Information.era();
    let mut expected_rng = sim.game.rng.clone();
    for _ in 0..12 {
        expected_rng.gameplay.below(1).unwrap();
    }
    sim.execute(ACTOR, command(settler)).unwrap();
    let city = sim.game.board.get(site).unwrap().city.unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), 19);
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn stock_first_ring_visits_wrapped_aliases_in_each_direction() {
    let (mut sim, settler) = fixture();
    sim.game.board = Board::new(2, 8, true, Plot::default());
    let site = PlotId(6);
    sim.game.units.get_mut(settler).unwrap().plot = site;
    let expected: BTreeSet<_> = sim
        .game
        .board
        .neighbors(site)
        .into_iter()
        .chain([site])
        .collect();
    let rng = sim.game.rng.clone();
    sim.execute(ACTOR, command(settler)).unwrap();
    let city = sim.game.board.get(site).unwrap().city.unwrap();
    assert_eq!(expected.len(), 6);
    assert_eq!(sim.game.cities.get(city).unwrap().territory, expected);
    assert_eq!(sim.game.rng, rng);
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
    assert!(founding_offered(&sim, settler));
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
fn stock_founding_keeps_districts_and_queued_wonders_with_the_donor() {
    let (mut sim, settler) = fixture();
    let at = |q, r| sim.game.board.id_at(Hex { q, r }).unwrap();
    let site = at(5, 5);
    let donor_center = at(9, 4);
    let campus = at(6, 5);
    let pyramids = at(6, 4);
    let museum = at(4, 5);
    let natural = at(5, 6);
    let park = [at(5, 3), at(6, 3), at(6, 2), at(5, 4)];
    let neutral = at(4, 6);
    for plot in park {
        sim.game.board.get_mut(plot).unwrap().feature = Some(Feature::Woods);
    }
    sim.game.units.get_mut(settler).unwrap().plot = site;
    let (donor, settler) = add_donor(&mut sim, settler, donor_center);
    use c6_sim::geography::{NaturalWonder, natural_wonder_at, place_wonder};
    let wonder_id = place_wonder(
        &mut sim.game,
        NaturalWonder::FountainOfYouth,
        [natural].into(),
    )
    .unwrap();
    for plot in [campus, pyramids, museum, natural].into_iter().chain(park) {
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
        kind: DistrictKind::Campus,
        plot: campus,
        layout: Default::default(),
    };
    let wonder = Production::Wonder {
        kind: WonderKind::Pyramids,
        plot: pyramids,
        layout: Default::default(),
    };
    sim.execute(
        ACTOR,
        Command::SetProduction {
            city: donor,
            production: wonder.clone(),
        },
    )
    .unwrap();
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
    assert!(founding_offered(&sim, settler));
    sim.game.units.get_mut(settler).unwrap().plot = site;
    sim.execute(ACTOR, command(settler)).unwrap();
    let donor_state = sim.game.cities.get(donor).unwrap();
    let founded = sim.game.board.get(site).unwrap().city.unwrap();
    let territory = &sim.game.cities.get(founded).unwrap().territory;
    for plot in [campus, pyramids]
        .into_iter()
        .chain(park[..3].iter().copied())
    {
        assert!(donor_state.territory.contains(&plot));
        assert!(!territory.contains(&plot));
    }
    for plot in [museum, neutral, natural, park[3]] {
        assert!(territory.contains(&plot));
        assert!(!donor_state.territory.contains(&plot));
    }
    assert_eq!(territory.len(), 7);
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
    assert_eq!(
        natural_wonder_at(&sim.game, natural),
        Some((wonder_id, NaturalWonder::FountainOfYouth))
    );
    let tourism =
        |city| c6_sim::culture::tourism_sources_in_city(&sim.rules, &sim.game, ACTOR, city).secular;
    assert!(tourism(founded) > 0);
    assert_eq!(tourism(donor), 0);
    let saved = sim.snapshot_json().unwrap();
    Simulator::from_snapshot_json(sim.rules, &saved).unwrap();
}

#[test]
fn founding_replaces_foreign_first_ring_plots_without_taking_owned_plots() {
    let (mut sim, settler) = configured_founding_fixture();
    let at = |q, r| sim.game.board.id_at(Hex { q, r }).unwrap();
    let site = at(5, 5);
    let foreign_center = at(9, 5);
    let foreign_first_ring = [at(6, 5), at(6, 4)];
    let foreign_second_ring = at(5, 3);
    let replacements = [PlotId(150), PlotId(260)];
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

    let mut replay = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    replay.execute(ACTOR, command(settler)).unwrap();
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
    assert_eq!(
        serde_json::to_value(&sim.game.rng).unwrap(),
        serde_json::to_value(&replay.game.rng).unwrap()
    );
}

#[test]
fn founding_replaces_clipped_directions_and_applies_start_era_bonus() {
    for wrap_x in [false, true] {
        let (mut sim, settler) = configured_founding_fixture();
        sim.game.board.wrap_x = wrap_x;
        sim.game.world.start_era = StartEra::Classical;
        sim.game.world.era = StartEra::Classical.era();
        let width = sim.game.board.width;
        let outer = if wrap_x {
            vec![PlotId(width + 1), PlotId(2 * width), PlotId(2 * width + 1)]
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
fn founding_counts_foreign_tiles_once_when_directions_wrap_to_them() {
    let (mut sim, settler) = configured_founding_fixture();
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
    let replacements = [PlotId(3), PlotId(11)];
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
        .chain([site])
        .chain(replacements)
        .collect();

    sim.execute(ACTOR, command(settler)).unwrap();

    let founded = sim.game.board.get(site).unwrap().city.unwrap();
    assert_eq!(sim.game.cities.get(founded).unwrap().territory, expected);
}

#[test]
fn founding_skips_neutral_plots_outside_the_eligible_claims() {
    for available in [None, Some(PlotId(3))] {
        let (mut sim, settler) = configured_founding_fixture();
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
            .collect();

        sim.execute(ACTOR, command(settler)).unwrap();

        let founded = sim.game.board.get(SITE).unwrap().city.unwrap();
        assert_eq!(sim.game.cities.get(founded).unwrap().territory, expected);
        assert_eq!(sim.game.board.get(beyond_radius).unwrap().owner, None);
    }
}
