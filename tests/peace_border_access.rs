use c6_sim::{
    MovementPoints,
    content::stock_ruleset,
    diplomacy::{self, CasusBelli, Command, OfferOutcome, Terms},
    engine::{Command as EngineCommand, Simulator},
    hex::Board,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, Diplomacy, Game, Plot, StandingOrder, Terrain, Unit, World},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::{SystemCommand, is_at_war},
    tactics,
};
use std::sync::Arc;

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const RIVAL: PlayerId = PlayerId(2);
const CITY_STATE: PlayerId = PlayerId(3);
const EXPELLED: &str = "A unit was expelled after peace was made";

fn fixture() -> (Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 1,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.turn = 0;
    game.board = Board::new(
        8,
        5,
        true,
        Plot {
            terrain: Terrain::Mountain,
            ..Plot::default()
        },
    );
    game.units = Default::default();
    game.cities = Default::default();
    game.districts = Default::default();
    game.world = World {
        turn_limit: game.world.turn_limit,
        ..World::default()
    };
    game.systems = Default::default();
    for (id, player) in game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.capital = None;
        player.capital_identity = None;
        player.discovered.clear();
        player.visible.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
        player.met = [A, B, RIVAL, CITY_STATE]
            .into_iter()
            .filter(|p| *p != id)
            .collect();
        player.civics.insert("early_empire".into());
        player.gold.set_cents(10000);
    }
    for (at, owner) in [
        (8, Some(A)),
        (9, None),
        (15, None),
        (28, Some(B)),
        (29, None),
    ] {
        ground(&mut game, at, owner);
    }
    (rules, game)
}

fn ground(game: &mut Game, at: u32, owner: Option<PlayerId>) {
    let plot = game.board.get_mut(PlotId(at)).unwrap();
    plot.owner = owner;
    plot.terrain = Terrain::Grassland;
}

fn unit(game: &mut Game, owner: PlayerId, at: u32, kind: &str) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        plot: PlotId(at),
        kind: kind.into(),
        hp: 100,
        movement: MovementPoints::from_quarters(5),
        attacks_remaining: 1,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn city(game: &mut Game, owner: PlayerId, at: u32, extra: u32) -> CityId {
    ground(game, at, Some(owner));
    ground(game, extra, Some(owner));
    let plot = PlotId(at);
    let id = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 2,
        hp: 200,
        loyalty: 100,
        territory: [plot, PlotId(extra)].into(),
        ..City::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(id);
    game.board.get_mut(plot).unwrap().city = Some(id);
    id
}

fn declare(rules: &Ruleset, game: &mut Game, actor: PlayerId, target: PlayerId) {
    diplomacy::apply_checked(
        rules,
        game,
        actor,
        Command::DeclareWar {
            target,
            casus_belli: CasusBelli::Surprise,
        },
    )
    .unwrap();
}

fn propose(rules: &Ruleset, game: &mut Game, target: PlayerId, terms: (Terms, Terms)) {
    let (mut give, mut receive) = terms;
    give.peace = true;
    receive.peace = true;
    diplomacy::apply_checked(
        rules,
        game,
        A,
        Command::Propose {
            target,
            give,
            receive,
            duration: 10,
        },
    )
    .unwrap();
}

fn response(accept: bool) -> Command {
    Command::Respond { offer: 0, accept }
}

fn assert_plot(game: &Game, id: UnitId, plot: u32) {
    assert_eq!(game.units.get(id).unwrap().plot, PlotId(plot));
}

#[test]
fn checked_peace_displaces_both_sides_and_preserves_escorts_and_rng() {
    let (rules, mut game) = fixture();
    declare(&rules, &mut game, A, B);
    let military = unit(&mut game, B, 8, "warrior");
    let civilian = unit(&mut game, B, 8, "builder");
    let opposite = unit(&mut game, A, 28, "scout");
    tactics::apply(
        &rules,
        &mut game,
        B,
        tactics::Command::LinkEscort { military, civilian },
    );
    assert_eq!(tactics::escort(&game, military), Some(civilian));
    let prepared = game.units.get_mut(military).unwrap();
    prepared.fortified = true;
    prepared.fortified_turns = 2;
    prepared.standing_order = StandingOrder::MoveTo {
        destination: PlotId(15),
        allow_attack: false,
    };
    game.players
        .get_mut(B)
        .unwrap()
        .discovered
        .insert(PlotId(15));
    game.players
        .get_mut(B)
        .unwrap()
        .known_plots
        .insert(PlotId(15), game.board.get(PlotId(15)).unwrap().clone());
    game.turn = 10;
    propose(&rules, &mut game, B, Default::default());
    assert_plot(&game, military, 8);
    assert_plot(&game, opposite, 28);

    game.active_player = B;
    let recipient = game.players.get_mut(B).unwrap();
    recipient.civics.insert("code_of_laws".into());
    recipient.policies = ["discipline".into(), "urban_planning".into()].into();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let pending = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &pending).unwrap();
    let rng = sim.game.rng.clone();
    let accept = EngineCommand::System(SystemCommand::Diplomacy(response(true)));
    let report = sim.execute(B, accept.clone()).unwrap();
    assert_eq!(report.events, replay.execute(B, accept).unwrap().events);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
    assert_eq!(
        report
            .events
            .iter()
            .filter(|event| *event == EXPELLED)
            .count(),
        3
    );
    assert_eq!(sim.game.rng, rng);
    assert!(!is_at_war(&sim.game, A, B));
    assert_eq!(sim.game.diplomacy.relation(A, B).unwrap().peace_until, 20);
    assert_plot(&sim.game, military, 9);
    assert_plot(&sim.game, civilian, 9);
    assert_plot(&sim.game, opposite, 29);
    let moved = sim.game.units.get(military).unwrap();
    assert_eq!(moved.movement, MovementPoints::from_quarters(5));
    assert_eq!(moved.attacks_remaining, 1);
    assert!(moved.needs_orders());
    assert!(!moved.fortified);
    assert_eq!(moved.fortified_turns, 0);
    assert_eq!(tactics::escort(&sim.game, military), Some(civilian));
    tactics::validate_state(&sim.rules, &sim.game).unwrap();
}

#[test]
fn peace_reads_each_direction_of_open_borders_in_the_committed_deal() {
    let (rules, mut game) = fixture();
    declare(&rules, &mut game, A, B);
    let b_unit = unit(&mut game, B, 8, "warrior");
    let a_unit = unit(&mut game, A, 28, "warrior");
    game.turn = 10;
    for (give, receive, a_plot, b_plot) in [
        (true, false, 29, 8),
        (false, true, 28, 9),
        (true, true, 28, 8),
    ] {
        let mut branch = game.clone();
        propose(
            &rules,
            &mut branch,
            B,
            (
                Terms {
                    open_borders: give,
                    ..Terms::default()
                },
                Terms {
                    open_borders: receive,
                    ..Terms::default()
                },
            ),
        );
        diplomacy::apply_checked(&rules, &mut branch, B, response(true)).unwrap();
        assert!(!is_at_war(&branch, A, B));
        assert_eq!(diplomacy::has_open_borders(&rules, &branch, A, B), give);
        assert_eq!(diplomacy::has_open_borders(&rules, &branch, B, A), receive);
        assert_plot(&branch, a_unit, a_plot);
        assert_plot(&branch, b_unit, b_plot);
    }
}

#[test]
fn early_passage_and_religion_survive_peace_while_blocked_relocation_reports() {
    let (rules, mut game) = fixture();
    game.players
        .get_mut(A)
        .unwrap()
        .civics
        .remove("early_empire");
    declare(&rules, &mut game, A, B);
    let early_visitor = unit(&mut game, B, 8, "warrior");
    let missionary = unit(&mut game, A, 28, "missionary");
    let warrior = unit(&mut game, A, 28, "scout");
    let water = game.board.get_mut(PlotId(30)).unwrap();
    water.terrain = Terrain::Coast;
    water.owner = Some(B);
    let galley = unit(&mut game, A, 30, "galley");
    game.turn = 10;
    propose(&rules, &mut game, B, Default::default());
    let events = diplomacy::apply_checked(&rules, &mut game, B, response(true)).unwrap();
    assert_eq!(
        events,
        [
            "Diplomatic action completed",
            EXPELLED,
            "Peace left no legal tile for a displaced unit"
        ]
    );
    assert_plot(&game, early_visitor, 8);
    assert_plot(&game, missionary, 28);
    assert_plot(&game, warrior, 29);
    assert_plot(&game, galley, 30);
}

#[test]
fn direct_city_state_peace_expels_units_from_both_closed_borders() {
    let (rules, mut game) = fixture();
    declare(&rules, &mut game, A, CITY_STATE);
    ground(&mut game, 28, Some(CITY_STATE));
    let city_state_unit = unit(&mut game, CITY_STATE, 8, "scout");
    let major_unit = unit(&mut game, A, 28, "warrior");
    game.turn = 10;
    diplomacy::apply_checked(
        &rules,
        &mut game,
        A,
        Command::MakePeace {
            city_state: CITY_STATE,
        },
    )
    .unwrap();
    assert!(!is_at_war(&game, A, CITY_STATE));
    assert_plot(&game, city_state_unit, 9);
    assert_plot(&game, major_unit, 29);
}

#[test]
fn aligned_city_state_peace_checks_returned_levy_ownership_and_leaves_direct_wars_active() {
    let (rules, mut game) = fixture();
    ground(&mut game, 6, Some(CITY_STATE));
    let ally = unit(&mut game, CITY_STATE, 6, "slinger");
    game.players
        .get_mut(B)
        .unwrap()
        .envoys
        .insert(CITY_STATE, 3);
    diplomacy::apply_checked(
        &rules,
        &mut game,
        B,
        Command::LevyArmy {
            city_state: CITY_STATE,
        },
    )
    .unwrap();
    declare(&rules, &mut game, RIVAL, CITY_STATE);
    declare(&rules, &mut game, A, B);
    assert!(is_at_war(&game, A, CITY_STATE));
    assert!(is_at_war(&game, RIVAL, CITY_STATE));
    assert_eq!(
        game.systems.diplomacy.aligned_wars[&Diplomacy::key(A, CITY_STATE)],
        B
    );
    assert!(
        !game
            .systems
            .diplomacy
            .aligned_wars
            .contains_key(&Diplomacy::key(RIVAL, CITY_STATE))
    );
    let a_unit = unit(&mut game, A, 6, "warrior");
    let rival = unit(&mut game, RIVAL, 6, "scout");
    game.units.get_mut(ally).unwrap().plot = PlotId(8);
    assert_eq!(game.units.get(ally).unwrap().owner, B);
    game.turn = 29;
    // The grant would protect the slinger in A's land if it still belonged to B.
    propose(
        &rules,
        &mut game,
        B,
        (
            Terms {
                open_borders: true,
                ..Terms::default()
            },
            Terms::default(),
        ),
    );
    game.turn = 30;
    game.systems.diplomacy.levies[0].stock_turns_remaining = Some(1);
    diplomacy::on_player_turn(&rules, &mut game, CITY_STATE);
    let events = diplomacy::apply_checked(&rules, &mut game, B, response(true)).unwrap();
    assert_eq!(events.iter().filter(|event| *event == EXPELLED).count(), 2);
    assert!(!is_at_war(&game, A, CITY_STATE));
    assert!(is_at_war(&game, RIVAL, CITY_STATE));
    assert!(game.systems.diplomacy.levies[0].returned);
    assert_eq!(game.units.get(ally).unwrap().owner, CITY_STATE);
    assert_plot(&game, ally, 9);
    assert_plot(&game, a_unit, 15);
    assert_plot(&game, rival, 6);
}

#[test]
fn peace_preserves_units_when_a_city_state_war_continues_under_a_new_suzerain() {
    let (rules, mut game) = fixture();
    ground(&mut game, 6, Some(CITY_STATE));
    game.players
        .get_mut(B)
        .unwrap()
        .envoys
        .insert(CITY_STATE, 3);
    declare(&rules, &mut game, A, RIVAL);
    declare(&rules, &mut game, A, B);
    let key = Diplomacy::key(A, CITY_STATE);
    assert_eq!(game.systems.diplomacy.aligned_wars[&key], B);
    let visitor = unit(&mut game, A, 6, "warrior");
    game.turn = 10;
    propose(&rules, &mut game, B, Default::default());

    // Model a change in effective Envoys before the alignment checkpoint.
    game.players
        .get_mut(RIVAL)
        .unwrap()
        .envoys
        .insert(CITY_STATE, 4);
    let events = diplomacy::apply_checked(&rules, &mut game, B, response(true)).unwrap();
    assert!(!events.iter().any(|event| event == EXPELLED));
    assert!(!is_at_war(&game, A, B));
    assert!(is_at_war(&game, A, CITY_STATE));
    assert_eq!(game.systems.diplomacy.aligned_wars[&key], RIVAL);
    assert_plot(&game, visitor, 6);
}

#[test]
fn peace_uses_the_resulting_city_territory() {
    let (rules, mut game) = fixture();
    let offered_city = city(&mut game, B, 27, 28);
    declare(&rules, &mut game, A, B);
    let arriving_owner = unit(&mut game, A, 28, "warrior");
    let remaining_invader = unit(&mut game, B, 8, "warrior");
    game.turn = 10;
    propose(
        &rules,
        &mut game,
        B,
        (
            Terms::default(),
            Terms {
                cities: vec![offered_city],
                ..Terms::default()
            },
        ),
    );
    let events = diplomacy::apply_checked(&rules, &mut game, B, response(true)).unwrap();
    assert_eq!(events.iter().filter(|event| *event == EXPELLED).count(), 1);
    assert_eq!(game.cities.get(offered_city).unwrap().owner, A);
    assert_plot(&game, arriving_owner, 28);
    assert_plot(&game, remaining_invader, 9);
}

#[test]
fn failed_and_declined_peace_responses_do_not_disturb_wartime_positions() {
    let (rules, mut game) = fixture();
    declare(&rules, &mut game, A, B);
    let visitor = unit(&mut game, A, 28, "warrior");
    game.turn = 10;
    propose(
        &rules,
        &mut game,
        B,
        (
            Terms::default(),
            Terms {
                gold: 500,
                ..Terms::default()
            },
        ),
    );
    let pending = serde_json::to_value(&game).unwrap();
    assert!(diplomacy::apply_checked(&rules, &mut game, RIVAL, response(true)).is_err());
    assert_eq!(serde_json::to_value(&game).unwrap(), pending);

    let mut declined = game.clone();
    diplomacy::apply_checked(&rules, &mut declined, B, response(false)).unwrap();
    assert_eq!(
        declined.systems.diplomacy.offers[0].outcome,
        Some(OfferOutcome::Declined)
    );
    assert_plot(&declined, visitor, 28);
    assert!(is_at_war(&declined, A, B));

    game.players.get_mut(B).unwrap().gold.set_cents(0);
    let mut unavailable = game.clone();
    unavailable.systems.diplomacy.offers[0].resolved = true;
    unavailable.systems.diplomacy.offers[0].outcome = Some(OfferOutcome::Unavailable);
    diplomacy::apply_checked(&rules, &mut game, B, response(true)).unwrap();
    assert_eq!(
        serde_json::to_value(&game).unwrap(),
        serde_json::to_value(&unavailable).unwrap()
    );
}
