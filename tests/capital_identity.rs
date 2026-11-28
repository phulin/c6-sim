use c6_sim::model::UnitKind;
use crate::owner_activation::next_activation;
use c6_sim::model::ProjectKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::{CivilizationKind, LeaderKind};
use c6_sim::{
    capital,
    civilization::CivilizationSelection,
    culture::slots,
    diplomacy,
    engine::{AttackTarget, Command, Simulator},
    ids::*,
    model::{District, Production, Terrain, Unit, VictoryConditions, VictoryKind},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game_with_roster},
    systems::{CaptureDisposition, SystemCommand, victories},
    visibility::refresh_visibility,
};
use std::sync::Arc;

const DIDO: PlayerId = PlayerId(0);
const ROME: PlayerId = PlayerId(1);

fn fixture() -> Simulator {
    fixture_with_city_states(0)
}

fn fixture_with_city_states(city_states: u32) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let roster = [
        (CivilizationKind::Phoenicia, LeaderKind::Dido),
        (CivilizationKind::Rome, LeaderKind::Trajan),
    ]
    .map(|(civilization, leader)| CivilizationSelection {
        civilization: civilization,
        leader: leader,
    });
    let mut game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
        &roster,
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment.hazards.clear();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for tile in &mut game.board.plots {
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        tile.feature = None;
        tile.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        tile.resource = None;
    }
    Simulator { rules, game }
}

fn unit(sim: &mut Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Unit::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn found(sim: &mut Simulator, actor: PlayerId, plot: PlotId) -> CityId {
    let settler = unit(sim, actor, UnitKind::Settler, plot);
    sim.game.active_player = actor;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: format!("City {}", plot.0),
        },
    )
    .unwrap();
    sim.game.board.get(plot).unwrap().city.unwrap()
}

fn cothon(sim: &mut Simulator, city: CityId) -> DistrictId {
    let plot = sim.game.cities.get(city).unwrap().plot;
    let plot = sim.game.board.neighbors(plot)[0];
    let district = sim.game.districts.insert(District {
        city,
        kind: DistrictKind::Cothon,
        plot,
        ..Default::default()
    });
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Coast;
    tile.district = Some(district);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    district
}

fn move_capital(city: CityId) -> Command {
    Command::SetProduction {
        city,
        production: Production::Project(ProjectKind::MoveCapital),
    }
}

fn fund_move(sim: &mut Simulator, city: CityId) {
    let item = Production::Project(ProjectKind::MoveCapital);
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .credit(Some(&item), cost)
        .unwrap();
}

fn relocate(sim: &mut Simulator, city: CityId) {
    sim.game.active_player = DIDO;
    sim.execute(DIDO, move_capital(city)).unwrap();
    fund_move(sim, city);
    assert!(c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new(),
    ));
}

fn capture(sim: &mut Simulator, actor: PlayerId, city: CityId) {
    let c = sim.game.cities.get_mut(city).unwrap();
    c.hp = 1;
    let defender = c.owner;
    let plot = c.plot;
    let from = sim.game.board.neighbors(plot)[2];
    let attacker = unit(sim, actor, UnitKind::Warrior, from);
    sim.game.diplomacy.relation_mut(actor, defender).at_war = true;
    sim.game.active_player = actor;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        actor,
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker,
            target: AttackTarget::City(city),
        },
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().owner, actor);
}

fn disposition(city: CityId, disposition: CaptureDisposition) -> Command {
    Command::System(SystemCommand::ResolveCapturedCity { city, disposition })
}

fn keep(sim: &mut Simulator, actor: PlayerId, city: CityId) {
    sim.execute(actor, disposition(city, CaptureDisposition::Keep))
        .unwrap();
}

fn capital_seat(sim: &Simulator, actor: PlayerId) -> Option<CityId> {
    sim.game.players.get(actor).unwrap().capital
}

fn palace_slots(sim: &Simulator, city: CityId) -> usize {
    slots(&sim.game, city)
        .iter()
        .filter(|slot| slot.owner == c6_sim::culture::SlotOwner::Building(BuildingKind::Palace))
        .count()
}

fn has_domination_claims(sim: &Simulator, actor: PlayerId) -> bool {
    let mut game = sim.game.clone();
    game.world.victory_conditions = VictoryConditions::from_enabled([VictoryKind::Domination]);
    victories(&sim.rules, &game)
        .iter()
        .any(|v| v.player == actor && v.kind == VictoryKind::Domination)
}

fn disable_domination(sim: &mut Simulator) {
    sim.game.world.victory_conditions = VictoryConditions::from_enabled(
        VictoryKind::ALL
            .into_iter()
            .filter(|&kind| kind != VictoryKind::Domination),
    );
}

#[test]
fn stock_city_state_palace_relocates_to_its_remaining_city() {
    let mut sim = fixture_with_city_states(1);
    let city_state = PlayerId(2);
    let capital = found(&mut sim, city_state, PlotId(100));
    found(&mut sim, DIDO, PlotId(300));
    let replacement = found(&mut sim, DIDO, PlotId(110));
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, replacement, city_state).unwrap();
    assert!(!capital::has_palace(&sim.game, replacement));
    let state = sim.game.players.get_mut(city_state).unwrap();
    state.palace_pillaged = true;

    capture(&mut sim, DIDO, capital);
    assert_eq!(capital_seat(&sim, city_state), Some(replacement));
    assert!(!capital::has_palace(&sim.game, capital));
    assert!(capital::has_operational_palace(&sim.game, replacement));
    assert_eq!(palace_slots(&sim, replacement), 1);
}

#[test]
fn stock_palace_strengthens_its_capitals_encampment() {
    let mut sim = fixture();
    let city = found(&mut sim, DIDO, PlotId(100));
    let plot = PlotId(102);
    let encampment = sim.game.districts.insert(District {
        city,
        kind: DistrictKind::Encampment,
        plot,
        ..Default::default()
    });
    let state = sim.game.cities.get_mut(city).unwrap();
    state.districts.push(encampment);
    state.territory.insert(plot);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.district = Some(encampment);
    tile.owner = Some(DIDO);
    c6_sim::fortifications::initialize_district(&sim.rules, &mut sim.game, encampment);
    let defense = |sim: &Simulator| {
        c6_sim::fortifications::district_defense(&sim.rules, &sim.game, encampment)
    };
    let with_palace = defense(&sim);
    sim.game.players.get_mut(DIDO).unwrap().palace_pillaged = true;
    assert_eq!(with_palace - defense(&sim), 3);
}

#[test]
fn equally_populous_replacements_follow_reused_city_slots() {
    let mut sim = fixture();
    disable_domination(&mut sim);
    let original = found(&mut sim, DIDO, PlotId(100));
    let displaced = found(&mut sim, DIDO, PlotId(110));
    let older = found(&mut sim, DIDO, PlotId(210));
    found(&mut sim, ROME, PlotId(300));

    capture(&mut sim, ROME, displaced);
    keep(&mut sim, ROME, displaced);
    let newer = found(&mut sim, DIDO, PlotId(120));
    assert!(older < newer);
    assert_eq!(
        sim.game.players.get(DIDO).unwrap().cities,
        [original, newer, older]
    );
    assert_eq!(
        sim.game.cities.get(newer).unwrap().population,
        sim.game.cities.get(older).unwrap().population
    );

    capture(&mut sim, ROME, original);
    assert_eq!(capital_seat(&sim, DIDO), Some(newer));
    assert!(capital::has_palace(&sim.game, newer));
    assert_eq!(capital::domination_city(&sim.game, DIDO), Some(original));
}

#[test]
fn losing_the_capital_with_only_occupied_cities_leaves_the_seat_vacant() {
    let mut sim = fixture();
    disable_domination(&mut sim);
    let original = found(&mut sim, DIDO, PlotId(100));
    found(&mut sim, ROME, PlotId(300));
    let foreign = found(&mut sim, ROME, PlotId(320));

    capture(&mut sim, DIDO, foreign);
    keep(&mut sim, DIDO, foreign);
    assert!(sim.game.cities.get(foreign).unwrap().occupied);

    capture(&mut sim, ROME, original);
    keep(&mut sim, ROME, original);
    let dido = sim.game.players.get(DIDO).unwrap();
    assert!(dido.alive);
    assert_eq!(dido.cities, [foreign]);
    assert_eq!(capital_seat(&sim, DIDO), None);
    assert!(!capital::has_palace(&sim.game, foreign));
    assert_eq!(capital::domination_city(&sim.game, DIDO), Some(original));

    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(capital_seat(&restored, DIDO), None);

    capture(&mut restored, DIDO, original);
    assert_eq!(capital_seat(&restored, DIDO), None);
    assert!(!capital::has_palace(&restored.game, original));

    let founded = found(&mut restored, DIDO, PlotId(210));
    assert_eq!(capital_seat(&restored, DIDO), None);
    assert!(!capital::has_palace(&restored.game, founded));
    assert_eq!(
        capital::domination_city(&restored.game, DIDO),
        Some(original)
    );

    cothon(&mut restored, founded);
    relocate(&mut restored, founded);
    assert_eq!(capital_seat(&restored, DIDO), None);
    assert!(!capital::has_palace(&restored.game, founded));
    assert_eq!(
        capital::domination_city(&restored.game, DIDO),
        Some(original)
    );
}

#[test]
fn move_capital_updates_the_claim_before_the_next_domination_retest() {
    let mut sim = fixture();
    let first = found(&mut sim, DIDO, PlotId(100));
    let destination = found(&mut sim, DIDO, PlotId(110));
    found(&mut sim, ROME, PlotId(300));
    cothon(&mut sim, destination);
    assert_eq!(capital::domination_city(&sim.game, DIDO), Some(first));
    assert!(!has_domination_claims(&sim, DIDO));

    // Author an eligible team without issuing any Domination retest event.
    for actor in [DIDO, ROME] {
        sim.game.players.get_mut(actor).unwrap().team = Some(19);
    }
    assert!(has_domination_claims(&sim, DIDO));
    relocate(&mut sim, destination);
    assert_eq!(capital::domination_city(&sim.game, DIDO), Some(destination));
    assert!(sim.game.world.winner.is_none());

    found(&mut sim, DIDO, PlotId(210));
    let winner = sim.game.world.winner.unwrap();
    assert_eq!(
        (winner.player, winner.kind),
        (DIDO, VictoryKind::Domination)
    );
}

#[test]
fn move_capital_relocates_a_foreign_held_domination_claim() {
    let mut sim = fixture();
    disable_domination(&mut sim);
    let original = found(&mut sim, DIDO, PlotId(100));
    let small = found(&mut sim, DIDO, PlotId(110));
    let large = found(&mut sim, DIDO, PlotId(210));
    let roman_capital = found(&mut sim, ROME, PlotId(300));
    let foreign = found(&mut sim, ROME, PlotId(320));
    let foreign_cothon = cothon(&mut sim, foreign);
    cothon(&mut sim, small);
    cothon(&mut sim, original);
    sim.game.cities.get_mut(large).unwrap().population = 3;

    capture(&mut sim, ROME, original);
    keep(&mut sim, ROME, original);
    assert_eq!(capital_seat(&sim, DIDO), Some(large));
    assert_eq!(palace_slots(&sim, large), 1);
    assert_eq!(palace_slots(&sim, original), 0);
    assert_eq!(capital::domination_city(&sim.game, DIDO), Some(original));
    assert!(capital::is_protected(&sim.game, original));
    assert!(has_domination_claims(&sim, ROME));

    sim.game.active_player = DIDO;
    sim.execute(DIDO, move_capital(small)).unwrap();
    fund_move(&mut sim, small);
    next_activation(&mut sim, DIDO);
    assert_eq!(capital_seat(&sim, DIDO), Some(small));
    assert_eq!(capital::domination_city(&sim.game, DIDO), Some(small));
    assert_eq!(sim.game.cities.get(original).unwrap().owner, ROME);
    let dido = sim.game.players.get(DIDO).unwrap();
    assert_eq!(
        dido.capital_identity.unwrap().first_founded_plot,
        PlotId(100)
    );
    assert!(!capital::is_protected(&sim.game, original));
    assert!(capital::is_protected(&sim.game, small));
    assert!(!has_domination_claims(&sim, ROME));

    capture(&mut sim, DIDO, foreign);
    keep(&mut sim, DIDO, foreign);
    assert_eq!(
        sim.game.districts.get(foreign_cothon).unwrap().kind,
        DistrictKind::Cothon
    );
    assert!(sim.validate(DIDO, &move_capital(foreign)).is_err());
    capture(&mut sim, DIDO, roman_capital);
    keep(&mut sim, DIDO, roman_capital);
    assert!(has_domination_claims(&sim, DIDO));

    sim.game.cities.get_mut(foreign).unwrap().population = 5;
    assert!(sim.game.cities.get(foreign).unwrap().occupied);

    let mut after_peace = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    after_peace.game.turn += 10;
    let terms = diplomacy::Terms {
        peace: true,
        ..Default::default()
    };
    diplomacy::apply_checked(
        &after_peace.rules,
        &mut after_peace.game,
        DIDO,
        diplomacy::Command::Propose {
            target: ROME,
            give: terms.clone(),
            receive: terms,
            duration: 10,
        },
    )
    .unwrap();
    diplomacy::apply_checked(
        &after_peace.rules,
        &mut after_peace.game,
        ROME,
        diplomacy::Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    assert!(!after_peace.game.cities.get(foreign).unwrap().occupied);
    after_peace.game.turn += 10;
    capture(&mut after_peace, ROME, small);
    assert_eq!(capital_seat(&after_peace, DIDO), Some(foreign));

    capture(&mut sim, ROME, small);
    assert!(
        sim.validate(ROME, &disposition(small, CaptureDisposition::Raze))
            .is_err()
    );
    keep(&mut sim, ROME, small);
    assert_eq!(capital_seat(&sim, DIDO), Some(large));
    assert_eq!(palace_slots(&sim, large), 1);
    assert_eq!(palace_slots(&sim, foreign), 0);
    assert_eq!(capital::domination_city(&sim.game, DIDO), Some(small));
    assert_eq!(sim.game.cities.get(foreign).unwrap().founder, ROME);

    capture(&mut sim, DIDO, original);
    assert!(!sim.game.systems.pending_captures.contains_key(&original));
    assert_eq!(capital_seat(&sim, DIDO), Some(large));
    assert_eq!(sim.game.cities.get(original).unwrap().founder, DIDO);
    assert!(!has_domination_claims(&sim, DIDO));
    relocate(&mut sim, original);
    assert_eq!(capital_seat(&sim, DIDO), Some(original));
    assert_eq!(capital::domination_city(&sim.game, DIDO), Some(original));
    assert!(!capital::is_protected(&sim.game, small));
    assert!(capital::is_protected(&sim.game, original));
    assert!(has_domination_claims(&sim, DIDO));
}
