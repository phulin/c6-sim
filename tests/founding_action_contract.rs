use c6_sim::model::CivilizationKind;
use c6_sim::model::UnitKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::ResourceKind;
use c6_sim::research::membership::CivicId;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    Command, MovementPoints, Simulator,
    content::stock_ruleset,
    hex::Hex,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, Feature, Improvement, Plot, Terrain, Unit},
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
        kind: UnitKind::Settler,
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
    rules.units.get_mut(UnitKind::Trader).unwrap().can_found = true;
    let (mut sim, unit) = fixture_with_rules(rules, None);
    let trader = sim.game.units.get_mut(unit).unwrap();
    trader.kind = UnitKind::Trader;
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

fn place_unit(sim: &mut Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let unit = sim.game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(unit);
    unit
}

fn close_borders(sim: &mut Simulator) {
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .civics
        .insert(CivicId::EarlyEmpire);
    configuration_fixture::repair(sim, ACTOR);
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
    let visitor = place_unit(&mut sim, OWNER, UnitKind::Warrior, center);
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
fn stock_city_center_keeps_fissures_and_resources_but_clears_improvements() {
    let (mut sim, settler) = fixture();
    let tile = sim.game.board.get_mut(SITE).unwrap();
    tile.feature = Some(Feature::Geothermal);
    tile.resource = Some(ResourceKind::Iron);
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
        pillaged: false,
    });
    sim.execute(ACTOR, command(settler)).unwrap();
    let tile = sim.game.board.get(SITE).unwrap();
    assert_eq!(tile.feature, Some(Feature::Geothermal));
    assert_eq!(tile.resource, Some(ResourceKind::Iron));
    assert!(tile.improvement.is_none());
}

#[test]
fn stock_russian_claim_quota_stacks_with_start_era_bonus() {
    let (mut sim, settler) = fixture();
    let site = sim.game.board.id_at(Hex { q: 5, r: 5 }).unwrap();
    sim.game.units.get_mut(settler).unwrap().plot = site;
    sim.game.players.get_mut(ACTOR).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Russia));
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
