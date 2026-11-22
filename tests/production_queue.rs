use c6_sim::{
    engine::{Command, Currency, Obligation, Simulator, complete_city_production, transfer_city},
    ids::{CityId, PlayerId},
    model::{City, OriginalVegetation, Production, Terrain},
    production::{self, ConstructionStatus, PRODUCTION_QUEUE_LIMIT, QueueEdit},
    query,
    rules::{ProjectDef, Ruleset},
    setup::{GameConfig, new_game},
    unit_economy::ResourcePayment,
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
    let founding = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|c| matches!(c, Command::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, founding).unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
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

fn unit(key: &str) -> Production {
    Production::Unit(key.into())
}

fn building(key: &str) -> Production {
    Production::Building(key.into())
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

#[test]
fn queue_commands_round_trip_and_validate_limits_edits_and_ownership() {
    let (mut sim, actor, city) = fixture(Ruleset::stock());
    let scout = unit("scout");
    let monument = building("monument");
    let first = append(city, &scout);
    let decision = sim.decision();
    assert!(decision.mandatory.contains(&Obligation::Production(city)));
    assert!(decision.is_required_command(&first));
    assert!(decision.action_space.contains(&first));
    let roundtrip =
        serde_json::from_str::<Command>(&serde_json::to_string(&first).unwrap()).unwrap();
    sim.execute(actor, roundtrip).unwrap();
    assert!(
        !sim.decision()
            .mandatory
            .contains(&Obligation::Production(city))
    );
    production::add(&sim.rules, &mut sim.game, city, 123).unwrap();

    sim.execute(actor, append(city, &monument)).unwrap();
    assert!(sim.execute(actor, append(city, &monument)).is_err());
    for _ in 2..PRODUCTION_QUEUE_LIMIT {
        sim.execute(actor, append(city, &scout)).unwrap();
    }
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(actor, append(city, &scout)).is_err());
    assert!(
        sim.execute(actor, edit(city, QueueEdit::Move { from: 0, to: 7 }))
            .is_err()
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), before);

    let move_order = edit(city, QueueEdit::Move { from: 0, to: 2 });
    assert!(restored.decision().action_space.contains(&move_order));
    restored.execute(actor, move_order).unwrap();
    let swap = edit(city, QueueEdit::SwapActive { index: 2 });
    assert!(restored.decision().action_space.contains(&swap));
    restored.execute(actor, swap).unwrap();
    let c = current(&restored, city);
    assert_eq!(c.production, Some(monument));
    assert_eq!(c.production_bank.queue, vec![scout.clone(); 7]);
    assert_eq!(c.production_bank.invested(&scout), 123);

    let other = restored
        .game
        .players
        .iter()
        .find(|(id, _)| *id != actor)
        .unwrap()
        .0;
    restored.game.active_player = other;
    assert!(
        restored
            .execute(other, edit(city, QueueEdit::RemoveActive))
            .is_err()
    );
    let plot = current(&restored, city).plot;
    let observer = restored.game.players.get_mut(other).unwrap();
    observer.visible.insert(plot);
    observer.discovered.insert(plot);
    let foreign = visibility::observe(&restored.rules, &restored.game, other).unwrap();
    assert!(
        foreign
            .cities
            .iter()
            .find(|(id, _)| *id == city)
            .unwrap()
            .1
            .owned
            .is_none()
    );
}

#[test]
fn overflow_reaches_next_copy_and_turn_resolves_only_one_unit() {
    let (mut sim, actor, city) = fixture(Ruleset::stock());
    let scout = unit("scout");
    for _ in 0..3 {
        sim.execute(actor, append(city, &scout)).unwrap();
    }
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &scout).unwrap();
    add_to_completion(&mut sim, city, cost + 75);
    assert_eq!(current(&sim, city).production_bank.investments.len(), 1);
    sim.execute(actor, Command::EndTurn).unwrap();
    let c = current(&sim, city);
    assert_eq!(c.production, Some(scout.clone()));
    assert_eq!(c.production_bank.queue, vec![scout.clone()]);
    assert!(c.production_bank.invested(&scout) >= cost + 75);
    assert_eq!(c.production_bank.overflow, 0);
    let scouts = |sim: &Simulator| {
        sim.game
            .units
            .iter()
            .filter(|(_, u)| u.owner == actor && u.kind == "scout")
            .count()
    };
    assert_eq!(scouts(&sim), 1);
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut Vec::new()
    ));
    assert_eq!(scouts(&sim), 2);
    assert!(current(&sim, city).production_bank.queue.is_empty());
    assert!(production::progress(&sim.game, city) >= 75);
}

const PAID_PROJECT: &str = "production_queue_paid_project";

fn paid_project_fixture() -> (Simulator, PlayerId, CityId, Production) {
    let mut rules = Ruleset::stock();
    rules.projects.insert(
        PAID_PROJECT.into(),
        ProjectDef {
            name: "Paid project".into(),
            cost: 800,
            start_resource: Some(ResourcePayment {
                resource: "iron".into(),
                amount: 5,
            }),
            ..Default::default()
        },
    );
    let (sim, actor, city) = fixture(rules);
    (sim, actor, city, Production::Project(PAID_PROJECT.into()))
}

#[test]
fn end_turn_carries_only_raw_work_to_the_next_order() {
    for (policy, bonus) in [("discipline", 0), ("agoge", 50)] {
        let (mut sim, actor, city) = fixture(Ruleset::stock());
        let player = sim.game.players.get_mut(actor).unwrap();
        player
            .civics
            .extend(["code_of_laws".into(), "craftsmanship".into()]);
        player.civic_research.selected = Some("foreign_trade".into());
        player.policies = [policy.into(), "god_king".into()].into();
        let warrior = unit("warrior");
        let next = building("monument");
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
        sim.execute(actor, Command::EndTurn).unwrap();
        let other = sim.game.active_player;
        sim.execute(
            other,
            Command::ChooseResearch {
                technology: "pottery".into(),
            },
        )
        .unwrap();
        sim.execute(
            other,
            Command::ChooseCivic {
                civic: "code_of_laws".into(),
            },
        )
        .unwrap();
        sim.execute(other, Command::EndTurn).unwrap();
        assert_eq!(sim.game.active_player, actor);
        assert_eq!(current(&sim, city).production, Some(next));
        let raw_spent = (remaining * 100 + multiplier - 1) / multiplier;
        assert_eq!(production::progress(&sim.game, city), base - raw_spent);
        assert_eq!(current(&sim, city).production_bank.overflow, 0);
    }
}

#[test]
fn repeated_paid_orders_charge_on_start_and_a_blocked_head_can_wait_or_be_reordered() {
    let (mut sim, actor, city, project) = paid_project_fixture();
    sim.game.systems.environment.speed_percent = 67;
    let payment = 3;
    let monument = building("monument");
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("iron".into(), 2 * payment);
    for _ in 0..3 {
        let command = append(city, &project);
        assert!(sim.decision().action_space.contains(&command));
        sim.execute(actor, command).unwrap();
    }
    sim.execute(actor, append(city, &monument)).unwrap();
    let iron = |sim: &Simulator| sim.game.players.get(actor).unwrap().resources["iron"];
    assert_eq!(iron(&sim), payment);
    for expected in 1..=2 {
        add_to_completion(&mut sim, city, 41);
        assert!(complete_city_production(
            &sim.rules,
            &mut sim.game,
            city,
            &mut Vec::new()
        ));
        let c = current(&sim, city);
        assert_eq!(c.completed_projects[PAID_PROJECT], expected);
        assert_eq!(iron(&sim), 0);
    }
    let c = current(&sim, city);
    assert_eq!(c.production, None);
    assert_eq!(
        c.production_bank.queue,
        vec![project.clone(), monument.clone()]
    );
    assert_eq!(c.production_bank.overflow, 41);
    assert!(c.production_bank.investment(&project).is_none());
    assert!(
        production::queue_head_status(&sim.rules, &sim.game, city)
            .unwrap()
            .is_err()
    );
    assert!(sim.decision().action_space.contains(&Command::EndTurn));
    let snapshot = sim.snapshot_json().unwrap();
    let mut waiting = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    waiting.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(current(&waiting, city).production, None);
    assert_eq!(current(&waiting, city).production_bank.overflow, 41);
    assert_eq!(
        current(&waiting, city).production_bank.queue,
        [project.clone(), monument.clone()]
    );

    let retry = edit(city, QueueEdit::Retry);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("iron".into(), payment - 1);
    let snapshot = sim.snapshot_json().unwrap();
    assert!(!sim.decision().action_space.contains(&retry));
    assert!(sim.execute(actor, retry.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);

    let move_order = edit(city, QueueEdit::Move { from: 1, to: 0 });
    assert!(sim.decision().action_space.contains(&move_order));
    sim.execute(actor, move_order).unwrap();
    assert_eq!(current(&sim, city).production, Some(monument.clone()));
    assert_eq!(production::progress(&sim.game, city), 41);
    sim.execute(actor, edit(city, QueueEdit::RemoveActive))
        .unwrap();
    assert_eq!(current(&sim, city).production_bank.invested(&monument), 41);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .resources
        .insert("iron".into(), payment);
    assert!(sim.decision().action_space.contains(&retry));
    sim.execute(actor, retry).unwrap();
    assert_eq!(current(&sim, city).production, Some(project));
    assert_eq!(iron(&sim), 0);
}

#[test]
fn queued_district_reserves_its_site_and_unlocks_queued_dependents_after_completion() {
    let (mut sim, actor, city) = fixture(Ruleset::stock());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("writing".into());
    let monument = building("monument");
    let library = building("library");
    let grants = Production::Project("campus_research_grants".into());
    sim.execute(actor, append(city, &monument)).unwrap();
    let place = sim
        .decision()
        .legal_commands
        .into_iter()
        .find_map(|c| match c {
            Command::EditProductionQueue {
                edit: QueueEdit::Append { item },
                ..
            } if matches!(&item, Production::District { kind, .. } if kind == "campus") => {
                Some(item)
            }
            _ => None,
        })
        .unwrap();
    let Production::District { plot, .. } = place else {
        unreachable!()
    };
    let price = query::production_cost_in_city(&sim.rules, &sim.game, city, &place).unwrap();
    sim.execute(actor, append(city, &place)).unwrap();
    assert_eq!(current(&sim, city).production, Some(monument));
    let district = sim.game.board.get(plot).unwrap().district.unwrap();
    assert_eq!(
        sim.game.districts.get(district).unwrap().construction,
        ConstructionStatus::Placed
    );
    assert_eq!(current(&sim, city).production_bank.invested(&place), 0);
    assert!(sim.execute(actor, append(city, &place)).is_err());
    sim.execute(actor, edit(city, QueueEdit::Remove { index: 0 }))
        .unwrap();
    assert_eq!(sim.game.board.get(plot).unwrap().district, Some(district));
    assert!(sim.execute(actor, append(city, &library)).is_err());
    sim.execute(actor, append(city, &place)).unwrap();
    for item in [&library, &grants] {
        let command = append(city, item);
        assert!(sim.decision().action_space.contains(&command));
        sim.execute(actor, command).unwrap();
    }
    for next in [Some(place), Some(library), Some(grants), None] {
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
            price
        );
    }
    assert!(
        sim.game
            .districts
            .get(district)
            .unwrap()
            .buildings
            .is_unpillaged("library")
    );
}

#[test]
fn malformed_saved_queue_rejects_unplaced_sites_duplicates_and_excess_orders() {
    let (mut sim, actor, city) = fixture(Ruleset::stock());
    sim.execute(actor, append(city, &building("monument")))
        .unwrap();
    let district = Production::District {
        kind: "campus".into(),
        plot: current(&sim, city).plot,
        layout: Default::default(),
    };
    for orders in [
        vec![district],
        vec![building("monument")],
        vec![unit("scout"); PRODUCTION_QUEUE_LIMIT],
    ] {
        let mut game = sim.game.clone();
        game.cities.get_mut(city).unwrap().production_bank.queue = orders;
        let error = Simulator::new(sim.rules.clone(), game).err().unwrap();
        assert!(error.to_string().contains("production queue"));
    }
}

#[test]
fn queued_wonder_race_loss_releases_only_its_site_and_refunds_banked_work() {
    let (mut sim, actor, city) = fixture(Ruleset::stock());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("masonry".into());
    let c = current(&sim, city);
    let plot = c
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != c.plot
                && !sim
                    .game
                    .systems
                    .geography
                    .wonders
                    .values()
                    .any(|w| w.tiles.contains(&plot))
        })
        .unwrap();
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Desert;
    tile.hills = false;
    tile.feature = None;
    tile.original_vegetation = OriginalVegetation::Absent;
    tile.resource = None;
    tile.improvement = None;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let wonder = Production::Wonder {
        kind: "pyramids".into(),
        plot,
        layout: Default::default(),
    };
    let scout = unit("scout");
    sim.execute(actor, append(city, &wonder)).unwrap();
    production::add(&sim.rules, &mut sim.game, city, 300).unwrap();
    sim.execute(actor, append(city, &scout)).unwrap();
    sim.execute(actor, edit(city, QueueEdit::SwapActive { index: 0 }))
        .unwrap();
    let before = current(&sim, city);
    assert_eq!(before.production_bank.queue, vec![wonder.clone()]);
    assert_eq!(before.production_bank.invested(&wonder), 300);
    assert!(production::wonder_site_reserved(&sim.game, plot));

    let elsewhere = Production::Wonder {
        kind: "pyramids".into(),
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
fn purchases_consume_unique_queue_entries_and_capture_discards_directives() {
    let (mut sim, actor, city) = fixture(Ruleset::stock());
    let scout = unit("scout");
    let monument = building("monument");
    sim.game.players.get_mut(actor).unwrap().gold = 100_000;
    for item in [&scout, &monument, &scout] {
        sim.execute(actor, append(city, item)).unwrap();
    }
    production::add(&sim.rules, &mut sim.game, city, 123).unwrap();
    for item in [monument, scout.clone()] {
        sim.execute(
            actor,
            Command::Purchase {
                city,
                item,
                currency: Currency::Gold,
            },
        )
        .unwrap();
        assert_eq!(
            current(&sim, city).production_bank.queue,
            vec![scout.clone()]
        );
        assert_eq!(current(&sim, city).production_bank.invested(&scout), 123);
    }
    let other = sim
        .game
        .players
        .iter()
        .find(|(id, _)| *id != actor)
        .unwrap()
        .0;
    transfer_city(&sim.rules, &mut sim.game, city, other).unwrap();
    let c = current(&sim, city);
    assert_eq!(c.production, None);
    assert!(c.production_bank.queue.is_empty());
    assert_eq!(c.production_bank.invested(&scout), 123);
}
