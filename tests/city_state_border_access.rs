use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;

use c6_sim::model::UnitKind;
use c6_sim::{
    Command, MovementPoints, Simulator,
    action_space::Availability,
    congress::{self, Agenda, Resolution, Session, Side, Target},
    content::stock_ruleset,
    diplomacy::{self, Command as DiplomaticCommand, GovernorKind, Promotion},
    hex::Board,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{
        City, Diplomacy, Game, Governor, PlayerKind, Plot, Production, StockGovernorEstablishment,
        Terrain, Unit,
    },
    setup::{GameConfig, new_game},
    systems::{SystemCommand, is_at_war},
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
            p.civics.insert(CivicId::EarlyEmpire);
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

fn unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind,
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
fn tying_the_lead_expels_the_former_suzerains_army_before_returning_the_levy() {
    let (mut sim, _) = fixture();
    let warrior = unit(&mut sim.game, FORMER, UnitKind::Warrior, BORDER);
    let missionary = unit(&mut sim.game, FORMER, UnitKind::Missionary, BORDER);
    let levied = unit(&mut sim.game, CITY_STATE, UnitKind::Warrior, LEVY_PLOT);
    let price = diplomacy::levy_price(&sim.rules, &sim.game, FORMER, CITY_STATE);
    sim.game
        .players
        .get_mut(FORMER)
        .unwrap()
        .gold
        .set_cents(price + 1);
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
    assert_eq!(levied.owner, CITY_STATE);
    assert_ne!(levied.plot, LEVY_PLOT);
    assert_eq!(sim.game.rng, rng);
    assert!(
        events
            .iter()
            .any(|event| event == "A unit was expelled after losing suzerainty")
    );
}

#[test]
fn lost_suzerainty_expels_levied_units_before_aligning_the_new_suzerains_war() {
    let (mut sim, _) = fixture();
    let levied = unit(&mut sim.game, CITY_STATE, UnitKind::Warrior, LEVY_PLOT);
    sim.game.diplomacy.relation_mut(FORMER, RIVAL).at_war = true;
    let price = diplomacy::levy_price(&sim.rules, &sim.game, FORMER, CITY_STATE);
    sim.game
        .players
        .get_mut(FORMER)
        .unwrap()
        .gold
        .set_cents(price + 1);
    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        FORMER,
        DiplomaticCommand::LevyArmy {
            city_state: CITY_STATE,
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(levied).unwrap().plot, LEVY_PLOT);
    assert!(is_at_war(&sim.game, CITY_STATE, RIVAL));
    assert!(!is_at_war(&sim.game, CITY_STATE, FORMER));
    let expected = sim
        .game
        .board
        .neighbors(LEVY_PLOT)
        .into_iter()
        .filter(|&plot| sim.game.board.get(plot).unwrap().owner.is_none())
        .min()
        .unwrap();

    diplomacy::grant_envoys(&sim.rules, &mut sim.game, RIVAL, CITY_STATE, 2);

    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), Some(RIVAL));
    assert!(!is_at_war(&sim.game, CITY_STATE, RIVAL));
    assert!(is_at_war(&sim.game, CITY_STATE, FORMER));
    let unit = sim.game.units.get(levied).unwrap();
    assert_eq!((unit.owner, unit.plot), (CITY_STATE, expected));
}

#[test]
fn early_passage_and_portugal_keep_access_after_suzerainty_ends() {
    for portugal in [false, true] {
        let (mut sim, _) = fixture();
        let p = sim.game.players.get_mut(FORMER).unwrap();
        if portugal {
            p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Portugal));
            p.leader = Some(LeaderKind::JoaoIii);
        } else {
            p.civics.remove(&CivicId::EarlyEmpire);
        }
        let warrior = unit(&mut sim.game, FORMER, UnitKind::Warrior, BORDER);

        send_envoy(&mut sim);

        assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), None);
        assert!(diplomacy::has_open_borders(
            &sim.rules, &sim.game, CITY_STATE, FORMER
        ));
        assert_eq!(sim.game.units.get(warrior).unwrap().plot, BORDER);
    }
}

#[test]
fn war_with_the_new_suzerain_does_not_prevent_earlier_border_expulsion() {
    let (mut sim, _) = fixture();
    let warrior = unit(&mut sim.game, FORMER, UnitKind::Warrior, BORDER);
    sim.game.diplomacy.relation_mut(FORMER, RIVAL).at_war = true;
    let expected = sim
        .game
        .board
        .neighbors(BORDER)
        .into_iter()
        .filter(|&plot| sim.game.board.get(plot).unwrap().owner.is_none())
        .min()
        .unwrap();

    diplomacy::grant_envoys(&sim.rules, &mut sim.game, RIVAL, CITY_STATE, 2);

    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), Some(RIVAL));
    assert!(c6_sim::systems::is_at_war(&sim.game, FORMER, CITY_STATE));
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, expected);
}

#[test]
fn aligned_wartime_dispatch_ends_the_war_and_expels_the_former_suzerains_unit() {
    let (mut sim, host) = fixture();
    sim.game.active_player = RIVAL;
    let rival = sim.game.players.get_mut(RIVAL).unwrap();
    rival.civics.remove(&CivicId::EarlyEmpire);
    rival.unassigned_envoys = 1;
    let warrior = unit(&mut sim.game, FORMER, UnitKind::Warrior, BORDER);
    let border_tiles = sim.game.cities.get(host).unwrap().territory.len();
    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        RIVAL,
        DiplomaticCommand::DeclareWar {
            target: FORMER,
            casus_belli: diplomacy::CasusBelli::Surprise,
        },
    )
    .unwrap();

    let envoy = DiplomaticCommand::SendEnvoy {
        city_state: CITY_STATE,
    };
    let dispatched = Command::System(SystemCommand::Diplomacy(envoy.clone()));
    let war_key = Diplomacy::key(RIVAL, CITY_STATE);
    assert_eq!(sim.game.systems.diplomacy.aligned_wars[&war_key], FORMER);
    assert!(is_at_war(&sim.game, RIVAL, CITY_STATE));
    assert!(!diplomacy::has_open_borders(
        &sim.rules, &sim.game, CITY_STATE, RIVAL
    ));
    assert!(diplomacy::has_open_borders(
        &sim.rules, &sim.game, CITY_STATE, FORMER
    ));
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.diplomatic_availability(&envoy),
        Some(Availability::Known)
    );

    let mut direct_war = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    direct_war
        .game
        .systems
        .diplomacy
        .aligned_wars
        .remove(&war_key);
    assert!(
        !direct_war
            .player_view()
            .unwrap()
            .allows(&dispatched)
            .unwrap()
    );
    assert!(direct_war.execute(RIVAL, dispatched.clone()).is_err());
    assert!(
        diplomacy::apply_checked(&sim.rules, &mut direct_war.game, RIVAL, envoy.clone()).is_err()
    );
    let p = direct_war.game.players.get(RIVAL).unwrap();
    assert_eq!((p.unassigned_envoys, p.envoys[&CITY_STATE]), (1, 2));

    let mut standalone = sim.game.clone();
    let events = diplomacy::apply_checked(&sim.rules, &mut standalone, RIVAL, envoy).unwrap();
    assert_eq!(
        events,
        [
            "A unit was expelled after losing suzerainty",
            "Diplomatic action completed",
        ]
    );
    let mut legacy = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    sim.execute(RIVAL, dispatched).unwrap();
    legacy
        .execute(
            RIVAL,
            Command::System(SystemCommand::SendEnvoy {
                city_state: CITY_STATE,
            }),
        )
        .unwrap();
    assert_eq!(
        sim.snapshot_json().unwrap(),
        legacy.snapshot_json().unwrap()
    );

    for game in [&standalone, &sim.game] {
        let p = game.players.get(RIVAL).unwrap();
        assert_eq!((p.unassigned_envoys, p.envoys[&CITY_STATE]), (0, 3));
        assert!(is_at_war(game, RIVAL, FORMER));
        assert!(!is_at_war(game, RIVAL, CITY_STATE));
        assert_eq!(diplomacy::suzerain(game, CITY_STATE), None);
        assert!(!diplomacy::has_open_borders(
            &sim.rules, game, CITY_STATE, FORMER
        ));
        assert!(diplomacy::has_open_borders(
            &sim.rules, game, CITY_STATE, RIVAL
        ));
        assert_ne!(game.units.get(warrior).unwrap().plot, BORDER);
        assert_eq!(game.cities.get(host).unwrap().territory.len(), border_tiles);
    }
}

#[test]
fn reassigning_amani_closes_borders_immediately() {
    let (mut sim, host) = fixture();
    let p = sim.game.players.get_mut(FORMER).unwrap();
    p.envoys.insert(CITY_STATE, 1);
    p.governors.push(Governor {
        city: Some(host),
        established_turn: sim.game.turn,
        ..Governor::new(GovernorKind::Amani)
    });
    let warrior = unit(&mut sim.game, FORMER, UnitKind::Warrior, BORDER);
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
        city: Some(host),
        established_turn: sim.game.turn,
        promotions: [Promotion::LocalInformants].into(),
        ..Governor::new(GovernorKind::Amani)
    });
    let warrior = unit(&mut sim.game, FORMER, UnitKind::Warrior, BORDER);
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
fn amani_establishment_resolves_on_her_owners_activation() {
    let (mut sim, host) = fixture();
    let p = sim.game.players.get_mut(RIVAL).unwrap();
    p.governors.push(Governor {
        city: Some(host),
        established_turn: sim.game.turn + 1,
        stock_establishment: Some(StockGovernorEstablishment {
            tenure: [(host, GovernorKind::Amani.establishment() - 1)].into(),
            ..Default::default()
        }),
        ..Governor::new(GovernorKind::Amani)
    });
    let former = sim.game.players.get_mut(FORMER).unwrap();
    former.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    former.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    let former_city = former.cities[0];
    let warrior = unit(&mut sim.game, FORMER, UnitKind::Warrior, BORDER);
    sim.game.active_player = CITY_STATE;
    let opening_turn = sim.game.turn;
    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), Some(FORMER));

    let free_cities = sim
        .execute(CITY_STATE, Command::EndTurn)
        .unwrap()
        .next_player
        .unwrap();
    assert_eq!(
        sim.game.players.get(free_cities).unwrap().kind,
        PlayerKind::FreeCities
    );
    let report = sim.execute(free_cities, Command::EndTurn).unwrap();

    assert_eq!(sim.game.turn, opening_turn + 1);
    assert_eq!(report.next_player, Some(FORMER));
    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), Some(FORMER));
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, BORDER);

    configuration_fixture::repair(&mut sim, FORMER);
    sim.execute(
        FORMER,
        Command::SetProduction {
            city: former_city,
            production: Production::Unit(UnitKind::Scout.into()),
        },
    )
    .unwrap();
    let report = sim.execute(FORMER, Command::EndTurn).unwrap();

    assert_eq!(sim.game.turn, opening_turn + 1);
    assert_eq!(report.next_player, Some(RIVAL));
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
                city: Some(host),
                established_turn: sim.game.turn,
                ..Governor::new(GovernorKind::Amani)
            });
        }
        let warrior = unit(&mut sim.game, FORMER, UnitKind::Warrior, BORDER);
        assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), Some(FORMER));
        sim.game.phase =
            c6_sim::model::Phase::WorldCongress(c6_sim::congress::VotingSession::Regular);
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
            congress::Command::Vote {
                agenda: 0,
                side: Side::B,
                target: Target::Governor(GovernorKind::Amani),
                votes: 1,
            },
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
