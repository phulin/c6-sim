use c6_sim::model::DistrictKind;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    city_economy,
    culture::{self, Class, Command, Person, PersonLocation, Slot, Target},
    engine::{self, Command as EngineCommand, Simulator},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;

fn fixture() -> (Simulator, CityId, DistrictId, DistrictId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = sim.game.active_player;
    let found = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|c| matches!(c, EngineCommand::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, found).unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    sim.game.cities.get_mut(city).unwrap().population = 10;
    let center = sim.game.cities.get(city).unwrap().plot;
    let plots: Vec<_> = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .filter(|p| *p != center)
        .collect();
    assert!(plots.len() >= 3);
    let mut ids = vec![];
    for (plot, kind, buildings) in [
        (plots[0], DistrictKind::Lavra, vec!["shrine", "temple"]),
        (
            plots[1],
            DistrictKind::TheaterSquare,
            vec!["amphitheater", "art_museum", "broadcast_center"],
        ),
        (plots[2], DistrictKind::Campus, vec!["library"]),
    ] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        vegetation_fixture::clear_feature(tile);
        tile.resource = None;
        let district = sim.game.districts.insert(District {
            city,
            kind: kind.into(),
            plot,
            buildings: buildings.into_iter().map(str::to_owned).collect(),
            ..Default::default()
        });
        tile.district = Some(district);
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .push(district);
        ids.push(district);
    }
    (sim, city, ids[0], ids[1])
}
fn person(sim: &mut Simulator, key: &str, plot: PlotId) -> u32 {
    let definition = culture::roster().iter().find(|p| p.id == key).unwrap();
    let id = sim.game.systems.culture.people.len() as u32;
    sim.game.systems.culture.claimed.insert(key.into());
    sim.game.systems.culture.people.push(Person {
        definition: key.into(),
        owner: sim.game.active_player,
        charges: culture::definition_charges(definition),
        location: PersonLocation::OnMap {
            embarked: false,
            plot,
            movement: c6_sim::MovementPoints::from_whole(4),
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    id
}
fn execute(sim: &mut Simulator, command: Command) {
    sim.execute(
        sim.game.active_player,
        EngineCommand::System(SystemCommand::Culture(command)),
    )
    .unwrap();
}
fn writing(sim: &mut Simulator, city: CityId, theater: DistrictId, key: &str) -> u32 {
    let plot = sim.game.districts.get(theater).unwrap().plot;
    let id = person(sim, key, plot);
    execute(
        sim,
        Command::Activate {
            person: id,
            target: Target::Slot(Slot {
                city,
                building: "amphitheater".into(),
                index: 0,
            }),
        },
    );
    id
}
#[test]
fn recruitment_is_free_of_expansion_and_each_work_charge_expands_once() {
    let (mut sim, city, _, theater) = fixture();
    let actor = sim.game.active_player;
    let size = sim.game.cities.get(city).unwrap().territory.len();
    let candidate = culture::candidate(&sim.game, Class::Writer).unwrap();
    let cost = culture::recruitment_cost(&sim.game, actor, candidate);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert("writer".into(), cost);
    execute(
        &mut sim,
        Command::Recruit {
            class: Class::Writer,
            payment: culture::Payment::Points,
        },
    );
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), size);
    let plot = sim.game.districts.get(theater).unwrap().plot;
    culture::move_person_to(
        &mut sim.game,
        0,
        plot,
        c6_sim::MovementPoints::from_whole(4),
    );
    let investment = serde_json::to_string(&sim.game.systems.city_economy).unwrap();
    for index in 0..2 {
        culture::refresh_people_movement(&sim.rules, &mut sim.game, actor);
        let mut expected = sim.game.clone();
        city_economy::grant_border_tiles(&sim.rules, &mut expected, city, 1);
        let expected_tile = *expected
            .cities
            .get(city)
            .unwrap()
            .territory
            .difference(&sim.game.cities.get(city).unwrap().territory)
            .next()
            .unwrap();
        execute(
            &mut sim,
            Command::Activate {
                person: 0,
                target: Target::Slot(Slot {
                    city,
                    building: "amphitheater".into(),
                    index,
                }),
            },
        );
        assert!(
            sim.game
                .cities
                .get(city)
                .unwrap()
                .territory
                .contains(&expected_tile)
        );
        assert_eq!(
            sim.game.cities.get(city).unwrap().territory.len(),
            size + usize::from(index) + 1
        );
        assert_eq!(sim.game.rng, expected.rng);
    }
    assert_eq!(
        sim.game.systems.culture.people[0].location,
        PersonLocation::Retired
    );
    assert_eq!(
        serde_json::to_string(&sim.game.systems.city_economy).unwrap(),
        investment
    );
}
#[test]
fn artist_and_musician_charge_paths_and_military_retirement_expand() {
    for (key, building, charges) in [
        ("michelangelo", "art_museum", 3),
        ("ludwig_van_beethoven", "broadcast_center", 2),
        ("sun_tzu", "amphitheater", 1),
    ] {
        let (mut sim, city, _, theater) = fixture();
        let plot = sim.game.districts.get(theater).unwrap().plot;
        let p = person(&mut sim, key, plot);
        let size = sim.game.cities.get(city).unwrap().territory.len();
        for index in 0..charges {
            let actor = sim.game.active_player;
            culture::refresh_people_movement(&sim.rules, &mut sim.game, actor);
            let (building, slot_index) = if key == "ludwig_van_beethoven" && index == 1 {
                let center = sim.game.cities.get(city).unwrap().plot;
                culture::move_person_to(
                    &mut sim.game,
                    p,
                    center,
                    c6_sim::MovementPoints::from_whole(4),
                );
                ("palace", 0)
            } else {
                (building, index)
            };
            execute(
                &mut sim,
                Command::Activate {
                    person: p,
                    target: Target::Slot(Slot {
                        city,
                        building: building.into(),
                        index: slot_index,
                    }),
                },
            );
            assert_eq!(
                sim.game.cities.get(city).unwrap().territory.len(),
                size + usize::from(index) + 1,
                "{key}"
            );
        }
        assert_eq!(sim.game.systems.culture.people[p as usize].charges, 0);
    }
}
#[test]
fn definition_authority_and_operating_state_control_the_reward() {
    for case in 0..4 {
        let (mut sim, city, lavra, theater) = fixture();
        match case {
            0 => sim.game.districts.get_mut(lavra).unwrap().pillaged = true,
            1 => {
                sim.game.districts.get_mut(lavra).unwrap().construction =
                    c6_sim::production::ConstructionStatus::Placed
            }
            2 => {
                Arc::make_mut(&mut sim.rules)
                    .districts
                    .get_mut(DistrictKind::Lavra)
                    .unwrap()
                    .great_person_expenditure_tiles = 0
            }
            _ => {
                // The installed capability, not the district's spelling or civilization, is authoritative.
                sim.game.districts.get_mut(lavra).unwrap().kind = DistrictKind::HolySite;
                Arc::make_mut(&mut sim.rules)
                    .districts
                    .get_mut(DistrictKind::HolySite)
                    .unwrap()
                    .great_person_expenditure_tiles = 2;
            }
        }
        let before = sim.game.cities.get(city).unwrap().territory.len();
        writing(&mut sim, city, theater, "homer");
        assert_eq!(
            sim.game.cities.get(city).unwrap().territory.len(),
            before + if case == 3 { 2 } else { 0 }
        );
    }
}
#[test]
fn exhaustion_preserves_successful_activation_and_no_defeat_or_query_reward() {
    let (mut sim, city, _, theater) = fixture();
    let center = sim.game.cities.get(city).unwrap().plot;
    let all: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|p| sim.game.board.distance(center, *p).unwrap() <= 5)
        .collect();
    for plot in all {
        sim.game.board.get_mut(plot).unwrap().owner = Some(sim.game.active_player);
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(plot);
    }
    assert!(
        !sim.game
            .board
            .ids()
            .any(|plot| city_economy::eligible_border_tile(&sim.game, city, plot, 5))
    );
    let size = sim.game.cities.get(city).unwrap().territory.len();
    writing(&mut sim, city, theater, "homer");
    assert_eq!(sim.game.systems.culture.works.len(), 1);
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), size);
    let before = sim.snapshot_json().unwrap();
    let _ = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    let _ = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    assert_eq!(sim.snapshot_json().unwrap(), before);

    // Defeat/elimination retires the actor without a successful expenditure.
    sim.game
        .players
        .get_mut(sim.game.active_player)
        .unwrap()
        .alive = false;
    culture::reconcile_people(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.game.systems.culture.people[0].location,
        PersonLocation::Retired
    );
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), size);
}
#[test]
fn snapshot_continuation_is_deterministic() {
    let (mut sim, city, _, theater) = fixture();
    writing(&mut sim, city, theater, "homer");
    let actor = sim.game.active_player;
    culture::refresh_people_movement(&sim.rules, &mut sim.game, actor);
    let json = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    for s in [&mut sim, &mut restored] {
        execute(
            s,
            Command::Activate {
                person: 0,
                target: Target::Slot(Slot {
                    city,
                    building: "amphitheater".into(),
                    index: 1,
                }),
            },
        );
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
}
#[test]
fn prophet_foundation_rewards_once_and_linked_removal_does_not_duplicate_it() {
    let (mut sim, city, lavra, _) = fixture();
    let actor = sim.game.active_player;
    sim.game.players.get_mut(actor).unwrap().pantheon = Some("god_of_the_sea".into());
    let plot = sim.game.districts.get(lavra).unwrap().plot;
    let unit = sim.game.units.insert(Unit {
        owner: actor,
        kind: "great_prophet".into(),
        plot,
        hp: 100,
        charges: 1,
        movement: c6_sim::MovementPoints::from_whole(4),
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(unit);
    let p = person(&mut sim, "simon_peter", plot);
    sim.game.systems.culture.people[p as usize].location = PersonLocation::Unit(unit);
    sim.game.systems.culture.people[p as usize].charges = 0;
    let size = sim.game.cities.get(city).unwrap().territory.len();
    sim.execute(
        actor,
        EngineCommand::System(SystemCommand::Religion(c6_sim::religion::Command::Found {
            prophet: unit,
            city,
            name: "Faith".into(),
            additional_belief: "tithe".into(),
            follower: "choral_music".into(),
        })),
    )
    .unwrap();
    assert!(!sim.game.units.contains(unit));
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), size + 1);
    assert_eq!(
        sim.game.systems.culture.people[p as usize].location,
        PersonLocation::Retired
    );
}
#[test]
fn capture_follows_current_owner_and_outside_city_activations_do_not_borrow_lavra() {
    let (mut sim, city, lavra, theater) = fixture();
    let actor = sim.game.active_player;
    let other = PlayerId(1);
    let russian_leader = sim.rules.civilizations["russia"].default_leader.clone();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civilization = "russia".into();
    player.leader = russian_leader.into();
    let player = sim.game.players.get_mut(other).unwrap();
    player.civilization = "rome".into();
    player.leader = "trajan".into();
    engine::transfer_city(&sim.rules, &mut sim.game, city, other).unwrap();
    assert_eq!(
        sim.game.districts.get(lavra).unwrap().kind,
        DistrictKind::HolySite
    );
    let plot = sim.game.districts.get(theater).unwrap().plot;
    let size = sim.game.cities.get(city).unwrap().territory.len();
    // An old owner's person cannot receive territory by activating in a captured city.
    culture::on_person_expenditure(&sim.rules, &mut sim.game, actor, plot);
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), size);
    culture::on_person_expenditure(&sim.rules, &mut sim.game, other, plot);
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), size);
    let outside = sim
        .game
        .board
        .ids()
        .find(|p| sim.game.board.get(*p).unwrap().owner.is_none())
        .unwrap();
    culture::on_person_expenditure(&sim.rules, &mut sim.game, other, outside);
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), size);
    // The replacement city claims Russia's five extra starter plots.
    engine::transfer_city(&sim.rules, &mut sim.game, city, actor).unwrap();
    assert_eq!(
        sim.game.districts.get(lavra).unwrap().kind,
        DistrictKind::Lavra
    );
    let transferred_size = sim.game.cities.get(city).unwrap().territory.len();
    assert_eq!(transferred_size, size + 5);
    culture::on_person_expenditure(&sim.rules, &mut sim.game, other, plot);
    assert_eq!(
        sim.game.cities.get(city).unwrap().territory.len(),
        transferred_size
    );
    culture::on_person_expenditure(&sim.rules, &mut sim.game, actor, plot);
    assert_eq!(
        sim.game.cities.get(city).unwrap().territory.len(),
        transferred_size + 1
    );
    let outside = sim
        .game
        .board
        .ids()
        .find(|p| sim.game.board.get(*p).unwrap().owner.is_none())
        .unwrap();
    culture::on_person_expenditure(&sim.rules, &mut sim.game, actor, outside);
    assert_eq!(
        sim.game.cities.get(city).unwrap().territory.len(),
        transferred_size + 1
    );
}

#[test]
fn corporation_consumes_merchant_once_even_with_multiple_unused_charges() {
    let (mut sim, city, _, _) = fixture();
    let actor = sim.game.active_player;
    sim.game.systems.culture.corporations.enabled = true;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(["currency".into(), "economics".into()]);
    let center = sim.game.cities.get(city).unwrap().plot;
    let plots: Vec<_> = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .filter(|p| sim.game.board.get(*p).unwrap().district.is_none())
        .take(3)
        .collect();
    assert_eq!(plots.len(), 3);
    // Control every deposit of this resource in the scenario.
    sim.game.board.cliff_edges.clear();
    for (_, player) in sim.game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for tile in &mut sim.game.board.plots {
        if tile.resource.as_deref() == Some("tea") {
            tile.resource = None;
        }
    }
    for plot in &plots {
        let tile = sim.game.board.get_mut(*plot).unwrap();
        tile.resource = Some("tea".into());
        tile.improvement = Some(Improvement {
            kind: "plantation".into(),
            pillaged: false,
        });
    }
    let plot = plots.iter().copied().find(|p| *p != center).unwrap();
    sim.game
        .board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .kind = "industry".into();
    let merchant = person(&mut sim, "marcus_licinius_crassus", plot);
    assert_eq!(
        sim.game.systems.culture.people[merchant as usize].charges,
        3
    );
    let size = sim.game.cities.get(city).unwrap().territory.len();
    execute(
        &mut sim,
        Command::CreateCorporation {
            person: merchant,
            plot,
        },
    );
    assert_eq!(
        sim.game.systems.culture.people[merchant as usize].charges,
        0
    );
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), size + 1);
    let before = sim.snapshot_json().unwrap();
    assert!(
        sim.execute(
            actor,
            EngineCommand::System(SystemCommand::Culture(Command::CreateCorporation {
                person: merchant,
                plot
            }))
        )
        .is_err()
    );
    assert_eq!(sim.snapshot_json().unwrap(), before);
}
#[test]
fn activation_in_another_city_and_defeat_never_borrow_a_lavra() {
    let (mut sim, city, _, _) = fixture();
    let actor = sim.game.active_player;
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim
        .game
        .board
        .ids()
        .find(|p| {
            sim.game.board.get(*p).unwrap().owner.is_none()
                && sim.game.board.distance(center, *p).unwrap() >= 6
        })
        .unwrap();
    let other = sim.game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        population: 3,
        territory: [plot].into(),
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().cities.push(other);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.owner = Some(actor);
    tile.city = Some(other);
    tile.terrain = Terrain::Grassland;
    let theater = sim.game.districts.insert(District {
        city: other,
        kind: DistrictKind::TheaterSquare,
        plot,
        buildings: ["amphitheater".into()].into(),
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(other)
        .unwrap()
        .districts
        .push(theater);
    let size = sim.game.cities.get(city).unwrap().territory.len();
    writing(&mut sim, other, theater, "homer");
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), size);
    assert_eq!(sim.game.cities.get(other).unwrap().territory.len(), 1);
    // The remaining charge disappears due to elimination; there are eligible border plots.
    assert!(
        sim.game
            .board
            .ids()
            .any(|plot| city_economy::eligible_border_tile(&sim.game, city, plot, 5))
    );
    sim.game.players.get_mut(actor).unwrap().alive = false;
    culture::reconcile_people(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), size);
}
#[test]
fn one_remaining_plot_beyond_workable_radius_is_claimed_without_stealing() {
    let (mut sim, city, _, theater) = fixture();
    let actor = sim.game.active_player;
    let center = sim.game.cities.get(city).unwrap().plot;
    let candidate = sim
        .game
        .board
        .ids()
        .find(|p| sim.game.board.distance(center, *p) == Some(4))
        .unwrap();
    let all: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|p| sim.game.board.distance(center, *p).unwrap() <= 5)
        .collect();
    for plot in all {
        if plot == candidate {
            continue;
        }
        sim.game.board.get_mut(plot).unwrap().owner = Some(actor);
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(plot);
    }
    sim.game.board.get_mut(candidate).unwrap().owner = None;
    city_economy::advance_borders(&sim.rules, &mut sim.game, city, 0);
    assert_eq!(
        city_economy::next_border_tile(&sim.rules, &sim.game, city),
        Some(candidate)
    );
    writing(&mut sim, city, theater, "homer");
    assert_eq!(sim.game.board.get(candidate).unwrap().owner, Some(actor));
    assert!(city_economy::next_border_tile(&sim.rules, &sim.game, city).is_none());
}

#[test]
fn comandante_retirement_in_a_lavra_city_is_an_expenditure() {
    use c6_sim::civilization::{
        actions,
        complete::{Comandante, General},
    };
    let (mut sim, city, _, _) = fixture();
    let actor = sim.game.active_player;
    let plot = sim.game.cities.get(city).unwrap().plot;
    let unit = sim.game.units.insert(Unit {
        owner: actor,
        kind: "comandante_general".into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(unit);
    sim.game.systems.civilization.generals.insert(
        unit,
        General {
            identity: Comandante::AntonioNarino,
            era: Era::Classical,
        },
    );
    sim.game
        .systems
        .civilization
        .generals_earned
        .insert(Comandante::AntonioNarino);
    let size = sim.game.cities.get(city).unwrap().territory.len();
    sim.execute(
        actor,
        EngineCommand::System(SystemCommand::Civilization(
            actions::Command::RetireGeneral { unit, target: None },
        )),
    )
    .unwrap();
    assert!(!sim.game.units.contains(unit));
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), size + 1);
}

#[test]
fn annexing_a_neutral_activation_tile_does_not_retroactively_qualify_for_lavra() {
    let (mut sim, city, _, _) = fixture();
    let plot = sim
        .game
        .board
        .ids()
        .find(|p| city_economy::eligible_border_tile(&sim.game, city, *p, 3))
        .unwrap();
    let merchant = person(&mut sim, "marcus_licinius_crassus", plot);
    let size = sim.game.cities.get(city).unwrap().territory.len();
    execute(
        &mut sim,
        Command::Activate {
            person: merchant,
            target: Target::Plot(plot),
        },
    );
    assert!(sim.game.cities.get(city).unwrap().territory.contains(&plot));
    assert_eq!(sim.game.cities.get(city).unwrap().territory.len(), size + 1);
    assert_eq!(
        sim.game.systems.culture.people[merchant as usize].charges,
        2
    );
}
