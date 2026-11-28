use c6_sim::model::{DistrictKind, WonderKind};
use std::sync::Arc;

use c6_sim::{
    Command, MovementPoints, Simulator,
    congress::{self, Agenda, Resolution, ScoredCompetition, ScoredKind, Session, Side, Target},
    engine::{Error, Report},
    ids::PlayerId,
    model::{
        Era, Phase, Player, PlayerKind, Production, StandingOrder, Terrain, Victory,
        VictoryConditions, VictoryKind, WonderLayout,
    },
    production,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    space_race::{Expedition, SpaceRacePhase, expedition_destination},
    systems::{SystemCommand, victories},
};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const C: PlayerId = PlayerId(2);

fn fixture_with_conditions(
    major_players: u32,
    victories: impl IntoIterator<Item = VictoryKind>,
) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            major_players,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            victory_conditions: VictoryConditions::from_enabled(victories),
            ..Default::default()
        },
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn fixture(enabled: bool) -> Simulator {
    fixture_with_conditions(3, enabled.then_some(VictoryKind::Diplomacy))
}

fn pair_first_players(sim: &mut Simulator) {
    for teammate in [A, B] {
        sim.game.players.get_mut(teammate).unwrap().team = Some(7);
    }
    // The synthetic team starts with the same silent requirement registration as setup.
    sim.game.world.stock_activation_victory = None;
    *sim = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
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
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: "mining".into(),
        },
    )
    .unwrap();
}

fn end_first_turn(sim: &mut Simulator, actor: PlayerId) -> Report {
    choose_research(sim, actor);
    sim.execute(actor, Command::EndTurn).unwrap()
}

fn free_cities(sim: &Simulator) -> PlayerId {
    sim.game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0
}

fn end_free_cities_turn(sim: &mut Simulator) -> Report {
    sim.execute(free_cities(sim), Command::EndTurn).unwrap()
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
            Target::District(DistrictKind::Campus),
        );
        assert_eq!(report.next_player, Some(next));
    }
    assert_eq!((points(&sim, A), points(&sim, B)), (19, 19));
    let unit = sim.game.players.get(A).unwrap().units[0];
    let origin = sim.game.units.get(unit).unwrap().plot;
    let destination = sim.game.board.neighbors(origin)[0];
    let unit_state = sim.game.units.get_mut(unit).unwrap();
    unit_state.movement = MovementPoints::ZERO;
    unit_state.standing_order = StandingOrder::MoveTo {
        destination,
        allow_attack: false,
    };

    let report = ballot(
        &mut sim,
        C,
        0,
        Side::B,
        Target::District(DistrictKind::Campus),
    );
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
    assert_eq!(unit_state.plot, origin);
    assert!(unit_state.movement > MovementPoints::ZERO);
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
    ballot(
        &mut sim,
        A,
        0,
        Side::A,
        Target::District(DistrictKind::Campus),
    );
    assert_eq!(
        ballot(&mut sim, A, 1, Side::A, Target::Player(A)).next_player,
        Some(B)
    );

    ballot(
        &mut sim,
        B,
        0,
        Side::A,
        Target::District(DistrictKind::Campus),
    );
    let report = ballot(&mut sim, B, 1, Side::B, Target::Player(A));
    assert_eq!(report.next_player, Some(C));
    ballot(
        &mut sim,
        C,
        0,
        Side::B,
        Target::District(DistrictKind::Campus),
    );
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
    let wonder = WonderKind::PotalaPalace;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        A,
        Command::SetProduction {
            city,
            production: Production::Wonder {
                kind: wonder,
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

    let free_cities = free_cities(&sim);
    assert_eq!(end_first_turn(&mut sim, C).next_player, Some(free_cities));
    assert_eq!(points(&sim, A), 19);
    assert_eq!(end_free_cities_turn(&mut sim).next_player, Some(A));
    assert_eq!(points(&sim, A), 20);
    assert!(
        sim.game
            .systems
            .ordinary_content
            .completed_wonder_grants
            .contains(&wonder)
    );
    assert!(sim.game.world.winner.is_none());
    let order = Production::Unit("warrior".into());
    sim.execute(
        A,
        Command::SetProduction {
            city,
            production: order,
        },
    )
    .unwrap();
    for (actor, next) in [(A, Some(B)), (B, Some(C)), (C, Some(free_cities))] {
        assert_eq!(
            sim.execute(actor, Command::EndTurn).unwrap().next_player,
            next
        );
    }
    assert_eq!(end_free_cities_turn(&mut sim).next_player, None);
    assert!(matches!(
        sim.game.world.winner,
        Some(Victory {
            player: A,
            kind: VictoryKind::Diplomacy,
            turn: 3,
        })
    ));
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
        end_first_turn(&mut sim, C);
        assert!(!sim.game.systems.congress.scored[0].resolved);
        let report = end_free_cities_turn(&mut sim);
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

#[test]
fn one_teammate_can_trigger_another_teammates_qualification_in_the_same_turn() {
    for (a_points, b_points, eligible) in [(10, 10, false), (20, 0, true), (0, 21, true)] {
        let mut sim = fixture(true);
        pair_first_players(&mut sim);
        set_points(&mut sim, A, a_points);
        set_points(&mut sim, B, b_points);
        let winners = victories(&sim.rules, &sim.game);
        assert_eq!(winners.len(), usize::from(eligible));
        if eligible {
            assert_eq!(winners[0].player, A);
        }
        assert_eq!(
            end_first_turn(&mut sim, A).next_player,
            (!eligible).then_some(B)
        );
        assert_eq!(sim.game.active_player, B);
        assert_eq!(
            sim.game.world.winner.as_ref().map(|win| win.player),
            eligible.then_some(A)
        );
    }
}

#[test]
fn a_living_nonmajor_on_a_registered_team_counts_in_the_requirement() {
    let mut sim = fixture(true);
    pair_first_players(&mut sim);
    let member = sim.game.players.insert(Player {
        kind: PlayerKind::FreeCities,
        team: Some(7),
        diplomatic_victory_points: 20,
        ..Player::default()
    });
    assert!(victories(&sim.rules, &sim.game).is_empty());
    sim.game.players.get_mut(member).unwrap().alive = true;
    assert_eq!(end_first_turn(&mut sim, A).next_player, None);
    assert_eq!(sim.game.world.winner.unwrap().player, A);
}

#[test]
fn rankings_display_the_highest_disclosed_living_teammate_balance() {
    let mut sim = fixture(true);
    pair_first_players(&mut sim);
    sim.game.players.get_mut(A).unwrap().met.remove(&B);
    set_points(&mut sim, A, 11);
    set_points(&mut sim, B, 19);
    let ranking = |sim: &Simulator| sim.player_view().unwrap().world_rankings().unwrap();

    let hidden = ranking(&sim);
    assert_eq!(hidden.civilizations[&A].diplomatic_victory_points, Some(11));
    assert!(!hidden.civilizations.contains_key(&B));

    sim.game.players.get_mut(A).unwrap().met.insert(B);
    let disclosed = ranking(&sim);
    for team_member in [A, B] {
        assert_eq!(
            disclosed.civilizations[&team_member].diplomatic_victory_points,
            Some(19)
        );
    }

    sim.game.players.get_mut(B).unwrap().alive = false;
    assert_eq!(
        ranking(&sim).civilizations[&A].diplomatic_victory_points,
        Some(11)
    );
}

#[test]
fn winning_diplomacy_keeps_the_result_after_later_science_arrival_and_upkeep() {
    let mut sim = fixture_with_conditions(1, [VictoryKind::Diplomacy, VictoryKind::Science]);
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
    let city = sim.game.players.get(A).unwrap().cities[0];
    sim.execute(
        A,
        Command::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
    )
    .unwrap();
    production::add(
        &sim.rules,
        &mut sim.game,
        city,
        sim.rules.units["warrior"].cost,
    )
    .unwrap();

    let destination = expedition_destination(&sim.game).whole_light_years();
    let before_gold = sim.game.players.get(A).unwrap().gold.cents();
    sim.game.players.get_mut(A).unwrap().space_race = SpaceRacePhase::Expedition(Expedition {
        light_years: destination - 1,
        lagrange_stations: 0,
    });
    set_points(&mut sim, A, 20);
    end_first_turn(&mut sim, A);
    let report = end_free_cities_turn(&mut sim);
    assert_eq!((report.round, report.next_player), (2, None));
    assert_eq!(
        sim.game.world.winner.as_ref().unwrap().kind,
        VictoryKind::Diplomacy
    );
    assert!(sim.game.players.get(A).unwrap().gold.cents() > before_gold);
    assert!(sim.game.cities.get(city).unwrap().production.is_none());
    assert!(
        sim.game
            .units
            .iter()
            .any(|(_, unit)| unit.owner == A && unit.kind == "warrior")
    );
    assert_eq!(
        sim.game.players.get(A).unwrap().space_race,
        SpaceRacePhase::Expedition(Expedition {
            light_years: destination,
            lagrange_stations: 0,
        })
    );
}

#[test]
fn post_victory_elimination_cannot_replace_the_historical_winner_with_domination() {
    let mut sim = fixture_with_conditions(2, [VictoryKind::Diplomacy, VictoryKind::Domination]);
    // Keep B eligible for Domination once A is the only player eliminated.
    let free = free_cities(&sim);
    sim.game.players.get_mut(free).unwrap().alive = false;
    assert!(victories(&sim.rules, &sim.game).is_empty());
    // Leave the Settler as A's last unit so bankruptcy eliminates A.
    let roster = &mut sim.game.players.get_mut(A).unwrap().units;
    roster.retain(|&id| {
        if sim.game.units.get(id).unwrap().kind == "settler" {
            true
        } else {
            sim.game.units.remove(id);
            false
        }
    });
    let &[settler] = roster.as_slice() else {
        panic!("expected a single starting Settler");
    };
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut("settler")
        .unwrap()
        .maintenance = 1_000;
    sim.game.players.get_mut(A).unwrap().gold.set_cents(0);
    sim.game.players.get_mut(B).unwrap().gold.set_cents(10_000);
    set_points(&mut sim, A, 20);

    assert_eq!(end_first_turn(&mut sim, A).next_player, Some(B));
    let report = end_first_turn(&mut sim, B);
    assert_eq!((report.round, report.next_player), (2, None));
    assert_eq!(sim.game.active_player, A);
    assert!(!sim.game.players.get(A).unwrap().alive);
    assert!(!sim.game.units.contains(settler));
    assert!(matches!(
        victories(&sim.rules, &sim.game).as_slice(),
        [Victory {
            player: B,
            kind: VictoryKind::Domination,
            turn: 2,
        }]
    ));
    assert!(matches!(
        sim.game.world.winner,
        Some(Victory {
            player: A,
            kind: VictoryKind::Diplomacy,
            turn: 2,
        })
    ));
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
}

#[test]
fn a_legacy_snapshot_initializes_silently_until_the_requirement_crosses_again() {
    let mut sim = fixture(true);
    pair_first_players(&mut sim);
    set_points(&mut sim, A, 20);
    let mut legacy: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    legacy["game"]["world"]
        .as_object_mut()
        .unwrap()
        .remove("stock_activation_victory");
    let mut sim = Simulator::from_snapshot_json(sim.rules, &legacy.to_string()).unwrap();
    assert_eq!(end_first_turn(&mut sim, A).next_player, Some(B));
    assert_eq!(end_first_turn(&mut sim, B).next_player, Some(C));
    set_points(&mut sim, A, 19);
    end_first_turn(&mut sim, C);
    assert_eq!(end_free_cities_turn(&mut sim).next_player, Some(A));
    set_points(&mut sim, A, 20);

    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
    for sim in [&mut sim, &mut restored] {
        assert_eq!(sim.execute(A, Command::EndTurn).unwrap().next_player, None);
        assert_eq!(sim.game.active_player, B);
        assert_eq!(sim.game.world.winner.as_ref().unwrap().player, A);
    }
    assert_eq!(
        restored.snapshot_json().unwrap(),
        sim.snapshot_json().unwrap()
    );
}
