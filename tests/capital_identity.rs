use crate::owner_activation::next_activation;
use c6_sim::{
    capital,
    civilization::CivilizationSelection,
    culture::{Slot, Work, WorkKind, slots},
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
            city_states: 0,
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
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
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
        kind: "cothon".into(),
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
        }.into(),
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
    assert_eq!(sim.game.systems.culture.works[0].location.slot().unwrap().city, next);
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
    c6_sim::congress::on_round(&sim.rules, &mut sim.game);
    // Keeping the relocated capital claim incurs exactly the existing -5
    // occupied-capital penalty, without the removed flat +1 upkeep grant.
    assert_eq!(sim.game.players.get(ROME).unwrap().diplomatic_favor, 15);
}

#[test]
fn lost_claim_stays_fixed_while_the_palace_moves_and_recapture_restores_eligibility() {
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
    relocate(&mut sim, small);
    assert_eq!(capital_seat(&sim, DIDO), Some(small));
    assert_eq!(capital::domination_city(&sim.game, DIDO), Some(original));
    assert!(has_domination_claims(&sim, ROME));

    capture(&mut sim, DIDO, foreign);
    keep(&mut sim, DIDO, foreign);
    assert_eq!(
        sim.game.districts.get(foreign_cothon).unwrap().kind,
        "cothon"
    );
    assert!(sim.validate(DIDO, &move_capital(foreign)).is_err());
    capture(&mut sim, DIDO, roman_capital);
    keep(&mut sim, DIDO, roman_capital);
    assert!(!has_domination_claims(&sim, DIDO));

    sim.game.cities.get_mut(foreign).unwrap().population = 5;
    capture(&mut sim, ROME, small);
    keep(&mut sim, ROME, small);
    assert_eq!(capital_seat(&sim, DIDO), Some(foreign));
    assert_eq!(palace_slots(&sim, foreign), 1);
    assert_eq!(capital::domination_city(&sim.game, DIDO), Some(original));
    assert_eq!(sim.game.cities.get(foreign).unwrap().founder, ROME);

    capture(&mut sim, DIDO, original);
    assert!(!sim.game.systems.pending_captures.contains_key(&original));
    assert_eq!(capital_seat(&sim, DIDO), Some(foreign));
    assert_eq!(sim.game.cities.get(original).unwrap().founder, DIDO);
    assert!(has_domination_claims(&sim, DIDO));
    relocate(&mut sim, original);
    assert_eq!(capital_seat(&sim, DIDO), Some(original));
    assert_eq!(capital::domination_city(&sim.game, DIDO), Some(original));
}
