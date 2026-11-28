use c6_sim::model::BuildingKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::{
    culture::{Person, PersonLocation},
    diplomacy::{self as d, CityStateCategory as Category, CityStateIdentity},
    ids::*,
    model::*,
    production::ConstructionStatus,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    yields::Yields,
};

fn fixture(category: Category) -> (Ruleset, Game, CityId, PlayerId) {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = PlayerId(0);
    let cs = PlayerId(2);
    for player in [actor, PlayerId(1)] {
        let p = game.players.get_mut(player).unwrap();
        p.civilization = None;
        p.leader = None;
        p.capital = None;
        p.envoys.insert(cs, 6);
    }
    let state = game.systems.diplomacy.city_states.get_mut(&cs).unwrap();
    state.category = category;
    state.identity = CityStateIdentity::Kabul; // No passive city yield modifier.
    let plot = PlotId(0);
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        loyalty: 100,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().cities.push(city);
    (rules, game, city, cs)
}

fn building(rules: &Ruleset, game: &mut Game, city: CityId, key: BuildingKind) -> DistrictId {
    let kind = rules
        .buildings
        .get(key)
        .map_or(DistrictKind::HolySite, |def| def.district);
    if let Some(id) = game
        .cities
        .get(city)
        .unwrap()
        .districts
        .iter()
        .copied()
        .find(|id| game.districts.get(*id).unwrap().kind == kind)
    {
        game.districts
            .get_mut(id)
            .unwrap()
            .buildings
            .install(key.into());
        return id;
    }
    let id = game.districts.insert(District {
        fortification: None,
        layout: Default::default(),
        city,
        kind: kind.into(),
        plot: PlotId(1),
        buildings: [key.into()].into(),
        pillaged: false,
        naval_access_while_pillaged: false,
        construction: ConstructionStatus::Complete,
        construction_cost: 0,
        construction_cost_is_fixed: false,
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    id
}

fn envoy_delta(rules: &Ruleset, game: &mut Game, city: CityId, cs: PlayerId) -> Yields {
    let owner = game.cities.get(city).unwrap().owner;
    let before = serde_json::to_string(game).unwrap();
    let with = query::city_yields(rules, game, city);
    assert_eq!(serde_json::to_string(game).unwrap(), before);
    let count = game
        .players
        .get_mut(owner)
        .unwrap()
        .envoys
        .remove(&cs)
        .unwrap();
    let without = query::city_yields(rules, game, city);
    game.players
        .get_mut(owner)
        .unwrap()
        .envoys
        .insert(cs, count);
    with - without
}

#[test]
fn every_stock_replacement_inherits_its_envoy_building_tier_in_city_economy() {
    let cases = [
        (Category::Scientific, BuildingKind::Library, 100),
        (Category::Scientific, BuildingKind::University, 200),
        (Category::Scientific, BuildingKind::ResearchLab, 300),
        (Category::Cultural, BuildingKind::Amphitheater, 100),
        (Category::Cultural, BuildingKind::ArtMuseum, 200),
        (Category::Cultural, BuildingKind::ArchaeologicalMuseum, 200),
        (Category::Cultural, BuildingKind::BroadcastCenter, 300),
        (Category::Religious, BuildingKind::Shrine, 100),
        (Category::Religious, BuildingKind::Temple, 200),
        (Category::Militaristic, BuildingKind::Barracks, 100),
        (Category::Militaristic, BuildingKind::Stable, 100),
        (Category::Militaristic, BuildingKind::Armory, 200),
        (Category::Militaristic, BuildingKind::MilitaryAcademy, 300),
        (Category::Industrial, BuildingKind::Workshop, 100),
        (Category::Industrial, BuildingKind::Factory, 200),
        (Category::Industrial, BuildingKind::CoalPowerPlant, 300),
        (Category::Industrial, BuildingKind::OilPowerPlant, 300),
        (Category::Industrial, BuildingKind::NuclearPowerPlant, 300),
        (Category::Trade, BuildingKind::Market, 200),
        (Category::Trade, BuildingKind::Lighthouse, 200),
        (Category::Trade, BuildingKind::Bank, 400),
        (Category::Trade, BuildingKind::Shipyard, 400),
        (Category::Trade, BuildingKind::StockExchange, 600),
        (Category::Trade, BuildingKind::Seaport, 600),
    ];
    let (rules, origin, city, cs) = fixture(Category::Scientific);
    let mut replacements = Vec::new();
    for (category, base, expected) in cases {
        let mut game = origin.clone();
        game.systems
            .diplomacy
            .city_states
            .get_mut(&cs)
            .unwrap()
            .category = category;
        let keys: Vec<_> = std::iter::once(base)
            .chain(
                rules
                    .unique_content
                    .buildings
                    .iter()
                    .filter(|(_, u)| u.replaces == Some(base))
                    .map(|(key, _)| key),
            )
            .collect();
        for key in keys {
            if key != base {
                replacements.push(key.clone());
            }
            game.cities.get_mut(city).unwrap().districts.clear();
            building(&rules, &mut game, city, key);
            game.cities.get_mut(city).unwrap().production = match category {
                Category::Industrial => Some(Production::Building(BuildingKind::Monument)),
                Category::Militaristic => Some(Production::Unit(UnitKind::Warrior.into())),
                _ => None,
            };
            assert_eq!(
                d::envoy_city_yield_amount(&rules, &game, city, cs),
                expected,
                "{key}"
            );
            let delta = envoy_delta(&rules, &mut game, city, cs);
            let actual = match category {
                Category::Scientific => delta.science,
                Category::Cultural => delta.culture,
                Category::Religious => delta.faith,
                Category::Trade => delta.gold,
                Category::Industrial | Category::Militaristic => delta.production,
            };
            assert_eq!(actual, expected, "normal city yield for {key}");
        }
    }
    for key in [
        BuildingKind::NavigationSchool,
        BuildingKind::FilmStudio,
        BuildingKind::Marae,
        BuildingKind::Ordu,
        BuildingKind::GrandBazaar,
        BuildingKind::Sukiennice,
    ] {
        assert!(
            replacements.iter().any(|k| *k == key),
            "missing coverage {key}"
        );
    }
}

#[test]
fn trade_buildings_count_individually_at_all_thresholds() {
    let (rules, mut game, city, cs) = fixture(Category::Trade);
    for key in [
        BuildingKind::Market,
        BuildingKind::Lighthouse,
        BuildingKind::Bank,
        BuildingKind::Shipyard,
        BuildingKind::StockExchange,
        BuildingKind::Seaport,
        BuildingKind::Consulate,
        BuildingKind::Chancery,
    ] {
        building(&rules, &mut game, city, key);
    }
    game.players.get_mut(PlayerId(0)).unwrap().capital = Some(city);
    for (envoys, expected) in [(0, 0), (1, 600), (2, 600), (3, 1800), (5, 1800), (6, 3600)] {
        game.players
            .get_mut(PlayerId(0))
            .unwrap()
            .envoys
            .insert(cs, envoys);
        assert_eq!(
            d::envoy_city_yield_amount(&rules, &game, city, cs),
            expected
        );
        assert_eq!(envoy_delta(&rules, &mut game, city, cs).gold, expected);
    }
}

#[test]
fn worship_scope_and_production_categories_remain_restricted() {
    let (rules, mut game, city, cs) = fixture(Category::Religious);
    for key in [
        BuildingKind::Cathedral,
        BuildingKind::Gurdwara,
        BuildingKind::MeetingHouse,
        BuildingKind::Mosque,
        BuildingKind::Pagoda,
        BuildingKind::Stupa,
        BuildingKind::Synagogue,
        BuildingKind::Wat,
        BuildingKind::DarEMehr,
    ] {
        game.cities.get_mut(city).unwrap().districts.clear();
        building(&rules, &mut game, city, key);
        assert_eq!(envoy_delta(&rules, &mut game, city, cs).faith, 300, "{key}");
    }
    game.cities.get_mut(city).unwrap().districts.clear();
    building(&rules, &mut game, city, BuildingKind::Granary);
    assert_eq!(d::envoy_city_yield_amount(&rules, &game, city, cs), 0);
    for (category, key, eligible, ineligible) in [
        (
            Category::Militaristic,
            BuildingKind::Ordu,
            Production::Unit(UnitKind::Warrior.into()),
            Production::Building(BuildingKind::Monument),
        ),
        (
            Category::Industrial,
            BuildingKind::ElectronicsFactory,
            Production::Wonder {
                kind: WonderKind::Pyramids,
                plot: PlotId(3),
                layout: Default::default(),
            },
            Production::Unit(UnitKind::Warrior.into()),
        ),
    ] {
        let (rules, mut game, city, cs) = fixture(category);
        building(&rules, &mut game, city, key);
        game.cities.get_mut(city).unwrap().production = Some(ineligible);
        assert_eq!(envoy_delta(&rules, &mut game, city, cs).production, 0);
        game.cities.get_mut(city).unwrap().production = Some(eligible);
        assert!(envoy_delta(&rules, &mut game, city, cs).production > 0);
    }
}
