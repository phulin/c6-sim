use c6_sim::{
    Command, MovementPoints, Simulator,
    city_economy::{self, Command as CityCommand},
    culture, engine, environment, geography,
    ids::{CityId, PlayerId, PlotId},
    model::{
        District, DistrictLayout, Improvement, PlayerKind, Production, Terrain, Unit, WonderLayout,
    },
    production::{ConstructionStatus, QueueEdit},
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
    sim.game.players.get_mut(actor).unwrap().gold += 20_000;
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
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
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
            kind: "campus".into(),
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
    sim.game.players.get_mut(actor).unwrap().gold = i32::MAX;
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
    p.gold = 0;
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
    assert_eq!(sim.game.players.get(actor).unwrap().gold, 0);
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
            kind: "campus".into(),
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

    for kind in ["ice_hockey_rink", "open_air_museum", "golf_course"] {
        sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: kind.into(),
            pillaged: true,
        });
        assert_swap_rejected(&mut sim, actor, transfer.clone());
    }
    sim.game.board.get_mut(plot).unwrap().improvement = None;

    let park_plots: Vec<_> = std::iter::once(plot)
        .chain(
            sim.game
                .cities
                .get(donor)
                .unwrap()
                .territory
                .iter()
                .copied()
                .filter(|p| *p != plot),
        )
        .take(4)
        .collect();
    sim.game.systems.culture.parks.push(culture::Park {
        city: donor,
        plots: park_plots.try_into().unwrap(),
    });
    assert_swap_rejected(&mut sim, actor, transfer.clone());
    sim.game.systems.culture.parks.clear();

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
    assert!(sim.game.board.get(plot).unwrap().wonder.is_none());
    assert!(sim.game.world.wonder_sites.contains_key(&plot));
    assert_swap_rejected(&mut sim, actor, transfer);
}
