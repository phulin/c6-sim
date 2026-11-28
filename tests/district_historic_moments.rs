use c6_sim::model::DistrictKind;
use std::sync::Arc;

use c6_sim::{
    engine::{self, Command, Currency, Simulator},
    environment::{self, Event, HistoricMoment},
    hex::{Board, Hex},
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{City, District, Era, Feature, Game, Governor, Plot, Production, Terrain},
    production, query,
    rules::{Requirements, Ruleset},
    setup::{GameConfig, StartEra, new_game},
    tactics::RepairTarget,
};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);

fn fixture() -> (Ruleset, Game) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 18,
            height: 12,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.board = Board::new(
        18,
        12,
        false,
        Plot {
            terrain: Terrain::Grassland,
            ..Plot::default()
        },
    );
    game.systems.geography = Default::default();
    game.units = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.known_cliff_edges.clear();
        player.civilization = "rome".into();
        player.leader = "trajan".into();
    }
    (rules, game)
}

fn add_city(game: &mut Game, owner: PlayerId, q: i32) -> (CityId, PlotId) {
    let center = game.board.id_at(Hex { q, r: 3 }).unwrap();
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot: center,
        population: 4,
        hp: 200,
        loyalty: 100,
        ..City::default()
    });
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(city);
    player.capital.get_or_insert(city);
    game.board.get_mut(center).unwrap().city = Some(city);
    install_district(game, city, center, DistrictKind::CityCenter);

    let plot = game.board.id_at(Hex { q: q + 2, r: 3 }).unwrap();
    claim(game, city, plot);
    (city, plot)
}

fn claim(game: &mut Game, city: CityId, plot: PlotId) {
    let c = game.cities.get_mut(city).unwrap();
    c.territory.insert(plot);
    game.board.get_mut(plot).unwrap().owner = Some(c.owner);
}

fn install_district(game: &mut Game, city: CityId, plot: PlotId, kind: DistrictKind) -> DistrictId {
    claim(game, city, plot);
    let id = game.districts.insert(District {
        kind: kind,
        city,
        plot,
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    game.board.get_mut(plot).unwrap().district = Some(id);
    id
}

fn district_order(kind: DistrictKind, plot: PlotId) -> Production {
    Production::District {
        kind: kind,
        plot,
        layout: Default::default(),
    }
}

fn unlock(game: &mut Game, city: CityId, req: &Requirements) {
    let player = game
        .players
        .get_mut(game.cities.get(city).unwrap().owner)
        .unwrap();
    player.technologies.extend(req.technology.iter().cloned());
    player.civics.extend(req.civic.iter().cloned());
}

fn select(rules: &Ruleset, game: &mut Game, city: CityId, item: &Production) {
    match item {
        Production::District { kind, .. } => {
            unlock(game, city, &rules.districts[*kind].requirements)
        }
        Production::Building(key) => {
            unlock(game, city, &rules.buildings[key.as_str()].requirements)
        }
        _ => {}
    }
    production::select(rules, game, city, item.clone()).unwrap();
}

fn complete(rules: &Ruleset, game: &mut Game, city: CityId, item: &Production) {
    let cost = query::production_cost_in_city(rules, game, city, item).unwrap();
    production::add(rules, game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        rules,
        game,
        city,
        &mut Vec::new()
    ));
    dispatch_environment(rules, game);
}

fn dispatch_environment(rules: &Ruleset, game: &mut Game) {
    while let Some(event) = game.flow.pending_events.pop_front() {
        environment::on_event(rules, game, &event);
    }
}

fn build(rules: &Ruleset, game: &mut Game, city: CityId, item: Production) {
    select(rules, game, city, &item);
    complete(rules, game, city, &item);
}

fn build_tier(rules: &Ruleset, game: &mut Game, city: CityId, key: &str) {
    build(rules, game, city, Production::Building(key.into()));
}

fn moments(game: &Game, player: PlayerId) -> Vec<(HistoricMoment, i32)> {
    game.systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            Event::HistoricMoment {
                player: actor,
                moment,
                points,
            } if *actor == player => Some((moment.clone(), *points)),
            _ => None,
        })
        .collect()
}

fn set_adjacent_terrain(game: &mut Game, plot: PlotId, n: usize, terrain: Terrain) {
    for neighbor in game.board.neighbors(plot).into_iter().take(n) {
        game.board.get_mut(neighbor).unwrap().terrain = terrain;
    }
}

#[test]
fn splendid_campus_uses_unmultiplied_adjacency_when_construction_finishes() {
    let (rules, mut game) = fixture();
    let (low, low_plot) = add_city(&mut game, A, 1);
    let (high, high_plot) = add_city(&mut game, A, 7);
    let (later, later_plot) = add_city(&mut game, A, 13);
    let player = game.players.get_mut(A).unwrap();
    player.civics.insert("recorded_history".into());
    player.policies.insert("natural_philosophy".into());

    set_adjacent_terrain(&mut game, low_plot, 2, Terrain::Mountain);
    build(
        &rules,
        &mut game,
        low,
        district_order(DistrictKind::Campus, low_plot),
    );
    assert_eq!(
        query::starting_district_adjacency(&rules, &game, low_plot, DistrictKind::Campus.as_str())
            .science,
        200
    );
    assert_eq!(
        query::district_adjacency(&rules, &game, low_plot, DistrictKind::Campus).science,
        400
    );
    assert!(moments(&game, A).is_empty());

    let order = district_order(DistrictKind::Campus, high_plot);
    set_adjacent_terrain(&mut game, high_plot, 2, Terrain::Mountain);
    select(&rules, &mut game, high, &order);
    assert!(moments(&game, A).is_empty());
    set_adjacent_terrain(&mut game, high_plot, 3, Terrain::Mountain);
    complete(&rules, &mut game, high, &order);

    set_adjacent_terrain(&mut game, later_plot, 4, Terrain::Mountain);
    build(
        &rules,
        &mut game,
        later,
        district_order(DistrictKind::Campus, later_plot),
    );
    assert_eq!(
        moments(&game, A),
        [(
            HistoricMoment::DistrictAdjacency {
                city: high,
                kind: DistrictKind::Campus.to_string(),
                adjacency: 3,
            },
            3,
        )]
    );
}

#[test]
fn purchasing_a_harbor_uses_starting_adjacency_before_harbormaster() {
    for resources in [0, 2] {
        let (rules, mut game) = fixture();
        let (city, _) = add_city(&mut game, A, 1);
        let plot = game.board.id_at(Hex { q: 2, r: 3 }).unwrap();
        claim(&mut game, city, plot);
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        for neighbor in game.board.neighbors(plot).into_iter().take(resources) {
            let tile = game.board.get_mut(neighbor).unwrap();
            tile.terrain = Terrain::Coast;
            tile.resource = Some("fish".into());
        }
        let player = game.players.get_mut(A).unwrap();
        player.gold.set_cents(100_000);
        player.governors.push(Governor {
            kind: "reyna".into(),
            city: Some(city),
            promotions: ["harbormaster", "tax_collector", "contractor"]
                .map(String::from)
                .into(),
            established_turn: game.turn,
            ..Governor::default()
        });
        game.cities.get_mut(city).unwrap().governor = Some("reyna".into());
        unlock(
            &mut game,
            city,
            &rules.districts[DistrictKind::Harbor].requirements,
        );
        c6_sim::visibility::refresh_visibility(&rules, &mut game);
        let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
        sim.execute(
            A,
            Command::Purchase {
                city,
                item: district_order(DistrictKind::Harbor, plot),
                currency: Currency::Gold,
            },
        )
        .unwrap();
        let Simulator { rules, game } = sim;
        let starting = 200 + 100 * resources as i32;
        assert_eq!(
            query::starting_district_adjacency(&rules, &game, plot, DistrictKind::Harbor.as_str())
                .gold,
            starting
        );
        assert_eq!(
            query::district_adjacency(&rules, &game, plot, DistrictKind::Harbor).gold,
            starting * 2
        );
        let awarded = moments(&game, A);
        if resources == 0 {
            assert!(awarded.is_empty());
        } else {
            assert_eq!(
                awarded,
                [(
                    HistoricMoment::DistrictAdjacency {
                        city,
                        kind: DistrictKind::Harbor.to_string(),
                        adjacency: 4,
                    },
                    3,
                )]
            );
        }
    }
}

#[test]
fn holy_site_pantheon_counts_and_unique_districts_receive_their_own_moment() {
    let (rules, mut game) = fixture();
    let (holy, holy_plot) = add_city(&mut game, A, 1);
    let (korea, korea_plot) = add_city(&mut game, B, 7);
    game.players.get_mut(A).unwrap().pantheon = Some("desert_folklore".into());
    set_adjacent_terrain(&mut game, holy_plot, 3, Terrain::Desert);
    build(
        &rules,
        &mut game,
        holy,
        district_order(DistrictKind::HolySite, holy_plot),
    );
    assert_eq!(
        moments(&game, A),
        [(
            HistoricMoment::DistrictAdjacency {
                city: holy,
                kind: DistrictKind::HolySite.to_string(),
                adjacency: 3,
            },
            3,
        )]
    );

    let player = game.players.get_mut(B).unwrap();
    player.civilization = "korea".into();
    player.leader = (&rules.civilizations["korea"].default_leader).into();
    game.board.get_mut(korea_plot).unwrap().hills = true;
    build(
        &rules,
        &mut game,
        korea,
        district_order(DistrictKind::Seowon, korea_plot),
    );
    assert_eq!(
        query::starting_district_adjacency(
            &rules,
            &game,
            korea_plot,
            DistrictKind::Seowon.as_str()
        )
        .science,
        400
    );
    assert_eq!(
        moments(&game, B),
        [(
            HistoricMoment::UniqueInfrastructure {
                key: DistrictKind::Seowon.to_string(),
            },
            4,
        )]
    );
}

#[test]
fn neighborhood_awards_civilization_and_world_firsts_once_across_reload() {
    let (rules, mut game) = fixture();
    let (first, first_plot) = add_city(&mut game, A, 1);
    let (second, second_plot) = add_city(&mut game, B, 7);
    let (repeat, repeat_plot) = add_city(&mut game, A, 13);
    game.world.start_era = StartEra::Modern;
    game.world.era = Era::Atomic;
    build(
        &rules,
        &mut game,
        first,
        district_order(DistrictKind::Neighborhood, first_plot),
    );
    let mut game: Game = serde_json::from_value(serde_json::to_value(&game).unwrap()).unwrap();
    build(
        &rules,
        &mut game,
        second,
        district_order(DistrictKind::Neighborhood, second_plot),
    );
    build(
        &rules,
        &mut game,
        repeat,
        district_order(DistrictKind::Neighborhood, repeat_plot),
    );
    assert_eq!(
        moments(&game, A),
        [(
            HistoricMoment::FirstNeighborhood {
                city: first,
                plot: first_plot,
            },
            3,
        )]
    );
    assert_eq!(
        moments(&game, B),
        [(
            HistoricMoment::FirstNeighborhood {
                city: second,
                plot: second_plot,
            },
            2,
        )]
    );
}

#[test]
fn atomic_start_keeps_the_civilization_first_and_mbanza_stays_unique() {
    let (rules, mut game) = fixture();
    let (city, plot) = add_city(&mut game, A, 1);
    let (kongo, kongo_plot) = add_city(&mut game, B, 7);
    game.world.start_era = StartEra::Atomic;
    game.world.era = Era::Atomic;

    let player = game.players.get_mut(B).unwrap();
    player.civilization = "kongo".into();
    player.leader = (&rules.civilizations["kongo"].default_leader).into();
    player.technologies.insert("mining".into());
    game.board.get_mut(kongo_plot).unwrap().feature = Some(Feature::Woods);
    build(
        &rules,
        &mut game,
        kongo,
        district_order(DistrictKind::Mbanza, kongo_plot),
    );
    assert_eq!(
        moments(&game, B),
        [(
            HistoricMoment::UniqueInfrastructure {
                key: DistrictKind::Mbanza.to_string(),
            },
            4,
        )]
    );

    build(
        &rules,
        &mut game,
        city,
        district_order(DistrictKind::Neighborhood, plot),
    );
    assert_eq!(
        moments(&game, A),
        [(HistoricMoment::FirstNeighborhood { city, plot }, 2)]
    );
    assert!(
        !game
            .systems
            .environment
            .world_firsts
            .contains("first-neighborhood")
    );
}

#[test]
fn all_four_district_families_award_on_their_first_full_buildout() {
    for (kind, tier_keys) in [
        (DistrictKind::Aerodrome, &["hangar", "airport"][..]),
        (
            DistrictKind::Encampment,
            &["barracks", "armory", "military_academy"],
        ),
        (
            DistrictKind::EntertainmentComplex,
            &["arena", "zoo", "stadium"],
        ),
        (
            DistrictKind::WaterPark,
            &["ferris_wheel", "aquarium", "aquatic_center"],
        ),
    ] {
        let (rules, mut game) = fixture();
        let (city, plot) = add_city(&mut game, A, 1);
        let (repeat, repeat_plot) = add_city(&mut game, A, 7);
        install_district(&mut game, city, plot, kind);
        install_district(&mut game, repeat, repeat_plot, kind);
        for (i, key) in tier_keys.iter().enumerate() {
            build_tier(&rules, &mut game, city, key);
            if i + 1 < tier_keys.len() {
                assert!(moments(&game, A).is_empty(), "{kind} after {key}");
            }
        }
        for key in tier_keys {
            build_tier(&rules, &mut game, repeat, key);
        }
        assert_eq!(
            moments(&game, A),
            [(
                HistoricMoment::DistrictFullyDeveloped {
                    city,
                    kind: kind.to_string(),
                },
                3,
            )]
        );
    }
}

#[test]
fn alternative_and_replacement_tiers_count_even_when_pillaged() {
    for (civilization, district_kind, first_tier) in [
        ("rome", DistrictKind::Encampment, "stable"),
        ("mongolia", DistrictKind::Encampment, "ordu"),
        ("zulu", DistrictKind::Ikanda, "barracks"),
    ] {
        let (rules, mut game) = fixture();
        let player = game.players.get_mut(A).unwrap();
        player.civilization = civilization.into();
        player.leader = (&rules.civilizations[civilization].default_leader).into();
        let (city, plot) = add_city(&mut game, A, 1);
        let district = install_district(&mut game, city, plot, district_kind);
        build_tier(&rules, &mut game, city, first_tier);
        build_tier(&rules, &mut game, city, "armory");
        game.districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged(first_tier, true);
        build_tier(&rules, &mut game, city, "military_academy");
        assert!(
            moments(&game, A).contains(&(
                HistoricMoment::DistrictFullyDeveloped {
                    city,
                    kind: DistrictKind::Encampment.to_string(),
                },
                3,
            )),
            "{civilization}"
        );
    }
}

#[test]
fn transfer_and_repairs_do_not_count_but_completing_the_acquired_district_does() {
    let (rules, mut game) = fixture();
    let _capital = add_city(&mut game, A, 1);
    let (full, full_plot) = add_city(&mut game, A, 5);
    let (partial, partial_plot) = add_city(&mut game, A, 9);
    let _receiving_capital = add_city(&mut game, B, 13);
    let full_district = install_district(&mut game, full, full_plot, DistrictKind::Encampment);
    install_district(&mut game, partial, partial_plot, DistrictKind::Encampment);
    for city in [full, partial] {
        build_tier(&rules, &mut game, city, "barracks");
        build_tier(&rules, &mut game, city, "armory");
    }
    build_tier(&rules, &mut game, full, "military_academy");
    engine::transfer_city(&rules, &mut game, full, B).unwrap();
    engine::transfer_city(&rules, &mut game, partial, B).unwrap();
    unlock(
        &mut game,
        full,
        &rules.buildings["military_academy"].requirements,
    );
    game.districts
        .get_mut(full_district)
        .unwrap()
        .buildings
        .set_pillaged("military_academy", true);
    build(
        &rules,
        &mut game,
        full,
        Production::Repair(RepairTarget::Building {
            district: full_district,
            building: "military_academy".into(),
        }),
    );
    assert!(moments(&game, B).is_empty());

    build_tier(&rules, &mut game, partial, "military_academy");
    assert_eq!(
        moments(&game, B),
        [(
            HistoricMoment::DistrictFullyDeveloped {
                city: partial,
                kind: DistrictKind::Encampment.to_string(),
            },
            3,
        )]
    );
}
