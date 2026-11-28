use super::configuration_fixture;
use super::owner_activation::next_activation;
use c6_sim::model::DistrictKind;
use c6_sim::{
    engine::{self, Command, Simulator},
    ids::*,
    model::*,
    player_view::ConstructionMethod,
    production::{self, ConstructionStatus, QueueEdit},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility,
};
use std::sync::Arc;

fn fixture() -> (Ruleset, Game, PlayerId, CityId, PlotId) {
    fixture_with_players(2)
}

fn fixture_with_players(major_players: u32) -> (Ruleset, Game, PlayerId, CityId, PlotId) {
    let rules = Ruleset::stock();
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let actor = sim.game.active_player;
    let (city, plot) = found_pyramids_city(&mut sim, actor);
    (rules, sim.game, actor, city, plot)
}

fn found_pyramids_city(sim: &mut Simulator, actor: PlayerId) -> (CityId, PlotId) {
    let cmd = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, cmd).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| {
            *p != center
                && sim.game.board.get(*p).unwrap().district.is_none()
                && !sim
                    .game
                    .systems
                    .geography
                    .wonders
                    .values()
                    .any(|w| w.tiles.contains(p))
        })
        .unwrap();
    let p = sim.game.board.get_mut(plot).unwrap();
    p.terrain = Terrain::Desert;
    p.hills = false;
    p.feature = None;
    p.original_vegetation = OriginalVegetation::Absent;
    p.resource = None;
    p.improvement = None;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert("masonry".into());
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (city, plot)
}
fn wonder(kind: &str, plot: PlotId) -> Production {
    Production::Wonder {
        kind: kind.into(),
        plot,
        layout: WonderLayout::SinglePlot,
    }
}
fn state(game: &Game) -> String {
    serde_json::to_string(game).unwrap()
}
fn select(rules: &Ruleset, game: &mut Game, city: CityId, item: Production) {
    production::select(rules, game, city, item).unwrap();
}

#[test]
fn placement_clears_once_without_harvest_and_reserves_after_switch_and_snapshot() {
    let (rules, mut game, actor, city, plot) = fixture();
    let p = game.board.get_mut(plot).unwrap();
    p.resource = Some("stone".into());
    p.improvement = Some(Improvement {
        kind: "quarry".into(),
        pillaged: false,
    });
    p.feature = Some(Feature::Woods);
    p.original_vegetation = OriginalVegetation::Intact(VegetationKind::Woods);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("mining".into());
    let gold = game.players.get(actor).unwrap().gold.cents();
    let food = game.cities.get(city).unwrap().food;
    let rng_before = serde_json::to_string(&game.rng).unwrap();
    let order = wonder("pyramids", plot);
    select(&rules, &mut game, city, order.clone());
    assert_eq!(serde_json::to_string(&game.rng).unwrap(), rng_before);
    let p = game.board.get(plot).unwrap();
    assert!(
        p.resource.is_none()
            && p.feature.is_none()
            && p.improvement.is_none()
            && p.wonder.is_none()
    );
    assert_eq!(
        p.original_vegetation,
        OriginalVegetation::Removed(VegetationKind::Woods)
    );
    assert_eq!(game.players.get(actor).unwrap().gold.cents(), gold);
    assert_eq!(game.cities.get(city).unwrap().food, food);
    assert_eq!(production::progress(&game, city), 0);
    assert_eq!(
        game.world.wonder_sites[&plot].admitted_feature,
        Some(Feature::Woods)
    );
    production::add(&rules, &mut game, city, 123).unwrap();
    select(&rules, &mut game, city, Production::Unit("scout".into()));
    assert!(!query::workable_plots_with_rules(&rules, &game, city).contains(&plot));
    assert_eq!(
        query::tile_yields(&rules, &game, plot),
        c6_sim::yields::Yields::ZERO
    );
    assert!(query::can_place_district(&rules, &game, city, plot, DistrictKind::Campus).is_err());
    assert!(query::can_produce(&rules, &game, city, &wonder("oracle", plot)).is_err());
    select(&rules, &mut game, city, order.clone());
    assert_eq!(production::progress(&game, city), 123);
    visibility::refresh_visibility(&rules, &mut game);
    let sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    let json = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(Arc::new(rules), &json).unwrap();
    assert_eq!(state(&restored.game), state(&sim.game));
    assert_eq!(
        restored.game.world.wonder_sites[&plot].status,
        ConstructionStatus::Placed
    );
}

#[test]
fn resource_and_clearance_rejections_are_atomic_including_special_reveal() {
    for (resource, feature, tech) in [
        (Some("diamonds"), None, None),
        (Some("iron"), None, Some("bronze_working")),
        (Some("wheat"), None, None),
        (None, Some(Feature::Woods), None),
        (None, Some(Feature::Marsh), None),
    ] {
        let (rules, mut game, actor, city, plot) = fixture();
        let p = game.board.get_mut(plot).unwrap();
        p.resource = resource.map(Into::into);
        p.feature = feature;
        if let Some(tech) = tech {
            game.players
                .get_mut(actor)
                .unwrap()
                .technologies
                .insert(tech.into());
        }
        let before = state(&game);
        assert!(production::select(&rules, &mut game, city, wonder("pyramids", plot)).is_err());
        assert_eq!(state(&game), before);
    }
    let (rules, mut game, actor, city, plot) = fixture();
    game.board.get_mut(plot).unwrap().resource = Some("iron".into());
    game.systems
        .culture
        .people_effects
        .revealed_resources
        .entry(actor)
        .or_default()
        .insert("iron".into());
    assert!(production::select(&rules, &mut game, city, wonder("pyramids", plot)).is_err());
}

#[test]
fn revealed_hidden_deposit_does_not_invalidate_site_and_connects_before_completion() {
    let (rules, mut game, actor, city, plot) = fixture();
    game.board.get_mut(plot).unwrap().resource = Some("iron".into());
    let order = wonder("pyramids", plot);
    select(&rules, &mut game, city, order.clone());
    assert_eq!(
        game.board.get(plot).unwrap().resource.as_deref(),
        Some("iron")
    );
    assert!(!c6_sim::unit_economy::resource_income(&rules, &game, actor).contains_key("iron"));
    select(&rules, &mut game, city, Production::Unit("scout".into()));
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("bronze_working".into());
    select(&rules, &mut game, city, order);
    assert_eq!(
        c6_sim::unit_economy::resource_income(&rules, &game, actor)["iron"],
        2
    );
}

#[test]
fn required_marsh_is_consumed_but_admission_survives_switch_and_completion() {
    let (rules, mut game, actor, city, plot) = fixture();
    game.board.get_mut(plot).unwrap().feature = Some(Feature::Marsh);
    let p = game.players.get_mut(actor).unwrap();
    p.technologies
        .extend(["writing".into(), "irrigation".into()]);
    let order = wonder("etemenanki", plot);
    select(&rules, &mut game, city, order.clone());
    assert!(game.board.get(plot).unwrap().feature.is_none());
    select(&rules, &mut game, city, Production::Unit("scout".into()));
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let resume = Command::SetProduction {
        city,
        production: order.clone(),
    };
    let view = sim.player_view().unwrap();
    assert!(view.allows(&resume).unwrap());
    assert!(view.action_space().unwrap().contains(&resume));
    sim.execute(actor, resume).unwrap();
    let cost = sim.rules.wonders["etemenanki"].cost;
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    next_activation(&mut sim, actor);
    assert_eq!(
        sim.game.world.wonder_sites[&plot].status,
        ConstructionStatus::Complete
    );
    assert_eq!(
        sim.game.board.get(plot).unwrap().wonder.as_deref(),
        Some("etemenanki")
    );
    assert!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .investment(&order)
            .is_none()
    );
}

#[test]
fn chichen_retains_its_prerequisite_rainforest_across_finish() {
    let (mut rules, mut game, actor, city, plot) = fixture();
    let p = game.board.get_mut(plot).unwrap();
    p.feature = Some(Feature::Rainforest);
    p.original_vegetation = OriginalVegetation::Intact(VegetationKind::Rainforest);
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("guilds".into());
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("bronze_working".into());
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    let order = wonder("chichen_itza", plot);
    select(&rules, &mut game, city, order.clone());
    assert_eq!(
        game.board.get(plot).unwrap().feature,
        Some(Feature::Rainforest)
    );
    production::add(&rules, &mut game, city, rules.wonders["chichen_itza"].cost).unwrap();
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    next_activation(&mut sim, actor);
    assert_eq!(
        sim.game.board.get(plot).unwrap().feature,
        Some(Feature::Rainforest)
    );
    assert_eq!(
        sim.game.world.wonder_sites[&plot].status,
        ConstructionStatus::Complete
    );
}

#[test]
fn active_wonder_salvage_finishes_replacement_and_carries_only_raw_refund() {
    for (remaining, carry) in [(1700, 0), (950, 300), (0, 1250)] {
        let (rules, game, loser, city, plot) = fixture();
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        let warrior = Production::Unit("warrior".into());
        select(&sim.rules, &mut sim.game, city, warrior.clone());
        let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &warrior).unwrap();
        production::add(&sim.rules, &mut sim.game, city, cost - remaining).unwrap();
        let lost = wonder("pyramids", plot);
        select(&sim.rules, &mut sim.game, city, lost.clone());
        production::add(&sim.rules, &mut sim.game, city, 2599).unwrap();
        sim.execute(
            loser,
            Command::EditProductionQueue {
                city,
                edit: QueueEdit::Append {
                    item: warrior.clone(),
                },
            },
        )
        .unwrap();
        sim.execute(loser, Command::EndTurn).unwrap();
        let winner = sim.game.active_player;
        let (winning_city, winning_plot) = found_pyramids_city(&mut sim, winner);
        let winning_order = wonder("pyramids", winning_plot);
        select(
            &sim.rules,
            &mut sim.game,
            winning_city,
            winning_order.clone(),
        );
        let cost =
            query::production_cost_in_city(&sim.rules, &sim.game, winning_city, &winning_order)
                .unwrap();
        production::add(&sim.rules, &mut sim.game, winning_city, cost).unwrap();

        // Supply the callback with an active loser without allowing two Wonders in one empire.
        sim.game.active_player = loser;
        let player = sim.game.players.get_mut(loser).unwrap();
        player
            .civics
            .extend(["code_of_laws".into(), "craftsmanship".into()]);
        player.policies = ["agoge".into(), "god_king".into()].into();
        let previous_units = player.units.len();
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .production_bank
            .overflow = 250.into();

        assert!(engine::complete_city_production(
            &sim.rules,
            &mut sim.game,
            winning_city,
            &mut Vec::new()
        ));
        let city_state = sim.game.cities.get(city).unwrap();
        assert!(city_state.production.is_none());
        assert!(city_state.production_bank.investments.is_empty());
        assert!(city_state.production_bank.queue.is_empty());
        assert_eq!(city_state.production_bank.overflow, carry);
        assert_eq!(city_state.production_bank.pending_wonder_salvage, 0);
        assert!(!sim.game.world.wonder_sites.contains_key(&plot));
        assert_eq!(
            sim.game.players.get(loser).unwrap().units.len(),
            previous_units + 1
        );
        assert!(!engine::complete_city_production(
            &sim.rules,
            &mut sim.game,
            winning_city,
            &mut Vec::new()
        ));
        assert_eq!(
            sim.game.cities.get(city).unwrap().production_bank.overflow,
            carry
        );
    }
}

#[test]
fn a_wonder_finished_by_salvage_settles_its_own_race_immediately() {
    let (rules, game, loser, city, plot) = fixture();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let great_bath = |sim: &mut Simulator, owner, city, pyramids_plot| {
        let state = sim.game.cities.get(city).unwrap();
        let plot = state
            .territory
            .iter()
            .copied()
            .find(|&p| {
                p != state.plot
                    && p != pyramids_plot
                    && !sim
                        .game
                        .systems
                        .geography
                        .wonders
                        .values()
                        .any(|w| w.tiles.contains(&p))
            })
            .unwrap();
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        tile.feature = Some(Feature::Floodplains);
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.resource = None;
        tile.improvement = None;
        sim.game
            .players
            .get_mut(owner)
            .unwrap()
            .technologies
            .insert("pottery".into());
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        wonder("great_bath", plot)
    };
    let bath = great_bath(&mut sim, loser, city, plot);
    select(&sim.rules, &mut sim.game, city, bath.clone());
    let bath_cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &bath).unwrap();
    production::add(&sim.rules, &mut sim.game, city, bath_cost - 500).unwrap();
    select(&sim.rules, &mut sim.game, city, wonder("pyramids", plot));
    production::add(&sim.rules, &mut sim.game, city, 2599).unwrap();
    sim.execute(
        loser,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append { item: bath },
        },
    )
    .unwrap();
    sim.execute(loser, Command::EndTurn).unwrap();

    let winner = sim.game.active_player;
    let (winning_city, winning_plot) = found_pyramids_city(&mut sim, winner);
    let competing_bath = great_bath(&mut sim, winner, winning_city, winning_plot);
    select(
        &sim.rules,
        &mut sim.game,
        winning_city,
        competing_bath.clone(),
    );
    production::add(&sim.rules, &mut sim.game, winning_city, 199).unwrap();
    let pyramids = wonder("pyramids", winning_plot);
    select(&sim.rules, &mut sim.game, winning_city, pyramids.clone());
    let cost =
        query::production_cost_in_city(&sim.rules, &sim.game, winning_city, &pyramids).unwrap();
    production::add(&sim.rules, &mut sim.game, winning_city, cost + 175).unwrap();

    sim.game.active_player = loser;
    let mut trace = Vec::new();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        winning_city,
        &mut trace
    ));
    assert_eq!(sim.game.world.wonders.get("pyramids"), Some(&winning_city));
    assert_eq!(sim.game.world.wonders.get("great_bath"), Some(&city));
    assert_eq!(
        trace,
        ["Completed wonder pyramids", "Completed wonder great_bath"]
    );
    let bank = &sim.game.cities.get(winning_city).unwrap().production_bank;
    assert!(bank.investment(&competing_bath).is_none());
    assert_eq!(bank.pending_wonder_salvage, 50);
    assert_eq!(bank.overflow, 175);
    assert_eq!(
        sim.game.cities.get(city).unwrap().production_bank.overflow,
        750
    );
}

#[test]
fn restored_legacy_active_site_can_finish_after_an_old_transfer_created_a_duplicate() {
    let (rules, game, loser, city, plot) = fixture();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let paused = wonder("pyramids", plot);
    select(&sim.rules, &mut sim.game, city, paused.clone());
    production::add(&sim.rules, &mut sim.game, city, 150).unwrap();
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .overflow = 125.into();
    sim.execute(loser, Command::EndTurn).unwrap();
    let winner = sim.game.active_player;
    let (winning_city, winning_plot) = found_pyramids_city(&mut sim, winner);
    let selected = wonder("pyramids", winning_plot);
    select(&sim.rules, &mut sim.game, winning_city, selected.clone());
    let cost =
        query::production_cost_in_city(&sim.rules, &sim.game, winning_city, &selected).unwrap();
    production::add(&sim.rules, &mut sim.game, winning_city, cost).unwrap();

    let mut legacy_rules = (*sim.rules).clone();
    legacy_rules.id = "legacy-transfer-fixture".into();
    engine::transfer_city(&legacy_rules, &mut sim.game, city, winner).unwrap();
    // At the time of this transfer, saves did not track owner-local district slots.
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    assert!(
        snapshot["game"]["systems"]
            .as_object_mut()
            .unwrap()
            .remove("district_owner_slots")
            .is_some()
    );
    let mut restored = Simulator::from_snapshot_json(sim.rules, &snapshot.to_string()).unwrap();
    for (city, item) in [(city, &paused), (winning_city, &selected)] {
        assert_eq!(
            query::can_produce(&restored.rules, &restored.game, city, item).unwrap_err(),
            "another city already started this wonder"
        );
    }
    let mut unplaced = restored.game.clone();
    unplaced.world.wonder_sites.remove(&plot);
    unplaced
        .cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .queue
        .push(paused);
    assert!(engine::complete_city_production(
        &restored.rules,
        &mut unplaced,
        winning_city,
        &mut Vec::new()
    ));
    let unplaced_bank = &unplaced.cities.get(city).unwrap().production_bank;
    assert!(unplaced_bank.queue.is_empty() && unplaced_bank.investments.is_empty());
    assert_eq!(unplaced_bank.overflow, 125);

    assert!(engine::complete_city_production(
        &restored.rules,
        &mut restored.game,
        winning_city,
        &mut Vec::new()
    ));
    assert_eq!(
        restored.game.world.wonders.get("pyramids"),
        Some(&winning_city)
    );
    assert!(!restored.game.world.wonder_sites.contains_key(&plot));
    assert_eq!(
        restored
            .game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .overflow,
        175
    );
}

#[test]
fn inactive_wonder_salvage_waits_for_activation_across_snapshot_and_transfer() {
    let (rules, game, loser, city, plot) = fixture_with_players(3);
    let free_cities = game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let lost_wonder = wonder("pyramids", plot);
    let order = |city, production| Command::SetProduction { city, production };
    sim.execute(loser, order(city, lost_wonder.clone()))
        .unwrap();
    production::add(&sim.rules, &mut sim.game, city, 2599).unwrap();

    // An unfinished alternate order keeps its own work when the Wonder is lost.
    let scout = Production::Unit("scout".into());
    sim.execute(loser, order(city, scout.clone())).unwrap();
    sim.execute(loser, Command::EndTurn).unwrap();
    let winner = sim.game.active_player;
    let (winning_city, winning_plot) = found_pyramids_city(&mut sim, winner);
    let rival_wonder = wonder("pyramids", winning_plot);
    sim.execute(winner, order(winning_city, rival_wonder.clone()))
        .unwrap();
    let cost =
        query::production_cost_in_city(&sim.rules, &sim.game, winning_city, &rival_wonder).unwrap();
    production::add(&sim.rules, &mut sim.game, winning_city, cost - 1).unwrap();
    let winning_state = sim.game.cities.get(winning_city).unwrap();
    let stone_plot = winning_state
        .territory
        .iter()
        .copied()
        .find(|&id| {
            id != winning_state.plot
                && id != winning_plot
                && sim.game.board.get(id).is_some_and(|tile| {
                    !matches!(
                        tile.terrain,
                        Terrain::Coast | Terrain::Ocean | Terrain::Mountain
                    ) && tile.district.is_none()
                        && tile.improvement.is_none()
                })
                && !sim
                    .game
                    .systems
                    .geography
                    .wonders
                    .values()
                    .any(|w| w.tiles.contains(&id))
        })
        .unwrap();
    sim.game.board.get_mut(stone_plot).unwrap().resource = Some("stone".into());
    let builder = sim.game.units.insert(Unit {
        owner: winner,
        kind: "builder".into(),
        plot: stone_plot,
        hp: 100,
        charges: 1,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(winner)
        .unwrap()
        .units
        .push(builder);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let finish = Command::HarvestResource {
        builder,
        city: Some(winning_city),
    };
    sim.execute(winner, finish).unwrap();
    sim.execute(winner, order(winning_city, scout.clone()))
        .unwrap();
    sim.execute(winner, Command::EndTurn).unwrap();
    let spacer = sim.game.active_player;
    assert_ne!(spacer, loser);
    assert_ne!(spacer, winner);

    let bank = &sim.game.cities.get(city).unwrap().production_bank;
    assert_eq!(bank.overflow, 0);
    assert_eq!(bank.pending_wonder_salvage, 1250);
    assert!(bank.investment(&lost_wonder).is_none());
    assert!(!sim.game.world.wonder_sites.contains_key(&plot));
    let saved = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    let mut transferred = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    let (spacer_city, _) = found_pyramids_city(&mut replay, spacer);
    sim = replay;
    sim.execute(spacer, order(spacer_city, scout.clone()))
        .unwrap();
    sim.execute(spacer, Command::EndTurn).unwrap();
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, loser);
    let bank = &sim.game.cities.get(city).unwrap().production_bank;
    assert_eq!(bank.pending_wonder_salvage, 0);
    assert_eq!(bank.overflow, 0);
    assert!(bank.invested(&scout) > 1250);
    let retry = Command::EditProductionQueue {
        city,
        edit: QueueEdit::Retry,
    };
    let saved = sim.snapshot_json().unwrap();
    assert!(sim.execute(loser, retry).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), saved);
    let monument = Production::Building("monument".into());
    sim.execute(loser, order(city, monument)).unwrap();
    assert_eq!(production::progress(&sim.game, city), 0);
    assert_eq!(
        sim.game.cities.get(city).unwrap().production_bank.overflow,
        0
    );

    let (spacer_city, _) = found_pyramids_city(&mut transferred, spacer);
    c6_sim::engine::transfer_city(&transferred.rules, &mut transferred.game, city, spacer).unwrap();
    let bank = &transferred.game.cities.get(city).unwrap().production_bank;
    assert_eq!(bank.pending_wonder_salvage, 0);
    assert_eq!(bank.overflow, 0);
    assert!(bank.investments.is_empty());
    for id in [spacer_city, city] {
        transferred
            .execute(spacer, order(id, scout.clone()))
            .unwrap();
    }
    transferred.execute(spacer, Command::EndTurn).unwrap();
    transferred.execute(free_cities, Command::EndTurn).unwrap();
    if transferred.game.active_player == loser {
        transferred.execute(loser, Command::EndTurn).unwrap();
    }
    assert_eq!(transferred.game.active_player, winner);
    transferred.execute(winner, Command::EndTurn).unwrap();
    assert_eq!(transferred.game.active_player, spacer);
    let bank = &transferred.game.cities.get(city).unwrap().production_bank;
    assert_eq!(bank.pending_wonder_salvage, 0);
    assert_eq!(bank.overflow, 0);
    assert!((1..1250).contains(&bank.invested(&scout)));
}

#[test]
fn stock_transfer_rebuilds_production_and_keeps_completed_infrastructure() {
    let (rules, mut game, owner, city, plot) = fixture();
    let loser = game.cities.get(city).unwrap();
    let center = game.board.get(loser.plot).unwrap().district.unwrap();
    let site = loser
        .territory
        .iter()
        .copied()
        .find(|&p| {
            p != loser.plot
                && p != plot
                && !game
                    .systems
                    .geography
                    .wonders
                    .values()
                    .any(|w| w.tiles.contains(&p))
        })
        .unwrap();
    let tile = game.board.get_mut(site).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.feature = None;
    tile.original_vegetation = OriginalVegetation::Absent;
    tile.resource = None;
    tile.improvement = None;
    game.players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("writing".into());
    let campus = Production::District {
        kind: DistrictKind::Campus,
        plot: site,
        layout: DistrictLayout::SinglePlot,
    };
    let unfinished_wonder = wonder("pyramids", plot);
    select(&rules, &mut game, city, unfinished_wonder);
    production::add(&rules, &mut game, city, 2599).unwrap();
    select(&rules, &mut game, city, campus);
    production::add(&rules, &mut game, city, 150).unwrap();
    let district = game.board.get(site).unwrap().district.unwrap();
    assert_eq!(
        game.districts.get(district).unwrap().construction,
        ConstructionStatus::Placed
    );
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    sim.execute(
        owner,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append {
                item: Production::Unit("scout".into()),
            },
        },
    )
    .unwrap();
    let bank = &mut sim.game.cities.get_mut(city).unwrap().production_bank;
    bank.overflow = 175.into();
    bank.pending_wonder_salvage = 1250.into();
    let recipient = sim.game.players.ids().find(|&p| p != owner).unwrap();
    engine::transfer_city(&sim.rules, &mut sim.game, city, recipient).unwrap();
    let captured = sim.game.cities.get(city).unwrap();
    assert_eq!(captured.owner, recipient);
    assert_eq!(captured.districts, vec![center]);
    assert!(captured.production.is_none());
    assert!(captured.production_bank.queue.is_empty());
    assert!(captured.production_bank.investments.is_empty());
    assert_eq!(captured.production_bank.overflow, 0);
    assert_eq!(captured.production_bank.pending_wonder_salvage, 0);
    assert!(sim.game.districts.get(district).is_none());
    assert!(sim.game.board.get(site).unwrap().district.is_none());
    assert!(!sim.game.world.wonder_sites.contains_key(&plot));
}

#[test]
fn stock_wonder_grants_its_policy_slot_once_without_legacy_grant_history() {
    use c6_sim::{ordinary_content::WonderEffect, rules::PolicySlot};

    let (mut rules, mut game, actor, city, plot) = fixture();
    rules
        .wonders
        .get_mut("pyramids")
        .unwrap()
        .effects
        .push(WonderEffect::PolicySlot(PolicySlot::Military));
    game.players.get_mut(actor).unwrap().policy_slot_grants = None;
    let item = wonder("pyramids", plot);
    select(&rules, &mut game, city, item.clone());
    let cost = query::production_cost_in_city(&rules, &game, city, &item).unwrap();
    production::add(&rules, &mut game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        city,
        &mut Vec::new()
    ));
    let grants = game
        .players
        .get(actor)
        .unwrap()
        .policy_slot_grants
        .as_ref()
        .unwrap();
    assert_eq!(
        grants
            .iter()
            .filter(|&&slot| slot == PolicySlot::Military)
            .count(),
        1
    );
    Simulator::new(Arc::new(rules), game).unwrap();
}

#[test]
fn explicit_site_destruction_releases_order_without_recreating_cleared_material() {
    let (rules, mut game, _, city, plot) = fixture();
    let order = wonder("pyramids", plot);
    select(&rules, &mut game, city, order.clone());
    production::wonder_site_removed(&rules, &mut game, plot);
    assert!(!game.world.wonder_sites.contains_key(&plot));
    assert!(game.cities.get(city).unwrap().production.is_none());
    assert!(
        game.cities
            .get(city)
            .unwrap()
            .production_bank
            .investment(&order)
            .is_none()
    );
    assert!(game.board.get(plot).unwrap().feature.is_none());
}

#[test]
fn retained_feature_cannot_be_chopped_or_improved_and_menu_agrees() {
    let (rules, mut game, actor, city, plot) = fixture();
    game.board.get_mut(plot).unwrap().feature = Some(Feature::Rainforest);
    game.board.get_mut(plot).unwrap().original_vegetation =
        OriginalVegetation::Intact(VegetationKind::Rainforest);
    let p = game.players.get_mut(actor).unwrap();
    p.civics.insert("guilds".into());
    p.technologies
        .extend(["bronze_working".into(), "mining".into()]);
    let builder = game.units.insert(Unit {
        owner: actor,
        kind: "builder".into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        charges: 3,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(builder);
    select(&rules, &mut game, city, wonder("chichen_itza", plot));
    select(&rules, &mut game, city, Production::Unit("scout".into()));
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    for command in [
        Command::RemoveFeature { builder },
        Command::ImproveTile {
            builder,
            plot,
            improvement: "farm".into(),
        },
    ] {
        let before = state(&sim.game);
        assert!(sim.validate(actor, &command).is_err());
        let view = sim.player_view().unwrap();
        assert!(!view.allows(&command).unwrap());
        assert!(!view.action_space().unwrap().contains(&command));
        assert!(sim.execute(actor, command).is_err());
        assert_eq!(state(&sim.game), before);
    }
}

#[test]
fn permanent_submergence_removes_the_site_and_its_selected_commitment() {
    let (rules, mut game, _, city, plot) = fixture();
    select(&rules, &mut game, city, wonder("pyramids", plot));
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .lowland = Some(0);
    game.world.co2 = i32::MAX;
    c6_sim::environment::on_round(&rules, &mut game);
    assert!(game.systems.environment.hazards[&plot].submerged);
    assert!(!game.world.wonder_sites.contains_key(&plot));
    assert!(game.cities.get(city).unwrap().production.is_none());
    assert!(
        game.cities
            .get(city)
            .unwrap()
            .production_bank
            .investments
            .is_empty()
    );
}

#[test]
fn another_city_of_same_owner_cannot_start_reserved_wonder() {
    let (rules, mut game, actor, city, plot) = fixture();
    select(&rules, &mut game, city, wonder("pyramids", plot));
    let center = game.cities.get(city).unwrap().plot;
    let other_plot = game
        .board
        .neighbors(center)
        .into_iter()
        .find(|p| *p != plot && game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    let other = game.cities.insert(City {
        owner: actor,
        founder: actor,
        territory: [other_plot].into(),
        ..Default::default()
    });
    game.board.get_mut(other_plot).unwrap().owner = Some(actor);
    game.board.get_mut(other_plot).unwrap().terrain = Terrain::Desert;
    let other_wonder = wonder("pyramids", other_plot);
    let blocked = |game: &Game| {
        assert_eq!(
            query::can_produce(&rules, game, other, &other_wonder).unwrap_err(),
            "another city already started this wonder"
        )
    };
    blocked(&game);
    select(&rules, &mut game, city, Production::Unit("scout".into()));
    blocked(&game);
    select(&rules, &mut game, city, wonder("pyramids", plot));
    game.world.wonder_sites.remove(&plot);
    blocked(&game);
}

#[test]
fn each_wet_feature_wonder_resumes_after_its_own_initial_clearance() {
    for (kind, feature, retained) in [
        ("great_bath", Feature::Floodplains, true),
        ("etemenanki", Feature::Floodplains, true),
        ("mont_st_michel", Feature::Floodplains, true),
        ("mont_st_michel", Feature::Marsh, false),
    ] {
        let (rules, mut game, actor, city, plot) = fixture();
        let p = game.players.get_mut(actor).unwrap();
        p.technologies
            .extend(["irrigation".into(), "pottery".into(), "writing".into()]);
        p.civics.insert("divine_right".into());
        game.board.get_mut(plot).unwrap().feature = Some(feature);
        let order = wonder(kind, plot);
        select(&rules, &mut game, city, order.clone());
        assert_eq!(
            game.board.get(plot).unwrap().feature,
            retained.then_some(feature)
        );
        select(&rules, &mut game, city, Production::Unit("scout".into()));
        select(&rules, &mut game, city, order);
        assert_eq!(
            game.world.wonder_sites[&plot].admitted_feature,
            Some(feature)
        );
    }
}

#[test]
fn mahabodhi_retains_woods_and_resumes_after_placement_adjacency_changes() {
    let (rules, mut game, actor, city, plot) = fixture();
    let center = game.cities.get(city).unwrap().plot;
    let holy_plot = game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| {
            *p != center
                && game.cities.get(city).unwrap().territory.contains(p)
                && game.board.get(*p).unwrap().district.is_none()
        })
        .unwrap();
    let holy = game.districts.insert(District {
        city,
        kind: DistrictKind::HolySite,
        plot: holy_plot,
        buildings: ["shrine".into(), "temple".into()].into(),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(holy);
    game.board.get_mut(holy_plot).unwrap().district = Some(holy);
    let religion = game.world.religions.insert(Religion {
        founder: actor,
        name: "fixture faith".into(),
        beliefs: Default::default(),
        holy_city: Some(city),
    });
    let p = game.players.get_mut(actor).unwrap();
    p.religion = Some(religion);
    p.technologies.insert("mining".into());
    p.civics.insert("theology".into());
    let tile = game.board.get_mut(plot).unwrap();
    tile.feature = Some(Feature::Woods);
    tile.original_vegetation = OriginalVegetation::Intact(VegetationKind::Woods);
    let order = wonder("mahabodhi_temple", plot);
    select(&rules, &mut game, city, order.clone());
    assert_eq!(game.board.get(plot).unwrap().feature, Some(Feature::Woods));
    select(&rules, &mut game, city, Production::Unit("scout".into()));
    game.districts
        .get_mut(holy)
        .unwrap()
        .buildings
        .remove("temple");
    select(&rules, &mut game, city, order);
    assert_eq!(game.board.get(plot).unwrap().feature, Some(Feature::Woods));
}

#[test]
fn completed_wonder_submergence_preserves_historical_completion_claim() {
    let (rules, mut game, actor, city, plot) = fixture();
    select(&rules, &mut game, city, wonder("pyramids", plot));
    production::add(&rules, &mut game, city, rules.wonders["pyramids"].cost).unwrap();
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    next_activation(&mut sim, actor);
    assert!(
        sim.game
            .systems
            .ordinary_content
            .completed_wonder_grants
            .contains("pyramids")
    );
    sim.game
        .systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .lowland = Some(0);
    sim.game.world.co2 = i32::MAX;
    c6_sim::environment::on_round(&sim.rules, &mut sim.game);
    assert!(!sim.game.world.wonder_sites.contains_key(&plot));
    assert!(!sim.game.world.wonders.contains_key("pyramids"));
    assert!(sim.game.board.get(plot).unwrap().wonder.is_none());
    assert!(
        sim.game
            .systems
            .ordinary_content
            .completed_wonder_grants
            .contains("pyramids")
    );
    let other = sim
        .game
        .board
        .neighbors(sim.game.cities.get(city).unwrap().plot)
        .into_iter()
        .find(|p| *p != plot)
        .unwrap();
    assert!(query::can_produce(&sim.rules, &sim.game, city, &wonder("pyramids", other)).is_err());
}

#[test]
fn installed_definition_owns_retention_for_custom_and_stock_keys() {
    use c6_sim::ordinary_content::WonderEffect;
    for (key, keep_declaration) in [("custom_rainforest_wonder", true), ("chichen_itza", false)] {
        let (mut rules, mut game, actor, city, plot) = fixture();
        let mut definition = rules.wonders["chichen_itza"].clone();
        if !keep_declaration {
            definition
                .effects
                .retain(|effect| !matches!(effect, WonderEffect::PreserveFeature(_)));
        }
        rules.wonders.insert(key.into(), definition);
        game.board.get_mut(plot).unwrap().feature = Some(Feature::Rainforest);
        game.board.get_mut(plot).unwrap().original_vegetation =
            OriginalVegetation::Intact(VegetationKind::Rainforest);
        let p = game.players.get_mut(actor).unwrap();
        p.civics.insert("guilds".into());
        p.technologies.insert("bronze_working".into());
        let order = wonder(key, plot);
        select(&rules, &mut game, city, order.clone());
        assert_eq!(
            game.board.get(plot).unwrap().feature,
            keep_declaration.then_some(Feature::Rainforest)
        );
        select(&rules, &mut game, city, Production::Unit("scout".into()));
        select(&rules, &mut game, city, order.clone());
        assert_eq!(
            game.world.wonder_sites[&plot].admitted_feature,
            Some(Feature::Rainforest)
        );
        assert_eq!(
            game.board.get(plot).unwrap().feature,
            keep_declaration.then_some(Feature::Rainforest)
        );
    }
}

#[test]
fn completed_transport_capability_requires_retained_physical_layout() {
    use c6_sim::ordinary_content::WonderEffect;
    let (rules, mut game, actor, city, plot) = fixture();
    select(&rules, &mut game, city, wonder("pyramids", plot));
    production::add(&rules, &mut game, city, rules.wonders["pyramids"].cost).unwrap();
    visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules.clone()), game).unwrap();
    next_activation(&mut sim, actor);
    let mut transport_rules = rules.clone();
    transport_rules
        .wonders
        .get_mut("pyramids")
        .unwrap()
        .effects
        .push(WonderEffect::Canals);
    // Installed capability is authoritative even under an unrelated stock key.
    assert!(production::validate_state(&transport_rules, &sim.game).is_err());
    sim.game.world.wonder_sites.remove(&plot);
    assert!(production::validate_state(&transport_rules, &sim.game).is_err());
    // Older handcrafted ordinary-completion fixtures retain their bounded contract.
    production::validate_state(&rules, &sim.game).unwrap();
}

#[test]
fn flooded_coastal_lowlands_block_new_wonder_sites_without_leaking_under_fog() {
    use c6_sim::{action_space::Availability, production::QueueEdit};

    let (rules, mut game, actor, city, plot) = fixture();
    let order = wonder("pyramids", plot);
    let command = Command::SetProduction {
        city,
        production: order.clone(),
    };
    let scout = Production::Unit("scout".into());
    select(&rules, &mut game, city, scout);
    let append = Command::EditProductionQueue {
        city,
        edit: QueueEdit::Append {
            item: order.clone(),
        },
    };
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let availability = |sim: &Simulator| {
        sim.player_view()
            .unwrap()
            .assess_construction(city, &order, ConstructionMethod::Select)
            .ok()
            .map(|choice| choice.availability)
    };
    let hazard = sim
        .game
        .systems
        .environment
        .hazards
        .entry(plot)
        .or_default();
    hazard.lowland = Some(1);
    hazard.river_floods = 1;
    assert!(matches!(availability(&sim), Some(Availability::Known)));
    assert!(query::can_produce(&sim.rules, &sim.game, city, &order).is_ok());

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&plot);
    let hidden_dry = availability(&sim);
    assert!(matches!(
        &hidden_dry,
        Some(Availability::Unconfirmed { .. })
    ));
    sim.game
        .systems
        .environment
        .hazards
        .get_mut(&plot)
        .unwrap()
        .flooded = true;
    assert_eq!(availability(&sim), hidden_dry);

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(plot);
    assert_eq!(availability(&sim), None);
    let reason = "wonder cannot be placed on flooded Coastal Lowlands";
    assert_eq!(
        query::can_produce(&sim.rules, &sim.game, city, &order).unwrap_err(),
        reason
    );
    for command in [command.clone(), append] {
        let view = sim.player_view().unwrap();
        assert!(!view.allows(&command).unwrap());
        assert!(!view.action_space().unwrap().contains(&command));
        assert_eq!(
            sim.execute(actor, command).unwrap_err(),
            c6_sim::engine::Error::Invalid(reason.into())
        );
    }
    assert!(!sim.game.world.wonder_sites.contains_key(&plot));
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&plot);
    assert_eq!(
        sim.execute(actor, command).unwrap_err(),
        c6_sim::engine::Error::Invalid(
            "construction placement unconfirmed: Coastal Lowland flooding unconfirmed".into(),
        )
    );
}

#[test]
fn existing_wonder_site_can_resume_when_coastal_lowlands_flood() {
    let (rules, mut game, actor, city, plot) = fixture();
    let order = wonder("pyramids", plot);
    select(&rules, &mut game, city, order.clone());
    select(&rules, &mut game, city, Production::Unit("scout".into()));
    let hazard = game.systems.environment.hazards.entry(plot).or_default();
    hazard.lowland = Some(1);
    hazard.flooded = true;
    assert!(query::can_produce(&rules, &game, city, &order).is_ok());

    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let command = Command::SetProduction {
        city,
        production: order,
    };
    let view = sim.player_view().unwrap();
    assert!(view.allows(&command).unwrap());
    assert!(view.action_space().unwrap().contains(&command));
    sim.execute(actor, command).unwrap();
    assert_eq!(
        sim.game.world.wonder_sites[&plot].status,
        ConstructionStatus::Placed
    );
}

#[test]
fn repaired_coastal_lowlands_and_submerged_coast_use_current_wonder_terrain() {
    use c6_sim::{action_space::Availability, ordinary_content::WonderPlacement};

    let (rules, mut game, _, city, plot) = fixture();
    let dry_wonder = wonder("pyramids", plot);
    let hazard = game.systems.environment.hazards.entry(plot).or_default();
    hazard.lowland = Some(1);
    hazard.flooded = true;
    let center = game.cities.get(city).unwrap().plot;
    let city_center = game.board.get(center).unwrap().district.unwrap();
    game.districts
        .get_mut(city_center)
        .unwrap()
        .buildings
        .install("flood_barrier".into());
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let offered = |sim: &Simulator| {
        sim.player_view()
            .unwrap()
            .assess_construction(city, &dry_wonder, ConstructionMethod::Select)
            .is_ok_and(|choice| choice.availability == Availability::Known)
    };
    assert!(offered(&sim));
    assert!(query::can_produce(&sim.rules, &sim.game, city, &dry_wonder).is_ok());

    sim.game
        .systems
        .environment
        .hazards
        .get_mut(&plot)
        .unwrap()
        .submerged = true;
    sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!offered(&sim));
    assert!(query::can_produce(&sim.rules, &sim.game, city, &dry_wonder).is_err());

    Arc::make_mut(&mut sim.rules)
        .wonders
        .get_mut("pyramids")
        .unwrap()
        .placement = vec![WonderPlacement::Water];
    assert!(offered(&sim));
    assert!(query::can_produce(&sim.rules, &sim.game, city, &dry_wonder).is_ok());
}
