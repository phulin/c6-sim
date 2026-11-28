use super::*;
use crate::research::membership::TechnologyId;
use crate::model::UnitKind;
use crate::{
    Command, Simulator, culture,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const C: PlayerId = PlayerId(2);
const D: PlayerId = PlayerId(3);

fn fixture(
    players: u32,
    conditions: impl IntoIterator<Item = VictoryKind>,
) -> (Arc<Ruleset>, Game) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: players,
            city_states: 0,
            barbarians: false,
            victory_conditions: VictoryConditions::from_enabled(conditions),
            ..Default::default()
        },
    )
    .unwrap();
    (rules, game)
}

fn meet(game: &mut Game, a: PlayerId, b: PlayerId) {
    game.players.get_mut(a).unwrap().met.insert(b);
    game.players.get_mut(b).unwrap().met.insert(a);
}

fn lifetime_culture(game: &mut Game, player: PlayerId, domestic: i64) {
    game.systems
        .culture
        .remaining_domestic_tourists
        .remove(&player);
    game.systems
        .culture
        .lifetime_culture
        .insert(player, (domestic * 10_000).into());
}

fn visits(game: &mut Game, member: PlayerId, source: PlayerId, count: i64) {
    game.systems
        .culture
        .visiting_tourists_by_origin
        .get_or_insert_default()
        .entry(member)
        .or_default()
        .insert(source, count);
}

fn register(game: &mut Game) {
    game.world.stock_activation_victory = None;
    initialize_stock_activation_victory(game);
}

fn activate(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Option<(PlayerId, VictoryKind)> {
    match stock_victory_at_activation(rules, game, actor) {
        Some(StockActivationResult::Victory(victory)) => Some((victory.player, victory.kind)),
        Some(StockActivationResult::TimeDefeat) => panic!("unexpected Time Defeat"),
        None => None,
    }
}

fn culture_winner(rules: &Ruleset, game: &Game) -> Option<PlayerId> {
    victories(rules, game)
        .into_iter()
        .find(|victory| victory.kind == VictoryKind::Culture)
        .map(|victory| victory.player)
}

#[test]
fn stock_uses_member_tourists_unmet_rivals_and_strict_comparisons() {
    let (rules, mut game) = fixture(4, [VictoryKind::Culture]);
    for player in [A, B] {
        game.players.get_mut(player).unwrap().team = Some(7);
    }
    meet(&mut game, A, B);
    meet(&mut game, B, C);
    visits(&mut game, A, B, 3);
    visits(&mut game, B, C, 3);
    lifetime_culture(&mut game, C, 5);
    lifetime_culture(&mut game, D, 4);
    assert_eq!(culture::visiting_tourists(&game, A), 3);
    assert_eq!(culture_winner(&rules, &game), None);

    game.systems
        .culture
        .cultural_dominance
        .insert(B, [C].into());
    lifetime_culture(&mut game, D, 3);
    assert!(culture::culturally_dominates(&game, B, C));
    assert_eq!(culture_winner(&rules, &game), None);

    // Only B now clears both opposing civilizations, including unmet D.
    visits(&mut game, A, B, 0);
    lifetime_culture(&mut game, D, 2);
    assert_eq!(culture_winner(&rules, &game), Some(A));
    game.players.get_mut(C).unwrap().alive = false;
    assert_eq!(culture::visiting_tourists(&game, B), 0);
    assert_eq!(culture_winner(&rules, &game), None);
    game.players.get_mut(C).unwrap().alive = true;
    assert_eq!(culture_winner(&rules, &game), Some(A));
}

#[test]
fn removing_the_last_blocker_uses_cached_comparisons_even_when_a_live_count_changed() {
    let (rules, mut game) = fixture(4, [VictoryKind::Culture]);
    meet(&mut game, A, B);
    visits(&mut game, A, B, 2);
    lifetime_culture(&mut game, B, 3);
    lifetime_culture(&mut game, C, 1);
    lifetime_culture(&mut game, D, 3);
    register(&mut game);

    lifetime_culture(&mut game, B, 20);
    crate::lifecycle::eliminate_player(&rules, &mut game, D);
    assert_eq!(culture_winner(&rules, &game), None);
    let victory = take_pending_stock_victory(&mut game).unwrap();
    assert_eq!((victory.player, victory.kind), (A, VictoryKind::Culture));
}

#[test]
fn fresh_callbacks_use_score_then_culture_then_diplomacy_in_team_registration_order() {
    for (score_seat, expected) in [(A, VictoryKind::Score), (B, VictoryKind::Culture)] {
        let (rules, mut game) = fixture(
            2,
            [
                VictoryKind::Culture,
                VictoryKind::Diplomacy,
                VictoryKind::Score,
            ],
        );
        game.turn = game.world.finite_turn_limit().unwrap().get();
        game.players.get_mut(score_seat).unwrap().era_score = 100;
        meet(&mut game, A, B);
        visits(&mut game, A, B, 2);
        lifetime_culture(&mut game, B, 2);
        game.players.get_mut(A).unwrap().diplomatic_victory_points = 20;

        assert_eq!(activate(&rules, &mut game, A), Some((A, expected)));
    }
}

#[test]
fn a_recreated_leaf_follows_older_diplomatic_callbacks_and_survives_reload() {
    let (rules, mut game) = fixture(4, [VictoryKind::Culture, VictoryKind::Diplomacy]);
    meet(&mut game, A, B);
    visits(&mut game, A, B, 2);
    lifetime_culture(&mut game, B, 4);
    lifetime_culture(&mut game, C, 1);
    register(&mut game);

    crate::lifecycle::eliminate_player(&rules, &mut game, D);
    assert!(take_pending_stock_victory(&mut game).is_none());
    lifetime_culture(&mut game, D, 3);
    game.players.get_mut(D).unwrap().alive = true;
    retest_victory_after_player_change(&mut game, D);
    assert!(take_pending_stock_victory(&mut game).is_none());
    lifetime_culture(&mut game, B, 2);
    lifetime_culture(&mut game, D, 1);
    game.players.get_mut(A).unwrap().diplomatic_victory_points = 20;

    let sim = Simulator::new(rules.clone(), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);

    assert_eq!(culture_winner(&rules, &restored.game), Some(A));
    assert_eq!(
        activate(&rules, &mut restored.game, A),
        Some((A, VictoryKind::Diplomacy))
    );
}

fn city_with_faith(game: &mut Game, player: PlayerId, faith: Option<ReligionId>) {
    let city = game.cities.insert(City {
        founder: player,
        owner: player,
        population: 1,
        religion_followers: faith.into_iter().map(|id| (id, 1)).collect(),
        ..City::default()
    });
    game.players.get_mut(player).unwrap().cities.push(city);
}

#[test]
fn rival_defeat_uses_the_first_living_collection_notification_across_teams() {
    for (tourism, religion, expected) in [
        (A, B, (A, VictoryKind::Culture)),
        (B, A, (A, VictoryKind::Religion)),
        (A, A, (A, VictoryKind::Culture)),
    ] {
        let (rules, mut game) = fixture(3, [VictoryKind::Culture, VictoryKind::Religion]);
        let origin = if tourism == A { B } else { A };
        meet(&mut game, tourism, origin);
        visits(&mut game, tourism, origin, 2);
        lifetime_culture(&mut game, origin, 2);
        lifetime_culture(&mut game, C, 3);
        let faith = game.world.religions.insert(Religion {
            founder: religion,
            ..Religion::default()
        });
        game.players.get_mut(religion).unwrap().religion = Some(faith);
        city_with_faith(&mut game, if religion == A { B } else { A }, Some(faith));
        city_with_faith(&mut game, C, None);
        game.world.religious_victory = None;
        initialize_religious_victory(&mut game);
        register(&mut game);

        crate::lifecycle::eliminate_player(&rules, &mut game, C);
        let victory = take_pending_stock_victory(&mut game).unwrap();
        assert_eq!((victory.player, victory.kind), expected);
    }
}

fn choose_opening_research(sim: &mut Simulator, actor: PlayerId) {
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: TechnologyId::Mining,
        },
    )
    .unwrap();
}

#[test]
fn same_turn_foreign_activation_keeps_settling_after_its_culture_victory_notification() {
    let (rules, game) = fixture(2, [VictoryKind::Culture]);
    let (free_cities, _) = crate::lifecycle::free_cities_recipient(&game).unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    choose_opening_research(&mut sim, A);
    assert_eq!(
        sim.execute(A, Command::EndTurn).unwrap().next_player,
        Some(B)
    );
    choose_opening_research(&mut sim, B);
    assert_eq!(
        sim.execute(B, Command::EndTurn).unwrap().next_player,
        Some(free_cities)
    );
    assert_eq!(
        sim.execute(free_cities, Command::EndTurn)
            .unwrap()
            .next_player,
        Some(A)
    );

    let settler = sim
        .game
        .players
        .get(B)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&unit| sim.game.units.get(unit).unwrap().kind == UnitKind::Settler)
        .unwrap();
    for unit in sim.game.players.get(B).unwrap().units.clone() {
        if unit != settler {
            crate::lifecycle::remove_unit(&sim.rules, &mut sim.game, unit);
        }
    }
    // Bankruptcy defeats a cityless major when it destroys the final unit.
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(UnitKind::Settler)
        .unwrap()
        .maintenance = 1_000;
    sim.game.players.get_mut(A).unwrap().gold.set_cents(10_000);
    sim.game.players.get_mut(B).unwrap().gold.set_cents(0);
    meet(&mut sim.game, A, B);
    lifetime_culture(&mut sim.game, B, 2);
    // A settles enough Tourism during this turn to cross the requirement.
    let threshold = culture::tourist_threshold(&sim.game);
    culture::accrue_tourism(&mut sim.game, A, B, 2 * threshold);
    assert_eq!(culture_winner(&sim.rules, &sim.game), Some(A));
    let report = sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (2, None));
    assert_eq!(sim.game.active_player, B);
    assert!(report.events.contains(&format!(
        "Bankruptcy disbanded unit {} for player {}",
        settler.0, B.0
    )));
    assert!(!sim.game.players.get(B).unwrap().alive);
    let victory = sim.game.world.winner.as_ref().unwrap();
    assert_eq!(
        (victory.player, victory.kind, victory.turn),
        (A, VictoryKind::Culture, 2)
    );

    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
}

#[test]
fn legacy_snapshot_starts_silent_and_requires_a_new_crossing() {
    let (rules, mut game) = fixture(2, [VictoryKind::Culture]);
    meet(&mut game, A, B);
    visits(&mut game, A, B, 2);
    lifetime_culture(&mut game, B, 2);
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let mut legacy: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    legacy["game"]["world"]
        .as_object_mut()
        .unwrap()
        .remove("stock_activation_victory");
    let mut sim = Simulator::from_snapshot_json(rules.clone(), &legacy.to_string()).unwrap();

    assert_eq!(activate(&rules, &mut sim.game, A), None);
    lifetime_culture(&mut sim.game, B, 4);
    assert_eq!(activate(&rules, &mut sim.game, B), None);
    lifetime_culture(&mut sim.game, B, 2);
    assert_eq!(
        activate(&rules, &mut sim.game, A),
        Some((A, VictoryKind::Culture))
    );
}

#[test]
fn migrating_a_diplomatic_cache_preserves_its_pending_crossing() {
    let (rules, mut game) = fixture(2, [VictoryKind::Culture, VictoryKind::Diplomacy]);
    for player in [A, B] {
        game.players.get_mut(player).unwrap().team = None;
    }
    game.players.get_mut(A).unwrap().diplomatic_victory_points = 20;
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let mut legacy: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let world = legacy["game"]["world"].as_object_mut().unwrap();
    world.remove("stock_activation_victory");
    world.insert(
        "diplomatic_victory".into(),
        serde_json::json!({
            "requirements": [
                { "team": { "Solo": 0 }, "satisfied": false },
                { "team": { "Solo": 1 }, "satisfied": false },
            ],
        }),
    );
    let mut sim = Simulator::from_snapshot_json(rules.clone(), &legacy.to_string()).unwrap();
    assert!(sim.game.world.diplomatic_victory.is_none());
    assert_eq!(
        activate(&rules, &mut sim.game, A),
        Some((A, VictoryKind::Diplomacy))
    );
}

#[test]
fn a_living_npc_teammate_preserves_registration_order_when_the_last_major_revives() {
    let (rules, mut game) = fixture(
        3,
        [
            VictoryKind::Culture,
            VictoryKind::Religion,
            VictoryKind::Diplomacy,
            VictoryKind::Score,
        ],
    );
    game.players.get_mut(A).unwrap().team = Some(7);
    game.players.insert(Player {
        team: Some(7),
        kind: PlayerKind::CityState,
        alive: true,
        ..Player::default()
    });
    game.world.religious_victory = None;
    initialize_religious_victory(&mut game);
    register(&mut game);

    game.players.get_mut(A).unwrap().alive = false;
    retest_victory_after_player_change(&mut game, A);
    assert!(
        game.world
            .religious_victory
            .as_ref()
            .unwrap()
            .requirements
            .iter()
            .any(|requirement| requirement.team == MajorTeam::Explicit(7))
    );
    assert!(take_pending_stock_victory(&mut game).is_none());

    game.players.get_mut(A).unwrap().alive = true;
    retest_victory_after_player_change(&mut game, A);
    game.turn = game.world.finite_turn_limit().unwrap().get();
    game.players.get_mut(A).unwrap().diplomatic_victory_points = 20;
    game.players.get_mut(B).unwrap().era_score = 100;
    assert_eq!(
        activate(&rules, &mut game, A),
        Some((A, VictoryKind::Diplomacy))
    );
}

#[test]
fn stock_activation_compares_zero_visitors_to_a_negative_domestic_balance() {
    let (rules, mut game) = fixture(2, [VictoryKind::Culture]);
    meet(&mut game, A, B);
    let balances = &mut game.systems.culture.remaining_domestic_tourists;
    balances.insert(A, 0);
    balances.insert(B, -1);
    assert_eq!(culture::visiting_tourists(&game, A), 0);
    assert_eq!(culture::domestic_tourists(&game, B), 0);
    assert_eq!(culture_winner(&rules, &game), Some(A));
    assert_eq!(
        activate(&rules, &mut game, A),
        Some((A, VictoryKind::Culture))
    );
}
