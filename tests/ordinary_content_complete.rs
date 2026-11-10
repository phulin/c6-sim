use c6_sim::{
    content::stock_ruleset,
    engine::{self, GameEvent, ProductionSource},
    hex::Board,
    ids::*,
    model::*,
    ordinary_content as ordinary, query,
    rules::{PolicySlot, Ruleset},
    setup::{GameConfig, new_game},
    store::Store,
};
fn fixture() -> (Ruleset, Game, CityId) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.board = Board::new(12, 10, false, Plot::default());
    game.cities = Store::new();
    game.districts = Store::new();
    game.units = Store::new();
    for (_, p) in game.players.iter_mut() {
        p.cities.clear();
        p.units.clear();
        p.capital = None;
        p.civilization = "rome".into();
        p.leader = "trajan".into();
    }
    let tiles = game.board.ids().collect();
    let city = game.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: PlotId(65),
        population: 10,
        territory: tiles,
        capital: true,
        loyalty: 100,
        ..City::default()
    });
    game.players.get_mut(PlayerId(0)).unwrap().cities.push(city);
    game.players.get_mut(PlayerId(0)).unwrap().capital = Some(city);
    for plot in &mut game.board.plots {
        plot.owner = Some(PlayerId(0));
    }
    game.board.get_mut(PlotId(65)).unwrap().city = Some(city);
    let center = game.districts.insert(District {
        city,
        kind: "city_center".into(),
        plot: PlotId(65),
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    (rules, game, city)
}
fn policies(game: &mut Game, keys: &[&str]) {
    game.players.get_mut(PlayerId(0)).unwrap().policies =
        keys.iter().map(|s| (*s).into()).collect();
}
fn district(
    game: &mut Game,
    city: CityId,
    key: &str,
    plot: PlotId,
    buildings: &[&str],
) -> DistrictId {
    let id = game.districts.insert(District {
        city,
        kind: key.into(),
        plot,
        buildings: buildings.iter().map(|s| (*s).into()).collect(),
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    game.board.get_mut(plot).unwrap().district = Some(id);
    id
}
fn completion(game: &mut Game, rules: &Ruleset, city: CityId, key: &str, plot: PlotId) {
    game.world.wonders.insert(key.into(), city);
    game.board.get_mut(plot).unwrap().wonder = Some(key.into());
    ordinary::on_event(
        rules,
        game,
        &GameEvent::ProductionCompleted {
            actor: PlayerId(0),
            city,
            item: Production::Wonder {
                kind: key.into(),
                plot,
            },
            source: ProductionSource::Production,
        },
    );
}
#[test]
fn public_catalog_has_closed_unlocks_and_nonempty_semantic_rules() {
    let r = stock_ruleset();
    for p in ordinary::policy_rules() {
        assert!(!p.effects.is_empty(), "{}", p.key);
        assert!(
            r.policies[p.key].modifiers.is_empty(),
            "legacy generic effects must not duplicate typed {}",
            p.key
        );
        if let Some(c) = p.civic {
            assert!(r.civics.contains_key(c), "{} civic {c}", p.key)
        }
        if let Some(g) = p.government {
            assert!(r.governments.contains_key(g), "{} government {g}", p.key)
        }
        for other in p.obsolete_by {
            assert!(
                ordinary::policy_rule(other).is_some(),
                "{} successor {other}",
                p.key
            )
        }
    }
    for w in ordinary::wonder_rules() {
        assert!(r.wonders.contains_key(w.key), "{}", w.key);
        if let Some(t) = w.technology {
            assert!(r.technologies.contains_key(t), "{} technology {t}", w.key)
        }
        if let Some(c) = w.civic {
            assert!(r.civics.contains_key(c), "{} civic {c}", w.key)
        }
        assert!(!w.placement.is_empty());
    }
    for b in ordinary::INFRASTRUCTURE {
        let actual = &r.buildings[b.key];
        assert_eq!(actual.cost, b.cost);
        for key in b.prerequisites.iter().chain(b.exclusive) {
            assert!(r.buildings.contains_key(*key), "{} references {key}", b.key)
        }
    }
}
#[test]
fn dark_eligibility_is_pure_and_obsolete_cards_cannot_be_slotted() {
    let (r, mut g, _) = fixture();
    g.players.get_mut(PlayerId(0)).unwrap().era = Era::Classical;
    let rng = g.rng.clone();
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "monasticism").is_err());
    g.systems
        .environment
        .eras
        .entry(PlayerId(0))
        .or_default()
        .age = c6_sim::environment::Age::Dark;
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "monasticism").is_ok());
    g.players.get_mut(PlayerId(0)).unwrap().era = Era::Industrial;
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "monasticism").is_err());
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "monumentality").is_err());
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.civics
        .extend(["military_training".into(), "scorched_earth".into()]);
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "raid").is_err());
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "total_war").is_ok());
    assert_eq!(rng, g.rng);
}
#[test]
fn housing_and_production_apply_only_to_their_bounded_selectors() {
    let (r, mut g, c) = fixture();
    policies(
        &mut g,
        &["insulae", "liberalism", "colonization", "veterancy"],
    );
    district(&mut g, c, "campus", PlotId(64), &[]);
    assert_eq!(ordinary::housing(&r, &g, c), 0);
    district(&mut g, c, "holy_site", PlotId(66), &[]);
    assert_eq!(ordinary::housing(&r, &g, c), 1);
    assert_eq!(ordinary::amenities(&r, &g, c), 1);
    assert_eq!(
        ordinary::production_percent(&r, &g, c, &Production::Unit("settler".into())),
        50
    );
    assert_eq!(
        ordinary::production_percent(&r, &g, c, &Production::Unit("warrior".into())),
        0
    );
    assert_eq!(
        ordinary::production_percent(&r, &g, c, &Production::Building("barracks".into())),
        30
    );
    assert_eq!(
        ordinary::production_percent(&r, &g, c, &Production::Building("library".into())),
        0
    );
}
#[test]
fn buildings_receive_independent_population_and_adjacency_thresholds() {
    let (r, mut g, c) = fixture();
    policies(&mut g, &["rationalism"]);
    let plot = PlotId(64);
    district(&mut g, c, "campus", plot, &["library"]);
    assert_eq!(
        ordinary::building_yield_percent(&r, &g, c, "campus").science,
        0
    );
    g.cities.get_mut(c).unwrap().population = 15;
    assert_eq!(
        ordinary::building_yield_percent(&r, &g, c, "campus").science,
        50
    );
    let ns = g.board.neighbors(plot);
    for n in ns.iter().take(4) {
        g.board.get_mut(*n).unwrap().terrain = Terrain::Mountain;
    }
    assert_eq!(
        ordinary::building_yield_percent(&r, &g, c, "campus").science,
        100
    );
}
#[test]
fn petra_and_etemenanki_preserve_city_and_feature_scopes() {
    let (r, mut g, c) = fixture();
    let plot = PlotId(1);
    g.board.get_mut(plot).unwrap().terrain = Terrain::Desert;
    completion(&mut g, &r, c, "petra", PlotId(2));
    let y = ordinary::plot_yields(&r, &g, c, plot);
    assert_eq!((y.food, y.production, y.gold), (200, 100, 200));
    g.board.get_mut(plot).unwrap().feature = Some(Feature::Floodplains);
    assert_eq!(
        ordinary::plot_yields(&r, &g, c, plot),
        c6_sim::yields::Yields::ZERO
    );
    completion(&mut g, &r, c, "etemenanki", PlotId(3));
    let y = ordinary::plot_yields(&r, &g, c, plot);
    assert_eq!((y.science, y.production), (100, 100));
    g.board.get_mut(plot).unwrap().feature = Some(Feature::Marsh);
    let y = ordinary::plot_yields(&r, &g, c, plot);
    assert_eq!((y.science, y.production), (200, 200)); // Petra remains active on desert marsh.
}
#[test]
fn wonders_validate_adjacency_and_terrain_not_just_unlocks() {
    let (r, mut g, c) = fixture();
    let plot = PlotId(64);
    g.board.get_mut(plot).unwrap().terrain = Terrain::Desert;
    assert!(ordinary::wonder_allowed(&r, &g, c, "pyramids", plot).is_ok());
    g.board.get_mut(plot).unwrap().hills = true;
    assert!(ordinary::wonder_allowed(&r, &g, c, "pyramids", plot).is_err());
    assert!(ordinary::wonder_allowed(&r, &g, c, "oracle", plot).is_ok());
    let n = g.board.neighbors(plot)[0];
    g.board.get_mut(plot).unwrap().hills = false;
    g.board.get_mut(plot).unwrap().river = true;
    assert!(ordinary::wonder_allowed(&r, &g, c, "big_ben", plot).is_err());
    district(&mut g, c, "commercial_hub", n, &["bank"]);
    assert!(ordinary::wonder_allowed(&r, &g, c, "big_ben", plot).is_ok());
}
#[test]
fn unique_wonder_race_preserves_the_losing_city_investment() {
    let (r, mut g, c) = fixture();
    let plot = PlotId(64);
    g.board.get_mut(plot).unwrap().terrain = Terrain::Desert;
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("masonry".into());
    let item = Production::Wonder {
        kind: "pyramids".into(),
        plot,
    };
    let cost = query::production_cost_in_city(&r, &g, c, &item).unwrap();
    g.cities.get_mut(c).unwrap().production = Some(item.clone());
    g.cities.get_mut(c).unwrap().production_progress = cost + 50;
    g.world.wonders.insert("pyramids".into(), CityId(999));
    let before = serde_json::to_value(g.cities.get(c).unwrap()).unwrap();
    assert!(!engine::complete_city_production(
        &r,
        &mut g,
        c,
        &mut Vec::new()
    ));
    assert_eq!(
        serde_json::to_value(g.cities.get(c).unwrap()).unwrap(),
        before
    );
    g.world.wonders.clear();
    assert!(engine::complete_city_production(
        &r,
        &mut g,
        c,
        &mut Vec::new()
    ));
    assert_eq!(g.cities.get(c).unwrap().production_progress, 50);
    assert_eq!(g.world.wonders.get("pyramids"), Some(&c));
}
#[test]
fn completion_grants_are_one_shot_and_pending_rewards_survive_snapshot() {
    let (r, mut g, c) = fixture();
    g.players.get_mut(PlayerId(0)).unwrap().gold = 10000;
    completion(&mut g, &r, c, "big_ben", PlotId(1));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().gold, 15000);
    completion(&mut g, &r, c, "big_ben", PlotId(1));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().gold, 15000);
    assert_eq!(
        ordinary::policy_slot_bonus(&g, PlayerId(0), PolicySlot::Economic),
        1
    );
    // Block every land deployment tile: the free army is retained as typed pending rewards.
    for plot in &mut g.board.plots {
        plot.terrain = Terrain::Mountain;
    }
    completion(&mut g, &r, c, "statue_of_zeus", PlotId(2));
    let pending = ordinary::pending_unit_grants(&g, PlayerId(0));
    assert_eq!(pending.iter().map(|p| p.remaining).sum::<u32>(), 7);
    let snapshot = serde_json::to_string(&g).unwrap();
    let mut restored: Game = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(
        ordinary::pending_unit_grants(&restored, PlayerId(0)).len(),
        3
    );
    for plot in &mut restored.board.plots {
        plot.terrain = Terrain::Grassland;
    }
    ordinary::on_event(
        &r,
        &mut restored,
        &GameEvent::TurnStarted { actor: PlayerId(0) },
    );
    assert!(ordinary::pending_unit_grants(&restored, PlayerId(0)).is_empty());
    assert_eq!(
        restored
            .units
            .iter()
            .filter(|(_, u)| u.owner == PlayerId(0))
            .count(),
        7
    );
}
#[test]
fn government_chain_unlocks_and_completion_titles_and_legacy_are_explicit() {
    let (r, mut g, c) = fixture();
    district(&mut g, c, "government_plaza", PlotId(64), &[]);
    assert!(ordinary::building_allowed(&r, &g, c, "ancestral_hall").is_err());
    g.players.get_mut(PlayerId(0)).unwrap().government = "classical_republic".into();
    assert!(ordinary::building_allowed(&r, &g, c, "ancestral_hall").is_ok());
    assert!(ordinary::building_allowed(&r, &g, c, "royal_society").is_err());
    let e = GameEvent::ProductionCompleted {
        actor: PlayerId(0),
        city: c,
        item: Production::Building("ancestral_hall".into()),
        source: ProductionSource::Production,
    };
    ordinary::on_event(&r, &mut g, &e);
    ordinary::on_event(&r, &mut g, &e);
    assert_eq!(g.players.get(PlayerId(0)).unwrap().governor_titles, 1);
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "gov_classical_republic").is_err());
    g.players.get_mut(PlayerId(0)).unwrap().government = "oligarchy".into();
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "gov_classical_republic").is_ok());
}
#[test]
fn capture_uses_current_ownership_for_persistent_wonder_effects() {
    let (r, mut g, c) = fixture();
    completion(&mut g, &r, c, "hanging_gardens", PlotId(2));
    assert_eq!(ordinary::growth_percent(&r, &g, c), 15);
    engine::transfer_city(&mut g, c, PlayerId(1)).unwrap();
    assert_eq!(ordinary::wonder_effects(&g, PlayerId(0)).count(), 0);
    assert_eq!(ordinary::growth_percent(&r, &g, c), 15);
}
#[test]
fn free_wonder_units_use_grant_origin_and_do_not_retrigger_training_rewards() {
    let (r, mut g, c) = fixture();
    policies(&mut g, &["serfdom"]);
    completion(&mut g, &r, c, "pyramids", PlotId(1));
    let builders: Vec<_> = g
        .units
        .iter()
        .filter(|(_, u)| u.kind == "builder")
        .collect();
    assert_eq!(builders.len(), 1);
    assert_eq!(
        builders[0].1.charges, 4,
        "Pyramids applies to all builders; Serfdom applies to trained builders"
    );
    completion(&mut g, &r, c, "venetian_arsenal", PlotId(2));
    let sea = PlotId(64);
    g.board.get_mut(sea).unwrap().terrain = Terrain::Coast;
    ordinary::on_event(
        &r,
        &mut g,
        &GameEvent::ProductionCompleted {
            actor: PlayerId(0),
            city: c,
            item: Production::Unit("galley".into()),
            source: ProductionSource::Production,
        },
    );
    assert_eq!(
        g.units.iter().filter(|(_, u)| u.kind == "galley").count(),
        1
    );
    ordinary::on_event(
        &r,
        &mut g,
        &GameEvent::ProductionCompleted {
            actor: PlayerId(0),
            city: c,
            item: Production::Unit("galley".into()),
            source: ProductionSource::Grant,
        },
    );
    assert_eq!(
        g.units.iter().filter(|(_, u)| u.kind == "galley").count(),
        1
    );
}
#[test]
fn ordinary_building_abilities_have_live_yield_housing_and_pillage_consumers() {
    let (r, mut g, c) = fixture();
    let cc = g.cities.get(c).unwrap().districts[0];
    g.districts
        .get_mut(cc)
        .unwrap()
        .buildings
        .extend(["monument".into(), "water_mill".into()]);
    assert_eq!(ordinary::city_yields(&r, &g, c).culture, 100);
    g.cities.get_mut(c).unwrap().loyalty = 99;
    assert_eq!(ordinary::city_yields(&r, &g, c).culture, 0);
    let farm = PlotId(2);
    g.board.get_mut(farm).unwrap().resource = Some("wheat".into());
    g.board.get_mut(farm).unwrap().improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: false,
    });
    assert_eq!(ordinary::plot_yields(&r, &g, c, farm).food, 100);
    let coast = PlotId(64);
    g.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    let harbor = district(
        &mut g,
        c,
        "harbor",
        coast,
        &["lighthouse", "shipyard", "seaport"],
    );
    let worked_coast = PlotId(63);
    g.board.get_mut(worked_coast).unwrap().terrain = Terrain::Coast;
    let y = ordinary::plot_yields(&r, &g, c, worked_coast);
    assert_eq!((y.food, y.production, y.gold), (100, 100, 200));
    assert_eq!(ordinary::housing(&r, &g, c), 2);
    g.systems
        .tactics
        .pillaged_buildings
        .entry(harbor)
        .or_default()
        .extend(["lighthouse".into(), "shipyard".into(), "seaport".into()]);
    assert_eq!(
        ordinary::plot_yields(&r, &g, c, worked_coast),
        c6_sim::yields::Yields::ZERO
    );
    assert_eq!(ordinary::housing(&r, &g, c), 0);
}
#[test]
fn kotoku_is_constructible_and_its_conditional_monks_use_the_religion_factory() {
    let (r, mut g, c) = fixture();
    let wonder = PlotId(64);
    let holy = g
        .board
        .neighbors(wonder)
        .into_iter()
        .find(|p| *p != g.cities.get(c).unwrap().plot)
        .unwrap();
    district(&mut g, c, "holy_site", holy, &["temple"]);
    assert!(r.wonders.contains_key("kotoku_in"));
    assert!(ordinary::wonder_allowed(&r, &g, c, "kotoku_in", wonder).is_ok());
    let religion = g.world.religions.insert(Religion {
        founder: PlayerId(0),
        name: "Fixture".into(),
        holy_city: Some(c),
        ..Religion::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().religion = Some(religion);
    completion(&mut g, &r, c, "kotoku_in", wonder);
    let monks: Vec<_> = g
        .units
        .iter()
        .filter(|(_, u)| u.kind == "warrior_monk")
        .collect();
    assert_eq!(monks.len(), 4);
    assert!(monks.iter().all(|(_, u)| u.religion == Some(religion)));
    assert_eq!(ordinary::city_yield_percent(&r, &g, c).faith, 20);
    let (r, mut g, c) = fixture();
    completion(&mut g, &r, c, "kotoku_in", wonder);
    assert!(g.units.iter().all(|(_, u)| u.kind != "warrior_monk"));
    assert!(ordinary::pending_unit_grants(&g, PlayerId(0)).is_empty());
    assert_eq!(ordinary::city_yield_percent(&r, &g, c).faith, 20);
}
