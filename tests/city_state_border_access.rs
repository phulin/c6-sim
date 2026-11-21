use c6_sim::{
    Command, MovementPoints, Simulator,
    congress::{self, Agenda, Resolution, Session, Side, Target},
    content::stock_ruleset,
    diplomacy::{self, Command as DiplomaticCommand, GovernorKind, Promotion},
    hex::Board,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, Game, Governor, Plot, Terrain, Unit},
    setup::{GameConfig, new_game},
};

const FORMER: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const CITY_STATE: PlayerId = PlayerId(2);
const BORDER: PlotId = PlotId(59);
const LEVY_PLOT: PlotId = PlotId(70);

fn add_city(game: &mut Game, owner: PlayerId, center: PlotId, plots: &[PlotId]) -> CityId {
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot: center,
        name: format!("City {}", owner.0),
        population: 1,
        hp: 100,
        loyalty: 100,
        territory: std::iter::once(center)
            .chain(plots.iter().copied())
            .collect(),
        ..Default::default()
    });
    let p = game.players.get_mut(owner).unwrap();
    p.cities.push(city);
    p.capital = Some(city);
    game.board.get_mut(center).unwrap().city = Some(city);
    for plot in std::iter::once(center).chain(plots.iter().copied()) {
        game.board.get_mut(plot).unwrap().owner = Some(owner);
    }
    city
}

fn fixture() -> (Simulator, CityId) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.board = Board::new(
        12,
        10,
        false,
        Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        },
    );
    game.cities = Default::default();
    game.districts = Default::default();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems
        .diplomacy
        .first_meet_envoys
        .insert(CITY_STATE, FORMER);
    for (id, p) in game.players.iter_mut() {
        p.cities.clear();
        p.capital = None;
        p.capital_identity = None;
        p.units.clear();
        p.envoys.clear();
        p.met.extend(
            [FORMER, RIVAL, CITY_STATE]
                .into_iter()
                .filter(|&other| other != id),
        );
        p.discovered.clear();
        p.visible.clear();
        p.known_plots.clear();
        if id != CITY_STATE {
            p.civics.insert("early_empire".into());
        }
    }
    add_city(&mut game, FORMER, PlotId(13), &[]);
    add_city(&mut game, RIVAL, PlotId(106), &[]);
    let host = add_city(&mut game, CITY_STATE, PlotId(58), &[BORDER, LEVY_PLOT]);
    for (id, count) in [(FORMER, 3), (RIVAL, 2)] {
        game.players
            .get_mut(id)
            .unwrap()
            .envoys
            .insert(CITY_STATE, count);
    }
    let sim = Simulator {
        game,
        rules: rules.into(),
    };
    (sim, host)
}

fn unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn send_envoy(sim: &mut Simulator) -> Vec<String> {
    sim.game.players.get_mut(RIVAL).unwrap().unassigned_envoys = 1;
    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        RIVAL,
        DiplomaticCommand::SendEnvoy {
            city_state: CITY_STATE,
        },
    )
    .unwrap()
}

#[test]
fn tying_the_lead_expels_the_former_suzerains_army_and_returns_the_levy_first() {
    let (mut sim, _) = fixture();
    let warrior = unit(&mut sim.game, FORMER, "warrior", BORDER);
    let missionary = unit(&mut sim.game, FORMER, "missionary", BORDER);
    let levied = unit(&mut sim.game, CITY_STATE, "warrior", LEVY_PLOT);
    let price = diplomacy::levy_price(&sim.rules, &sim.game, FORMER, CITY_STATE);
    sim.game.players.get_mut(FORMER).unwrap().gold = price;
    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        FORMER,
        DiplomaticCommand::LevyArmy {
            city_state: CITY_STATE,
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(levied).unwrap().owner, FORMER);
    assert!(diplomacy::has_open_borders(
        &sim.rules, &sim.game, CITY_STATE, FORMER
    ));
    let rng = sim.game.rng.clone();
    let nearest = sim
        .game
        .board
        .neighbors(BORDER)
        .into_iter()
        .filter(|&plot| sim.game.board.get(plot).unwrap().owner.is_none())
        .min()
        .unwrap();

    let events = send_envoy(&mut sim);

    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), None);
    assert!(!diplomacy::has_open_borders(
        &sim.rules, &sim.game, CITY_STATE, FORMER
    ));
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, nearest);
    assert_eq!(sim.game.units.get(missionary).unwrap().plot, BORDER);
    let levied = sim.game.units.get(levied).unwrap();
    assert_eq!((levied.owner, levied.plot), (CITY_STATE, LEVY_PLOT));
    assert_eq!(sim.game.rng, rng);
    assert!(
        events
            .iter()
            .any(|event| event == "A unit was expelled after losing suzerainty")
    );
}

#[test]
fn early_passage_and_portugal_keep_access_after_suzerainty_ends() {
    for portugal in [false, true] {
        let (mut sim, _) = fixture();
        let p = sim.game.players.get_mut(FORMER).unwrap();
        if portugal {
            p.civilization = "portugal".into();
            p.leader = "joao_iii".into();
        } else {
            p.civics.remove("early_empire");
        }
        let warrior = unit(&mut sim.game, FORMER, "warrior", BORDER);

        send_envoy(&mut sim);

        assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), None);
        assert!(diplomacy::has_open_borders(
            &sim.rules, &sim.game, CITY_STATE, FORMER
        ));
        assert_eq!(sim.game.units.get(warrior).unwrap().plot, BORDER);
    }
}

#[test]
fn war_with_the_new_suzerain_preserves_access_after_city_state_alignment() {
    let (mut sim, _) = fixture();
    let warrior = unit(&mut sim.game, FORMER, "warrior", BORDER);
    sim.game.diplomacy.relation_mut(FORMER, RIVAL).at_war = true;

    diplomacy::grant_envoys(&sim.rules, &mut sim.game, RIVAL, CITY_STATE, 2);

    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), Some(RIVAL));
    assert!(c6_sim::systems::is_at_war(&sim.game, FORMER, CITY_STATE));
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, BORDER);
}

#[test]
fn reassigning_amani_closes_borders_immediately() {
    let (mut sim, host) = fixture();
    let p = sim.game.players.get_mut(FORMER).unwrap();
    p.envoys.insert(CITY_STATE, 1);
    p.governors.push(Governor {
        kind: "amani".into(),
        city: Some(host),
        established_turn: sim.game.turn,
        ..Default::default()
    });
    let warrior = unit(&mut sim.game, FORMER, "warrior", BORDER);
    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), Some(FORMER));

    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        FORMER,
        DiplomaticCommand::AssignGovernor {
            kind: GovernorKind::Amani,
            city: None,
        },
    )
    .unwrap();

    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), None);
    assert_ne!(sim.game.units.get(warrior).unwrap().plot, BORDER);
}

#[test]
fn puppeteer_recalculates_access_when_promoted() {
    let (mut sim, host) = fixture();
    sim.game
        .players
        .get_mut(FORMER)
        .unwrap()
        .envoys
        .insert(CITY_STATE, 5);
    let p = sim.game.players.get_mut(RIVAL).unwrap();
    p.governor_titles = 1;
    p.governors.push(Governor {
        kind: "amani".into(),
        city: Some(host),
        established_turn: sim.game.turn,
        promotions: ["local_informants".into()].into(),
        ..Default::default()
    });
    let warrior = unit(&mut sim.game, FORMER, "warrior", BORDER);
    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), Some(FORMER));

    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        RIVAL,
        DiplomaticCommand::PromoteGovernor {
            kind: GovernorKind::Amani,
            promotion: Promotion::Puppeteer,
        },
    )
    .unwrap();

    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), Some(RIVAL));
    assert_ne!(sim.game.units.get(warrior).unwrap().plot, BORDER);
}

#[test]
fn amani_establishment_resolves_at_the_round_boundary() {
    let (mut sim, host) = fixture();
    let p = sim.game.players.get_mut(RIVAL).unwrap();
    p.governors.push(Governor {
        kind: "amani".into(),
        city: Some(host),
        established_turn: sim.game.turn + 1,
        ..Default::default()
    });
    let warrior = unit(&mut sim.game, FORMER, "warrior", BORDER);
    sim.game.active_player = CITY_STATE;
    let opening_turn = sim.game.turn;
    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), Some(FORMER));

    let report = sim.execute(CITY_STATE, Command::EndTurn).unwrap();

    assert_eq!(sim.game.turn, opening_turn + 1);
    assert_eq!(report.next_player, Some(FORMER));
    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), Some(RIVAL));
    assert_ne!(sim.game.units.get(warrior).unwrap().plot, BORDER);
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "A unit was expelled after losing suzerainty")
    );
}

#[test]
fn governance_doctrine_checks_access_after_all_amani_assignments_are_removed() {
    for (former_envoys, rival_envoys, retained) in [(3, 2, true), (2, 1, false)] {
        let (mut sim, host) = fixture();
        for (id, count) in [(FORMER, former_envoys), (RIVAL, rival_envoys)] {
            let p = sim.game.players.get_mut(id).unwrap();
            p.envoys.insert(CITY_STATE, count);
            p.governors.push(Governor {
                kind: "amani".into(),
                city: Some(host),
                established_turn: sim.game.turn,
                ..Default::default()
            });
        }
        let warrior = unit(&mut sim.game, FORMER, "warrior", BORDER);
        assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), Some(FORMER));
        sim.game.systems.congress.session = Some(Session {
            opened: sim.game.turn,
            participants: vec![FORMER, RIVAL],
            agenda: vec![Agenda {
                resolution: Resolution::GovernanceDoctrine,
                ballots: Default::default(),
            }],
        });
        congress::apply(
            &sim.rules,
            &mut sim.game,
            FORMER,
            congress::Command::Abstain { agenda: 0 },
        );
        let events = congress::apply(
            &sim.rules,
            &mut sim.game,
            RIVAL,
            congress::Command::Vote {
                agenda: 0,
                side: Side::B,
                target: Target::Governor(GovernorKind::Amani),
                votes: 1,
            },
        );
        assert_eq!(
            diplomacy::suzerain(&sim.game, CITY_STATE),
            retained.then_some(FORMER),
        );
        assert_eq!(
            sim.game.units.get(warrior).unwrap().plot == BORDER,
            retained
        );
        assert_eq!(
            events
                .iter()
                .any(|event| event == "A unit was expelled after losing suzerainty"),
            !retained,
        );
    }
}
