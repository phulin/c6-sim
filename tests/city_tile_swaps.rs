use c6_sim::model::DistrictKind;
use c6_sim::{
    Command, MovementPoints, Simulator,
    action_space::Availability,
    city_economy::{self, Command as CityCommand},
    culture, engine, environment, geography,
    ids::{CityId, PlayerId, PlotId},
    model::{
        City, District, DistrictLayout, Improvement, ImprovementOwnership, PlayerKind, Production,
        Terrain, Unit, WonderLayout,
    },
    production::{ConstructionStatus, ProductionWork, QueueEdit},
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::{PendingCapture, SystemCommand},
    visibility,
};
use std::sync::Arc;

struct Fixture {
    sim: Simulator,
    actor: PlayerId,
    donor: CityId,
    receiver: CityId,
    donor_first_ring: PlotId,
    plot: PlotId,
}

fn city_command(command: CityCommand) -> Command {
    Command::System(SystemCommand::CityEconomy(command))
}

fn swap(from_city: CityId, city: CityId, plot: PlotId) -> Command {
    city_command(CityCommand::SwapTile {
        from_city,
        city,
        plot,
    })
}

fn found_city(sim: &mut Simulator, actor: PlayerId, plot: PlotId, name: &str) -> CityId {
    let settler = sim.game.units.insert(Unit {
        owner: actor,
        kind: "settler".into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Unit::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(settler);
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: name.into(),
        },
    )
    .unwrap();
    *sim.game.players.get(actor).unwrap().cities.last().unwrap()
}

fn fixture() -> Fixture {
    let rules = Arc::new(Ruleset::stock());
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
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, found).unwrap();
    let donor = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(donor).unwrap().plot;
    let board = &sim.game.board;
    let line = (0..6)
        .find_map(|direction| {
            let mut pos = board.hex(center).unwrap();
            let plots: Vec<_> = (0..4)
                .map(|_| {
                    pos = pos.neighbor(direction);
                    board.id_at(pos).filter(|p| {
                        geography::natural_wonder_at(&sim.game, *p).is_none()
                            && sim.game.units.iter().all(|(_, unit)| unit.plot != *p)
                    })
                })
                .collect::<Option<_>>()?;
            Some(plots)
        })
        .unwrap();
    let donor_first_ring = line[0];
    let plot = line[1];
    let receiving_center = line[3];
    for &id in &line {
        let tile = sim.game.board.get_mut(id).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.original_vegetation = Default::default();
        tile.resource = None;
        tile.hills = id == plot;
    }
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .add_cents(i64::from(20_000));
    if sim.game.board.get(plot).unwrap().owner.is_none() {
        sim.execute(
            actor,
            city_command(CityCommand::BuyTile { city: donor, plot }),
        )
        .unwrap();
    }
    let receiver = found_city(&mut sim, actor, receiving_center, "Receiving City");
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    Fixture {
        sim,
        actor,
        donor,
        receiver,
        donor_first_ring,
        plot,
    }
}

fn assert_swap_rejected(sim: &mut Simulator, actor: PlayerId, command: Command) {
    let original = serde_json::to_vec(&sim.game).unwrap();
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&command).unwrap());
    assert!(!view.action_space().unwrap().contains(&command));
    assert!(sim.validate(actor, &command).is_err());
    let Command::System(SystemCommand::CityEconomy(city_command)) = &command else {
        panic!("expected a city economy command");
    };
    let events = city_economy::apply(&sim.rules, &mut sim.game, actor, city_command.clone());
    assert!(events[0].starts_with("rejected city economy command"));
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), original);
    assert!(sim.execute(actor, command).is_err());
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), original);
}

fn campus(city: CityId, plot: PlotId) -> Command {
    Command::SetProduction {
        city,
        production: Production::District {
            kind: DistrictKind::Campus,
            plot,
            layout: DistrictLayout::SinglePlot,
        },
    }
}

#[test]
fn authored_city_state_keeps_swaps_between_its_cities() {
    let Fixture {
        mut sim,
        actor,
        donor,
        receiver,
        plot,
        ..
    } = fixture();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(i32::MAX);
    let is_buy = |command: &Command| {
        matches!(
            command,
            Command::System(SystemCommand::CityEconomy(CityCommand::BuyTile { .. }))
        )
    };
    let original = sim.player_view().unwrap().city_economy_options(receiver);
    let change = swap(donor, receiver, plot);
    assert!(original.contains(&change));
    let buy = original
        .iter()
        .find(|&command| is_buy(command))
        .unwrap()
        .clone();

    sim.game.players.get_mut(actor).unwrap().kind = PlayerKind::CityState;
    let view = sim.player_view().unwrap();
    assert!(view.allows(&change).unwrap());
    assert!(!view.allows(&buy).unwrap());
    let expected: Vec<_> = original
        .into_iter()
        .filter(|command| !is_buy(command))
        .collect();
    assert_eq!(view.city_economy_options(receiver), expected);
}

#[test]
fn borrowed_swap_changes_territory_citizens_and_construction() {
    let Fixture {
        mut sim,
        actor,
        donor,
        receiver,
        plot,
        ..
    } = fixture();
    let p = sim.game.players.get_mut(actor).unwrap();
    p.technologies.insert("writing".into());
    p.gold.set_cents(0);
    sim.game.cities.get_mut(receiver).unwrap().population = 10;
    city_economy::assign_citizens(&sim.rules, &mut sim.game, receiver);
    sim.execute(
        actor,
        city_command(CityCommand::LockTile {
            city: donor,
            plot,
            locked: true,
        }),
    )
    .unwrap();
    assert!(
        sim.game
            .cities
            .get(donor)
            .unwrap()
            .worked_plots
            .contains(&plot)
    );
    assert!(sim.validate(actor, &campus(donor, plot)).is_ok());
    assert!(sim.validate(actor, &campus(receiver, plot)).is_err());

    let transfer = swap(donor, receiver, plot);
    let view = sim.player_view().unwrap();
    assert!(view.allows(&transfer).unwrap());
    assert!(view.city_economy_options(receiver).contains(&transfer));
    assert!(!view.city_economy_options(donor).contains(&transfer));
    assert!(!view.allows(&swap(receiver, donor, plot)).unwrap());
    assert!(view.action_space().unwrap().contains(&transfer));
    let rng = serde_json::to_vec(&sim.game.rng).unwrap();
    let plot_before = serde_json::to_vec(sim.game.board.get(plot).unwrap()).unwrap();
    let food_before = [donor, receiver].map(|id| sim.game.cities.get(id).unwrap().food);
    let donor_border = &sim.game.systems.city_economy.cities[&donor];
    let counters = (
        donor_border.border_culture,
        donor_border.culture_tiles,
        donor_border.purchased_tiles,
    );
    sim.execute(actor, transfer.clone()).unwrap();

    let donor_city = sim.game.cities.get(donor).unwrap();
    assert!(!donor_city.territory.contains(&plot));
    assert!(!donor_city.worked_plots.contains(&plot));
    let receiver_city = sim.game.cities.get(receiver).unwrap();
    assert!(receiver_city.territory.contains(&plot));
    assert!(receiver_city.worked_plots.contains(&plot));
    let donor_state = &sim.game.systems.city_economy.cities[&donor];
    assert!(!donor_state.locked_tiles.contains(&plot));
    assert!(
        sim.game
            .systems
            .city_economy
            .cities
            .get(&receiver)
            .is_none_or(|state| !state.locked_tiles.contains(&plot))
    );
    assert_eq!(
        (
            donor_state.border_culture,
            donor_state.culture_tiles,
            donor_state.purchased_tiles
        ),
        counters
    );
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), 0);
    assert_eq!([donor_city.food, receiver_city.food], food_before);
    assert_eq!(serde_json::to_vec(&sim.game.rng).unwrap(), rng);
    assert_eq!(
        serde_json::to_vec(sim.game.board.get(plot).unwrap()).unwrap(),
        plot_before
    );
    assert_swap_rejected(&mut sim, actor, transfer);

    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert!(
        restored
            .player_view()
            .unwrap()
            .allows(&campus(receiver, plot))
            .unwrap()
    );
    assert!(restored.validate(actor, &campus(donor, plot)).is_err());
    restored.execute(actor, campus(receiver, plot)).unwrap();
    let district = restored.game.board.get(plot).unwrap().district.unwrap();
    assert_eq!(
        restored.game.districts.get(district).unwrap().city,
        receiver
    );
}

#[test]
fn swapped_unworked_tile_credits_harvest_to_its_new_owning_city() {
    let Fixture {
        mut sim,
        actor,
        donor,
        receiver,
        plot,
        ..
    } = fixture();
    let builder = sim.game.units.insert(Unit {
        owner: actor,
        kind: "builder".into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 2,
        ..Unit::default()
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.units.push(builder);
    player.technologies.insert("masonry".into());
    sim.game.board.get_mut(plot).unwrap().resource = Some("stone".into());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let locked = query::workable_plots_with_rules(&sim.rules, &sim.game, receiver)
        .into_iter()
        .find(|&id| id != sim.game.cities.get(receiver).unwrap().plot)
        .unwrap();
    sim.execute(
        actor,
        city_command(CityCommand::LockTile {
            city: receiver,
            plot: locked,
            locked: true,
        }),
    )
    .unwrap();

    let harvest = |city| Command::HarvestResource { builder, city };
    let before = harvest(Some(donor));
    let after = harvest(Some(receiver));
    assert!(sim.player_view().unwrap().allows(&before).unwrap());
    assert!(sim.validate(actor, &before).is_ok());
    assert!(sim.validate(actor, &after).is_err());

    sim.execute(actor, swap(donor, receiver, plot)).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    for city in [donor, receiver] {
        assert!(
            !sim.game
                .cities
                .get(city)
                .unwrap()
                .worked_plots
                .contains(&plot)
        );
    }
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&before).unwrap());
    assert!(view.allows(&after).unwrap());
    assert!(view.worker_options(builder).contains(&after));
    assert!(sim.validate(actor, &before).is_err());
    assert!(sim.validate(actor, &after).is_ok());
    sim.execute(actor, harvest(None)).unwrap();
    assert_eq!(
        sim.game.cities.get(donor).unwrap().production_bank.overflow,
        0
    );
    assert!(
        sim.game
            .cities
            .get(receiver)
            .unwrap()
            .production_bank
            .overflow
            > ProductionWork::ZERO
    );
    assert!(sim.game.board.get(plot).unwrap().resource.is_none());
}

#[test]
fn renewable_power_follows_the_tile_and_each_city_transfer_follows_its_territory() {
    let Fixture {
        mut sim,
        actor,
        donor,
        receiver,
        donor_first_ring,
        plot,
    } = fixture();
    sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "wind_farm".into(),
        pillaged: false,
    });
    for city in [donor, receiver] {
        let district_plot = query::workable_plots_with_rules(&sim.rules, &sim.game, city)
            .into_iter()
            .find(|id| *id != plot && query::is_passable_land(sim.game.board.get(*id).unwrap()))
            .unwrap();
        let district = sim.game.districts.insert(District {
            city,
            plot: district_plot,
            kind: DistrictKind::Campus,
            buildings: ["library".into(), "university".into(), "research_lab".into()]
                .into_iter()
                .collect(),
            ..District::default()
        });
        sim.game.board.get_mut(district_plot).unwrap().district = Some(district);
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .push(district);
        environment::refresh_city_power(&sim.rules, &mut sim.game, city);
    }
    let power =
        |sim: &Simulator, city| environment::power_breakdown(&sim.rules, &sim.game, city).renewable;
    assert_eq!((power(&sim, donor), power(&sim, receiver)), (2, 0));
    sim.execute(actor, swap(donor, receiver, plot)).unwrap();
    assert_eq!((power(&sim, donor), power(&sim, receiver)), (0, 2));
    assert_swap_rejected(&mut sim, actor, swap(donor, receiver, donor_first_ring));

    let rival = sim.game.players.ids().find(|id| *id != actor).unwrap();
    engine::transfer_city(&sim.rules, &mut sim.game, donor, rival).unwrap();
    assert_eq!(
        sim.game.board.get(donor_first_ring).unwrap().owner,
        Some(rival)
    );
    assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(actor));
    assert_eq!(power(&sim, receiver), 2);
    assert_swap_rejected(&mut sim, actor, swap(receiver, donor, plot));
    engine::transfer_city(&sim.rules, &mut sim.game, receiver, rival).unwrap();
    assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(rival));
    assert_eq!(power(&sim, receiver), 2);
}

#[test]
fn stock_tile_swap_preserves_recipient_improvements_and_recreates_other_owners() {
    let Fixture {
        sim: base,
        actor,
        donor,
        receiver,
        plot,
        ..
    } = fixture();
    let former_builder = base
        .game
        .players
        .iter()
        .find(|(id, player)| *id != actor && player.kind == PlayerKind::Major)
        .unwrap()
        .0;
    for owner in [Some(actor), Some(former_builder), None] {
        let mut sim = Simulator {
            rules: base.rules.clone(),
            game: base.game.clone(),
        };
        sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: "mine".into(),
            pillaged: true,
        });
        sim.game.systems.improvement_ownership.insert(
            plot,
            ImprovementOwnership {
                kind: "mine".into(),
                owner,
                original_builder: Some(former_builder),
            },
        );

        sim.execute(actor, swap(donor, receiver, plot)).unwrap();
        assert!(
            sim.game
                .cities
                .get(receiver)
                .unwrap()
                .territory
                .contains(&plot)
        );
        let improvement = sim
            .game
            .board
            .get(plot)
            .unwrap()
            .improvement
            .as_ref()
            .unwrap();
        let provenance = &sim.game.systems.improvement_ownership[&plot];
        let kept = owner == Some(actor);
        assert_eq!(improvement.kind, "mine");
        assert_eq!(improvement.pillaged, kept);
        assert_eq!(provenance.owner, Some(actor));
        assert_eq!(
            provenance.original_builder,
            Some(if kept { former_builder } else { actor })
        );
    }
}

#[test]
fn stock_culture_bomb_reclaims_the_owner_slot_of_an_incomplete_district() {
    let Fixture {
        mut sim,
        actor,
        donor,
        receiver,
        donor_first_ring,
        plot,
    } = fixture();
    let rival = sim
        .game
        .players
        .iter()
        .find(|(id, player)| *id != actor && player.kind == PlayerKind::Major)
        .unwrap()
        .0;
    engine::transfer_city(&sim.rules, &mut sim.game, receiver, rival).unwrap();
    let city = sim.game.cities.get_mut(donor).unwrap();
    city.territory.remove(&plot);
    city.worked_plots.remove(&plot);
    sim.game
        .cities
        .get_mut(receiver)
        .unwrap()
        .territory
        .insert(plot);
    sim.game.board.get_mut(plot).unwrap().owner = Some(rival);
    sim.game
        .players
        .get_mut(rival)
        .unwrap()
        .technologies
        .insert("writing".into());
    let district_order = Production::District {
        kind: DistrictKind::Campus,
        plot,
        layout: DistrictLayout::default(),
    };
    c6_sim::production::select(&sim.rules, &mut sim.game, receiver, district_order).unwrap();
    let district = sim.game.board.get(plot).unwrap().district.unwrap();

    c6_sim::civilization::complete::culture_bomb(
        &sim.rules,
        &mut sim.game,
        actor,
        donor_first_ring,
        true,
    );

    let tile = sim.game.board.get(plot).unwrap();
    assert_eq!(tile.owner, Some(actor));
    assert!(tile.district.is_none());
    assert!(sim.game.districts.get(district).is_none());
    assert!(sim.game.cities.get(receiver).unwrap().production.is_none());
    c6_sim::validation::validate_game(&sim.rules, &sim.game).unwrap();
}

#[test]
fn swap_requires_a_unique_source_city_and_accepts_unworkable_land() {
    let Fixture {
        mut sim,
        actor,
        donor,
        receiver,
        plot,
        ..
    } = fixture();
    let third_center = sim
        .game
        .board
        .ids()
        .find(|&id| {
            sim.game
                .board
                .get(id)
                .is_some_and(|tile| tile.owner.is_none() && query::is_passable_land(tile))
                && geography::natural_wonder_at(&sim.game, id).is_none()
                && sim
                    .game
                    .cities
                    .iter()
                    .all(|(_, city)| sim.game.board.distance(city.plot, id).unwrap() >= 4)
                && sim.game.board.distance(plot, id).unwrap() >= 4
        })
        .unwrap();
    let third = found_city(&mut sim, actor, third_center, "Third City");
    sim.game
        .cities
        .get_mut(third)
        .unwrap()
        .territory
        .insert(plot);
    let command = swap(donor, receiver, plot);
    assert_swap_rejected(&mut sim, actor, command.clone());
    assert_swap_rejected(&mut sim, actor, swap(third, receiver, plot));

    sim.game
        .cities
        .get_mut(third)
        .unwrap()
        .territory
        .remove(&plot);
    sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(sim.player_view().unwrap().allows(&command).unwrap());
    sim.execute(actor, command).unwrap();
    let new_city = sim.game.cities.get(receiver).unwrap();
    assert!(new_city.territory.contains(&plot));
    assert!(!new_city.worked_plots.contains(&plot));
}

#[test]
fn stock_requires_an_adjacent_tile_uniquely_owned_by_the_receiving_city() {
    let Fixture {
        mut sim,
        actor,
        donor,
        receiver,
        plot,
        ..
    } = fixture();
    let ambiguous: Vec<_> = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .filter(|neighbor| {
            sim.game
                .cities
                .get(receiver)
                .unwrap()
                .territory
                .contains(neighbor)
                && sim.game.board.get(*neighbor).unwrap().owner == Some(actor)
        })
        .collect();
    assert!(!ambiguous.is_empty());
    let command = swap(donor, receiver, plot);
    assert!(sim.validate(actor, &command).is_ok());
    sim.game
        .cities
        .get_mut(donor)
        .unwrap()
        .territory
        .extend(ambiguous);
    assert_swap_rejected(&mut sim, actor, command.clone());

    Arc::make_mut(&mut sim.rules).id = "authored-tile-swaps".into();
    assert!(sim.player_view().unwrap().allows(&command).unwrap());
    assert!(sim.validate(actor, &command).is_ok());
}

#[test]
fn unavailable_swaps_reject_occupation_protection_and_spatial_reservations() {
    let Fixture {
        mut sim,
        actor,
        donor,
        receiver,
        plot,
        ..
    } = fixture();
    let transfer = swap(donor, receiver, plot);
    sim.game.cities.get_mut(donor).unwrap().occupied = true;
    assert_swap_rejected(&mut sim, actor, transfer.clone());
    sim.game.cities.get_mut(donor).unwrap().occupied = false;
    let former_owner = sim.game.players.ids().find(|id| *id != actor).unwrap();
    sim.game.systems.pending_captures.insert(
        donor,
        PendingCapture {
            captor: actor,
            previous_owner: former_owner,
        },
    );
    assert_swap_rejected(&mut sim, actor, transfer.clone());
    sim.game.systems.pending_captures.remove(&donor);
    sim.game
        .cities
        .get_mut(donor)
        .unwrap()
        .owner_before_occupation = Some(former_owner);

    sim.game.cities.get_mut(receiver).unwrap().occupied = true;
    assert!(sim.player_view().unwrap().allows(&transfer).unwrap());
    assert!(sim.validate(actor, &transfer).is_ok());
    sim.game.cities.get_mut(receiver).unwrap().occupied = false;

    let adjacent = sim.game.board.neighbors(plot);
    let receiver_city = sim.game.cities.get_mut(receiver).unwrap();
    let original_territory = receiver_city.territory.clone();
    receiver_city
        .territory
        .retain(|tile| !adjacent.contains(tile));
    assert_swap_rejected(&mut sim, actor, transfer.clone());
    sim.game.cities.get_mut(receiver).unwrap().territory = original_territory;

    let p = sim.game.players.get_mut(actor).unwrap();
    p.technologies.insert("writing".into());
    p.civics.insert("mysticism".into());
    let mut district_sim = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    district_sim.execute(actor, campus(donor, plot)).unwrap();
    let district = district_sim.game.board.get(plot).unwrap().district.unwrap();
    assert_eq!(
        district_sim
            .game
            .districts
            .get(district)
            .unwrap()
            .construction,
        ConstructionStatus::Placed
    );
    assert_swap_rejected(&mut district_sim, actor, transfer.clone());

    Arc::make_mut(&mut sim.rules)
        .improvements
        .get_mut("farm")
        .unwrap()
        .one_per_city = true;
    for kind in ["ice_hockey_rink", "open_air_museum", "golf_course", "farm"] {
        sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: kind.into(),
            pillaged: true,
        });
        assert_swap_rejected(&mut sim, actor, transfer.clone());
    }
    sim.game.board.get_mut(plot).unwrap().improvement = None;

    sim.execute(
        actor,
        Command::SetProduction {
            city: donor,
            production: Production::Unit("scout".into()),
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city: donor,
            edit: QueueEdit::Append {
                item: Production::Wonder {
                    kind: "oracle".into(),
                    plot,
                    layout: WonderLayout::SinglePlot,
                },
            },
        },
    )
    .unwrap();
    assert!(!sim.game.world.wonder_sites.contains_key(&plot));
    assert!(sim.player_view().unwrap().allows(&transfer).unwrap());
    assert!(sim.validate(actor, &transfer).is_ok());
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city: donor,
            edit: QueueEdit::SwapActive { index: 0 },
        },
    )
    .unwrap();
    assert!(sim.game.board.get(plot).unwrap().wonder.is_none());
    assert!(sim.game.world.wonder_sites.contains_key(&plot));
    assert_swap_rejected(&mut sim, actor, transfer);
}

#[test]
fn stock_swaps_a_park_tile_and_authored_rules_keep_the_existing_protection() {
    let Fixture {
        sim,
        actor,
        donor,
        receiver,
        plot,
        ..
    } = fixture();
    let transfer = swap(donor, receiver, plot);
    for swap_base in [false, true] {
        let mut current = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        let board = &current.game.board;
        let park_plots = board
            .ids()
            .find_map(|left| {
                let hex = board.hex(left)?;
                let plots = [
                    left,
                    board.id_at(hex.neighbor(0))?,
                    board.id_at(hex.neighbor(1))?,
                    board.id_at(hex.neighbor(5))?,
                ];
                (plots.contains(&plot)
                    && (plots[3] == plot) == swap_base
                    && plots.into_iter().all(|id| {
                        board.get(id).is_some_and(|tile| {
                            tile.city.is_none() && tile.owner.is_none_or(|owner| owner == actor)
                        }) && geography::natural_wonder_at(&current.game, id).is_none()
                    })
                    && board.neighbors(plot).iter().any(|id| {
                        !plots.contains(id)
                            && current
                                .game
                                .cities
                                .get(receiver)
                                .unwrap()
                                .territory
                                .contains(id)
                    }))
                .then_some(plots)
            })
            .unwrap();
        for id in park_plots {
            current
                .game
                .cities
                .get_mut(receiver)
                .unwrap()
                .territory
                .remove(&id);
            current
                .game
                .cities
                .get_mut(donor)
                .unwrap()
                .territory
                .insert(id);
            let tile = current.game.board.get_mut(id).unwrap();
            tile.owner = Some(actor);
            tile.terrain = Terrain::Grassland;
            tile.appeal = 10;
        }
        for city in [donor, receiver] {
            city_economy::assign_citizens(&current.rules, &mut current.game, city);
        }
        current.game.systems.culture.parks.push(culture::Park {
            city: donor,
            plots: park_plots,
        });
        let base = park_plots[3];
        current
            .game
            .systems
            .culture
            .park_designators
            .insert(base, actor);
        visibility::refresh_visibility(&current.rules, &mut current.game);
        if swap_base {
            let mut authored = Simulator {
                rules: current.rules.clone(),
                game: current.game.clone(),
            };
            Arc::make_mut(&mut authored.rules).id = "authored-tile-swaps".into();
            assert_swap_rejected(&mut authored, actor, transfer.clone());
        }

        let tourism = |sim: &Simulator, city| {
            culture::tourism_sources_in_city(&sim.rules, &sim.game, actor, city).secular
        };
        let park_tourism = tourism(&current, donor);
        assert!(park_tourism > 0);
        assert_eq!(tourism(&current, receiver), 0);
        assert!(current.player_view().unwrap().allows(&transfer).unwrap());
        current.execute(actor, transfer.clone()).unwrap();
        assert!(
            current
                .game
                .cities
                .get(receiver)
                .unwrap()
                .territory
                .contains(&plot)
        );
        assert_eq!(current.game.systems.culture.parks[0].plots, park_plots);
        assert_eq!(current.game.systems.culture.park_designators[&base], actor);
        let host = if swap_base { receiver } else { donor };
        let other = if swap_base { donor } else { receiver };
        let snapshot = current.snapshot_json().unwrap();
        let restored = Simulator::from_snapshot_json(current.rules.clone(), &snapshot).unwrap();
        for state in [&current, &restored] {
            let appeal = park_plots
                .into_iter()
                .map(|id| i64::from(geography::appeal_value(&state.game, id)))
                .sum::<i64>();
            assert_eq!(tourism(state, host), appeal * 100);
            assert_eq!(tourism(state, other), 0);
        }
    }
}

#[test]
fn foreign_city_center_blocks_a_stock_swap_when_checked() {
    let Fixture {
        mut sim,
        actor,
        donor,
        receiver,
        ..
    } = fixture();
    let donor_center = sim.game.cities.get(donor).unwrap().plot;
    let receiver_center = sim.game.cities.get(receiver).unwrap().plot;
    let board = &sim.game.board;
    let (plot, border, other_center) = board
        .ids()
        .find_map(|plot| {
            if !board
                .distance(donor_center, plot)
                .is_some_and(|d| (4..=5).contains(&d))
                || board.distance(receiver_center, plot) != Some(3)
                || board.get(plot)?.owner.is_some()
                || geography::natural_wonder_at(&sim.game, plot).is_some()
            {
                return None;
            }
            let neighbors = board.neighbors(plot);
            let border = neighbors.iter().copied().find(|&id| {
                board.distance(receiver_center, id) == Some(2)
                    && board
                        .get(id)
                        .is_some_and(|adjacent| adjacent.owner.is_none())
            })?;
            let other_center = neighbors.into_iter().find(|&id| {
                board.distance(donor_center, id).is_some_and(|d| d >= 4)
                    && board.distance(receiver_center, id) == Some(4)
                    && board
                        .get(id)
                        .is_some_and(|adjacent| adjacent.owner.is_none())
                    && geography::natural_wonder_at(&sim.game, id).is_none()
                    && !sim.game.players.get(actor).unwrap().visible.contains(&id)
            })?;
            Some((plot, border, other_center))
        })
        .unwrap();
    let tile = sim.game.board.get_mut(other_center).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.feature = None;
    for (city, tile) in [(donor, plot), (receiver, border)] {
        sim.game.board.get_mut(tile).unwrap().owner = Some(actor);
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(tile);
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let transfer = swap(donor, receiver, plot);
    let availability = |sim: &Simulator| {
        let view = sim.player_view().unwrap();
        assert!(view.allows(&transfer).unwrap());
        assert!(view.city_economy_options(receiver).contains(&transfer));
        view.action_space()
            .unwrap()
            .availability(&transfer)
            .cloned()
            .unwrap()
    };
    let empty_availability = availability(&sim);
    assert!(matches!(
        empty_availability,
        Availability::Conditional { .. }
    ));
    assert!(sim.validate(actor, &transfer).is_ok());
    let known_plots = sim.game.players.get(actor).unwrap().known_plots.clone();

    let rival = sim.game.players.ids().find(|id| *id != actor).unwrap();
    let city = sim.game.cities.insert(City {
        owner: rival,
        founder: rival,
        plot: other_center,
        population: 1,
        territory: [other_center].into(),
        ..City::default()
    });
    sim.game.players.get_mut(rival).unwrap().cities.push(city);
    let tile = sim.game.board.get_mut(other_center).unwrap();
    tile.owner = Some(rival);
    tile.city = Some(city);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let observer = sim.game.players.get(actor).unwrap();
    assert!(!observer.visible.contains(&other_center));
    assert_eq!(observer.known_plots, known_plots);
    assert_eq!(availability(&sim), empty_availability);
    let original = serde_json::to_vec(&sim.game).unwrap();
    assert!(sim.validate(actor, &transfer).is_err());
    assert!(sim.execute(actor, transfer.clone()).is_err());
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), original);

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(other_center);
    assert_swap_rejected(&mut sim, actor, transfer);
}
