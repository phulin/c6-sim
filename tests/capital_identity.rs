use crate::owner_activation::next_activation;
use c6_sim::model::DistrictKind;
use c6_sim::{
    capital,
    civilization::CivilizationSelection,
    culture::{Slot, Work, WorkKind, slots},
    diplomacy,
    engine::{AttackTarget, Command, Simulator},
    geography::ContinentId,
    ids::*,
    model::{District, Era, Production, Terrain, Unit, VictoryConditions, VictoryKind},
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
    let roster = [("phoenicia", "dido"), ("rome", "trajan")].map(|(civilization, leader)| {
        CivilizationSelection {
            civilization: civilization.into(),
            leader: leader.into(),
        }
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

fn unit(sim: &mut Simulator, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind: kind.into(),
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
    let settler = unit(sim, actor, "settler", plot);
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
        production: Production::Project("move_capital".into()),
    }
}

fn fund_move(sim: &mut Simulator, city: CityId) {
    let item = Production::Project("move_capital".into());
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
    let attacker = unit(sim, actor, "warrior", from);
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
        .filter(|slot| slot.building == "palace")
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
fn stock_city_state_palace_is_granted_on_founding_and_restored_on_liberation() {
    let mut sim = fixture_with_city_states(1);
    let city_state = PlayerId(2);
    let capital = found(&mut sim, city_state, PlotId(100));
    let dido = found(&mut sim, DIDO, PlotId(300));
    let rome = found(&mut sim, ROME, PlotId(210));
    assert_eq!(capital_seat(&sim, city_state), Some(capital));
    assert!(capital::has_operational_palace(&sim.game, capital));
    assert_eq!(palace_slots(&sim, capital), 1);

    // Keep Happiness equal while measuring the capital building's flat yields.
    sim.game.cities.get_mut(capital).unwrap().amenities_bonus = 1;
    let mut pillaged = sim.game.clone();
    let state = pillaged.players.get_mut(city_state).unwrap();
    state.palace_pillaged = true;
    assert_eq!(
        query::city_yields(&sim.rules, &sim.game, capital)
            - query::city_yields(&sim.rules, &pillaged, capital),
        c6_sim::yields::Yields {
            production: 100, // The City-State leader's -50% applies to the Palace's +2.
            gold: 500,
            science: 200,
            culture: 100,
            ..Default::default()
        }
    );
    assert_eq!(
        query::housing(&sim.rules, &sim.game, capital)
            - query::housing(&sim.rules, &pillaged, capital),
        1
    );
    assert_eq!(
        query::amenities(&sim.rules, &sim.game, capital)
            - query::amenities(&sim.rules, &pillaged, capital),
        2
    );
    assert_eq!(
        c6_sim::tactics::city_defense_strength(&sim.rules, &sim.game, capital)
            - c6_sim::tactics::city_defense_strength(&sim.rules, &pillaged, capital),
        3
    );

    capture(&mut sim, DIDO, capital);
    assert_eq!(capital_seat(&sim, city_state), None);
    assert!(!capital::has_palace(&sim.game, capital));
    assert_eq!(palace_slots(&sim, capital), 0);
    assert!(capital::has_operational_palace(&sim.game, dido));
    keep(&mut sim, DIDO, capital);
    // Stage the defeated City-State used by the liberation flow.
    sim.game.players.get_mut(city_state).unwrap().alive = false;

    capture(&mut sim, ROME, capital);
    assert!(capital::has_operational_palace(&sim.game, rome));
    assert!(!capital::has_palace(&sim.game, capital));
    sim.execute(ROME, disposition(capital, CaptureDisposition::Liberate))
        .unwrap();
    assert!(sim.game.players.get(city_state).unwrap().alive);
    assert_eq!(sim.game.cities.get(capital).unwrap().owner, city_state);
    assert_eq!(capital_seat(&sim, city_state), Some(capital));
    let restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    assert!(capital::has_operational_palace(&restored.game, capital));
    assert_eq!(palace_slots(&restored, capital), 1);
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
fn relocation_completes_in_live_settlement_and_transfers_protection_and_palace() {
    let mut sim = fixture();
    for center in [PlotId(110), PlotId(210)] {
        let coast = sim.game.board.neighbors(center)[0];
        sim.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    }
    let old = found(&mut sim, DIDO, PlotId(100));
    let next = found(&mut sim, DIDO, PlotId(110));
    let rival = found(&mut sim, ROME, PlotId(300));
    let parallel = found(&mut sim, DIDO, PlotId(210));
    cothon(&mut sim, next);
    cothon(&mut sim, parallel);
    sim.game
        .systems
        .geography
        .continents
        .insert(PlotId(100), ContinentId(1));
    sim.game
        .systems
        .geography
        .continents
        .insert(PlotId(110), ContinentId(2));
    for id in [ContinentId(1), ContinentId(2)] {
        sim.game
            .systems
            .geography
            .continent_names
            .insert(id, format!("Continent {}", id.0));
    }
    assert_eq!(palace_slots(&sim, old), 1);
    assert_eq!(palace_slots(&sim, next), 0);
    // Cover population demand in both cases to isolate the Palace's flat yields.
    sim.game.cities.get_mut(old).unwrap().amenities_bonus = 1;
    let capital_yields = query::city_yields(&sim.rules, &sim.game, old);
    let mut without_palace = sim.game.clone();
    without_palace.players.get_mut(DIDO).unwrap().capital = None;
    assert_eq!(
        capital_yields - query::city_yields(&sim.rules, &without_palace, old),
        c6_sim::yields::Yields {
            production: 200,
            gold: 500,
            science: 200,
            culture: 100,
            ..Default::default()
        }
    );
    assert_eq!(
        query::housing(&sim.rules, &sim.game, old)
            - query::housing(&sim.rules, &without_palace, old),
        1
    );
    assert_eq!(
        query::amenities(&sim.rules, &sim.game, old)
            - query::amenities(&sim.rules, &without_palace, old),
        2
    );
    assert!(
        query::can_produce(
            &sim.rules,
            &sim.game,
            old,
            &Production::Building("palace".into())
        )
        .is_err()
    );
    assert!(sim.validate(DIDO, &move_capital(old)).is_err());
    sim.game.systems.culture.works.push(Work {
        name: "Capital manuscript".into(),
        creator: "Author".into(),
        kind: WorkKind::Writing,
        era: Era::Ancient,
        origin: DIDO,
        location: Slot {
            city: old,
            building: "palace".into(),
            index: 0,
        }
        .into(),
    });
    sim.execute(DIDO, move_capital(next)).unwrap();
    assert!(sim.validate(DIDO, &move_capital(parallel)).is_err());
    fund_move(&mut sim, next);
    next_activation(&mut sim, DIDO);
    assert_eq!(capital_seat(&sim, DIDO), Some(next));
    assert_eq!(capital::domination_city(&sim.game, DIDO), Some(next));
    assert_eq!(capital::domination_city(&sim.game, ROME), Some(rival));
    assert_eq!(
        c6_sim::geography::original_capital_continent(&sim.game, DIDO),
        Some(ContinentId(1))
    );
    assert_eq!(palace_slots(&sim, old), 0);
    assert_eq!(palace_slots(&sim, next), 1);
    assert_eq!(
        sim.game.systems.culture.works[0]
            .location
            .slot()
            .unwrap()
            .city,
        next
    );
    assert!(
        !sim.game
            .districts
            .iter()
            .any(|(_, d)| d.buildings.is_installed("palace"))
    );
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    let mut invalid = sim.game.clone();
    invalid.players.get_mut(DIDO).unwrap().capital = Some(rival);
    assert!(Simulator::new(sim.rules.clone(), invalid).is_err());

    capture(&mut sim, ROME, old);
    assert!(!has_domination_claims(&sim, ROME));
    sim.execute(ROME, disposition(old, CaptureDisposition::Raze))
        .unwrap();
    assert!(!sim.game.cities.contains(old));
    assert_eq!(
        c6_sim::geography::original_capital_continent(&sim.game, DIDO),
        Some(ContinentId(1))
    );

    sim.game.players.get_mut(ROME).unwrap().diplomatic_favor = 20;
    sim.game.turn += 1;
    c6_sim::congress::on_round(&sim.rules, &mut sim.game);
    // The razed former seat is no longer a foreign capital claim. Chiefdom
    // grants no tier Favor; system upkeep must leave this balance unchanged.
    assert_eq!(sim.game.players.get(ROME).unwrap().diplomatic_favor, 20);

    let mut ongoing = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    disable_domination(&mut ongoing);
    capture(&mut sim, ROME, next);
    let victory = sim.game.world.winner.unwrap();
    assert_eq!(
        (victory.player, victory.kind),
        (ROME, VictoryKind::Domination)
    );

    capture(&mut ongoing, ROME, next);
    let mut sim = ongoing;
    let view = sim.player_view().unwrap();
    assert_eq!(view.owned_city(next).unwrap().owner, ROME);
    assert!(c6_sim::capital::is_protected(&sim.game, next));
    assert!(!c6_sim::capital::is_current(&sim.game, next));
    assert!(
        !view
            .captured_city_dispositions(next)
            .any(|choice| choice == CaptureDisposition::Raze)
    );
    let captured_state = sim.snapshot_json().unwrap();
    assert!(
        sim.execute(ROME, disposition(next, CaptureDisposition::Raze))
            .is_err()
    );
    assert_eq!(sim.snapshot_json().unwrap(), captured_state);
    keep(&mut sim, ROME, next);
    sim.game.players.get_mut(ROME).unwrap().diplomatic_favor = 20;
    sim.game.turn += 1;
    // Keep the same Grievance balances to isolate the occupied-capital penalty.
    let mut without_foreign_claim = sim.game.clone();
    without_foreign_claim
        .players
        .get_mut(DIDO)
        .unwrap()
        .capital_identity
        .as_mut()
        .unwrap()
        .domination_city = parallel;
    c6_sim::congress::on_round(&sim.rules, &mut sim.game);
    c6_sim::congress::on_round(&sim.rules, &mut without_foreign_claim);
    assert_eq!(
        sim.game.players.get(ROME).unwrap().diplomatic_favor + 5,
        without_foreign_claim
            .players
            .get(ROME)
            .unwrap()
            .diplomatic_favor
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
