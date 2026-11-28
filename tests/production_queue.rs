use c6_sim::model::UnitKind;
use super::owner_activation::next_activation;
use c6_sim::model::BuildingKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::ProjectKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    engine::{Command, Simulator, complete_city_production, grant_research},
    ids::{CityId, DistrictId, PlayerId},
    model::{City, OriginalVegetation, Production, Terrain},
    production::{self, ConstructionStatus, QueueEdit},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    tactics::RepairTarget,
    visibility,
};
use std::sync::Arc;

fn fixture(rules: Ruleset) -> (Simulator, PlayerId, CityId) {
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let actor = sim.game.active_player;
    crate::founding::found_first_city(&mut sim, actor);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    let city = player.cities[0];
    (sim, actor, city)
}

fn current(sim: &Simulator, city: CityId) -> &City {
    sim.game.cities.get(city).unwrap()
}

fn edit(city: CityId, edit: QueueEdit) -> Command {
    Command::EditProductionQueue { city, edit }
}

fn append(city: CityId, item: &Production) -> Command {
    edit(city, QueueEdit::Append { item: item.clone() })
}

fn unit(key: UnitKind) -> Production {
    Production::Unit(key.into())
}

fn building(key: BuildingKind) -> Production {
    Production::Building(key)
}

fn add_to_completion(sim: &mut Simulator, city: CityId, extra: i32) {
    let item = current(sim, city).production.as_ref().unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, item).unwrap();
    let progress = production::progress(&sim.game, city);
    production::add(
        &sim.rules,
        &mut sim.game,
        city,
        (cost - progress + extra).max(0),
    )
    .unwrap();
}

fn finish_active(sim: &mut Simulator, city: CityId) {
    add_to_completion(sim, city, 0);
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
}

fn university_fixture(rules: Ruleset) -> (Simulator, PlayerId, CityId, DistrictId) {
    let (mut sim, actor, city) = fixture(rules);
    for tech in [
        &ResearchKey::Technology(TechnologyId::Writing),
        &ResearchKey::Technology(TechnologyId::Education),
    ] {
        grant_research(&sim.rules, &mut sim.game, actor, tech, false).unwrap();
    }
    let plot = current(&sim, city)
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            query::can_place_district(&sim.rules, &sim.game, city, plot, DistrictKind::Campus)
                .is_ok()
        })
        .unwrap();
    let campus = Production::District {
        kind: DistrictKind::Campus,
        plot,
        layout: Default::default(),
    };
    for item in [&campus, &building(BuildingKind::Library)] {
        sim.execute(actor, append(city, item)).unwrap();
        finish_active(&mut sim, city);
    }
    let district = sim.game.board.get(plot).unwrap().district.unwrap();
    (sim, actor, city, district)
}

fn pillage_university_prerequisite(
    sim: &mut Simulator,
    district: DistrictId,
    pillage_campus: bool,
) -> Production {
    let campus = sim.game.districts.get_mut(district).unwrap();
    let repair = if pillage_campus {
        campus.pillaged = true;
        RepairTarget::District(district)
    } else {
        campus.buildings.set_pillaged(BuildingKind::Library, true);
        RepairTarget::Building {
            district,
            building: BuildingKind::Library,
        }
    };
    Production::Repair(repair)
}

#[test]
fn building_with_pillaged_prerequisite_can_be_requeued_after_repair() {
    let rules = Ruleset::stock();
    let (mut sim, actor, city, campus) = university_fixture(rules);
    let university = building(BuildingKind::University);
    let scout = unit(UnitKind::Scout);
    for item in [&building(BuildingKind::Monument), &university, &scout] {
        sim.execute(actor, append(city, item)).unwrap();
    }
    pillage_university_prerequisite(&mut sim, campus, false);

    finish_active(&mut sim, city);
    let c = current(&sim, city);
    assert_eq!(c.production, Some(scout.clone()));
    assert!(c.production_bank.queue.is_empty());
    assert!(sim.validate(actor, &append(city, &university)).is_err());
    let repair = Production::Repair(RepairTarget::Building {
        district: campus,
        building: BuildingKind::Library,
    });
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: repair,
        },
    )
    .unwrap();
    finish_active(&mut sim, city);
    assert!(sim.validate(actor, &append(city, &university)).is_ok());
}

#[test]
fn recurring_work_keeps_the_original_building_yield_and_uses_the_next_orders_rate() {
    use c6_sim::{
        diplomacy::{CityState, CityStateCategory, CityStateIdentity},
        model::{Player, PlayerKind},
    };

    let (mut sim, actor, city, campus) = university_fixture(Ruleset::stock());
    let state = sim.game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    sim.game.systems.diplomacy.city_states.insert(
        state,
        CityState {
            identity: CityStateIdentity::Brussels,
            category: CityStateCategory::Industrial,
            quests: Default::default(),
        },
    );
    let player = sim.game.players.get_mut(actor).unwrap();
    player.envoys.insert(state, 1);
    player
        .civics
        .extend([CivicId::CodeOfLaws, CivicId::Craftsmanship]);
    player.civic_research.selected = Some(ResearchKey::Civic(CivicId::ForeignTrade));
    player.policies = [PolicyKind::Agoge, PolicyKind::GodKing].into();
    let university = building(BuildingKind::University);
    let warrior = unit(UnitKind::Warrior);
    sim.execute(actor, append(city, &university)).unwrap();
    let prior_work = 123;
    production::add(&sim.rules, &mut sim.game, city, prior_work).unwrap();
    sim.execute(actor, append(city, &warrior)).unwrap();
    pillage_university_prerequisite(&mut sim, campus, false);

    let building_yield = query::city_yields(&sim.rules, &sim.game, city).production;
    let mut replacement = sim.game.clone();
    production::select(&sim.rules, &mut replacement, city, warrior.clone()).unwrap();
    let unit_yield = query::city_yields(&sim.rules, &replacement, city).production;
    assert_eq!(building_yield - unit_yield, 100);
    let credited = query::production_yield(&sim.rules, &replacement, city, building_yield);
    assert!(credited > building_yield);

    next_activation(&mut sim, actor);
    let c = current(&sim, city);
    assert_eq!(c.production, Some(warrior));
    assert!(c.production_bank.queue.is_empty());
    assert_eq!(c.production_bank.invested(&university), prior_work);
    assert_eq!(production::progress(&sim.game, city), credited);
}

#[test]
fn direct_work_skips_an_invalid_active_building_and_preserves_its_investment() {
    let (mut sim, actor, city, campus) = university_fixture(Ruleset::stock());
    let university = building(BuildingKind::University);
    let monument = building(BuildingKind::Monument);
    sim.execute(actor, append(city, &university)).unwrap();
    let prior_work = 123;
    production::add(&sim.rules, &mut sim.game, city, prior_work).unwrap();
    sim.execute(actor, append(city, &monument)).unwrap();
    pillage_university_prerequisite(&mut sim, campus, true);

    let new_work = 465;
    production::add(&sim.rules, &mut sim.game, city, new_work).unwrap();
    let c = current(&sim, city);
    assert_eq!(c.production, Some(monument));
    assert!(c.production_bank.queue.is_empty());
    assert_eq!(c.production_bank.invested(&university), prior_work);
    assert_eq!(production::progress(&sim.game, city), new_work);
}

#[test]
fn overflow_reaches_next_copy_and_activation_resolves_only_one_unit() {
    let (mut sim, actor, city) = fixture(Ruleset::stock());
    let scout = unit(UnitKind::Scout);
    for _ in 0..3 {
        sim.execute(actor, append(city, &scout)).unwrap();
    }
    let base = query::city_yields(&sim.rules, &sim.game, city).production;
    assert!(base > 75);
    add_to_completion(&mut sim, city, 75 - base);
    assert_eq!(current(&sim, city).production_bank.investments.len(), 1);
    next_activation(&mut sim, actor);
    let c = current(&sim, city);
    assert_eq!(c.production, Some(scout.clone()));
    assert_eq!(c.production_bank.queue, vec![scout.clone()]);
    assert_eq!(c.production_bank.invested(&scout), 0);
    assert_eq!(c.production_bank.overflow, 75);
    let scouts = |sim: &Simulator| {
        sim.game
            .units
            .iter()
            .filter(|(_, u)| u.owner == actor && u.kind == UnitKind::Scout)
            .count()
    };
    assert_eq!(scouts(&sim), 1);
    assert!(!complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
    let base = query::city_yields(&sim.rules, &sim.game, city).production;
    next_activation(&mut sim, actor);
    assert_eq!(scouts(&sim), 1);
    assert_eq!(current(&sim, city).production_bank.queue, vec![scout]);
    assert_eq!(current(&sim, city).production_bank.overflow, 0);
    assert_eq!(production::progress(&sim.game, city), base + 75);
}

#[test]
fn owner_activation_carries_only_raw_work_to_the_next_order() {
    for (policy, bonus) in [(PolicyKind::Discipline, 0), (PolicyKind::Agoge, 50)] {
        let (mut sim, actor, city) = fixture(Ruleset::stock());
        let player = sim.game.players.get_mut(actor).unwrap();
        player
            .civics
            .extend([CivicId::CodeOfLaws, CivicId::Craftsmanship]);
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::ForeignTrade));
        player.policies = [policy, PolicyKind::GodKing].into();
        let warrior = unit(UnitKind::Warrior);
        let next = building(BuildingKind::Monument);
        sim.execute(actor, append(city, &warrior)).unwrap();
        sim.execute(actor, append(city, &next)).unwrap();
        let base = query::city_yields(&sim.rules, &sim.game, city).production;
        let multiplier = 100 + bonus;
        assert!(base > 100);
        assert_eq!(
            query::production_yield(&sim.rules, &sim.game, city, base),
            base * multiplier / 100
        );
        let remaining = 101;
        add_to_completion(&mut sim, city, -remaining);
        next_activation(&mut sim, actor);
        assert_eq!(current(&sim, city).production, Some(next));
        assert_eq!(production::progress(&sim.game, city), 0);
        assert_eq!(
            current(&sim, city).production_bank.overflow,
            base - remaining
        );
    }
}

#[test]
fn militaristic_envoy_work_completes_a_unit_without_increasing_its_carry() {
    use c6_sim::{
        diplomacy::{CityState, CityStateCategory, CityStateIdentity},
        model::{Player, PlayerKind},
    };
    let (mut sim, actor, city) = fixture(Ruleset::stock());
    let warrior = unit(UnitKind::Warrior);
    let next = building(BuildingKind::Monument);
    sim.execute(actor, append(city, &warrior)).unwrap();
    sim.execute(actor, append(city, &next)).unwrap();
    let generic = query::city_yields(&sim.rules, &sim.game, city).production;
    let state = sim.game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    sim.game.systems.diplomacy.city_states.insert(
        state,
        CityState {
            identity: CityStateIdentity::Kabul,
            category: CityStateCategory::Militaristic,
            quests: Default::default(),
        },
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .envoys
        .insert(state, 1);
    let category = query::city_yields(&sim.rules, &sim.game, city).production;
    assert_eq!(category - generic, 100);
    add_to_completion(&mut sim, city, -generic - 50);
    next_activation(&mut sim, actor);
    assert_eq!(current(&sim, city).production, Some(next));
    assert_eq!(current(&sim, city).production_bank.overflow, 0);
}

#[test]
fn queued_district_places_and_locks_current_cost_when_it_reaches_the_front() {
    let (mut sim, actor, city) = fixture(Ruleset::stock());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Writing);
    let monument = building(BuildingKind::Monument);
    let library = building(BuildingKind::Library);
    let grants = Production::Project(ProjectKind::CampusResearchGrants);
    sim.execute(actor, append(city, &monument)).unwrap();
    let place = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find_map(|c| match c {
            Command::EditProductionQueue {
                edit: QueueEdit::Append { item },
                ..
            } if matches!(&item, Production::District { kind, .. } if *kind == DistrictKind::Campus) => {
                Some(item)
            }
            _ => None,
        })
        .unwrap();
    let Production::District { plot, .. } = place else {
        unreachable!()
    };
    let original_price =
        query::production_cost_in_city(&sim.rules, &sim.game, city, &place).unwrap();
    sim.execute(actor, append(city, &place)).unwrap();
    assert_eq!(current(&sim, city).production, Some(monument.clone()));
    assert!(sim.game.board.get(plot).unwrap().district.is_none());
    assert!(
        current(&sim, city)
            .production_bank
            .investment(&place)
            .is_none()
    );
    sim.execute(actor, append(city, &place)).unwrap();
    assert_eq!(
        current(&sim, city).production_bank.queue,
        [place.clone(), place.clone()]
    );
    sim.execute(actor, edit(city, QueueEdit::Remove { index: 0 }))
        .unwrap();
    assert!(sim.game.board.get(plot).unwrap().district.is_none());
    assert!(sim.execute(actor, append(city, &library)).is_err());
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    assert_eq!(current(&sim, city).production_bank.queue, [place.clone()]);
    let check_dependents_blocked = |sim: &mut Simulator| {
        for item in [&library, &grants] {
            let command = append(city, item);
            assert!(!sim.player_view().unwrap().allows(&command).unwrap());
            assert!(sim.execute(actor, command).is_err());
        }
    };
    check_dependents_blocked(&mut sim);

    assert!(
        grant_research(
            &sim.rules,
            &mut sim.game,
            actor,
            &ResearchKey::Technology(TechnologyId::Mining),
            false
        )
        .unwrap()
    );
    let live_price = query::production_cost_in_city(&sim.rules, &sim.game, city, &place).unwrap();
    assert_ne!(original_price, live_price);
    add_to_completion(&mut sim, city, 83);
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
    assert_eq!(current(&sim, city).production.as_ref(), Some(&place));
    let district = sim.game.board.get(plot).unwrap().district.unwrap();
    assert_eq!(
        sim.game.districts.get(district).unwrap().construction,
        ConstructionStatus::Placed
    );
    assert_eq!(current(&sim, city).production_bank.invested(&place), 0);
    let scout = unit(UnitKind::Scout);
    sim.execute(actor, append(city, &scout)).unwrap();
    let active_copy = append(city, &place);
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&active_copy)
    );
    sim.execute(actor, active_copy).unwrap();
    check_dependents_blocked(&mut sim);
    assert_eq!(
        sim.game.districts.get(district).unwrap().construction_cost,
        live_price
    );
    add_to_completion(&mut sim, city, 83);
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
    assert_eq!(current(&sim, city).production.as_ref(), Some(&scout));
    assert_eq!(current(&sim, city).production_bank.queue, [place.clone()]);
    sim.execute(actor, edit(city, QueueEdit::RemoveActive))
        .unwrap();
    assert!(current(&sim, city).production.is_none());
    assert!(current(&sim, city).production_bank.queue.is_empty());
    for item in [&library, &grants] {
        let command = append(city, item);
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&command)
        );
        sim.execute(actor, command).unwrap();
    }
    for next in [Some(grants), None] {
        add_to_completion(&mut sim, city, 83);
        assert!(complete_city_production(
            &sim.rules,
            &mut sim.game,
            city,
            &mut Vec::new()
        ));
        assert_eq!(current(&sim, city).production, next);
        assert_eq!(
            sim.game.districts.get(district).unwrap().construction_cost,
            live_price
        );
    }
    assert!(
        sim.game
            .districts
            .get(district)
            .unwrap()
            .buildings
            .is_unpillaged(BuildingKind::Library)
    );
}

#[test]
fn district_order_round_trips_from_pause_through_queued_completion() {
    let (mut sim, actor, city) = fixture(Ruleset::stock());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Writing);
    let plot = current(&sim, city)
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            query::can_place_district(&sim.rules, &sim.game, city, plot, DistrictKind::Campus)
                .is_ok()
        })
        .unwrap();
    let order = Production::District {
        kind: DistrictKind::Campus,
        plot,
        layout: Default::default(),
    };
    let append_campus = append(city, &order);
    let serialized_command = serde_json::to_value(&append_campus).unwrap();
    assert_eq!(
        serialized_command["EditProductionQueue"]["edit"]["Append"]["item"]["District"]["kind"],
        DistrictKind::Campus.as_str()
    );
    sim.execute(actor, serde_json::from_value(serialized_command).unwrap())
        .unwrap();
    production::add(&sim.rules, &mut sim.game, city, 123).unwrap();
    let site = sim.game.board.get(plot).unwrap().district.unwrap();
    let locked_cost = sim.game.districts.get(site).unwrap().construction_cost;
    let scout = unit(UnitKind::Scout);
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: scout.clone(),
        },
    )
    .unwrap();

    let restore = |sim: &Simulator| {
        let snapshot = sim.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
        assert_eq!(restored.snapshot_json().unwrap(), snapshot);
        assert_eq!(restored.game.board.get(plot).unwrap().district, Some(site));
        let district = restored.game.districts.get(site).unwrap();
        assert_eq!(district.kind, DistrictKind::Campus);
        assert_eq!(district.construction, ConstructionStatus::Placed);
        assert_eq!(district.construction_cost, locked_cost);
        assert_eq!(
            current(&restored, city).production_bank.invested(&order),
            123
        );
        restored
    };
    sim = restore(&sim);
    assert!(current(&sim, city).production_bank.queue.is_empty());
    assert_eq!(current(&sim, city).production, Some(scout));

    sim.execute(actor, append_campus).unwrap();
    sim = restore(&sim);
    assert_eq!(
        current(&sim, city).production_bank.queue,
        vec![order.clone()]
    );
    sim.execute(actor, edit(city, QueueEdit::RemoveActive))
        .unwrap();
    assert_eq!(current(&sim, city).production.as_ref(), Some(&order));
    assert_eq!(production::progress(&sim.game, city), 123);

    add_to_completion(&mut sim, city, 0);
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
    assert_eq!(sim.game.board.get(plot).unwrap().district, Some(site));
    assert!(production::district_operational(
        sim.game.districts.get(site).unwrap()
    ));
    assert!(
        current(&sim, city)
            .production_bank
            .investment(&order)
            .is_none()
    );
}

fn pyramids_fixture() -> (Simulator, PlayerId, CityId, [Production; 2]) {
    let (mut sim, actor, city) = fixture(Ruleset::stock());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Masonry);
    let c = current(&sim, city);
    let mut plots = c.territory.iter().copied().filter(|&plot| {
        plot != c.plot
            && !sim
                .game
                .systems
                .geography
                .wonders
                .values()
                .any(|w| w.tiles.contains(&plot))
    });
    let plots = [plots.next().unwrap(), plots.next().unwrap()];
    let wonders = plots.map(|plot| {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Desert;
        tile.hills = false;
        tile.feature = None;
        tile.original_vegetation = OriginalVegetation::Absent;
        tile.resource = None;
        tile.improvement = None;
        Production::Wonder {
            kind: WonderKind::Pyramids,
            plot,
            layout: Default::default(),
        }
    });
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, city, wonders)
}

#[test]
fn queued_wonder_race_loss_releases_only_its_site_and_refunds_banked_work() {
    let (mut sim, actor, city, [wonder, _]) = pyramids_fixture();
    let Production::Wonder { plot, .. } = wonder else {
        unreachable!()
    };
    let scout = unit(UnitKind::Scout);
    let old_road = sim.game.board.get(plot).unwrap().road;
    sim.execute(actor, append(city, &scout)).unwrap();
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&append(city, &wonder))
            .unwrap()
    );
    sim.execute(actor, append(city, &wonder)).unwrap();
    assert_eq!(current(&sim, city).production.as_ref(), Some(&scout));
    assert_eq!(current(&sim, city).production_bank.queue, [wonder.clone()]);
    assert!(
        current(&sim, city)
            .production_bank
            .investment(&wonder)
            .is_none()
    );
    assert!(!production::wonder_site_reserved(&sim.game, plot));
    assert_eq!(sim.game.board.get(plot).unwrap().road, old_road);
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);

    sim.execute(actor, edit(city, QueueEdit::SwapActive { index: 0 }))
        .unwrap();
    assert!(production::wonder_site_reserved(&sim.game, plot));
    assert!(sim.game.board.get(plot).unwrap().road.exists());
    production::add(&sim.rules, &mut sim.game, city, 300).unwrap();
    sim.execute(actor, edit(city, QueueEdit::SwapActive { index: 0 }))
        .unwrap();
    let before = current(&sim, city);
    assert_eq!(before.production_bank.queue, vec![wonder.clone()]);
    assert_eq!(before.production_bank.invested(&wonder), 300);
    assert!(production::wonder_site_reserved(&sim.game, plot));

    let elsewhere = Production::Wonder {
        kind: WonderKind::Pyramids,
        plot: before.plot,
        layout: Default::default(),
    };
    // Exercise the shared completion cleanup. The winner has a different site.
    production::acquisition_completed(&mut sim.game, city, &elsewhere);
    let after = current(&sim, city);
    assert_eq!(after.production, Some(scout));
    assert!(after.production_bank.queue.is_empty());
    assert!(after.production_bank.investment(&wonder).is_none());
    assert_eq!(after.production_bank.overflow, 150);
    assert!(!production::wonder_site_reserved(&sim.game, plot));
}

#[test]
fn explicit_wonder_queue_entries_keep_their_plots_when_the_front_is_swapped() {
    let (mut sim, actor, city, [first, alternate]) = pyramids_fixture();
    let Production::Wonder {
        plot: original_plot,
        ..
    } = first
    else {
        unreachable!()
    };
    let Production::Wonder {
        plot: alternate_plot,
        ..
    } = alternate
    else {
        unreachable!()
    };
    let scout = unit(UnitKind::Scout);
    for order in [&scout, &first, &first] {
        sim.execute(actor, append(city, order)).unwrap();
    }
    let swap = |index| edit(city, QueueEdit::SwapActive { index });
    sim.execute(actor, swap(0)).unwrap();
    production::add(&sim.rules, &mut sim.game, city, 125).unwrap();
    // A raw alternate plot request can be stored even though the menu only offers
    // the retained site. An exact normal append is a resume of that site.
    let alternate_append = append(city, &alternate);
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&alternate_append)
            .unwrap()
    );
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&alternate_append)
    );
    sim.execute(actor, alternate_append).unwrap();
    sim.execute(actor, append(city, &first)).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    assert_eq!(snapshot.matches("\"explicit_wonder_placement\"").count(), 2);

    // The first explicit duplicate is blocked by the newly placed site. The
    // valid Scout becomes active and the later resume keeps its queue position.
    sim.execute(actor, swap(1)).unwrap();
    assert_eq!(current(&sim, city).production.as_ref(), Some(&scout));
    assert_eq!(
        current(&sim, city).production_bank.queue,
        [first.clone(), alternate.clone(), first.clone()]
    );
    // The alternate request checks its own plot, then works the existing site.
    sim.execute(actor, swap(1)).unwrap();
    assert_eq!(current(&sim, city).production.as_ref(), Some(&first));
    assert_eq!(production::progress(&sim.game, city), 125);
    assert!(production::wonder_site_reserved(&sim.game, original_plot));
    assert!(!production::wonder_site_reserved(&sim.game, alternate_plot));
    sim.execute(actor, swap(1)).unwrap();
    assert_eq!(
        current(&sim, city).production_bank.queue,
        [first.clone(), alternate.clone(), first.clone()]
    );
    // Removing the pending plot requests still leaves the exact resume available.
    for _ in 0..2 {
        sim.execute(actor, edit(city, QueueEdit::Remove { index: 0 }))
            .unwrap();
    }
    sim.execute(actor, edit(city, QueueEdit::RemoveActive))
        .unwrap();
    assert_eq!(current(&sim, city).production, Some(first));
    assert_eq!(production::progress(&sim.game, city), 125);
    sim.execute(actor, append(city, &alternate)).unwrap();
    add_to_completion(&mut sim, city, 0);
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
    assert!(current(&sim, city).production_bank.queue.is_empty());
    assert!(!production::wonder_site_reserved(&sim.game, alternate_plot));
}
