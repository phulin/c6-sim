use c6_sim::model::PolicyKind;
use c6_sim::research::membership::CivicId;
use c6_sim::model::UnitKind;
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
    fixture_with_rules(stock_ruleset(), 3)
}

fn fixture_with_rules(rules: Ruleset, major_players: u32) -> (Ruleset, Game) {
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players,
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
    let players: Vec<_> = game.players.ids().collect();
    for (id, player) in game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.capital = None;
        player.capital_identity = None;
        player.discovered.clear();
        player.visible.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
        player.met = players
            .iter()
            .copied()
            .filter(|&other| other != id)
            .collect();
        player.civics.insert(CivicId::EarlyEmpire);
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
    for player in players {
        reveal_ground(&mut game, player, 9);
        reveal_ground(&mut game, player, 29);
    }
    (rules, game)
}

fn reveal_ground(game: &mut Game, player: PlayerId, at: u32) {
    let plot = PlotId(at);
    let tile = game.board.get(plot).unwrap().clone();
    let player = game.players.get_mut(player).unwrap();
    player.discovered.insert(plot);
    player.known_plots.insert(plot, tile);
}

fn ground(game: &mut Game, at: u32, owner: Option<PlayerId>) {
    let plot = game.board.get_mut(PlotId(at)).unwrap();
    plot.owner = owner;
    plot.terrain = Terrain::Grassland;
}

fn unit(game: &mut Game, owner: PlayerId, at: u32, kind: UnitKind) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        plot: PlotId(at),
        kind,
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
fn online_peace_and_redeclaration_open_on_the_eighth_turn() {
    for target_team in [None, Some(2)] {
        let (rules, mut game) = fixture();
        game.systems.environment.speed_percent = 50;
        declare(&rules, &mut game, A, B);
        game.turn = 7;
        declare(&rules, &mut game, RIVAL, B);
        for (player, team) in [(A, Some(5)), (RIVAL, Some(5)), (B, target_team)] {
            game.players.get_mut(player).unwrap().team = team;
        }
        game.active_player = A;
        let actor = game.players.get_mut(A).unwrap();
        actor.civics.insert(CivicId::CodeOfLaws);
        actor.policies = [PolicyKind::Discipline, PolicyKind::UrbanPlanning].into();
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        let peace = Terms {
            peace: true,
            ..Terms::default()
        };
        let proposal = Command::Propose {
            target: B,
            give: peace.clone(),
            receive: peace,
            duration: 10,
        };
        let redeclare = Command::DeclareWar {
            target: B,
            casus_belli: CasusBelli::Surprise,
        };
        for (turn, available) in [(7, false), (8, true)] {
            sim.game.turn = turn;
            assert_eq!(
                diplomacy::validate(&sim.rules, &sim.game, A, &proposal).is_ok(),
                available
            );
            assert_eq!(
                sim.player_view()
                    .unwrap()
                    .diplomatic_availability(&proposal)
                    .is_some(),
                available
            );
        }
        diplomacy::apply_checked(&sim.rules, &mut sim.game, A, proposal).unwrap();
        diplomacy::apply_checked(&sim.rules, &mut sim.game, B, response(true)).unwrap();
        assert_eq!(sim.game.diplomacy.relation(A, B).unwrap().peace_until, 16);
        assert_eq!(is_at_war(&sim.game, RIVAL, B), target_team.is_none());
        for (turn, available) in [(15, false), (16, true)] {
            sim.game.turn = turn;
            assert_eq!(
                diplomacy::validate(&sim.rules, &sim.game, A, &redeclare).is_ok(),
                available
            );
            assert_eq!(
                sim.player_view()
                    .unwrap()
                    .diplomatic_availability(&redeclare)
                    .is_some(),
                available
            );
        }
    }
}

#[test]
fn checked_peace_displaces_both_sides_and_preserves_escorts_and_rng() {
    let (rules, mut game) = fixture();
    declare(&rules, &mut game, A, B);
    let military = unit(&mut game, B, 8, UnitKind::Warrior);
    let civilian = unit(&mut game, B, 8, UnitKind::Builder);
    let opposite = unit(&mut game, A, 28, UnitKind::Scout);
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
    reveal_ground(&mut game, B, 15);
    game.turn = 10;
    propose(&rules, &mut game, B, Default::default());
    assert_plot(&game, military, 8);
    assert_plot(&game, opposite, 28);

    game.active_player = B;
    let recipient = game.players.get_mut(B).unwrap();
    recipient.civics.insert(CivicId::CodeOfLaws);
    recipient.civic_research.selected = None;
    recipient.policies = [PolicyKind::Discipline, PolicyKind::UrbanPlanning].into();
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
    assert_plot(&sim.game, military, 15);
    assert_plot(&sim.game, civilian, 15);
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
fn stock_peace_displaces_before_registering_each_direction_of_open_borders() {
    let (rules, mut game) = fixture();
    declare(&rules, &mut game, A, B);
    let b_unit = unit(&mut game, B, 8, UnitKind::Warrior);
    let a_unit = unit(&mut game, A, 28, UnitKind::Warrior);
    reveal_ground(&mut game, B, 15);
    game.turn = 10;
    for (give, receive) in [(true, false), (false, true), (true, true)] {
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
        assert_plot(&branch, a_unit, 29);
        assert_plot(&branch, b_unit, 15);
    }
}

#[test]
fn stock_peace_expels_ordinary_units_with_early_passage_and_preserves_legal_religious_placement() {
    let (rules, mut game) = fixture();
    game.players
        .get_mut(A)
        .unwrap()
        .civics
        .remove(&CivicId::EarlyEmpire);
    declare(&rules, &mut game, A, B);
    let early_visitor = unit(&mut game, B, 8, UnitKind::Warrior);
    let missionary = unit(&mut game, A, 28, UnitKind::Missionary);
    let warrior = unit(&mut game, A, 28, UnitKind::Scout);
    let water = game.board.get_mut(PlotId(30)).unwrap();
    water.terrain = Terrain::Coast;
    water.owner = Some(B);
    let galley = unit(&mut game, A, 30, UnitKind::Galley);
    game.turn = 10;
    propose(&rules, &mut game, B, Default::default());
    let events = diplomacy::apply_checked(&rules, &mut game, B, response(true)).unwrap();
    assert_eq!(
        events,
        [
            EXPELLED,
            "Peace left no legal tile for a displaced unit",
            EXPELLED,
            "Diplomatic action completed"
        ]
    );
    assert_plot(&game, early_visitor, 9);
    assert_plot(&game, missionary, 28);
    assert_plot(&game, warrior, 29);
    assert_plot(&game, galley, 30);
}

#[test]
fn direct_city_state_peace_expels_units_from_both_closed_borders() {
    let (rules, mut game) = fixture();
    declare(&rules, &mut game, A, CITY_STATE);
    declare(&rules, &mut game, RIVAL, CITY_STATE);
    for id in [A, RIVAL] {
        game.players.get_mut(id).unwrap().team = Some(5);
    }
    ground(&mut game, 28, Some(CITY_STATE));
    let city_state_unit = unit(&mut game, CITY_STATE, 8, UnitKind::Scout);
    let major_unit = unit(&mut game, A, 28, UnitKind::Warrior);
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
    assert!(is_at_war(&game, RIVAL, CITY_STATE));
    assert_plot(&game, city_state_unit, 9);
    assert_plot(&game, major_unit, 29);
}

#[test]
fn aligned_city_state_peace_checks_returned_levy_ownership_and_leaves_direct_wars_active() {
    let (rules, mut game) = fixture();
    ground(&mut game, 6, Some(CITY_STATE));
    let ally = unit(&mut game, CITY_STATE, 6, UnitKind::Slinger);
    ground(&mut game, 37, None);
    unit(&mut game, CITY_STATE, 37, UnitKind::Settler);
    unit(&mut game, B, 28, UnitKind::Settler);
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
    let a_unit = unit(&mut game, A, 6, UnitKind::Warrior);
    let rival = unit(&mut game, RIVAL, 6, UnitKind::Scout);
    game.units.get_mut(ally).unwrap().plot = PlotId(8);
    assert_eq!(game.units.get(ally).unwrap().owner, B);
    game.turn = 29;
    // The levy has returned by the time the Peace Treaty applies.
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
fn stock_peace_checks_territory_before_a_city_transfer() {
    let (rules, mut game) = fixture();
    let offered_city = city(&mut game, B, 27, 28);
    declare(&rules, &mut game, A, B);
    let arriving_owner = unit(&mut game, A, 28, UnitKind::Warrior);
    let remaining_invader = unit(&mut game, B, 8, UnitKind::Warrior);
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
    assert_eq!(events.iter().filter(|event| *event == EXPELLED).count(), 2);
    assert_eq!(game.cities.get(offered_city).unwrap().owner, A);
    assert_plot(&game, arriving_owner, 29);
    assert_plot(&game, remaining_invader, 9);
}

#[test]
fn failed_and_declined_peace_responses_do_not_disturb_wartime_positions() {
    let (rules, mut game) = fixture();
    declare(&rules, &mut game, A, B);
    let visitor = unit(&mut game, A, 28, UnitKind::Warrior);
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
