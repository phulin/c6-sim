use super::*;
use crate::model::ImprovementKind;
use crate::model::{CivilizationKind, LeaderKind};
use crate::research::membership::TechnologyId;
use crate::{
    Simulator,
    civilization::CivilizationSelection,
    model::MapSize,
    policy::{NpcPolicy, Policy},
    setup::{GameConfig, GameDifficulty, MapProfile, new_game_with_roster},
};
use std::sync::Arc;

#[test]
fn builder_request_uses_whole_initial_value_and_two_distinct_comparisons() {
    let request = BuilderRequest::new(2, 28_664).unwrap();
    assert_eq!(request.value_q8, 28_416);
    assert!(BuilderRequest::new(2, 255).is_none());
    assert!(!request.prioritizes(2, 0, 0));
    assert!(request.prioritizes(3, 28_672, 28_416));
    assert!(!request.prioritizes(3, 28_673, 28_416));
    assert!(!request.prioritizes(3, 28_672, 28_417));
}

#[test]
fn early_override_requires_the_matching_order_and_a_strictly_higher_value() {
    let item = Production::Building(crate::model::BuildingKind::Monument);
    let city = City {
        owner: PlayerId(2),
        production: Some(item.clone()),
        founded_turn: 1,
        ..Default::default()
    };
    let mut rating = RatedOrder {
        owner: city.owner,
        item,
        value_q8: 11_383,
    };
    let request = BuilderRequest::new(2, 28_664).unwrap();
    assert!(request.can_override(&city, 2, Some(&rating)));
    assert!(!request.can_override(&city, 3, Some(&rating)));
    rating.value_q8 = request.value_q8;
    assert!(!request.can_override(&city, 2, Some(&rating)));
    rating.value_q8 = 0;
    rating.item = Production::Unit(UnitKind::Slinger.into());
    assert!(!request.can_override(&city, 2, Some(&rating)));
    assert!(!request.can_override(&city, 2, None));
}

#[test]
fn queued_request_keeps_the_higher_value_after_serialization() {
    let mut request = BuilderRequest::new(2, 38_218).unwrap();
    assert_eq!(request.value_q8, 38_144);
    request.record_training(30_000);
    assert_eq!(request.value_q8, 38_144);
    request.record_training(40_128);
    let trained = BuilderContract::Training(request);
    let saved = serde_json::to_string(&trained).unwrap();
    assert_eq!(
        serde_json::from_str::<BuilderContract>(&saved).unwrap(),
        trained
    );
    assert_eq!(request.value_q8, 40_128);
}

#[test]
fn pending_request_expires_on_the_ninth_unmatched_wait() {
    let mut request = BuilderRequest::new(2, 28_664).unwrap();
    for _ in 0..8 {
        assert!(request.tick_unmatched_wait());
    }
    assert!(!request.tick_unmatched_wait());
}

#[test]
fn stock_continents_city_states_request_and_start_builders_in_separate_activations() {
    let roster = [
        (CivilizationKind::America, LeaderKind::TeddyRoosevelt),
        (CivilizationKind::Japan, LeaderKind::HojoTokimune),
        (CivilizationKind::Arabia, LeaderKind::Saladin),
        (CivilizationKind::Brazil, LeaderKind::PedroIi),
        (CivilizationKind::Canada, LeaderKind::WilfridLaurier),
        (CivilizationKind::England, LeaderKind::Victoria),
        (CivilizationKind::France, LeaderKind::CatherineDeMedici),
        (CivilizationKind::Germany, LeaderKind::FrederickBarbarossa),
    ]
    .map(|(civilization, leader)| CivilizationSelection {
        civilization: civilization,
        leader: leader,
    });
    let rules = Arc::new(Ruleset::stock());
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            map_size: MapSize::Standard,
            map_profile: MapProfile::Continents,
            width: 84,
            height: 54,
            seed: 591_941,
            map_seed: Some(917_431),
            major_players: 8,
            city_states: 12,
            difficulty: Some(GameDifficulty::Prince),
            barbarians: false,
            ..GameConfig::default()
        },
        &roster,
    )
    .unwrap();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let mut session = sim.decision_session();
    for major in 0..8 {
        session.execute(PlayerId(major), Command::EndTurn).unwrap();
    }
    let mut cities = Vec::new();
    for actor in [PlayerId(8), PlayerId(9)] {
        let mut policy = NpcPolicy::new(u64::from(actor.0));
        for _ in 0..2 {
            let view = session.player_view().unwrap();
            let command = policy.choose_view(&view).unwrap().unwrap();
            session.execute(actor, command).unwrap();
        }
        let view = session.player_view().unwrap();
        let (city, state) = view.owned_cities().next().unwrap();
        let item = state.production.clone().unwrap();
        assert!(
            session.game().systems.npc.city_state_improvements.cities[&city]
                .rated_order
                .as_ref()
                .is_some_and(|rating| rating.item == item)
        );
        cities.push((actor, city, item));
        session.execute(actor, Command::EndTurn).unwrap();
    }
    while (session.game().turn, session.game().active_player) != (2, PlayerId(8)) {
        let actor = session.game().active_player;
        session.execute(actor, Command::EndTurn).unwrap();
    }
    let before_geneva_city_build = session.game().clone();
    let mut retained = Vec::new();
    for ((actor, city, item), expected_value) in cities.iter().zip([38_144, 28_416]) {
        let state = session.game().cities.get(*city).unwrap();
        assert_eq!(state.production.as_ref(), Some(item));
        let invested = state.production_bank.exact_investment(item);
        assert!(invested > ProductionWork::ZERO);
        session.execute(*actor, Command::EndTurn).unwrap();
        let state = session.game().cities.get(*city).unwrap();
        assert!(state.production.is_none());
        assert_eq!(state.production_bank.exact_investment(item), invested);
        let request = pending_request(session.game(), *city).unwrap();
        assert_eq!(request.submitted_turn, 2);
        assert_eq!(request.value_q8, expected_value);
        retained.push(invested);
    }
    let (geneva, geneva_city, monument) = &cities[1];
    let plan_plot = session.game().systems.npc.city_state_improvements.cities[geneva_city]
        .improvement
        .as_ref()
        .unwrap()
        .plot;
    purchases_with_previous_city_build_threat(
        &rules,
        before_geneva_city_build,
        *geneva,
        *geneva_city,
        plan_plot,
    );
    defensive_builds_gate_builder_training(
        &rules,
        session.game(),
        *geneva,
        *geneva_city,
        plan_plot,
    );
    let mut funded_game = session.game().clone();
    funded_game.players.get_mut(*geneva).unwrap().gold =
        crate::model::Treasury::from_stock_q8(257 * Q8 as i32);
    let mut funded_sim = Simulator::new(rules.clone(), funded_game).unwrap();
    let mut funded = funded_sim.decision_session();
    while (funded.game().turn, funded.game().active_player) != (3, *geneva) {
        let actor = funded.game().active_player;
        funded.execute(actor, Command::EndTurn).unwrap();
    }
    let funded_game = funded.game();
    let funded_city = funded_game.cities.get(*geneva_city).unwrap();
    assert!(funded_city.production.is_none());
    assert_eq!(
        funded_city.production_bank.exact_investment(monument),
        retained[1]
    );
    let funded_plan = funded_game.systems.npc.city_state_improvements.cities[geneva_city]
        .improvement
        .as_ref()
        .unwrap();
    assert!(matches!(funded_plan.builder, BuilderContract::Assigned(_)));
    assert!(funded_game.players.get(*geneva).unwrap().gold.floor_whole() < 100);

    while (session.game().turn, session.game().active_player) != (3, PlayerId(8)) {
        let actor = session.game().active_player;
        session.execute(actor, Command::EndTurn).unwrap();
    }
    for (((actor, city, item), &invested), best_unit) in
        cities.iter().zip(&retained).zip([8_872, 9_554])
    {
        let state = session.game().cities.get(*city).unwrap();
        assert_eq!(state.production, Some(Production::Unit(BUILDER.into())));
        assert_eq!(production::progress(session.game(), *city), 0);
        assert_eq!(state.production_bank.exact_investment(item), invested);
        assert_eq!(
            city_build_ratings(&rules, session.game(), *city),
            Some(CityBuildRatings {
                ordinary_unit_q8: best_unit,
                project_q8: 0,
                builder_q8: 82,
            })
        );
        let plan = session.game().systems.npc.city_state_improvements.cities[city]
            .improvement
            .as_ref()
            .unwrap();
        assert!(matches!(plan.builder, BuilderContract::Training(_)));
        if actor == geneva {
            defensive_builds_retire_only_working_builders(
                &rules,
                session.game(),
                *actor,
                *city,
                plan.plot,
            );
        }
        session.execute(*actor, Command::EndTurn).unwrap();
    }
    let (geneva, city, monument) = &cities[1];
    while (session.game().turn, session.game().active_player) != (9, *geneva) {
        let actor = session.game().active_player;
        session.execute(actor, Command::EndTurn).unwrap();
    }
    let game = session.game();
    let state = game.cities.get(*city).unwrap();
    assert_eq!(
        state.production_bank.exact_investment(monument),
        retained[1]
    );
    let plan = game.systems.npc.city_state_improvements.cities[city]
        .improvement
        .as_ref()
        .unwrap();
    let BuilderContract::Assigned(unit) = plan.builder else {
        panic!("Geneva's completed Builder should own its improvement plan");
    };
    assert_eq!(game.units.get(unit).unwrap().kind, BUILDER);

    let plot = plan.plot;
    assert_eq!(game.board.get(plot).unwrap().feature, Some(Feature::Woods));
    let mut work_game = game.clone();
    let worker = work_game.units.relocate(unit, plot).unwrap();
    worker.movement = crate::MovementPoints::ONE;
    let initial_charges = worker.charges;
    crate::visibility::refresh_visibility(&rules, &mut work_game);
    let mut work = Simulator::new(rules.clone(), work_game).unwrap();
    assert!(
        work.player_view()
            .unwrap()
            .npc_improvement_order()
            .is_none()
    );
    work.game
        .players
        .get_mut(*geneva)
        .unwrap()
        .technologies
        .insert(TechnologyId::Mining);
    let clear = work.player_view().unwrap().npc_improvement_order().unwrap();
    assert_eq!(clear, Command::RemoveFeature { builder: unit });
    work.execute(*geneva, clear).unwrap();
    assert_eq!(
        work.game.units.get(unit).unwrap().charges,
        initial_charges - 1
    );
    assert!(work.game.board.get(plot).unwrap().feature.is_none());
    reach_activation(&mut work, *geneva, 10);
    let next_plot = prepare_next_farm_site(&mut work, *city, plot);
    let mut stale = work.game.clone();
    let improve = work.player_view().unwrap().npc_improvement_order().unwrap();
    assert_eq!(
        improve,
        Command::ImproveTile {
            builder: unit,
            plot,
            improvement: ImprovementKind::Farm,
        }
    );
    work.execute(*geneva, improve).unwrap();
    assert_eq!(
        work.game.units.get(unit).unwrap().charges,
        initial_charges - 2
    );
    assert_eq!(
        work.game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap()
            .kind,
        ImprovementKind::Farm
    );
    assert!(!assigned_builder(&work.game, unit));
    assert!(
        work.game
            .systems
            .npc
            .city_state_improvements
            .cities
            .get(city)
            .is_none_or(|planner| planner.improvement.is_none())
    );
    assert_replans_after_save(work, *geneva, unit, next_plot);

    stale.install_improvement(plot, ImprovementKind::Farm, *geneva);
    let mut stale = Simulator::new(rules, stale).unwrap();
    reach_activation(&mut stale, *geneva, 11);
    assert!(!assigned_builder(&stale.game, unit));
    assert!(
        stale
            .player_view()
            .unwrap()
            .npc_improvement_order()
            .is_none()
    );
    reach_activation(&mut stale, *geneva, 12);
    assert_eq!(
        stale.player_view().unwrap().npc_improvement_order(),
        Some(Command::MoveTo {
            unit,
            destination: next_plot,
        })
    );
}

fn reach_activation(sim: &mut Simulator, owner: PlayerId, turn: u32) {
    while (sim.game.turn, sim.game.active_player) != (turn, owner) {
        assert!(sim.game.turn <= turn);
        sim.execute(sim.game.active_player, Command::EndTurn)
            .unwrap();
    }
}

fn prepare_next_farm_site(sim: &mut Simulator, city: CityId, plot: PlotId) -> PlotId {
    let state = sim.game.cities.get(city).unwrap();
    let next_plot = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|&neighbor| {
            state.territory.contains(&neighbor)
                && sim.game.board.get(neighbor).is_some_and(|tile| {
                    tile.owner == Some(state.owner)
                        && !query::is_water(tile)
                        && tile.terrain != Terrain::Mountain
                        && tile.city.is_none()
                        && tile.district.is_none()
                        && tile.wonder.is_none()
                        && tile.improvement.is_none()
                })
                && sim
                    .game
                    .units
                    .ids_at_plot_in_entry_order(neighbor)
                    .is_empty()
        })
        .unwrap();
    let territory = state.territory.clone();
    for candidate in territory {
        let tile = sim.game.board.get_mut(candidate).unwrap();
        if candidate == next_plot {
            tile.terrain = Terrain::Grassland;
            tile.hills = false;
            tile.feature = None;
            tile.original_vegetation = Default::default();
            tile.resource = None;
        } else if candidate != plot && tile.city.is_none() && tile.improvement.is_none() {
            tile.hills = true;
        }
    }
    next_plot
}

fn assert_replans_after_save(
    mut work: Simulator,
    geneva: PlayerId,
    unit: UnitId,
    next_plot: PlotId,
) {
    assert!(
        work.player_view()
            .unwrap()
            .npc_improvement_order()
            .is_none()
    );
    let saved = work.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(work.rules.clone(), &saved).unwrap();
    for game in [&mut work, &mut resumed] {
        reach_activation(game, geneva, 11);
        let movement = game.player_view().unwrap().npc_improvement_order().unwrap();
        assert_eq!(
            movement,
            Command::MoveTo {
                unit,
                destination: next_plot,
            }
        );
        game.execute(geneva, movement).unwrap();
        if game.game.units.get(unit).unwrap().movement.is_empty() {
            reach_activation(game, geneva, 12);
        }
        let improve = game.player_view().unwrap().npc_improvement_order().unwrap();
        assert_eq!(
            improve,
            Command::ImproveTile {
                builder: unit,
                plot: next_plot,
                improvement: ImprovementKind::Farm,
            }
        );
        game.execute(geneva, improve).unwrap();
        assert!(game.game.units.get(unit).is_none());
        assert!(
            game.game
                .board
                .get(next_plot)
                .unwrap()
                .improvement
                .as_ref()
                .is_some_and(|farm| farm.kind == ImprovementKind::Farm)
        );
    }
}

fn purchases_with_previous_city_build_threat(
    rules: &Arc<Ruleset>,
    mut game: Game,
    city_state: PlayerId,
    city: CityId,
    plan_plot: PlotId,
) {
    let invader = add_invaders(
        &mut game,
        city_state,
        city,
        plan_plot,
        UnitKind::Spearman,
        1,
    )[0];
    let major = PlayerId(0);
    crate::visibility::refresh_visibility(rules, &mut game);
    let mut threatened = Simulator::new(rules.clone(), game).unwrap();
    while threatened.game.active_player != city_state {
        let actor = threatened.game.active_player;
        threatened.execute(actor, Command::EndTurn).unwrap();
    }
    assert_eq!(threatened.game.turn, 2);
    let defense = crate::tactics::city_defense_for_threat(rules, &threatened.game, city)
        .unwrap()
        .without_garrison;
    assert!((defense + 5..defense + 20).contains(&rules.units[UnitKind::Spearman].melee));
    assert!(
        threatened
            .game
            .systems
            .entity_knowledge
            .for_player(city_state)
            .and_then(|knowledge| knowledge.units.current(invader))
            .is_some()
    );
    assert_eq!(
        threatened
            .game
            .systems
            .npc
            .city_state_threats
            .published(city),
        Some(true)
    );
    let mut damaged = threatened.game.clone();
    let state = damaged.cities.get_mut(city).unwrap();
    state.hp -= 1;
    let opening_order = state.production.clone().unwrap();
    let mut damaged = Simulator::new(rules.clone(), damaged).unwrap();
    damaged.execute(city_state, Command::EndTurn).unwrap();
    assert_eq!(
        damaged.game.cities.get(city).unwrap().production,
        Some(opening_order)
    );
    assert!(pending_request(&damaged.game, city).is_some());

    threatened
        .game
        .diplomacy
        .relation_mut(city_state, major)
        .at_war = false;
    threatened.execute(city_state, Command::EndTurn).unwrap();

    let mut funded = threatened.game;
    funded.players.get_mut(city_state).unwrap().gold =
        crate::model::Treasury::from_stock_q8(200 * Q8 as i32);
    retained_contracts_can_retry_purchases(rules, &funded, city_state, city);

    let mut funded = Simulator::new(rules.clone(), funded).unwrap();
    reach_activation(&mut funded, city_state, 3);
    assert_eq!(
        funded.game.systems.npc.city_state_threats.published(city),
        Some(false)
    );
    let plan = funded.game.systems.npc.city_state_improvements.cities[&city]
        .improvement
        .as_ref()
        .unwrap();
    assert!(matches!(plan.builder, BuilderContract::Assigned(_)));
    assert!(
        funded
            .game
            .players
            .get(city_state)
            .unwrap()
            .gold
            .floor_whole()
            < 10
    );
}

fn add_invaders(
    game: &mut Game,
    city_state: PlayerId,
    city: CityId,
    plan_plot: PlotId,
    kind: UnitKind,
    count: usize,
) -> Vec<UnitId> {
    let major = PlayerId(0);
    let center = game.cities.get(city).unwrap().plot;
    let nearby = game
        .board
        .neighbors(center)
        .into_iter()
        .filter(|&plot| plot != plan_plot)
        .filter(|&plot| {
            game.board
                .get(plot)
                .is_some_and(|tile| !query::is_water(tile) && tile.terrain != Terrain::Mountain)
                && game.units.ids_at_plot_in_entry_order(plot).is_empty()
        })
        .take(count)
        .collect::<Vec<_>>();
    assert_eq!(nearby.len(), count);
    game.diplomacy.relation_mut(city_state, major).at_war = true;
    nearby
        .into_iter()
        .map(|plot| {
            let id = game.units.insert(Unit {
                owner: major,
                kind,
                plot,
                hp: 100,
                ..Unit::default()
            });
            game.players.get_mut(major).unwrap().units.push(id);
            id
        })
        .collect()
}

fn defensive_builds_gate_builder_training(
    rules: &Arc<Ruleset>,
    game: &Game,
    owner: PlayerId,
    city: CityId,
    plot: PlotId,
) {
    for (kind, count, inner_damage, outer_damage, blocked) in [
        (UnitKind::Swordsman, 1, 0, 0, false),
        (UnitKind::Swordsman, 1, 50, 0, true),
        (UnitKind::Swordsman, 1, 0, 40, false),
        (UnitKind::Scout, 3, 0, 0, true),
    ] {
        let mut game = game.clone();
        add_invaders(&mut game, owner, city, plot, kind, count);
        if kind == UnitKind::Scout {
            game.systems.tactics.strongest_melee.insert(owner, 30);
        }
        let state = game.cities.get_mut(city).unwrap();
        state.hp -= inner_damage;
        state.outer_defense.damage = outer_damage;
        if outer_damage > 0 {
            state.outer_defense.last_damage_turn = Some(game.turn);
            let center = game.board.get(state.plot).unwrap().district.unwrap();
            game.districts
                .get_mut(center)
                .unwrap()
                .buildings
                .install(crate::model::BuildingKind::AncientWalls);
        }
        crate::visibility::refresh_visibility(rules, &mut game);
        let mut sim = Simulator::new(rules.clone(), game).unwrap();
        reach_activation(&mut sim, owner, 3);
        let state = sim.game.cities.get(city).unwrap();
        if kind == UnitKind::Scout {
            let defense = crate::tactics::city_defense_for_threat(rules, &sim.game, city).unwrap();
            assert!(rules.units[kind].melee <= defense.without_garrison - 5);
        }
        assert_eq!(
            sim.game.systems.npc.city_state_threats.published(city),
            Some(true),
            "{kind}, count {count}, inner damage {inner_damage}, outer damage {outer_damage}"
        );
        let ratings = city_build_ratings(rules, &sim.game, city).unwrap();
        if let Some(request) = pending_request(&sim.game, city) {
            assert!(request.prioritizes(3, ratings.ordinary_unit_q8, ratings.project_q8));
        }
        assert_eq!(defensive_builds_only(rules, &sim.game, city), blocked);
        assert_eq!(
            state.production.as_ref().is_some_and(is_builder),
            !blocked,
            "{kind}, count {count}, inner damage {inner_damage}, outer damage {outer_damage}, ratings {:?}",
            ratings
        );
        assert_eq!(pending_request(&sim.game, city).is_some(), blocked);
        if blocked {
            let view = sim.player_view().unwrap();
            let builder = Command::SetProduction {
                city,
                production: Production::Unit(BUILDER.into()),
            };
            assert!(view.allows(&builder).unwrap());
            for required in [false, true] {
                let orders = view.npc_production_orders(vec![city], required);
                assert!(!orders.is_empty());
                assert!(!orders.contains(&builder));
            }
        }
        if count == 1 && !blocked && outer_damage == 0 {
            check_defensive_builder_retirement(rules, &sim.game, owner, city, true, true);
        }
    }
}

fn defensive_builds_retire_only_working_builders(
    rules: &Arc<Ruleset>,
    game: &Game,
    owner: PlayerId,
    city: CityId,
    plot: PlotId,
) {
    let mut game = game.clone();
    add_invaders(&mut game, owner, city, plot, UnitKind::Spearman, 1);
    crate::visibility::refresh_visibility(rules, &mut game);
    let retired = check_defensive_builder_retirement(rules, &game, owner, city, false, true);
    let kept = check_defensive_builder_retirement(rules, &game, owner, city, false, false);
    assert_eq!(retired, kept);
}

fn check_defensive_builder_retirement(
    rules: &Arc<Ruleset>,
    game: &Game,
    owner: PlayerId,
    city: CityId,
    prior_threat: bool,
    working_contract: bool,
) -> ProductionWork {
    assert_eq!(
        game.systems.npc.city_state_threats.published(city),
        Some(prior_threat)
    );
    let mut game = game.clone();
    let warrior = Production::Unit(UnitKind::Warrior.into());
    let slinger = Production::Unit(UnitKind::Slinger.into());
    let builder = Production::Unit(BUILDER.into());
    let state = game.cities.get_mut(city).unwrap();
    state.hp -= 50;
    state.production_bank.queue.push(warrior.clone());
    state.production_bank.queue.push(slinger.clone());
    if !working_contract {
        clear_plan(&mut game, city);
    }
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    sim.execute(owner, Command::EndTurn).unwrap();
    reach_activation(&mut sim, owner, 4);

    let state = sim.game.cities.get(city).unwrap();
    assert!(defensive_builds_only(rules, &sim.game, city));
    assert_eq!(
        state.production,
        if prior_threat {
            Some(warrior.clone())
        } else if working_contract {
            None
        } else {
            Some(builder.clone())
        }
    );
    assert_eq!(
        state.production_bank.queue,
        if prior_threat {
            vec![slinger]
        } else if working_contract {
            vec![]
        } else {
            vec![warrior, slinger]
        }
    );
    let invested = state.production_bank.exact_investment(&builder);
    assert!(invested > ProductionWork::ZERO);
    if working_contract {
        assert!(
            sim.game.systems.npc.city_state_improvements.cities[&city]
                .improvement
                .is_none()
        );
    }
    invested
}

fn retained_contracts_can_retry_purchases(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    city: CityId,
) {
    let mut game = game.clone();
    let request = pending_request(&game, city).unwrap();
    game.turn = request.submitted_turn + 3;
    settle_savings(&mut game, owner);
    assert!(purchase_order(&game, city).is_some());
    assert!(matches!(
        builder_funding(&game, owner, city, 20_000),
        BuilderFunding::Purchase { threatened: true }
    ));
    training_started(&mut game, city, Q8);
    assert!(
        begin_activation(rules, &mut game, owner)
            .pending_requests
            .is_empty()
    );
    assert!(purchase_order(&game, city).is_none());
}
