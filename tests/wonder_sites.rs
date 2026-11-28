use c6_sim::model::ImprovementKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::model::BuildingKind;
use c6_sim::model::WonderKind;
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
    crate::founding::found_first_city(sim, actor);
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
    player.technologies.insert(TechnologyId::Masonry);
    player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (city, plot)
}
fn wonder(kind: WonderKind, plot: PlotId) -> Production {
    Production::Wonder {
        kind,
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
fn resource_and_clearance_rejections_are_atomic_including_special_reveal() {
    for (resource, feature, tech) in [
        (Some(ResourceKind::Diamonds), None, None),
        (
            Some(ResourceKind::Iron),
            None,
            Some(TechnologyId::BronzeWorking),
        ),
        (Some(ResourceKind::Wheat), None, None),
        (None, Some(Feature::Woods), None),
        (None, Some(Feature::Marsh), None),
    ] {
        let (rules, mut game, actor, city, plot) = fixture();
        let p = game.board.get_mut(plot).unwrap();
        p.resource = resource;
        p.feature = feature;
        if let Some(tech) = tech {
            game.players
                .get_mut(actor)
                .unwrap()
                .technologies
                .insert(tech);
        }
        let before = state(&game);
        assert!(
            production::select(&rules, &mut game, city, wonder(WonderKind::Pyramids, plot))
                .is_err()
        );
        assert_eq!(state(&game), before);
    }
    let (rules, mut game, actor, city, plot) = fixture();
    game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Iron);
    game.systems
        .culture
        .people_effects
        .revealed_resources
        .entry(actor)
        .or_default()
        .insert(ResourceKind::Iron);
    assert!(
        production::select(&rules, &mut game, city, wonder(WonderKind::Pyramids, plot)).is_err()
    );
}

#[test]
fn revealed_hidden_deposit_does_not_invalidate_site_and_connects_before_completion() {
    let (rules, mut game, actor, city, plot) = fixture();
    game.board.get_mut(plot).unwrap().resource = Some(ResourceKind::Iron);
    let order = wonder(WonderKind::Pyramids, plot);
    select(&rules, &mut game, city, order.clone());
    assert_eq!(
        game.board.get(plot).unwrap().resource,
        Some(ResourceKind::Iron)
    );
    assert!(
        !c6_sim::unit_economy::resource_income(&rules, &game, actor)
            .contains_key(&ResourceKind::Iron)
    );
    select(
        &rules,
        &mut game,
        city,
        Production::Unit(UnitKind::Scout.into()),
    );
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::BronzeWorking);
    select(&rules, &mut game, city, order);
    assert_eq!(
        c6_sim::unit_economy::resource_income(&rules, &game, actor)[&ResourceKind::Iron],
        2
    );
}

#[test]
fn active_wonder_salvage_finishes_replacement_and_carries_only_raw_refund() {
    for (remaining, carry) in [(1700, 0), (950, 300), (0, 1250)] {
        let (rules, game, loser, city, plot) = fixture();
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        let warrior = Production::Unit(UnitKind::Warrior.into());
        select(&sim.rules, &mut sim.game, city, warrior.clone());
        let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &warrior).unwrap();
        production::add(&sim.rules, &mut sim.game, city, cost - remaining).unwrap();
        let lost = wonder(WonderKind::Pyramids, plot);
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
        let winning_order = wonder(WonderKind::Pyramids, winning_plot);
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
            .extend([CivicId::CodeOfLaws, CivicId::Craftsmanship]);
        player.policies = [PolicyKind::Agoge, PolicyKind::GodKing].into();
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
            .insert(TechnologyId::Pottery);
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        wonder(WonderKind::GreatBath, plot)
    };
    let bath = great_bath(&mut sim, loser, city, plot);
    select(&sim.rules, &mut sim.game, city, bath.clone());
    let bath_cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &bath).unwrap();
    production::add(&sim.rules, &mut sim.game, city, bath_cost - 500).unwrap();
    select(
        &sim.rules,
        &mut sim.game,
        city,
        wonder(WonderKind::Pyramids, plot),
    );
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
    let pyramids = wonder(WonderKind::Pyramids, winning_plot);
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
    assert_eq!(
        sim.game.world.wonders.get(&WonderKind::Pyramids),
        Some(&winning_city)
    );
    assert_eq!(
        sim.game.world.wonders.get(&WonderKind::GreatBath),
        Some(&city)
    );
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
fn inactive_wonder_salvage_waits_for_activation_across_snapshot_and_transfer() {
    let (rules, game, loser, city, plot) = fixture_with_players(3);
    let free_cities = game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let lost_wonder = wonder(WonderKind::Pyramids, plot);
    let order = |city, production| Command::SetProduction { city, production };
    sim.execute(loser, order(city, lost_wonder.clone()))
        .unwrap();
    production::add(&sim.rules, &mut sim.game, city, 2599).unwrap();

    // An unfinished alternate order keeps its own work when the Wonder is lost.
    let scout = Production::Unit(UnitKind::Scout.into());
    sim.execute(loser, order(city, scout.clone())).unwrap();
    sim.execute(loser, Command::EndTurn).unwrap();
    let winner = sim.game.active_player;
    let (winning_city, winning_plot) = found_pyramids_city(&mut sim, winner);
    let rival_wonder = wonder(WonderKind::Pyramids, winning_plot);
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
    sim.game.board.get_mut(stone_plot).unwrap().resource = Some(ResourceKind::Stone);
    let builder = sim.game.units.insert(Unit {
        owner: winner,
        kind: UnitKind::Builder,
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
    let monument = Production::Building(BuildingKind::Monument);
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
fn explicit_site_destruction_releases_order_without_recreating_cleared_material() {
    let (rules, mut game, _, city, plot) = fixture();
    let order = wonder(WonderKind::Pyramids, plot);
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
fn permanent_submergence_removes_the_site_and_its_selected_commitment() {
    let (rules, mut game, _, city, plot) = fixture();
    select(&rules, &mut game, city, wonder(WonderKind::Pyramids, plot));
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .lowland = Some(0);
    vegetation_fixture::advance_climate_to(&rules, &mut game, 7);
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
fn flooded_coastal_lowlands_block_new_wonder_sites_without_leaking_under_fog() {
    use c6_sim::{action_space::Availability, production::QueueEdit};

    let (rules, mut game, actor, city, plot) = fixture();
    let order = wonder(WonderKind::Pyramids, plot);
    let command = Command::SetProduction {
        city,
        production: order.clone(),
    };
    let scout = Production::Unit(UnitKind::Scout.into());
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
    let order = wonder(WonderKind::Pyramids, plot);
    select(&rules, &mut game, city, order.clone());
    select(
        &rules,
        &mut game,
        city,
        Production::Unit(UnitKind::Scout.into()),
    );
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
    let dry_wonder = wonder(WonderKind::Pyramids, plot);
    let hazard = game.systems.environment.hazards.entry(plot).or_default();
    hazard.lowland = Some(1);
    hazard.flooded = true;
    let center = game.cities.get(city).unwrap().plot;
    let city_center = game.board.get(center).unwrap().district.unwrap();
    game.districts
        .get_mut(city_center)
        .unwrap()
        .buildings
        .install(BuildingKind::FloodBarrier);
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
        .get_mut(WonderKind::Pyramids)
        .unwrap()
        .placement = vec![WonderPlacement::Water];
    assert!(offered(&sim));
    assert!(query::can_produce(&sim.rules, &sim.game, city, &dry_wonder).is_ok());
}
