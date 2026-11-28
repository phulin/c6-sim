//! Synthetic public-rules scenarios: these establish simulator behavior, not native parity.
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};

use c6_sim::{
    civilization::{self, traits},
    hex::Board,
    ids::*,
    model::*,
    query,
    rules::*,
    setup::{self, GameConfig},
};

fn fixture(civ: CivilizationKind, leader: LeaderKind) -> (Ruleset, Game, PlayerId, CityId) {
    let rules = Ruleset::stock();
    let roster = vec![civilization::CivilizationSelection {
        civilization: civ,
        leader: leader,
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
        kind,
        ..District::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(d);
    g.cities.get_mut(city).unwrap().territory.insert(plot);
    g.board.get_mut(plot).unwrap().district = Some(d);
    g.board.get_mut(plot).unwrap().owner = Some(owner);
    d
}
#[test]
fn seowon_observatory_hansa_and_acropolis_override_their_actual_context() {
    let (rules, mut g, p, c) = fixture(CivilizationKind::Korea, LeaderKind::Seondeok);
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
    g.players.get_mut(p).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Maya));
    g.board.get_mut(free).unwrap().terrain = Terrain::Grassland;
    g.board.get_mut(free).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Plantation,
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
    g.players.get_mut(p).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Greece));
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Acropolis).culture,
        200
    );
    g.players.get_mut(p).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Germany));
    district(&mut g, c, free, DistrictKind::CommercialHub);
    assert_eq!(
        query::district_adjacency(&rules, &g, plot, DistrictKind::Hansa).production,
        300
    );
}
#[test]
fn city_and_district_yields_combine_civilization_and_leader_traits() {
    use civilization::{Ability, traits::Trait};

    let (mut rules, mut g, owner, city) =
        fixture(CivilizationKind::Japan, LeaderKind::HojoTokimune);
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
        .get_mut(CivilizationKind::Japan)
        .unwrap()
        .abilities
        .push(Ability::Rule(Trait::SongsOfJeli));
    rules
        .leaders
        .get_mut(LeaderKind::HojoTokimune)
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
        .get_mut(LeaderKind::HojoTokimune)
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
    let (mut rules, mut g, p, c) = fixture(CivilizationKind::Mali, LeaderKind::MansaMusa);
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    g.board.get_mut(plot).unwrap().terrain = Terrain::Desert;
    g.board.get_mut(plot).unwrap().hills = true;
    g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Mine,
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
    g.cities.get_mut(c).unwrap().production = Some(Production::Unit(UnitKind::Warrior.into()));
    let unit_base = query::city_yields(&rules, &g, c).production;
    assert_eq!((base, unit_base), (1000, 700));
    // Songs of the Jeli reduces the city's unit Production before the item rate.
    // A quote for an already reduced base must preserve it.
    assert_eq!(query::production_yield(&rules, &g, c, unit_base), unit_base);
    use c6_sim::production_rules::{ProductionRuleSource, adapter::unit_production_breakdown};
    let rate = unit_production_breakdown(&rules, &g, c, UnitKind::Warrior, unit_base).unwrap();
    assert_eq!((rate.percent, rate.amount), (-30, unit_base));
    assert!(rate.contributions.iter().any(|contribution| {
        contribution.source == ProductionRuleSource::Civilization(CivilizationKind::Mali)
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
    g.players.get_mut(p).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Rome));
    let other = query::tile_yields(&rules, &g, plot);
    assert_eq!(mali.production - other.production, -100);
    assert_eq!(mali.gold - other.gold, 400);
}
#[test]
fn mountain_working_and_maori_civic_scaling_are_actual_tile_queries() {
    let (rules, mut g, p, c) = fixture(CivilizationKind::Inca, LeaderKind::Pachacuti);
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    g.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    assert!(query::workable_plots_with_rules(&rules, &g, c).contains(&plot));
    assert_eq!(query::tile_yields(&rules, &g, plot).production, 200);
    g.players.get_mut(p).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Maori));
    assert!(!query::workable_plots_with_rules(&rules, &g, c).contains(&plot));
    let tile = g.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.feature = Some(Feature::Woods);
    let early = query::tile_yields(&rules, &g, plot).production;
    g.players
        .get_mut(p)
        .unwrap()
        .civics
        .extend([CivicId::Mercantilism, CivicId::Conservation]);
    assert_eq!(query::tile_yields(&rules, &g, plot).production, early + 300);
    g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::LumberMill,
        pillaged: false,
    });
    assert_eq!(
        traits::contextual_plot_yields(&rules, &g, plot).production,
        0
    );
}
#[test]
fn maya_freshwater_cancellation_and_capital_distance_boundaries() {
    let (rules, mut g, _p, c) = fixture(CivilizationKind::Maya, LeaderKind::LadySixSky);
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
    let (rules, mut g, p, c) = fixture(CivilizationKind::England, LeaderKind::VictoriaSteam);
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    let d = district(&mut g, c, plot, DistrictKind::IndustrialZone);
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .install(BuildingKind::Workshop);
    assert_eq!(
        traits::city_yield_percent_by_type(&rules, &g, c).production,
        10
    );
    assert_eq!(
        traits::contextual_production_percent(
            &rules,
            &g,
            c,
            &Production::Building(BuildingKind::Factory)
        ),
        20
    );
    g.districts.get_mut(d).unwrap().pillaged = true;
    assert_eq!(
        traits::city_yield_percent_by_type(&rules, &g, c).production,
        0
    );
    g.players.get_mut(p).unwrap().leader = Some(LeaderKind::Victoria);
    assert_eq!(
        traits::city_yield_percent_by_type(&rules, &g, c).production,
        0
    );
}
#[test]
fn peter_trade_catchup_counts_progress_not_disjoint_tech_branches() {
    let (rules, mut g, p, c) = fixture(CivilizationKind::Russia, LeaderKind::Peter);
    let other = g.players.insert(Player {
        technologies: [
            TechnologyId::Pottery,
            TechnologyId::AnimalHusbandry,
            TechnologyId::Sailing,
        ]
        .into_iter()
        .collect(),
        ..Player::default()
    });
    let foreign = g.cities.insert(City {
        owner: other,
        ..City::default()
    });
    g.players.get_mut(p).unwrap().technologies = [
        TechnologyId::Mining,
        TechnologyId::Masonry,
        TechnologyId::Archery,
    ]
    .into_iter()
    .collect();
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
fn chemamull_appeal_placement_rounding_and_flight_are_real_yields() {
    let (rules, mut g, p, c) = fixture(CivilizationKind::Mapuche, LeaderKind::Lautaro);
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    g.board.get_mut(plot).unwrap().appeal = 3;
    assert!(traits::validate_improvement(&rules, &g, p, plot, ImprovementKind::Chemamull).is_err());
    g.board.get_mut(plot).unwrap().appeal = 5;
    assert!(traits::validate_improvement(&rules, &g, p, plot, ImprovementKind::Chemamull).is_ok());
    g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::Chemamull,
        pillaged: false,
    });
    assert_eq!(query::tile_yields(&rules, &g, plot).culture, 300);
    assert_eq!(traits::plot_tourism(&g, plot), 0);
    g.players
        .get_mut(p)
        .unwrap()
        .technologies
        .insert(TechnologyId::Flight);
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
    let (rules, mut g, p, c) = fixture(CivilizationKind::Sweden, LeaderKind::Kristina);
    let plot = g.board.neighbors(g.cities.get(c).unwrap().plot)[0];
    assert!(
        traits::validate_improvement(&rules, &g, p, plot, ImprovementKind::OpenAirMuseum).is_ok()
    );
    g.board.get_mut(plot).unwrap().improvement = Some(Improvement {
        kind: ImprovementKind::OpenAirMuseum,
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
            ImprovementKind::OpenAirMuseum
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
            ImprovementKind::OpenAirMuseum
        )
        .is_err()
    );
}
