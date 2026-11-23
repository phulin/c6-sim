use super::*;
use crate::{
    Simulator,
    civilization::CivilizationSelection,
    diplomacy::{DiplomaticMission, diplomatic_visibility, directed_key},
    model::Player,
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

fn setup(rules: &Ruleset, config: GameConfig) -> Game {
    let roster = [
        CivilizationSelection {
            civilization: "america".into(),
            leader: "teddy_roosevelt".into(),
        },
        CivilizationSelection {
            civilization: "japan".into(),
            leader: "hojo_tokimune".into(),
        },
    ];
    new_game_with_roster(rules, config, &roster).unwrap()
}

#[test]
fn ancient_setup_samples_majors_after_first_impressions() {
    let rules = Ruleset::stock();
    let game = setup(&rules, config());
    assert_eq!(hidden_agenda(&game, TEDDY), Some(Populous));
    assert_eq!(hidden_agenda(&game, HOJO), Some(Exploitative));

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
    assert_eq!(game.rng.gameplay, checkpoint.rng.gameplay);
}

#[test]
fn preferences_weight_in_place_without_an_extra_roll() {
    for (leader, preferred, bound) in [
        ("peter", Sycophant, 21),
        ("catherine_de_medici", Gossip, 22),
        ("gandhi", Populous, 23),
        ("ludwig_ii", WonderAdvocate, 28),
        ("jayavarman_vii", Sympathizer, 21),
    ] {
        let weights = weights(preferences(leader));
        assert_eq!(weights.iter().sum::<u32>(), bound);
        for (agenda, weight) in ANCIENT_POOL.iter().copied().zip(weights) {
            assert_eq!(weight, if agenda == preferred { bound - 19 } else { 1 });
        }
    }

    let mut rng = Rng::stock_gameplay(593_443_712);
    let weights = weights(preferences("gandhi"));
    assert_eq!(select(&mut rng, &weights, &[]), Some(Populous));
    assert_eq!(rng.state, 2_561_508_793);
    assert_eq!(weights[11], 4);
    assert_eq!(super::weights(preferences("teddy_roosevelt")), [1; 20]);
}

#[test]
fn exclusivity_rejects_after_drawing_and_falls_back_in_pool_order() {
    let mut rng = Rng::stock_gameplay(2);
    let hojo = historical_agenda("hojo_tokimune").unwrap();
    assert_eq!(
        select(&mut rng, &[1; 20], hojo.ancient_exclusions()),
        Some(FunLoving)
    );
    assert_eq!(rng.state, 1_495_354_192);

    let mut rng = Rng::stock_gameplay(3);
    let catherine = historical_agenda("catherine_de_medici").unwrap();
    assert_eq!(
        select(
            &mut rng,
            &weights(preferences("catherine_de_medici")),
            catherine.ancient_exclusions(),
        ),
        Some(Devout)
    );
    assert_eq!(rng.state, 465_823_161);

    // Five consecutive City-State Protector tickets leave Frederick with Civilized.
    let mut rng = Rng::stock_gameplay(2_711_817);
    let frederick = historical_agenda("frederick_barbarossa").unwrap();
    assert_eq!(
        select(&mut rng, &[1; 20], frederick.ancient_exclusions()),
        Some(Civilized)
    );
    assert_eq!(rng.state, 75_120_154);

    // The fallback skips both zero-weight and excluded entries.
    let mut weights = [1; 20];
    weights[0] = 0;
    let mut rng = Rng::stock_gameplay(2_711_817);
    assert_eq!(select(&mut rng, &weights, &[Civilized]), Some(Devout));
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
    game.players.get_mut(TEDDY).unwrap().leader = "hojo_tokimune".into();
    game.systems.diplomacy.hidden_agendas.clear();
    game.rng.gameplay = Rng::stock_gameplay(507);
    initialize(&mut game);
    for major in [TEDDY, HOJO] {
        assert_eq!(hidden_agenda(&game, major), Some(Exploitative));
    }
    assert_eq!(hidden_agenda(&game, dead), None);
    assert_eq!(hidden_agenda(&game, city_state), None);
    assert_eq!(game.rng.gameplay.state, 1_273_226_353);

    let later = setup(
        &rules,
        GameConfig {
            start_era: StartEra::Classical,
            ..config()
        },
    );
    assert!(later.systems.diplomacy.hidden_agendas.is_empty());
    let mut same = later.clone();
    initialize(&mut same);
    assert_eq!(later.rng, same.rng);
}

#[test]
fn disclosure_requires_contact_and_directional_open_access() {
    let rules = Ruleset::stock();
    let mut game = setup(&rules, config());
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
    assert_eq!(own.historical, historical_agenda("teddy_roosevelt"));
    assert_eq!(own.hidden, Some(Populous));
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
            historical: historical_agenda("hojo_tokimune"),
            hidden: None,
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
        None
    );

    game.players
        .get_mut(TEDDY)
        .unwrap()
        .technologies
        .insert("printing".into());
    assert_eq!(diplomatic_visibility(&game, TEDDY, HOJO), 2);
    assert_eq!(
        PlayerView::new(&rules, &game)
            .unwrap()
            .diplomatic_agendas(HOJO)
            .unwrap()
            .hidden,
        Some(Exploitative)
    );
    game.active_player = HOJO;
    assert_eq!(
        PlayerView::new(&rules, &game)
            .unwrap()
            .diplomatic_agendas(TEDDY)
            .unwrap()
            .hidden,
        None
    );

    game.players.get_mut(TEDDY).unwrap().kind = PlayerKind::CityState;
    assert!(validate(&game).is_ok());
    assert_eq!(hidden_agenda(&game, TEDDY), Some(Populous));
    assert_eq!(
        PlayerView::new(&rules, &game)
            .unwrap()
            .diplomatic_agendas(TEDDY),
        None
    );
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
    let mut malformed = legacy.clone();
    malformed["game"]["systems"]["diplomacy"]["hidden_agendas"]["999"] =
        serde_json::to_value(Populous).unwrap();
    let error = Simulator::from_snapshot_json(rules.clone(), &malformed.to_string())
        .err()
        .unwrap();
    assert!(format!("{error:?}").contains("invalid Hidden Agenda owner"));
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
            historical: historical_agenda("teddy_roosevelt"),
            hidden: None,
        })
    );
}

#[test]
fn catalog_identifies_every_stock_leader() {
    for leader in Ruleset::stock().leaders.keys() {
        assert!(
            historical_agenda(leader).is_some(),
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
