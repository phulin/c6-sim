use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::{
    Command, MovementPoints, Simulator,
    action_space::Availability,
    city_economy::{self, Command as CityCommand},
    engine, geography,
    ids::{CityId, PlayerId, PlotId},
    model::{City, DistrictLayout, PlayerKind, Production, Terrain, Unit},
    production::ProductionWork,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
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
    assert_swap_rejected(&mut sim, actor, command);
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
