use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::{
    civilization::{ContentKind, UniqueContent},
    culture::{Person, PersonLocation},
    diplomacy::{self as d, CityStateCategory as Category, CityStateIdentity},
    engine::transfer_city,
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
        p.civilization.clear();
        p.leader.clear();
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

fn building(rules: &Ruleset, game: &mut Game, city: CityId, key: &str) -> DistrictId {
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
        (Category::Scientific, "library", 100),
        (Category::Scientific, "university", 200),
        (Category::Scientific, "research_lab", 300),
        (Category::Cultural, "amphitheater", 100),
        (Category::Cultural, "art_museum", 200),
        (Category::Cultural, "archaeological_museum", 200),
        (Category::Cultural, "broadcast_center", 300),
        (Category::Religious, "shrine", 100),
        (Category::Religious, "temple", 200),
        (Category::Militaristic, "barracks", 100),
        (Category::Militaristic, "stable", 100),
        (Category::Militaristic, "armory", 200),
        (Category::Militaristic, "military_academy", 300),
        (Category::Industrial, "workshop", 100),
        (Category::Industrial, "factory", 200),
        (Category::Industrial, "coal_power_plant", 300),
        (Category::Industrial, "oil_power_plant", 300),
        (Category::Industrial, "nuclear_power_plant", 300),
        (Category::Trade, "market", 200),
        (Category::Trade, "lighthouse", 200),
        (Category::Trade, "bank", 400),
        (Category::Trade, "shipyard", 400),
        (Category::Trade, "stock_exchange", 600),
        (Category::Trade, "seaport", 600),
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
        let keys: Vec<_> = std::iter::once(base.to_string())
            .chain(
                rules
                    .unique_content
                    .iter()
                    .filter(|(_, u)| {
                        u.kind == ContentKind::Building && u.replaces.as_deref() == Some(base)
                    })
                    .map(|(key, _)| key.clone()),
            )
            .collect();
        for key in keys {
            if key != base {
                replacements.push(key.clone());
            }
            game.cities.get_mut(city).unwrap().districts.clear();
            building(&rules, &mut game, city, &key);
            game.cities.get_mut(city).unwrap().production = match category {
                Category::Industrial => Some(Production::Building("monument".into())),
                Category::Militaristic => Some(Production::Unit("warrior".into())),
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
        "navigation_school",
        "film_studio",
        "marae",
        "ordu",
        "grand_bazaar",
        "sukiennice",
    ] {
        assert!(
            replacements.iter().any(|k| k == key),
            "missing coverage {key}"
        );
    }
}

#[test]
fn trade_buildings_count_individually_at_all_thresholds() {
    let (rules, mut game, city, cs) = fixture(Category::Trade);
    for key in [
        "market",
        "lighthouse",
        "bank",
        "shipyard",
        "stock_exchange",
        "seaport",
        "consulate",
        "chancery",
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
fn operation_capture_and_snapshot_use_current_owner_without_unlock_or_rng_requirements() {
    let (rules, mut game, city, cs) = fixture(Category::Scientific);
    let district = building(&rules, &mut game, city, "navigation_school");
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .envoys
        .insert(cs, 3);
    let mut expected_rng = game.rng.clone();
    assert_eq!(envoy_delta(&rules, &mut game, city, cs).science, 200);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("navigation_school", true);
    assert_eq!(envoy_delta(&rules, &mut game, city, cs).science, 0);
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged("navigation_school", false);
    game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
    assert_eq!(envoy_delta(&rules, &mut game, city, cs).science, 0);
    game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Complete;
    game.districts.get_mut(district).unwrap().pillaged = true;
    assert_eq!(envoy_delta(&rules, &mut game, city, cs).science, 0);
    game.districts.get_mut(district).unwrap().pillaged = false;
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .envoys
        .insert(cs, 1);
    assert_eq!(game.rng, expected_rng);
    // The map edge leaves four adjacent plots, so Annexation draws two more.
    for _ in 0..2 {
        expected_rng.gameplay.next_u64();
    }
    transfer_city(&rules, &mut game, city, PlayerId(1)).unwrap();
    assert_eq!(game.rng, expected_rng);
    // Capture assigns a capital to a previously cityless recipient; isolate building yield.
    game.players.get_mut(PlayerId(1)).unwrap().capital = None;
    assert_eq!(envoy_delta(&rules, &mut game, city, cs).science, 0);
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .envoys
        .insert(cs, 3);
    assert_eq!(envoy_delta(&rules, &mut game, city, cs).science, 200);
    let restored: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    assert_eq!(
        query::city_yields(&rules, &restored, city),
        query::city_yields(&rules, &game, city)
    );
    assert_eq!(game.rng, expected_rng);
    assert_eq!(restored.rng, expected_rng);
}

#[test]
fn worship_scope_and_production_categories_remain_restricted() {
    let (rules, mut game, city, cs) = fixture(Category::Religious);
    for key in [
        "cathedral",
        "gurdwara",
        "meeting_house",
        "mosque",
        "pagoda",
        "stupa",
        "synagogue",
        "wat",
        "dar_e_mehr",
    ] {
        game.cities.get_mut(city).unwrap().districts.clear();
        building(&rules, &mut game, city, key);
        assert_eq!(envoy_delta(&rules, &mut game, city, cs).faith, 300, "{key}");
    }
    game.cities.get_mut(city).unwrap().districts.clear();
    building(&rules, &mut game, city, "religious_school");
    assert_eq!(d::envoy_city_yield_amount(&rules, &game, city, cs), 0);
    for (category, key, eligible, ineligible) in [
        (
            Category::Militaristic,
            "ordu",
            Production::Unit("warrior".into()),
            Production::Building("monument".into()),
        ),
        (
            Category::Industrial,
            "electronics_factory",
            Production::Wonder {
                kind: WonderKind::Pyramids,
                plot: PlotId(3),
                layout: Default::default(),
            },
            Production::Unit("warrior".into()),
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

fn add_city_state(game: &mut Game, category: Category, identity: CityStateIdentity) -> PlayerId {
    let id = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    game.systems.diplomacy.city_states.insert(
        id,
        d::CityState {
            identity,
            category,
            quests: Default::default(),
        },
    );
    id
}

#[test]
fn shared_envoy_tiers_preserve_city_state_order_and_war_gating() {
    let (rules, mut game, city, first) = fixture(Category::Cultural);
    let owner = PlayerId(0);
    game.systems
        .diplomacy
        .city_states
        .get_mut(&first)
        .unwrap()
        .identity = CityStateIdentity::Antananarivo;
    let second = add_city_state(&mut game, Category::Cultural, CityStateIdentity::Kabul);
    let trade = add_city_state(&mut game, Category::Trade, CityStateIdentity::Kumasi);
    let player = game.players.get_mut(owner).unwrap();
    player.capital = Some(city);
    player.envoys.insert(first, 7);
    player.envoys.insert(second, 3);
    player.envoys.insert(trade, 1);
    game.systems.culture.people.push(Person {
        definition: "homer".into(),
        owner,
        charges: 0,
        location: PersonLocation::Retired,
        activations: 0,
        charge_grants: Default::default(),
    });
    for key in [
        "amphitheater",
        "art_museum",
        "broadcast_center",
        "consulate",
        "chancery",
        "market",
    ] {
        building(&rules, &mut game, city, key);
    }

    let base = Yields {
        culture: 1000,
        ..Yields::ZERO
    };
    // The two City-States contribute 1200 and 600 Culture in the local subtotal.
    let yields = d::modify_city_yields(&rules, &game, city, base);
    assert_eq!(yields.culture, 2800);
    assert_eq!(yields.gold, 400);

    game.diplomacy.relation_mut(owner, first).at_war = true;
    assert_eq!(d::envoy_city_yield_amount(&rules, &game, city, first), 1200);
    let yields = d::modify_city_yields(&rules, &game, city, base);
    assert_eq!(yields.culture, 1600);
    assert_eq!(yields.gold, 400);
}

#[test]
fn replacement_ancestry_preserves_lowest_category_tier_and_exact_worship_keys() {
    let (mut rules, mut game, city, religious) = fixture(Category::Religious);
    let scientific = add_city_state(&mut game, Category::Scientific, CityStateIdentity::Geneva);
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .envoys
        .insert(scientific, 6);
    rules
        .buildings
        .insert("chapel".into(), rules.buildings["cathedral"].clone());

    for (key, parent) in [
        ("chapel", "cathedral"),
        ("cathedral", "temple"),
        ("temple", "shrine"),
        ("shrine", "consulate"),
        ("consulate", "library"),
    ] {
        rules.unique_content.insert(
            key.into(),
            UniqueContent {
                constructible: false,
                kind: ContentKind::Building,
                civilization: None,
                leader: None,
                replaces: Some(parent.into()),
            },
        );
    }
    building(&rules, &mut game, city, "chapel");
    assert_eq!(
        d::envoy_city_yield_amount(&rules, &game, city, religious),
        300
    );
    assert_eq!(
        d::envoy_city_yield_amount(&rules, &game, city, scientific),
        300
    );
    let yields = d::city_yields(&rules, &game, city);
    assert_eq!((yields.faith, yields.science), (300, 300));

    building(&rules, &mut game, city, "cathedral");
    assert_eq!(
        d::envoy_city_yield_amount(&rules, &game, city, religious),
        600
    );
    rules.unique_content.get_mut("consulate").unwrap().replaces = Some("shrine".into());
    // The cycle invalidates family matches. The installed Cathedral still qualifies.
    assert_eq!(
        d::envoy_city_yield_amount(&rules, &game, city, religious),
        300
    );
    assert_eq!(
        d::envoy_city_yield_amount(&rules, &game, city, scientific),
        0
    );
    let yields = d::city_yields(&rules, &game, city);
    assert_eq!((yields.faith, yields.science), (300, 0));
}
