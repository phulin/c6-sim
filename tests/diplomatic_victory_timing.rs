use std::sync::Arc;

use c6_sim::{
    Command, MovementPoints, Simulator,
    congress::{self, Agenda, Resolution, ScoredCompetition, ScoredKind, Session, Side, Target},
    engine::{Error, Report},
    ids::PlayerId,
    model::{
        Era, Phase, Production, StandingOrder, Terrain, Victory, VictoryConditions, VictoryKind,
        WonderLayout,
    },
    production,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::{SystemCommand, victories},
};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const C: PlayerId = PlayerId(2);

fn fixture(enabled: bool) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let victory_conditions = if enabled {
        VictoryConditions::from_enabled([VictoryKind::Diplomacy])
    } else {
        VictoryConditions::from_enabled([])
    };
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            victory_conditions,
            ..Default::default()
        },
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn points(sim: &Simulator, actor: PlayerId) -> u32 {
    sim.game
        .players
        .get(actor)
        .unwrap()
        .diplomatic_victory_points
}

fn set_points(sim: &mut Simulator, actor: PlayerId, points: u32) {
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .diplomatic_victory_points = points;
}

fn choose_research(sim: &mut Simulator, actor: PlayerId) {
    for command in [
        Command::ChooseResearch {
            technology: "mining".into(),
        },
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    ] {
        sim.execute(actor, command).unwrap();
    }
}

fn end_first_turn(sim: &mut Simulator, actor: PlayerId) -> Report {
    choose_research(sim, actor);
    sim.execute(actor, Command::EndTurn).unwrap()
}

fn start_session(sim: &mut Simulator, resolutions: &[Resolution]) {
    sim.game.world.era = Era::Modern;
    for actor in [A, B, C] {
        let player = sim.game.players.get_mut(actor).unwrap();
        player.met.extend([A, B, C]);
        player.research.selected = Some("mining".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    sim.game.phase = Phase::WorldCongress(congress::VotingSession::Regular);
    let congress = &mut sim.game.systems.congress;
    congress.last_session = sim.game.turn;
    congress.last_any_session = sim.game.turn;
    congress.session = Some(Session {
        opened: sim.game.turn,
        participants: vec![A, B, C],
        agenda: resolutions
            .iter()
            .map(|&resolution| Agenda {
                resolution,
                ballots: Default::default(),
            })
            .collect(),
    });
}

fn ballot(
    sim: &mut Simulator,
    actor: PlayerId,
    agenda: usize,
    side: Side,
    target: Target,
) -> Report {
    let vote = congress::Command::Vote {
        agenda,
        side,
        target,
        votes: 1,
    };
    sim.execute(actor, Command::System(SystemCommand::Congress(vote)))
        .unwrap()
}

#[test]
fn closing_ballot_qualifies_two_majors_and_the_next_eligible_activation_wins() {
    let mut sim = fixture(true);
    start_session(&mut sim, &[Resolution::UrbanDevelopment]);
    for (actor, next) in [(A, B), (B, C)] {
        set_points(&mut sim, actor, 19);
        let report = ballot(
            &mut sim,
            actor,
            0,
            Side::A,
            Target::District("campus".into()),
        );
        assert_eq!(report.next_player, Some(next));
    }
    assert_eq!((points(&sim, A), points(&sim, B)), (19, 19));
    let unit = sim.game.players.get(A).unwrap().units[0];
    let origin = sim.game.units.get(unit).unwrap().plot;
    let destination = sim.game.board.neighbors(origin)[0];
    let unit_state = sim.game.units.get_mut(unit).unwrap();
    unit_state.movement = MovementPoints::ZERO;
    unit_state.standing_order = StandingOrder::MoveTo { destination };

    let report = ballot(&mut sim, C, 0, Side::B, Target::District("campus".into()));
    assert_eq!((report.round, report.next_player), (2, None));
    assert_eq!((points(&sim, A), points(&sim, B)), (20, 20));
    assert!(sim.game.systems.congress.session.is_none());
    assert_eq!(sim.game.systems.congress.history.len(), 1);
    let eligible: Vec<_> = victories(&sim.rules, &sim.game)
        .into_iter()
        .map(|v| v.player)
        .collect();
    assert_eq!(eligible, [A, B]);
    assert_eq!(sim.game.active_player, A);
    assert!(matches!(
        sim.game.world.winner,
        Some(Victory {
            player: A,
            kind: VictoryKind::Diplomacy,
            turn: 2
        })
    ));
    let unit_state = sim.game.units.get(unit).unwrap();
    assert_eq!(
        (unit_state.plot, unit_state.movement),
        (origin, MovementPoints::ZERO)
    );
    assert_eq!(sim.game.phase, Phase::Finished);
    assert!(matches!(sim.player_view(), Err(Error::GameOver)));
    assert!(matches!(
        sim.execute(A, Command::EndTurn),
        Err(Error::GameOver)
    ));

    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
}

#[test]
fn a_point_loss_later_in_the_same_congress_session_prevents_victory() {
    let mut sim = fixture(true);
    start_session(
        &mut sim,
        &[Resolution::UrbanDevelopment, Resolution::DiplomaticVictory],
    );
    set_points(&mut sim, A, 19);
    ballot(&mut sim, A, 0, Side::A, Target::District("campus".into()));
    assert_eq!(
        ballot(&mut sim, A, 1, Side::A, Target::Player(A)).next_player,
        Some(B)
    );

    ballot(&mut sim, B, 0, Side::A, Target::District("campus".into()));
    let report = ballot(&mut sim, B, 1, Side::B, Target::Player(A));
    assert_eq!(report.next_player, Some(C));
    ballot(&mut sim, C, 0, Side::B, Target::District("campus".into()));
    let report = ballot(&mut sim, C, 1, Side::B, Target::Player(A));
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| e.starts_with("Congress enacted"))
            .count(),
        2
    );
    assert_eq!(points(&sim, A), 18);
    assert_eq!(sim.game.systems.congress.history.len(), 2);
    assert!(sim.game.systems.congress.session.is_none());
    assert_eq!(report.next_player, Some(A));
    assert!(sim.game.world.winner.is_none());
}

#[test]
fn a_completed_wonder_qualifies_its_owner_at_the_owners_next_activation() {
    let mut sim = fixture(true);
    set_points(&mut sim, A, 19);
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(A, found).unwrap();
    let player = sim.game.players.get_mut(A).unwrap();
    player.technologies.insert("astronomy".into());
    let city = player.cities[0];
    let host = sim.game.cities.get(city).unwrap();
    let plot = host
        .territory
        .iter()
        .copied()
        .find(|&p| p != host.plot)
        .unwrap();
    let mountain = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|&p| p != host.plot)
        .unwrap();
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.hills = true;
    tile.feature = None;
    tile.resource = None;
    tile.original_vegetation = Default::default();
    sim.game.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
    let wonder = "potala_palace";
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        A,
        Command::SetProduction {
            city,
            production: Production::Wonder {
                kind: wonder.into(),
                plot,
                layout: WonderLayout::SinglePlot,
            },
        },
    )
    .unwrap();
    production::add(
        &sim.rules,
        &mut sim.game,
        city,
        sim.rules.wonders[wonder].cost,
    )
    .unwrap();

    assert_eq!(end_first_turn(&mut sim, A).next_player, Some(B));
    assert_eq!(points(&sim, A), 19);
    assert_eq!(end_first_turn(&mut sim, B).next_player, Some(C));
    assert_eq!(points(&sim, A), 19);

    assert_eq!(end_first_turn(&mut sim, C).next_player, None);
    assert_eq!(points(&sim, A), 20);
    assert!(
        sim.game
            .systems
            .ordinary_content
            .completed_wonder_grants
            .contains(wonder)
    );
    assert_eq!(sim.game.world.winner.as_ref().unwrap().player, A);
}

#[test]
fn a_due_competition_pays_its_prizes_before_the_incoming_majors_victory_check() {
    for (enabled, starting_points, win) in [(true, 18, true), (true, 17, false), (false, 18, false)]
    {
        let mut sim = fixture(enabled);
        sim.game.world.era = Era::Industrial;
        sim.game.turn = 29;
        set_points(&mut sim, A, starting_points);
        sim.game.systems.congress.scored.push(ScoredCompetition {
            kind: ScoredKind::ClimateAccords,
            opened: 29,
            deadline: 30,
            members: vec![A, B, C],
            scores: [(A, 1_000), (B, 500), (C, 0)].into(),
            last_scored_turn: 29,
            resolved: false,
        });
        end_first_turn(&mut sim, A);
        end_first_turn(&mut sim, B);
        let rival_favor = sim.game.players.get(B).unwrap().diplomatic_favor;
        let report = end_first_turn(&mut sim, C);
        assert!(
            report
                .events
                .iter()
                .any(|e| e == "Scored competition ClimateAccords completed")
        );
        assert!(sim.game.systems.congress.scored[0].resolved);
        assert_eq!(points(&sim, A), starting_points + 2);
        assert_eq!(
            sim.game.players.get(B).unwrap().diplomatic_favor,
            rival_favor + 50
        );
        assert!(sim.game.systems.congress.session.is_none());
        assert_eq!(report.next_player, (!win).then_some(A));
        assert_eq!(sim.game.world.winner.is_some(), win);
    }
}
