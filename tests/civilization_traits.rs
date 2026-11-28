//! Synthetic public-rules scenarios: these establish simulator behavior, not native parity.
use c6_sim::model::DistrictKind;
#[path = "support/opening_name_draws.rs"]
mod opening_name_draws;

use c6_sim::{
    Command, Simulator,
    civilization::{self, traits},
    hex::Board,
    ids::*,
    model::*,
    query,
    rules::*,
    setup::{self, GameConfig},
};
use std::sync::Arc;

fn fixture(civ: &str, leader: &str) -> (Ruleset, Game, PlayerId, CityId) {
    let rules = Ruleset::stock();
    let roster = vec![civilization::CivilizationSelection {
        civilization: civ.into(),
        leader: leader.into(),
    }];
    let mut game = setup::new_game_with_roster(
        &rules,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
        &roster,
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    game.board = Board::new(12, 12, false, Plot::default());
    let player = PlayerId(0);
    let ids: Vec<_> = game.units.ids().collect();
    for id in ids {
        game.units.remove(id);
    }
    game.players.get_mut(player).unwrap().units.clear();
    let plot = PlotId(65);
    let city = game.cities.insert(City {
        owner: player,
        founder: player,
        plot,
        population: 4,
        hp: 200,
        loyalty: 100,
        ..City::default()
    });
    let center = game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::CityCenter,
        ..District::default()
    });
    let mut territory: std::collections::BTreeSet<_> =
        game.board.neighbors(plot).into_iter().collect();
    territory.insert(plot);
    for id in &territory {
        game.board.get_mut(*id).unwrap().owner = Some(player);
    }
    game.board.get_mut(plot).unwrap().city = Some(city);
    game.board.get_mut(plot).unwrap().district = Some(center);
    let c = game.cities.get_mut(city).unwrap();
    c.territory = territory;
    c.districts.push(center);
    let p = game.players.get_mut(player).unwrap();
    p.cities.push(city);
    p.capital = Some(city);
    (rules, game, player, city)
}
fn district(g: &mut Game, city: CityId, plot: PlotId, kind: DistrictKind) -> DistrictId {
    let owner = g.cities.get(city).unwrap().owner;
    let d = g.districts.insert(District {
        city,
        plot,
        kind: kind,
        ..District::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(d);
    g.cities.get_mut(city).unwrap().territory.insert(plot);
    g.board.get_mut(plot).unwrap().district = Some(d);
    g.board.get_mut(plot).unwrap().owner = Some(owner);
    d
}
#[test]
fn japanese_major_adjacency_and_unique_family_use_real_query_without_leaking() {
    let (rules, mut g, p, c) = fixture("japan", "hojo_tokimune");
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    district(&mut g, c, plot, DistrictKind::Campus);
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Campus).science,
        100
    );
    g.players.get_mut(p).unwrap().civilization = "rome".into();
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Campus).science,
        0
    );
    g.players.get_mut(p).unwrap().civilization = "netherlands".into();
    g.board.get_mut(plot).unwrap().river = true;
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Campus).science,
        200
    );
    // Generic district-family rules also apply when a unique replacement inherits the family.
    g.players.get_mut(p).unwrap().civilization = "australia".into();
    g.board.get_mut(plot).unwrap().appeal = 4;
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Campus).science,
        300
    );
    g.board.get_mut(plot).unwrap().appeal = 1;
    assert_eq!(c6_sim::geography::appeal(&rules, &g, plot), 2);
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Campus).science,
        100
    );
    // Plot.appeal is a local modifier; the river supplies the remaining +1.
    g.board.get_mut(plot).unwrap().appeal = 0;
    assert_eq!(c6_sim::geography::appeal(&rules, &g, plot), 1);
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Campus).science,
        0
    );
}
#[test]
fn seowon_observatory_hansa_and_acropolis_override_their_actual_context() {
    let (rules, mut g, p, c) = fixture("korea", "seondeok");
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    district(&mut g, c, plot, DistrictKind::Seowon);
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Seowon).science,
        300
    );
    let free = g
        .board
        .neighbors(plot)
        .into_iter()
        .find(|n| g.board.get(*n).unwrap().district.is_none())
        .unwrap();
    g.board.get_mut(free).unwrap().terrain = Terrain::Mountain;
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Seowon).science,
        300
    );
    g.players.get_mut(p).unwrap().civilization = "maya".into();
    g.board.get_mut(free).unwrap().terrain = Terrain::Grassland;
    g.board.get_mut(free).unwrap().improvement = Some(Improvement {
        kind: "plantation".into(),
        pillaged: false,
    });
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Observatory).science,
        250
    );
    g.board
        .get_mut(free)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Observatory).science,
        50
    );
    g.players.get_mut(p).unwrap().civilization = "greece".into();
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Acropolis).culture,
        200
    );
    g.players.get_mut(p).unwrap().civilization = "germany".into();
    district(&mut g, c, free, DistrictKind::CommercialHub);
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Hansa).production,
        300
    );
}
#[test]
fn city_and_district_yields_combine_civilization_and_leader_traits() {
    use civilization::{Ability, traits::Trait};

    let (mut rules, mut g, owner, city) = fixture("japan", "hojo_tokimune");
    let center = g.cities.get(city).unwrap().plot;
    let neighbors = g.board.neighbors(center);
    g.board.get_mut(neighbors[0]).unwrap().terrain = Terrain::Desert;
    g.cities.get_mut(city).unwrap().workforce = Some(Default::default());
    let capital = g.cities.insert(City {
        owner,
        plot: neighbors[1],
        ..City::default()
    });
    g.players.get_mut(owner).unwrap().capital = Some(capital);
    let food = query::city_yields(&rules, &g, city).food;

    rules
        .civilizations
        .get_mut("japan")
        .unwrap()
        .abilities
        .push(Ability::Rule(Trait::SongsOfJeli));
    rules
        .leaders
        .get_mut("hojo_tokimune")
        .unwrap()
        .abilities
        .push(Ability::Rule(Trait::IxMutalAjaw));
    assert_eq!(
        query::city_yields(&rules, &g, city).food,
        (food + 100) * 110 / 100
    );

    let holy_site = neighbors[2];
    district(&mut g, city, holy_site, DistrictKind::HolySite);
    g.board.get_mut(holy_site).unwrap().river = true;
    let faith = query::district_adjacency(&rules, &g, holy_site, DistrictKind::HolySite).faith;
    assert_eq!(faith, 100);
    rules
        .leaders
        .get_mut("hojo_tokimune")
        .unwrap()
        .abilities
        .push(Ability::Rule(Trait::MonasteriesKing));
    assert_eq!(
        query::district_adjacency(&rules, &g, holy_site, DistrictKind::HolySite).faith,
        faith + 200
    );
}

#[test]
fn mali_production_desert_and_mine_effects_are_conditional() {
    let (mut rules, mut g, p, c) = fixture("mali", "mansa_musa");
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    g.board.get_mut(plot).unwrap().terrain = Terrain::Desert;
    g.board.get_mut(plot).unwrap().hills = true;
    g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    let mali = query::tile_yields(&rules, &g, plot);
    assert_eq!(traits::city_yields(&rules, &g, c).food, 100);
    let city = g.cities.get_mut(c).unwrap();
    city.population = 1;
    city.workforce = Some(Default::default());
    // Add seven to the stock City Center and Palace's combined three Production.
    rules
        .districts
        .get_mut(DistrictKind::CityCenter)
        .unwrap()
        .base_yields
        .production = 700;
    let base = query::city_yields(&rules, &g, c).production;
    g.cities.get_mut(c).unwrap().production = Some(Production::Unit("warrior".into()));
    let unit_base = query::city_yields(&rules, &g, c).production;
    assert_eq!((base, unit_base), (1000, 700));
    // Songs of the Jeli reduces the city's unit Production before the item rate.
    // A quote for an already reduced base must preserve it.
    assert_eq!(query::production_yield(&rules, &g, c, unit_base), unit_base);
    use c6_sim::production_rules::{ProductionRuleSource, adapter::unit_production_breakdown};
    let rate = unit_production_breakdown(&rules, &g, c, "warrior", unit_base).unwrap();
    assert_eq!((rate.percent, rate.amount), (-30, unit_base));
    assert!(rate.contributions.iter().any(|contribution| {
        contribution.source == ProductionRuleSource::Civilization("mali".into())
            && contribution.percent == -30
    }));
    assert_eq!(
        traits::contextual_production_percent(
            &rules,
            &g,
            c,
            &Production::District {
                kind: DistrictKind::Campus,
                plot,
                layout: Default::default()
            }
        ),
        0
    );
    g.players.get_mut(p).unwrap().civilization = "rome".into();
    let other = query::tile_yields(&rules, &g, plot);
    assert_eq!(mali.production - other.production, -100);
    assert_eq!(mali.gold - other.gold, 400);
}
#[test]
fn mountain_working_and_maori_civic_scaling_are_actual_tile_queries() {
    let (rules, mut g, p, c) = fixture("inca", "pachacuti");
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    g.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    assert!(query::workable_plots_with_rules(&rules, &g, c).contains(&plot));
    assert_eq!(query::tile_yields(&rules, &g, plot).production, 200);
    g.players.get_mut(p).unwrap().civilization = "maori".into();
    assert!(!query::workable_plots_with_rules(&rules, &g, c).contains(&plot));
    let tile = g.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.feature = Some(Feature::Woods);
    let early = query::tile_yields(&rules, &g, plot).production;
    g.players
        .get_mut(p)
        .unwrap()
        .civics
        .extend(["mercantilism".into(), "conservation".into()]);
    assert_eq!(query::tile_yields(&rules, &g, plot).production, early + 300);
    g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "lumber_mill".into(),
        pillaged: false,
    });
    assert_eq!(
        traits::contextual_plot_yields(&rules, &g, plot).production,
        0
    );
}
#[test]
fn maya_freshwater_cancellation_and_capital_distance_boundaries() {
    let (rules, mut g, _p, c) = fixture("maya", "lady_six_sky");
    let center = g.cities.get(c).unwrap().plot;
    let dry = query::housing(&rules, &g, c);
    g.board.get_mut(center).unwrap().river = true;
    assert_eq!(query::housing(&rules, &g, c), dry);
    assert_eq!(traits::city_yield_percent(&rules, &g, c), 0);
    let near = g.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(66),
        ..City::default()
    });
    let far = g.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(0),
        ..City::default()
    });
    assert_eq!(traits::city_yield_percent(&rules, &g, near), 10);
    assert_eq!(traits::city_yield_percent(&rules, &g, far), -15);
}
#[test]
fn age_of_steam_counts_completed_industrial_buildings_and_only_their_city() {
    let (rules, mut g, p, c) = fixture("england", "victoria_steam");
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    let d = district(&mut g, c, plot, DistrictKind::IndustrialZone);
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("workshop".into());
    assert_eq!(
        traits::city_yield_percent_by_type(&rules, &g, c).production,
        10
    );
    assert_eq!(
        traits::contextual_production_percent(
            &rules,
            &g,
            c,
            &Production::Building("factory".into())
        ),
        20
    );
    g.districts.get_mut(d).unwrap().pillaged = true;
    assert_eq!(
        traits::city_yield_percent_by_type(&rules, &g, c).production,
        0
    );
    g.players.get_mut(p).unwrap().leader = "victoria".into();
    assert_eq!(
        traits::city_yield_percent_by_type(&rules, &g, c).production,
        0
    );
}
#[test]
fn peter_trade_catchup_counts_progress_not_disjoint_tech_branches() {
    let (rules, mut g, p, c) = fixture("russia", "peter");
    let other = g.players.insert(Player {
        technologies: ["a".into(), "b".into(), "c".into()].into_iter().collect(),
        ..Player::default()
    });
    let foreign = g.cities.insert(City {
        owner: other,
        ..City::default()
    });
    g.players.get_mut(p).unwrap().technologies =
        ["d".into(), "e".into(), "f".into()].into_iter().collect();
    assert_eq!(
        traits::contextual_trade_yields(&rules, &g, c, foreign).science,
        0
    );
    g.players.get_mut(p).unwrap().technologies.clear();
    assert_eq!(
        traits::contextual_trade_yields(&rules, &g, c, foreign).science,
        100
    );
}
#[test]
fn kupe_first_city_population_housing_and_snapshot_roundtrip_are_live_actions() {
    let rules = Arc::new(Ruleset::stock());
    let roster = [civilization::CivilizationSelection {
        civilization: "maori".into(),
        leader: "kupe".into(),
    }];
    let game = setup::new_game_with_roster(
        &rules,
        GameConfig {
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
        &roster,
    )
    .unwrap();
    let p = PlayerId(0);
    let settler = game
        .players
        .get(p)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| game.units.get(*id).unwrap().kind == "settler")
        .unwrap();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    assert!(sim.game.units.get(settler).unwrap().embarked);
    assert_eq!(
        sim.game
            .board
            .get(sim.game.units.get(settler).unwrap().plot)
            .unwrap()
            .terrain,
        Terrain::Ocean
    );
    let at_sea = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(rules.clone(), &at_sea).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), at_sea);
    let start = sim.game.units.get(settler).unwrap().plot;
    let warrior = sim
        .game
        .players
        .get(p)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&id| sim.game.units.get(id).unwrap().kind == "warrior")
        .unwrap();
    let to = sim
        .game
        .board
        .neighbors(start)
        .into_iter()
        .find(|&n| {
            query::is_water(sim.game.board.get(n).unwrap())
                && query::can_enter(&rules, &sim.game, warrior, n)
        })
        .unwrap();
    sim.execute(p, Command::MoveUnit { unit: warrior, to })
        .unwrap();
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, to);
    assert!(sim.game.units.get(warrior).unwrap().embarked);
    assert_eq!(sim.game.units.get(settler).unwrap().plot, start);
    sail_to_land(&mut sim, settler);
    assert!(!sim.game.units.get(settler).unwrap().embarked);
    if sim.game.units.get(settler).unwrap().movement.is_empty() {
        next_voyage_turn(&mut sim);
    }
    sim.execute(
        p,
        Command::FoundCity {
            settler,
            name: "First".into(),
        },
    )
    .unwrap();
    let city = sim.game.players.get(p).unwrap().capital.unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().population, 2);
    assert!(traits::housing(&rules, &sim.game, city) >= 3);
    assert_eq!(traits::amenities(&rules, &sim.game, city), 1);
    assert!(
        sim.game.players.get(p).unwrap().units.iter().any(|&id| sim
            .game
            .units
            .get(id)
            .unwrap()
            .kind
            == "builder")
    );
    let json = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(rules, &json).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), json);
}

#[test]
fn marae_feature_yields_and_flight_tourism_need_active_building() {
    let (rules, mut g, p, c) = fixture("maori", "kupe");
    let center = g.cities.get(c).unwrap().plot;
    let neighbors = g.board.neighbors(center);
    let d = district(&mut g, c, neighbors[0], DistrictKind::TheaterSquare);
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install("marae".into());
    let plot = neighbors[3];
    g.board.get_mut(plot).unwrap().feature = Some(Feature::Marsh);
    assert_eq!(
        traits::contextual_plot_yields(&rules, &g, plot).culture,
        100
    );
    assert_eq!(traits::contextual_plot_yields(&rules, &g, plot).faith, 100);
    assert_eq!(c6_sim::ordinary_content::building_tourism(&rules, &g, c), 0);
    g.players
        .get_mut(p)
        .unwrap()
        .technologies
        .insert("flight".into());
    assert_eq!(
        c6_sim::ordinary_content::building_tourism(&rules, &g, c),
        100
    );
    g.districts.get_mut(d).unwrap().pillaged = true;
    assert_eq!(traits::contextual_plot_yields(&rules, &g, plot).culture, 0);
    assert_eq!(c6_sim::ordinary_content::building_tourism(&rules, &g, c), 0);
}
#[test]
fn chemamull_appeal_placement_rounding_and_flight_are_real_yields() {
    let (rules, mut g, p, c) = fixture("mapuche", "lautaro");
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    g.board.get_mut(plot).unwrap().appeal = 3;
    assert!(traits::validate_improvement(&rules, &g, p, plot, "chemamull").is_err());
    g.board.get_mut(plot).unwrap().appeal = 5;
    assert!(traits::validate_improvement(&rules, &g, p, plot, "chemamull").is_ok());
    g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "chemamull".into(),
        pillaged: false,
    });
    assert_eq!(query::tile_yields(&rules, &g, plot).culture, 300);
    assert_eq!(traits::plot_tourism(&g, plot), 0);
    g.players
        .get_mut(p)
        .unwrap()
        .technologies
        .insert("flight".into());
    assert_eq!(traits::plot_tourism(&g, plot), 300);
    g.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(query::tile_yields(&rules, &g, plot).culture, 0);
    assert_eq!(traits::plot_tourism(&g, plot), 0);
}
#[test]
fn open_air_museum_terrain_diversity_loyalty_and_one_per_city() {
    let (rules, mut g, p, c) = fixture("sweden", "kristina");
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    assert!(traits::validate_improvement(&rules, &g, p, plot, "open_air_museum").is_ok());
    g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: "open_air_museum".into(),
        pillaged: false,
    });
    assert_eq!(query::tile_yields(&rules, &g, plot).culture, 200);
    assert_eq!(traits::plot_tourism(&g, plot), 200);
    let other = PlotId(0);
    g.board.get_mut(other).unwrap().terrain = Terrain::Desert;
    g.cities.insert(City {
        owner: p,
        plot: other,
        ..City::default()
    });
    assert_eq!(query::tile_yields(&rules, &g, plot).culture, 400);
    assert_eq!(traits::plot_tourism(&g, plot), 400);
    assert_eq!(traits::city_loyalty(&rules, &g, c), 2);
    assert!(
        traits::validate_improvement(
            &rules,
            &g,
            p,
            g.cities.get(c).unwrap().plot,
            "open_air_museum"
        )
        .is_err()
    );
    g.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = true;
    assert_eq!(traits::city_loyalty(&rules, &g, c), 0);
    // Pillaged museums still occupy their city's unique slot.
    assert!(
        traits::validate_improvement(
            &rules,
            &g,
            p,
            g.cities.get(c).unwrap().plot,
            "open_air_museum"
        )
        .is_err()
    );
}

#[test]
fn typed_context_rules_survive_ruleset_serialization() {
    let (rules, g, _, c) = fixture("mali", "mansa_musa");
    let encoded = serde_json::to_string(&rules).unwrap();
    let restored: Ruleset = serde_json::from_str(&encoded).unwrap();
    assert_eq!(
        query::city_yields(&rules, &g, c),
        query::city_yields(&restored, &g, c)
    );
    assert!(
        restored.civilizations["mali"]
            .abilities
            .iter()
            .any(|a| matches!(a, civilization::Ability::Rule(traits::Trait::SongsOfJeli)))
    );
}

fn next_voyage_turn(sim: &mut Simulator) {
    let player = PlayerId(0);
    if sim
        .game
        .players
        .get(player)
        .unwrap()
        .research
        .selected
        .is_none()
    {
        let key = sim
            .rules
            .technologies
            .keys()
            .find(|k| query::can_research(&sim.rules, &sim.game, player, k, false))
            .unwrap()
            .clone();
        sim.execute(player, Command::ChooseResearch { technology: key })
            .unwrap();
    }
    if sim
        .game
        .players
        .get(player)
        .unwrap()
        .civic_research
        .selected
        .is_none()
    {
        let key = sim
            .rules
            .civics
            .keys()
            .find(|k| query::can_research(&sim.rules, &sim.game, player, k, true))
            .unwrap()
            .clone();
        sim.execute(player, Command::ChooseCivic { civic: key })
            .unwrap();
    }
    sim.execute(player, Command::EndTurn).unwrap();
    let free_cities = sim
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, player);
}

fn sail_to_land(sim: &mut Simulator, settler: UnitId) {
    use std::collections::{BTreeMap, VecDeque};
    let start = sim.game.units.get(settler).unwrap().plot;
    let mut queue = VecDeque::from([start]);
    let mut previous = BTreeMap::from([(start, start)]);
    let land = loop {
        let p = queue.pop_front().expect("ocean start must reach land");
        if query::is_passable_land(sim.game.board.get(p).unwrap())
            && c6_sim::geography::natural_wonder_at(&sim.game, p).is_none()
            && sim
                .game
                .cities
                .iter()
                .all(|(_, c)| sim.game.board.distance(p, c.plot).unwrap() >= 4)
        {
            break p;
        }
        for n in sim.game.board.neighbors(p) {
            if !previous.contains_key(&n) && query::can_enter(&sim.rules, &sim.game, settler, n) {
                previous.insert(n, p);
                queue.push_back(n);
            }
        }
    };
    let mut path = Vec::new();
    let mut at = land;
    while at != start {
        path.push(at);
        at = previous[&at];
    }
    for to in path.into_iter().rev() {
        if sim.game.units.get(settler).unwrap().movement.is_empty() {
            next_voyage_turn(sim);
        }
        let command = Command::MoveUnit { unit: settler, to };
        match sim.execute(PlayerId(0), command.clone()) {
            Err(c6_sim::engine::Error::Invalid(reason))
                if reason == "insufficient movement for terrain" =>
            {
                next_voyage_turn(sim);
                sim.execute(PlayerId(0), command).unwrap();
            }
            result => {
                result.unwrap();
            }
        }
        assert_eq!(sim.game.units.get(settler).unwrap().plot, to);
    }
}

#[test]
fn kupe_ocean_rosters_preserve_map_rng_and_unrelated_starts() {
    use civilization::{Ability, CivilizationSelection};
    let rules = Ruleset::stock();
    let roster: Vec<_> = [("maori", "kupe"), ("rome", "trajan"), ("maori", "kupe")]
        .into_iter()
        .map(|(civilization, leader)| CivilizationSelection {
            civilization: civilization.into(),
            leader: leader.into(),
        })
        .collect();
    let mut land_rules = rules.clone();
    land_rules
        .leaders
        .get_mut("kupe")
        .unwrap()
        .abilities
        .retain(|a| !matches!(a, Ability::Rule(traits::Trait::Kupe)));
    for seed in 1..=8 {
        let config = GameConfig {
            seed,
            major_players: 3,
            city_states: 2,
            ..GameConfig::default()
        };
        let game = setup::new_game_with_roster(&rules, config.clone(), &roster).unwrap();
        let baseline = setup::new_game_with_roster(&land_rules, config.clone(), &roster).unwrap();
        let repeated = setup::new_game_with_roster(&rules, config, &roster).unwrap();
        assert_eq!(
            serde_json::to_string(&game).unwrap(),
            serde_json::to_string(&repeated).unwrap()
        );
        opening_name_draws::assert_opening_gameplay_matches(&game, &baseline);
        assert_eq!(game.rng.map, baseline.rng.map);
        assert_eq!(game.rng.policy, baseline.rng.policy);
        assert_eq!(
            serde_json::to_string(&game.board).unwrap(),
            serde_json::to_string(&baseline.board).unwrap()
        );
        let mut oceans = Vec::new();
        for player in [PlayerId(0), PlayerId(2)] {
            let units = &game.players.get(player).unwrap().units;
            let start = game.units.get(units[0]).unwrap().plot;
            oceans.push(start);
            let tile = game.board.get(start).unwrap();
            assert_eq!(tile.terrain, Terrain::Ocean, "seed {seed}");
            assert_ne!(tile.feature, Some(Feature::Ice), "seed {seed}");
            for &id in units {
                let unit = game.units.get(id).unwrap();
                assert!(unit.embarked);
                assert_eq!(unit.plot, start);
                assert_eq!(
                    unit.movement,
                    query::unit_stats(&rules, &game, id).unwrap().movement
                );
                assert_eq!(unit.movement, c6_sim::MovementPoints::from_whole(4));
            }
            // Barbarian Outpost defenders are seeded after the opening sight is established.
            for (other, unit) in baseline.units.iter() {
                if [PlayerId(0), PlayerId(2)].contains(&unit.owner)
                    || !matches!(
                        baseline.players.get(unit.owner).unwrap().kind,
                        PlayerKind::Major | PlayerKind::CityState
                    )
                {
                    continue;
                }
                assert!(game.board.distance(start, unit.plot).unwrap() >= 4);
                assert_eq!(
                    serde_json::to_string(game.units.get(other).unwrap()).unwrap(),
                    serde_json::to_string(unit).unwrap()
                );
            }
        }
        assert!(game.board.distance(oceans[0], oceans[1]).unwrap() >= 4);
        Simulator::new(Arc::new(rules.clone()), game).unwrap();
    }
}
