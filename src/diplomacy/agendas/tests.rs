use super::*;
use crate::model::CivilizationKind;
use crate::model::LeaderKind;
use crate::research::{ResearchKey, membership::TechnologyId};
use crate::{
    Simulator,
    civilization::CivilizationSelection,
    diplomacy::{Alliance, AllianceKind, DiplomaticMission, diplomatic_visibility, directed_key},
    model::{Diplomacy, Player},
    player_view::PlayerView,
    rules::Ruleset,
    setup::{GameConfig, StartEra, new_game_with_roster},
};
use std::sync::Arc;

const TEDDY: PlayerId = PlayerId(0);
const HOJO: PlayerId = PlayerId(1);

fn config() -> GameConfig {
    GameConfig {
        // Empty picker leaves this seed at the start of the native Future Era trace.
        seed: 899_892_879,
        width: 24,
        height: 16,
        major_players: 2,
        city_states: 0,
        city_state_pool: Some(Vec::new()),
        barbarians: false,
        tribal_villages: false,
        ..GameConfig::default()
    }
}

fn select_ancient(
    rng: &mut Rng,
    weights: &[u32],
    exclusions: &[HiddenAgenda],
) -> Option<HiddenAgenda> {
    select(
        rng,
        ANCIENT_POOL,
        weights,
        |agenda| !exclusions.contains(&agenda),
        |_| false,
    )
}

fn open(agenda: HiddenAgenda) -> HiddenAgendaAssignment {
    HiddenAgendaAssignment {
        agenda,
        visibility: AgendaVisibility::Open,
    }
}

fn secret(agenda: HiddenAgenda) -> HiddenAgendaAssignment {
    HiddenAgendaAssignment {
        agenda,
        visibility: AgendaVisibility::Secret,
    }
}

fn setup(rules: &Ruleset, config: GameConfig) -> Game {
    let roster = [
        CivilizationSelection {
            civilization: CivilizationKind::America,
            leader: LeaderKind::TeddyRoosevelt,
        },
        CivilizationSelection {
            civilization: CivilizationKind::Japan,
            leader: LeaderKind::HojoTokimune,
        },
    ];
    new_game_with_roster(rules, config, &roster).unwrap()
}

#[test]
fn ancient_setup_samples_majors_after_first_impressions() {
    let rules = Ruleset::stock();
    let game = setup(&rules, config());
    assert_eq!(hidden_agendas(&game, TEDDY), &[open(Populous)]);
    assert_eq!(hidden_agendas(&game, HOJO), &[open(Exploitative)]);

    let mut checkpoint = game.clone();
    checkpoint.systems.diplomacy.hidden_agendas.clear();
    checkpoint.rng.gameplay = Rng::stock_gameplay(593_443_712);
    let streams = checkpoint.rng.clone();
    initialize(&mut checkpoint);
    assert_eq!(checkpoint.rng.gameplay.state, 1_186_364_926);
    assert_eq!(checkpoint.rng.map, streams.map);
    assert_eq!(checkpoint.rng.policy, streams.policy);
    assert_eq!(
        checkpoint.systems.diplomacy.hidden_agendas,
        game.systems.diplomacy.hidden_agendas
    );
    for bound in [3, 3, 3, 3, 6, 3, 4, 4, 5] {
        checkpoint.rng.gameplay.below(bound).unwrap();
    }
    let named_volcanoes = game
        .systems
        .environment
        .volcano_sites
        .iter()
        .flatten()
        .filter(|site| site.name_ordinal.is_some())
        .count();
    for _ in 0..game.systems.geography.river_names.len() + named_volcanoes {
        checkpoint.rng.gameplay.next_u64();
    }
    assert_eq!(game.rng.gameplay, checkpoint.rng.gameplay);
}

#[test]
fn preferences_weight_in_place_without_an_extra_roll() {
    for (leader, preferred, bound) in [
        (LeaderKind::Peter, Sycophant, 21),
        (LeaderKind::CatherineDeMedici, Gossip, 22),
        (LeaderKind::Gandhi, Populous, 23),
        (LeaderKind::LudwigIi, WonderAdvocate, 28),
        (LeaderKind::JayavarmanVii, Sympathizer, 21),
    ] {
        let weights = weights(ANCIENT_POOL, preferences(Some(leader)));
        assert_eq!(weights.iter().sum::<u32>(), bound);
        for (agenda, weight) in ANCIENT_POOL.iter().copied().zip(weights) {
            assert_eq!(weight, if agenda == preferred { bound - 19 } else { 1 });
        }
    }

    assert_eq!(
        weights(
            NATIONALISM_POOL,
            preferences(Some(LeaderKind::RoughRiderTeddy))
        ),
        [1; 29]
    );
    let later_gandhi = weights(NATIONALISM_POOL, preferences(Some(LeaderKind::Gandhi)));
    assert_eq!(later_gandhi.iter().sum::<u32>(), 270);
    assert_eq!(
        NATIONALISM_POOL
            .iter()
            .copied()
            .zip(later_gandhi)
            .filter(|&(_, weight)| weight > 1)
            .collect::<Vec<_>>(),
        [(NukeLover, 189), (Populous, 54)]
    );

    let mut rng = Rng::stock_gameplay(593_443_712);
    let weights = weights(ANCIENT_POOL, preferences(Some(LeaderKind::Gandhi)));
    assert_eq!(select_ancient(&mut rng, &weights, &[]), Some(Populous));
    assert_eq!(rng.state, 2_561_508_793);
    assert_eq!(weights[11], 4);
    assert_eq!(
        super::weights(ANCIENT_POOL, preferences(Some(LeaderKind::TeddyRoosevelt))),
        [1; 20]
    );
}

#[test]
fn exclusivity_rejects_after_drawing_and_falls_back_in_pool_order() {
    let mut rng = Rng::stock_gameplay(2);
    let hojo = historical_agenda(LeaderKind::HojoTokimune);
    assert_eq!(
        select_ancient(&mut rng, &[1; 20], hojo.exclusions()),
        Some(FunLoving)
    );
    assert_eq!(rng.state, 1_495_354_192);

    let mut rng = Rng::stock_gameplay(3);
    let catherine = historical_agenda(LeaderKind::CatherineDeMedici);
    assert_eq!(
        select_ancient(
            &mut rng,
            &weights(
                ANCIENT_POOL,
                preferences(Some(LeaderKind::CatherineDeMedici))
            ),
            catherine.exclusions(),
        ),
        Some(Devout)
    );
    assert_eq!(rng.state, 465_823_161);

    // Five consecutive City-State Protector tickets leave Frederick with Civilized.
    let mut rng = Rng::stock_gameplay(2_711_817);
    let frederick = historical_agenda(LeaderKind::FrederickBarbarossa);
    assert_eq!(
        select_ancient(&mut rng, &[1; 20], frederick.exclusions()),
        Some(Civilized)
    );
    assert_eq!(rng.state, 75_120_154);

    // The fallback skips both zero-weight and excluded entries.
    let mut weights = [1; 20];
    weights[0] = 0;
    let mut rng = Rng::stock_gameplay(2_711_817);
    assert_eq!(
        select_ancient(&mut rng, &weights, &[Civilized]),
        Some(Devout)
    );
    assert_eq!(rng.state, 75_120_154);
}

#[test]
fn assignment_skips_non_majors_and_does_not_cap_duplicates() {
    let rules = Ruleset::stock();
    let mut game = setup(&rules, config());
    let dead = game.players.insert(Player {
        kind: PlayerKind::Major,
        ..Player::default()
    });
    let city_state = game.players.insert(Player {
        alive: true,
        kind: PlayerKind::CityState,
        ..Player::default()
    });
    let third_major = game.players.insert(Player {
        alive: true,
        kind: PlayerKind::Major,
        leader: Some(LeaderKind::HojoTokimune),
        ..Player::default()
    });
    game.players.get_mut(TEDDY).unwrap().leader = Some(LeaderKind::HojoTokimune);
    game.systems.diplomacy.hidden_agendas.clear();
    game.rng.gameplay = Rng::stock_gameplay(2_422);
    initialize(&mut game);
    for major in [TEDDY, HOJO, third_major] {
        assert_eq!(hidden_agendas(&game, major), &[open(Exploitative)]);
    }
    assert!(hidden_agendas(&game, dead).is_empty());
    assert!(hidden_agendas(&game, city_state).is_empty());
    assert_eq!(game.rng.gameplay.state, 1_285_259_341);
}

#[test]
fn disclosure_requires_contact_and_directional_open_access() {
    let rules = Ruleset::stock();
    let mut game = setup(&rules, config());
    game.systems
        .diplomacy
        .hidden_agendas
        .get_mut(&HOJO)
        .unwrap()
        .push(CityStateAlly, AgendaVisibility::Secret);
    for (_, player) in game.players.iter_mut() {
        player.met.clear();
    }
    let city_state = game.players.insert(Player {
        alive: true,
        kind: PlayerKind::CityState,
        ..Player::default()
    });

    let own = PlayerView::new(&rules, &game)
        .unwrap()
        .diplomatic_agendas(TEDDY)
        .unwrap();
    assert_eq!(
        own.historical,
        Some(historical_agenda(LeaderKind::TeddyRoosevelt))
    );
    assert_eq!(own.hidden, vec![open(Populous)]);
    assert_eq!(
        PlayerView::new(&rules, &game)
            .unwrap()
            .diplomatic_agendas(HOJO),
        None
    );

    game.players
        .get_mut(TEDDY)
        .unwrap()
        .met
        .extend([HOJO, city_state]);
    game.players.get_mut(HOJO).unwrap().met.insert(TEDDY);
    let view = PlayerView::new(&rules, &game).unwrap();
    assert_eq!(view.diplomatic_agendas(city_state), None);
    assert_eq!(
        view.diplomatic_agendas(HOJO),
        Some(LeaderAgendas {
            historical: Some(historical_agenda(LeaderKind::HojoTokimune)),
            hidden: Vec::new(),
        })
    );

    game.systems.diplomacy.missions.insert(
        directed_key(TEDDY, HOJO),
        DiplomaticMission {
            from: TEDDY,
            to: HOJO,
            embassy: false,
        },
    );
    assert_eq!(diplomatic_visibility(&game, TEDDY, HOJO), 1);
    assert_eq!(
        PlayerView::new(&rules, &game)
            .unwrap()
            .diplomatic_agendas(HOJO)
            .unwrap()
            .hidden,
        Vec::new()
    );

    game.players
        .get_mut(TEDDY)
        .unwrap()
        .technologies
        .insert(TechnologyId::Printing);
    assert_eq!(diplomatic_visibility(&game, TEDDY, HOJO), 2);
    assert_eq!(
        PlayerView::new(&rules, &game)
            .unwrap()
            .diplomatic_agendas(HOJO)
            .unwrap()
            .hidden,
        vec![open(Exploitative)]
    );
    game.systems.diplomacy.alliances.insert(
        Diplomacy::key(TEDDY, HOJO),
        Alliance {
            a: TEDDY,
            b: HOJO,
            kind: AllianceKind::Research,
            experience: 0,
            until: game.turn + 30,
            boost_elapsed: 0,
        },
    );
    assert_eq!(diplomatic_visibility(&game, TEDDY, HOJO), 3);
    assert_eq!(
        PlayerView::new(&rules, &game)
            .unwrap()
            .diplomatic_agendas(HOJO)
            .unwrap()
            .hidden,
        vec![open(Exploitative), secret(CityStateAlly)]
    );

    game.active_player = HOJO;
    assert_eq!(
        PlayerView::new(&rules, &game)
            .unwrap()
            .diplomatic_agendas(TEDDY)
            .unwrap()
            .hidden,
        Vec::new()
    );

    assert_eq!(
        PlayerView::new(&rules, &game)
            .unwrap()
            .diplomatic_agendas(HOJO)
            .unwrap()
            .hidden,
        vec![open(Exploitative), secret(CityStateAlly)]
    );

    game.players.get_mut(TEDDY).unwrap().kind = PlayerKind::CityState;
    assert!(validate(&game).is_ok());
    assert_eq!(hidden_agendas(&game, TEDDY), &[open(Populous)]);
    assert_eq!(
        PlayerView::new(&rules, &game)
            .unwrap()
            .diplomatic_agendas(TEDDY),
        None
    );
}

#[test]
fn nationalism_does_not_reroll_a_duplicate_but_retries_conflicting_agendas() {
    let rules = Ruleset::stock();
    for (seed, expected, rng_state) in [
        // Exploitative is already assigned, so its ticket goes straight to fallback.
        (2, AirPower, 2_207_042_835),
        // Environmentalist conflicts with Exploitative. The next ticket is Great White Fleet.
        (16, GreatWhiteFleet, 4_261_788_942),
    ] {
        let mut game = setup(&rules, config());
        game.players
            .get_mut(HOJO)
            .unwrap()
            .civics
            .insert(NATIONALISM.into());
        game.rng.gameplay = Rng::stock_gameplay(seed);
        on_civic_completed(&mut game, HOJO, NATIONALISM);
        assert_eq!(
            hidden_agendas(&game, HOJO),
            &[open(Exploitative), secret(expected)]
        );
        assert_eq!(game.rng.gameplay.state, rng_state);
    }
}

#[test]
fn nationalism_prefilters_caps_and_obsolete_religion_before_weighting() {
    let rules = Ruleset::stock();
    let mut game = setup(&rules, config());
    let owner = game.players.insert(Player {
        kind: PlayerKind::Major,
        ..Player::default()
    });
    let state = &mut game.systems.diplomacy;
    state
        .hidden_agendas
        .get_mut(&TEDDY)
        .unwrap()
        .push(NukeLover, AgendaVisibility::Secret);
    state
        .hidden_agendas
        .entry(owner)
        .or_default()
        .push(NukeLover, AgendaVisibility::Secret);

    // The second assignment belongs to a defeated major.
    assert!(!available_in_nationalism_pool(&game, NukeLover));
    let pool: Vec<_> = NATIONALISM_POOL
        .iter()
        .copied()
        .filter(|&agenda| available_in_nationalism_pool(&game, agenda))
        .collect();
    let weight = weights(&pool, preferences(Some(LeaderKind::Gandhi)));
    let populous = pool.iter().position(|&agenda| agenda == Populous).unwrap();
    assert_eq!(weight[populous], 6);

    // A late World Era in an Ancient Start leaves these choices available.
    game.world.era = Era::Information;
    assert!(available_in_nationalism_pool(&game, Intolerant));
    assert!(available_in_nationalism_pool(&game, Zealot));
    game.world.start_era = StartEra::Industrial;
    assert!(!available_in_nationalism_pool(&game, Intolerant));
    assert!(!available_in_nationalism_pool(&game, Zealot));
}

#[test]
fn nationalism_completion_assigns_only_the_completing_major() {
    use crate::engine::{Command, GameEvent, emit_game_event, grant_research};

    let rules = Arc::new(Ruleset::stock());
    let mut simulator = Simulator::new(rules.clone(), setup(&rules, config())).unwrap();
    let before = simulator.game.rng.clone();

    fn settle(simulator: &mut Simulator) {
        let wait = simulator
            .player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .find(|command| matches!(command, Command::SkipUnit { .. } | Command::WakeUnit { .. }))
            .expect("an opening unit can wait or wake");
        simulator.execute(TEDDY, wait).unwrap();
    }

    assert!(
        grant_research(
            &rules,
            &mut simulator.game,
            HOJO,
            &ResearchKey::Technology(TechnologyId::Steel),
            false
        )
        .unwrap()
    );
    settle(&mut simulator);
    assert_eq!(simulator.game.rng, before);
    assert_eq!(hidden_agendas(&simulator.game, HOJO), &[open(Exploitative)]);

    assert!(grant_research(&rules, &mut simulator.game, HOJO, &NATIONALISM.into(), true).unwrap());
    settle(&mut simulator);
    let assignment = hidden_agendas(&simulator.game, HOJO);
    assert_eq!(assignment.len(), 2);
    assert_eq!(assignment[0], open(Exploitative));
    assert_eq!(assignment[1].visibility, AgendaVisibility::Secret);
    assert_eq!(hidden_agendas(&simulator.game, TEDDY), &[open(Populous)]);
    assert_ne!(simulator.game.rng.gameplay, before.gameplay);
    assert_eq!(simulator.game.rng.map, before.map);
    assert_eq!(simulator.game.rng.policy, before.policy);

    let checkpoint = simulator.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(rules.clone(), &checkpoint).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), checkpoint);
    assert!(!grant_research(&rules, &mut restored.game, HOJO, &NATIONALISM.into(), true).unwrap());
    let rng = restored.game.rng.clone();
    emit_game_event(
        &mut restored.game,
        GameEvent::ResearchCompleted {
            actor: HOJO,
            key: NATIONALISM.into(),
            civic: true,
        },
    );
    // Re-dispatching the same completion leaves the assignment and stream alone.
    settle(&mut restored);
    assert_eq!(restored.game.rng, rng);
    assert_eq!(hidden_agendas(&restored.game, HOJO), assignment);
}

#[test]
fn later_starts_assign_hidden_agendas_from_seeded_civics() {
    let rules = Ruleset::stock();
    for (era, grant_nationalism) in [
        (StartEra::Classical, false),
        (StartEra::Industrial, false),
        (StartEra::Modern, true),
        (StartEra::Atomic, true),
        (StartEra::Information, true),
    ] {
        let mut game = setup(
            &rules,
            GameConfig {
                start_era: era,
                ..config()
            },
        );
        for actor in [TEDDY, HOJO] {
            let player = game.players.get(actor).unwrap();
            let assignments = hidden_agendas(&game, actor);
            assert_eq!(player.civics.contains(&NATIONALISM), grant_nationalism);
            assert_eq!(assignments.len(), 1 + usize::from(grant_nationalism));
            assert_eq!(assignments[0].visibility, AgendaVisibility::Open);
            if grant_nationalism {
                assert_eq!(assignments[1].visibility, AgendaVisibility::Secret);
                let expected = if actor == TEDDY { FunLoving } else { Gossip };
                assert_eq!(assignments[1].agenda, expected);
            }
        }
        let rng = game.rng.clone();
        initialize(&mut game);
        assert_eq!(game.rng, rng);
    }
}

#[test]
fn snapshot_preserves_assignment_and_legacy_snapshots_do_not_reroll() {
    let rules = Arc::new(Ruleset::stock());
    let game = setup(&rules, config());
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.game.rng, sim.game.rng);
    assert_eq!(
        restored.player_view().unwrap().diplomatic_agendas(TEDDY),
        sim.player_view().unwrap().diplomatic_agendas(TEDDY)
    );

    let mut legacy: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(
        legacy["game"]["systems"]["diplomacy"]["hidden_agendas"]["0"],
        "AGENDA_POPULOUS"
    );
    let mut malformed = legacy.clone();
    malformed["game"]["systems"]["diplomacy"]["hidden_agendas"]["999"] =
        serde_json::to_value(Populous).unwrap();
    let error = Simulator::from_snapshot_json(rules.clone(), &malformed.to_string())
        .err()
        .unwrap();
    assert!(format!("{error:?}").contains("invalid Hidden Agenda owner"));
    malformed = legacy.clone();
    malformed["game"]["systems"]["diplomacy"]["hidden_agendas"]["0"] =
        serde_json::to_value([open(Populous), secret(Populous)]).unwrap();
    let error = Simulator::from_snapshot_json(rules.clone(), &malformed.to_string())
        .err()
        .unwrap();
    assert!(format!("{error:?}").contains("invalid Hidden Agenda assignments"));

    legacy["game"]["systems"]["diplomacy"]
        .as_object_mut()
        .unwrap()
        .remove("hidden_agendas")
        .unwrap();
    let legacy = Simulator::from_snapshot_json(rules, &legacy.to_string()).unwrap();
    assert_eq!(legacy.game.rng, sim.game.rng);
    assert_eq!(
        legacy.player_view().unwrap().diplomatic_agendas(TEDDY),
        Some(LeaderAgendas {
            historical: Some(historical_agenda(LeaderKind::TeddyRoosevelt)),
            hidden: Vec::new(),
        })
    );
}

#[test]
fn catalog_identifies_every_stock_leader() {
    for leader in Ruleset::stock().leaders.keys() {
        assert!(
            !historical_agenda(leader).name().is_empty(),
            "missing agenda for {leader}"
        );
    }
    assert_eq!(
        serde_json::to_value(HeavyIndustry).unwrap(),
        "AGENDA_INDUSTRIALIST"
    );
    assert_eq!(HeavyIndustry.name(), "Heavy Industry");
    assert_eq!(
        serde_json::to_value(HistoricalAgenda::PatronOfTheArts).unwrap(),
        "AGENDA_GREAT_PERSON_OBSESSED"
    );
    assert_eq!(
        HistoricalAgenda::PatronOfTheArts.name(),
        "Patron of the Arts"
    );
}
