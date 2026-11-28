use super::*;
use crate::model::UnitKind;
use crate::{
    Simulator,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

fn fixture(major_players: u32) -> (Arc<Ruleset>, Game) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players,
            city_states: 0,
            barbarians: false,
            victory_conditions: VictoryConditions::from_enabled([VictoryKind::Religion]),
            ..GameConfig::default()
        },
    )
    .unwrap();
    (rules, game)
}

fn found_religion(game: &mut Game, founder: PlayerId) -> ReligionId {
    let faith = game.world.religions.insert(Religion {
        founder,
        ..Religion::default()
    });
    game.players.get_mut(founder).unwrap().religion = Some(faith);
    faith
}

fn city(game: &mut Game, owner: PlayerId, faith: Option<ReligionId>) -> CityId {
    let id = game.cities.insert(City {
        founder: owner,
        owner,
        population: 1,
        religion_followers: faith.into_iter().map(|religion| (religion, 1)).collect(),
        ..City::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(id);
    id
}

fn initialize(game: &mut Game) {
    game.world.religious_victory = None;
    initialize_religious_victory(game);
    game.world.stock_activation_victory = None;
    initialize_stock_activation_victory(game);
}

#[test]
fn teammates_can_satisfy_different_opponents_and_each_opponent_needs_one_majority_faith() {
    let (_, mut game) = fixture(4);
    let [founder, teammate, first, second] = [0, 1, 2, 3].map(PlayerId);
    for id in [founder, teammate] {
        game.players.get_mut(id).unwrap().team = Some(17);
    }
    let first_faith = found_religion(&mut game, founder);
    let second_faith = found_religion(&mut game, teammate);
    game.players.get_mut(founder).unwrap().alive = false;
    city(&mut game, first, Some(first_faith));
    let unconverted = city(&mut game, first, None);
    initialize(&mut game);
    assert_eq!(stock_religious_victor(&game), None);

    city(&mut game, second, Some(second_faith));
    retest_after_city_religion_changed(&mut game, second);
    assert!(take_pending_religious_victory(&mut game).is_none());
    game.cities
        .get_mut(unconverted)
        .unwrap()
        .religion_followers
        .insert(second_faith, 1);
    retest_after_city_religion_changed(&mut game, first);
    assert!(take_pending_religious_victory(&mut game).is_none());

    game.cities.get_mut(unconverted).unwrap().religion_followers = [(first_faith, 1)].into();
    retest_after_city_religion_changed(&mut game, first);
    assert_eq!(stock_religious_victor(&game), Some(teammate));
    assert_eq!(
        take_pending_religious_victory(&mut game).unwrap().player,
        teammate
    );
}

#[test]
fn opposing_defeat_prefers_registration_order_to_living_representative_order() {
    let (rules, mut game) = fixture(4);
    let [founder, other, teammate, blocker] = [0, 1, 2, 3].map(PlayerId);
    for id in [founder, teammate] {
        game.players.get_mut(id).unwrap().team = Some(91);
    }
    let first_faith = found_religion(&mut game, founder);
    let second_faith = found_religion(&mut game, other);
    city(&mut game, other, Some(first_faith));
    city(&mut game, teammate, Some(second_faith));
    initialize(&mut game);
    assert!(take_pending_religious_victory(&mut game).is_none());

    crate::lifecycle::eliminate_player(&rules, &mut game, founder);
    let mut legacy = game.clone();
    initialize(&mut legacy);
    crate::lifecycle::eliminate_player(&rules, &mut game, blocker);
    let result = take_pending_religious_victory(&mut game).unwrap();
    assert_eq!(
        (result.player, result.kind),
        (teammate, VictoryKind::Religion)
    );

    crate::lifecycle::eliminate_player(&rules, &mut legacy, blocker);
    assert_eq!(
        take_pending_religious_victory(&mut legacy).unwrap().player,
        other
    );
}

#[test]
fn revival_refreshes_a_new_teammate_branch_and_initializes_culled_roots_silently() {
    let (rules, mut game) = fixture(3);
    let [founder, teammate, other] = [0, 1, 2].map(PlayerId);
    for id in [founder, teammate] {
        game.players.get_mut(id).unwrap().team = Some(5);
    }
    let faith = found_religion(&mut game, founder);
    game.players.get_mut(teammate).unwrap().alive = false;
    let opponent_city = city(&mut game, other, None);
    initialize(&mut game);
    game.cities
        .get_mut(opponent_city)
        .unwrap()
        .religion_followers
        .insert(faith, 1);

    game.players.get_mut(teammate).unwrap().alive = true;
    retest_victory_after_player_change(&mut game, teammate);
    assert_eq!(
        take_pending_religious_victory(&mut game).unwrap().player,
        founder
    );

    crate::lifecycle::eliminate_player(&rules, &mut game, other);
    assert!(
        game.world
            .religious_victory
            .as_ref()
            .unwrap()
            .requirements
            .is_empty()
    );
    assert!(take_pending_religious_victory(&mut game).is_none());
    game.players.get_mut(other).unwrap().alive = true;
    retest_victory_after_player_change(&mut game, other);
    let [registered] = &game.world.religious_victory.as_ref().unwrap().requirements[..] else {
        panic!("only the revived team's requirement should register");
    };
    assert_eq!(registered.team, MajorTeam::Explicit(2));
    retest_after_city_religion_changed(&mut game, other);
    assert!(take_pending_religious_victory(&mut game).is_none());
}

#[test]
fn a_secular_follower_count_change_refreshes_only_the_current_owner() {
    let (_, mut game) = fixture(3);
    let [founder, first, second] = [0, 1, 2].map(PlayerId);
    let faith = found_religion(&mut game, founder);
    let first_city = city(&mut game, first, None);
    let second_city = city(&mut game, second, None);
    let secular_city = city(&mut game, second, None);
    city(&mut game, second, Some(faith));
    initialize(&mut game);
    for id in [first_city, second_city] {
        game.cities
            .get_mut(id)
            .unwrap()
            .religion_followers
            .insert(faith, 1);
    }
    game.cities.get_mut(secular_city).unwrap().population = 2;
    crate::religion::on_population_changed(&mut game, secular_city, 1);
    assert!(take_pending_religious_victory(&mut game).is_none());

    retest_after_city_religion_changed(&mut game, first);
    assert_eq!(
        take_pending_religious_victory(&mut game).unwrap().player,
        founder
    );
}

#[test]
fn stock_snapshot_load_rebuilds_legacy_requirements_silently_and_preserves_current_cache() {
    let (rules, game) = fixture(2);
    let sim = Simulator::new(Arc::clone(&rules), game).unwrap();
    let mut old: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    old["game"]["world"]
        .as_object_mut()
        .unwrap()
        .remove("religious_victory");
    let mut restored =
        Simulator::from_snapshot_json(Arc::clone(&rules), &serde_json::to_string(&old).unwrap())
            .unwrap();
    assert!(victory_after_action(&mut restored.game).is_none());
    assert_eq!(
        restored.snapshot_json().unwrap(),
        sim.snapshot_json().unwrap()
    );

    let state = restored.game.world.religious_victory.as_mut().unwrap();
    state.requirements[0]
        .members
        .get_mut(&PlayerId(0))
        .unwrap()
        .insert(PlayerId(1), true);
    let snapshot = restored.snapshot_json().unwrap();
    let mut saved = Simulator::from_snapshot_json(rules, &snapshot).unwrap();
    assert_eq!(saved.snapshot_json().unwrap(), snapshot);
    assert!(victory_after_action(&mut saved.game).is_none());
}

#[test]
fn a_conquistador_religion_copy_pulses_the_former_owners_unmodified_city() {
    let (rules, mut game) = fixture(3);
    let [founder, former, recipient] = [0, 1, 2].map(PlayerId);
    for id in [founder, recipient] {
        game.players.get_mut(id).unwrap().team = Some(11);
    }
    let founder_faith = found_religion(&mut game, founder);
    let receiving_faith = found_religion(&mut game, former);
    let target = city(&mut game, former, None);
    let center = PlotId(25);
    game.cities.get_mut(target).unwrap().plot = center;
    city(&mut game, recipient, Some(receiving_faith));
    initialize(&mut game);

    let state = game.cities.get_mut(target).unwrap();
    state.population = 4;
    state.religious_pressure.insert(founder_faith, 10_000);
    crate::religion::recompute_followers(state);
    let neighbor = game.board.neighbors(center)[0];
    game.units.insert(Unit {
        owner: former,
        kind: UnitKind::Conquistador,
        plot: neighbor,
        hp: 100,
        ..Unit::default()
    });
    crate::religion::prepare_stock_transfer_religion(&rules, &mut game, target, recipient);
    assert_eq!(
        crate::religion::majority(game.cities.get(target).unwrap()),
        Some(founder_faith)
    );
    assert_eq!(
        take_pending_religious_victory(&mut game).unwrap().player,
        founder
    );
}

#[test]
fn replacement_religion_is_secular_until_the_former_followers_are_recomputed() {
    let (rules, mut game) = fixture(3);
    let [founder, former, recipient] = [0, 1, 2].map(PlayerId);
    let faith = found_religion(&mut game, founder);
    let rival = found_religion(&mut game, recipient);
    let target = city(&mut game, former, Some(faith));
    city(&mut game, recipient, Some(faith));
    city(&mut game, former, Some(faith));
    let state = game.cities.get_mut(target).unwrap();
    state.population = 4;
    state.religion_followers = [(faith, 4), (rival, 0)].into();
    state.religious_pressure = [(faith, 10_000), (rival, 1)].into();
    state.religious_pressure_order = vec![rival, faith];
    state.religious_pressure_subunits = [(faith, 171)].into();
    state.religion_status = Some(CityReligionStatus {
        majority: Some(faith),
        secular_followers: Some(0),
        secular_pressure_subunits: 93,
        initiated: [faith, rival].into(),
    });
    let religion = &mut game.systems.religion;
    religion.secular_pressure.insert(target, 190);
    religion.last_majority.insert(target, faith);
    religion
        .fractional_pressure
        .insert(target, [(faith, 1)].into());
    initialize(&mut game);

    let mut snapshot =
        crate::religion::prepare_stock_transfer_religion(&rules, &mut game, target, recipient);
    game.players
        .get_mut(former)
        .unwrap()
        .cities
        .retain(|&id| id != target);
    game.players.get_mut(recipient).unwrap().cities.push(target);
    game.cities.get_mut(target).unwrap().owner = recipient;
    snapshot.begin_placement(&mut game, target);
    game.cities.get_mut(target).unwrap().population = 1;
    crate::religion::on_population_changed(&mut game, target, 0);

    let state = game.cities.get(target).unwrap();
    assert!(state.religion_followers.is_empty());
    assert!(state.religious_pressure.is_empty());
    assert!(state.religious_pressure_order.is_empty());
    assert!(state.religious_pressure_subunits.is_empty());
    let status = state.religion_status.as_ref().unwrap();
    assert_eq!(status.secular_followers, Some(1));
    assert_eq!(status.secular_pressure_subunits, 0);
    assert!(status.initiated.is_empty());
    assert_eq!(game.systems.religion.secular_pressure[&target], 50);
    assert!(!game.systems.religion.last_majority.contains_key(&target));
    assert!(
        !game
            .systems
            .religion
            .fractional_pressure
            .contains_key(&target)
    );
    assert!(take_pending_religious_victory(&mut game).is_none());

    snapshot.restore(&mut game, target, Some(3));

    let state = game.cities.get(target).unwrap();
    assert_eq!(state.population, 3);
    assert_eq!(state.religion_followers[&faith], 3);
    assert_eq!(state.religious_pressure[&faith], 10_000);
    assert_eq!(state.religious_pressure_order, [rival, faith]);
    assert_eq!(state.religious_pressure_subunits[&faith], 171);
    let status = state.religion_status.as_ref().unwrap();
    assert_eq!(status.secular_pressure_subunits, 93);
    assert_eq!(status.initiated, [faith, rival].into());
    assert_eq!(game.systems.religion.secular_pressure[&target], 190);
    assert_eq!(game.systems.religion.population[&target], 3);
    assert_eq!(game.systems.religion.last_majority[&target], faith);
    assert_eq!(
        game.systems.religion.fractional_pressure[&target][&faith],
        1
    );
    assert!(game.systems.religion.converted.is_empty());
    assert_eq!(
        take_pending_religious_victory(&mut game).unwrap().player,
        founder
    );
}
