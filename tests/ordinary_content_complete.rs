use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    engine::{self, GameEvent, ProductionSource},
    geography::ContinentId,
    hex::Board,
    ids::*,
    model::*,
    ordinary_content as ordinary, query,
    rules::{PolicySlot, Ruleset},
    setup::{GameConfig, new_game},
    store::Store,
    yields::Yields,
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
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    game.board = Board::new(12, 10, false, Plot::default());
    game.cities = Store::new();
    game.districts = Store::new();
    game.units = Default::default();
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
        loyalty: 100,
        ..City::default()
    });
    game.players.get_mut(PlayerId(0)).unwrap().cities.push(city);
    game.players.get_mut(PlayerId(0)).unwrap().capital = Some(city);
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for plot in &mut game.board.plots {
        plot.owner = Some(PlayerId(0));
    }
    game.board.get_mut(PlotId(65)).unwrap().city = Some(city);
    let center = game.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot: PlotId(65),
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    (rules, game, city)
}
fn policies(rules: &mut Ruleset, game: &mut Game, keys: &[&str]) {
    let p = game.players.get_mut(PlayerId(0)).unwrap();
    p.policies = keys.iter().map(|key| (*key).into()).collect();
    for key in keys {
        if let Some(civic) = &rules.policies[*key].requirements.civic {
            p.civics.insert(civic.clone());
            p.civic_research.investments.remove(civic);
        }
        if let Some(tech) = &rules.policies[*key].requirements.technology {
            p.technologies.insert(tech.clone());
            p.research.investments.remove(tech);
        }
    }
    configuration_fixture::neutral_government(
        rules,
        game,
        PlayerId(0),
        [0, 0, 0, keys.len() as u32],
    );
}
fn district(
    game: &mut Game,
    city: CityId,
    key: DistrictKind,
    plot: PlotId,
    buildings: &[&str],
) -> DistrictId {
    let id = game.districts.insert(District {
        city,
        kind: key,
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
                layout: Default::default(),
            },
            source: ProductionSource::Production,
            plaza_legacy_resolved: false,
        },
    );
}
#[test]
fn public_catalog_has_closed_unlocks_and_nonempty_semantic_rules() {
    let r = stock_ruleset();
    for (key, policy) in &r.policies {
        assert!(
            !policy.effects.is_empty()
                || !policy.modifiers.is_empty()
                || policy
                    .eligibility
                    .unsupported_reason
                    .as_ref()
                    .is_some_and(|reason| !reason.trim().is_empty()),
            "{key}"
        );
        if let Some(civic) = &policy.requirements.civic {
            assert!(r.civics.contains_key(civic), "{key} civic {civic}");
        }
        for government in policy
            .eligibility
            .government
            .iter()
            .chain(&policy.eligibility.legacy_government)
        {
            assert!(
                r.governments.contains_key(government),
                "{key} government {government}"
            );
        }
        for successor in &policy.eligibility.obsolete_by {
            assert!(
                r.policies.contains_key(successor),
                "{key} successor {successor}"
            );
        }
    }
    for (key, w) in &r.wonders {
        if let Some(t) = &w.requirements.technology {
            assert!(r.technologies.contains_key(t), "{key} technology {t}")
        }
        if let Some(c) = &w.requirements.civic {
            assert!(r.civics.contains_key(c), "{key} civic {c}")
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
    g.world.era = Era::Classical;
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
    g.world.era = Era::Industrial;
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
    let (mut r, mut g, c) = fixture();
    policies(
        &mut r,
        &mut g,
        &["insulae", "liberalism", "colonization", "veterancy"],
    );
    district(&mut g, c, DistrictKind::Campus, PlotId(64), &[]);
    assert_eq!(ordinary::housing(&r, &g, c), 0);
    district(&mut g, c, DistrictKind::HolySite, PlotId(66), &[]);
    assert_eq!(ordinary::housing(&r, &g, c), 1);
    assert_eq!(ordinary::amenities(&r, &g, c), 1);
    use c6_sim::production_rules::{ProductionRuleSource, adapter::unit_production_breakdown};
    let colonization = ProductionRuleSource::Policy("colonization".into());
    let colonization_percent = |unit| {
        unit_production_breakdown(&r, &g, c, unit, 100)
            .unwrap()
            .contributions
            .into_iter()
            .filter(|c| c.source == colonization)
            .map(|c| c.percent)
            .sum::<i32>()
    };
    assert_eq!(colonization_percent("settler"), 50);
    assert_eq!(colonization_percent("warrior"), 0);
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
    let (mut r, mut g, c) = fixture();
    let center = g.cities.get(c).unwrap().districts[0];
    g.board.get_mut(PlotId(65)).unwrap().district = Some(center);
    for (card, family, building, bonus) in [
        (
            "free_market",
            DistrictKind::CommercialHub,
            "market",
            Yields {
                gold: 50,
                ..Yields::ZERO
            },
        ),
        (
            "grand_opera",
            DistrictKind::TheaterSquare,
            "amphitheater",
            Yields {
                culture: 50,
                ..Yields::ZERO
            },
        ),
        (
            "rationalism",
            DistrictKind::Campus,
            "library",
            Yields {
                science: 50,
                ..Yields::ZERO
            },
        ),
        (
            "simultaneum",
            DistrictKind::HolySite,
            "shrine",
            Yields {
                faith: 50,
                ..Yields::ZERO
            },
        ),
    ] {
        let plot = PlotId(64);
        let placed = district(&mut g, c, family, plot, &[building]);
        policies(&mut r, &mut g, &[card]);
        for (population, adjacency, expected) in [
            (14, 300, Yields::ZERO),
            (15, 300, bonus),
            (14, 400, bonus),
            (15, 400, bonus + bonus),
        ] {
            g.cities.get_mut(c).unwrap().population = population;
            r.districts
                .get_mut(DistrictKind::CityCenter)
                .unwrap()
                .adjacency_contribution_percent = adjacency;
            assert_eq!(
                ordinary::building_yield_percent(&r, &g, c, family),
                expected,
                "{card}"
            );
        }
        assert_eq!(
            ordinary::building_yield_percent(&r, &g, c, DistrictKind::CityCenter),
            Yields::ZERO
        );
        g.districts.get_mut(placed).unwrap().pillaged = true;
        assert_eq!(
            ordinary::building_yield_percent(&r, &g, c, family),
            bonus,
            "{card}"
        );
        g.cities
            .get_mut(c)
            .unwrap()
            .districts
            .retain(|&id| id != placed);
        g.districts.remove(placed);
        g.board.get_mut(plot).unwrap().district = None;
    }
}

#[test]
fn stock_building_yields_use_live_replacement_adjacency() {
    let (mut r, mut g, c) = fixture();
    let owner = g.players.get_mut(PlayerId(0)).unwrap();
    owner.civilization = "korea".into();
    owner.leader = "seondeok".into();
    let plot = PlotId(36);
    g.board.get_mut(plot).unwrap().hills = true;
    let placed = district(
        &mut g,
        c,
        DistrictKind::Seowon,
        plot,
        &["library", "university"],
    );
    g.cities.get_mut(c).unwrap().amenities_bonus = 100;
    g.systems
        .city_economy
        .cities
        .entry(c)
        .or_default()
        .specialists
        .insert(placed, 1);
    assert!(c6_sim::city_economy::specialist_yields(&r, &g, c).science > 0);
    assert_eq!(
        query::starting_district_adjacency(&r, &g, plot, DistrictKind::Seowon.as_str()).science,
        400
    );
    assert_eq!(
        query::starting_district_adjacency(&r, &g, plot, DistrictKind::Campus.as_str()).science,
        0
    );
    let before = query::city_yields(&r, &g, c);
    r.policies.get_mut("rationalism").unwrap().effects.push(
        ordinary::PolicyEffect::BuildingYieldPercent(
            DistrictKind::Campus,
            Yields {
                science: 101,
                ..Yields::ZERO
            },
        ),
    );
    policies(&mut r, &mut g, &["rationalism"]);
    assert_eq!(
        ordinary::building_yield_percent(&r, &g, c, DistrictKind::Campus).science,
        50
    );
    let after = query::city_yields(&r, &g, c);
    let building_science =
        r.buildings["library"].yields.science + r.buildings["university"].yields.science;
    assert_eq!(
        Yields {
            science: before.science + (building_science / 2) * 120 / 100,
            ..before
        },
        after
    );

    let district = g.districts.get_mut(placed).unwrap();
    district.buildings.set_pillaged("library", true);
    district.buildings.set_pillaged("university", true);
    let after_pillage = query::city_yields(&r, &g, c);
    policies(&mut r, &mut g, &[]);
    assert_eq!(query::city_yields(&r, &g, c), after_pillage);
}

#[test]
fn stock_building_yields_ignore_doubling_and_preserve_serialized_legacy_scaling() {
    let (mut r, mut g, c) = fixture();
    let legacy: ordinary::PolicyEffect = serde_json::from_value(serde_json::json!({
        "BuildingYieldPercent": [DistrictKind::Campus, {
            "food": 0, "production": 0, "gold": 0, "science": 103, "culture": 0, "faith": -103
        }]
    }))
    .unwrap();
    r.policies
        .get_mut("rationalism")
        .unwrap()
        .effects
        .push(legacy);
    policies(&mut r, &mut g, &["rationalism", "natural_philosophy"]);
    let plot = PlotId(64);
    district(&mut g, c, DistrictKind::Campus, plot, &["library"]);
    for n in g.board.neighbors(plot).iter().take(2) {
        g.board.get_mut(*n).unwrap().terrain = Terrain::Mountain;
    }
    assert_eq!(
        query::starting_district_adjacency(&r, &g, plot, DistrictKind::Campus.as_str()).science,
        200
    );
    assert_eq!(
        query::district_adjacency(&r, &g, plot, DistrictKind::Campus).science,
        400
    );
    assert_eq!(
        ordinary::building_yield_percent(&r, &g, c, DistrictKind::Campus),
        Yields {
            science: 51,
            faith: -51,
            ..Yields::ZERO
        }
    );
    g.cities.get_mut(c).unwrap().population = 15;
    assert_eq!(
        ordinary::building_yield_percent(&r, &g, c, DistrictKind::Campus),
        Yields {
            science: 153,
            faith: -103,
            ..Yields::ZERO
        }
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
    district(&mut g, c, DistrictKind::CommercialHub, n, &["bank"]);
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
        layout: Default::default(),
    };
    let cost = query::production_cost_in_city(&r, &g, c, &item).unwrap();
    c6_sim::production::select(&r, &mut g, c, item).unwrap();
    c6_sim::production::add(&r, &mut g, c, cost + 50).unwrap();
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
    assert_eq!(g.cities.get(c).unwrap().production_bank.overflow, 50);
    assert_eq!(g.world.wonders.get("pyramids"), Some(&c));
}
#[test]
fn completion_grants_are_one_shot_and_pending_rewards_survive_snapshot() {
    let (r, mut g, c) = fixture();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .gold
        .set_cents(10000);
    completion(&mut g, &r, c, "big_ben", PlotId(1));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().gold.cents(), 15000);
    completion(&mut g, &r, c, "big_ben", PlotId(1));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().gold.cents(), 15000);
    assert_eq!(
        ordinary::policy_slot_bonus(&r, &g, PlayerId(0), PolicySlot::Economic),
        1
    );
    // Block every land deployment tile: the free army is retained as typed pending rewards.
    g.board.cliff_edges.clear();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for plot in &mut g.board.plots {
        plot.terrain = Terrain::Mountain;
    }
    completion(&mut g, &r, c, "statue_of_zeus", PlotId(2));
    let pending = ordinary::pending_unit_grants(&g, PlayerId(0));
    assert_eq!(pending.iter().map(|p| p.remaining).sum::<u32>(), 7);
    assert_eq!(g.systems.tactics.strongest_melee[&PlayerId(0)], 20);
    let snapshot = serde_json::to_string(&g).unwrap();
    let mut restored: Game = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(
        ordinary::pending_unit_grants(&restored, PlayerId(0)).len(),
        3
    );
    restored.board.cliff_edges.clear();
    for (_, player) in restored.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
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
        restored.systems.tactics.strongest_melee[&PlayerId(0)],
        r.units["spearman"].melee,
    );
    assert_eq!(
        restored.systems.tactics.strongest_ranged[&PlayerId(0)],
        r.units["archer"].ranged,
    );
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
fn hippodrome_district_and_building_grants_record_training_strength() {
    let (rules, mut opening, city) = fixture();
    let actor = PlayerId(0);
    let player = opening.players.get_mut(actor).unwrap();
    player.civilization = "byzantium".into();
    player.leader = "basil_ii".into();
    player.technologies.insert("wheel".into());
    let plot = PlotId(66);
    district(
        &mut opening,
        city,
        DistrictKind::Hippodrome,
        plot,
        &["arena"],
    );

    for item in [
        Production::District {
            kind: DistrictKind::Hippodrome,
            plot,
            layout: Default::default(),
        },
        Production::Building("arena".into()),
    ] {
        let mut game = opening.clone();
        c6_sim::civilization::complete::on_event(
            &rules,
            &mut game,
            GameEvent::ProductionCompleted {
                actor,
                city,
                item,
                source: ProductionSource::Production,
                plaza_legacy_resolved: false,
            },
        );
        let (_, unit) = game.units.iter().next().unwrap();
        assert_eq!(unit.kind, "heavy_chariot");
        assert_eq!(
            game.systems.tactics.strongest_melee[&actor],
            rules.units["heavy_chariot"].melee,
        );
    }
}

#[test]
fn emancipation_district_and_building_grants_record_base_strength() {
    let (rules, mut opening, city) = fixture();
    let actor = PlayerId(0);
    let player = opening.players.get_mut(actor).unwrap();
    player.civilization = "america".into();
    player.leader = "abraham_lincoln".into();
    player.technologies.insert("apprenticeship".into());
    let plot = PlotId(66);
    district(
        &mut opening,
        city,
        DistrictKind::IndustrialZone,
        plot,
        &["workshop"],
    );

    for item in [
        Production::District {
            kind: DistrictKind::IndustrialZone,
            plot,
            layout: Default::default(),
        },
        Production::Building("workshop".into()),
    ] {
        let mut game = opening.clone();
        c6_sim::civilization::complete::on_event(
            &rules,
            &mut game,
            GameEvent::ProductionCompleted {
                actor,
                city,
                item,
                source: ProductionSource::Production,
                plaza_legacy_resolved: false,
            },
        );
        let (id, unit) = game.units.iter().next().unwrap();
        assert_eq!(unit.kind, "man_at_arms");
        assert!(game.systems.civilization.units[&id].emancipation);
        assert_eq!(
            game.systems.tactics.strongest_melee[&actor],
            rules.units["man_at_arms"].melee,
        );
    }
}

#[test]
fn pax_britannica_foreign_continent_grant_records_base_strength() {
    let (rules, mut game, capital) = fixture();
    let actor = PlayerId(0);
    let player = game.players.get_mut(actor).unwrap();
    player.civilization = "england".into();
    player.leader = "victoria".into();
    player.technologies.insert("apprenticeship".into());

    let home = game.cities.get(capital).unwrap().plot;
    let plot = PlotId(30);
    game.systems
        .geography
        .continents
        .insert(home, ContinentId(0));
    game.systems
        .geography
        .continents
        .insert(plot, ContinentId(1));
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().cities.push(city);
    game.board.get_mut(plot).unwrap().city = Some(city);
    c6_sim::civilization::complete::on_event(
        &rules,
        &mut game,
        GameEvent::CityFounded { actor, city },
    );

    let (_, unit) = game.units.iter().next().unwrap();
    assert_eq!(unit.kind, "man_at_arms");
    assert_eq!(unit.plot, plot);
    assert_eq!(
        game.systems.tactics.strongest_melee[&actor],
        rules.units["man_at_arms"].melee,
    );
}

#[test]
fn government_chain_unlocks_and_completion_titles_and_legacy_are_explicit() {
    let (r, mut g, c) = fixture();
    district(&mut g, c, DistrictKind::GovernmentPlaza, PlotId(64), &[]);
    assert!(ordinary::building_allowed(&r, &g, c, "ancestral_hall").is_err());
    g.players.get_mut(PlayerId(0)).unwrap().government = "classical_republic".into();
    g.players.get_mut(PlayerId(0)).unwrap().government_history =
        c6_sim::government::initial_history(&g.players.get_mut(PlayerId(0)).unwrap().government);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .last_adopted_government_by_tier = c6_sim::government::initial_tier_history(
        &r,
        &g.players.get_mut(PlayerId(0)).unwrap().government,
    );
    assert!(ordinary::building_allowed(&r, &g, c, "ancestral_hall").is_ok());
    assert!(ordinary::building_allowed(&r, &g, c, "royal_society").is_err());
    let order = Production::Building("ancestral_hall".into());
    c6_sim::production::select(&r, &mut g, c, order.clone()).unwrap();
    let cost = c6_sim::query::production_cost_in_city(&r, &g, c, &order).unwrap();
    c6_sim::production::add(&r, &mut g, c, cost).unwrap();
    assert!(engine::complete_city_production(&r, &mut g, c, &mut vec![]));
    let e = GameEvent::ProductionCompleted {
        actor: PlayerId(0),
        city: c,
        item: Production::Building("ancestral_hall".into()),
        source: ProductionSource::Production,
        plaza_legacy_resolved: false,
    };
    ordinary::on_event(&r, &mut g, &e);
    ordinary::on_event(&r, &mut g, &e);
    assert_eq!(g.players.get(PlayerId(0)).unwrap().governor_titles, 1);
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "gov_classical_republic").is_err());
    g.players.get_mut(PlayerId(0)).unwrap().government = "oligarchy".into();
    g.players.get_mut(PlayerId(0)).unwrap().government_history =
        c6_sim::government::initial_history(&g.players.get_mut(PlayerId(0)).unwrap().government);
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .last_adopted_government_by_tier = c6_sim::government::initial_tier_history(
        &r,
        &g.players.get_mut(PlayerId(0)).unwrap().government,
    );
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "gov_classical_republic").is_ok());
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "gov_autocracy").is_err());
}
#[test]
fn capture_uses_current_ownership_for_persistent_wonder_effects() {
    let (r, mut g, c) = fixture();
    completion(&mut g, &r, c, "hanging_gardens", PlotId(2));
    assert_eq!(ordinary::growth_percent(&r, &g, c), 15);
    engine::transfer_city(&r, &mut g, c, PlayerId(1)).unwrap();
    assert_eq!(ordinary::wonder_effects(&r, &g, PlayerId(0)).count(), 0);
    assert_eq!(ordinary::growth_percent(&r, &g, c), 15);
}
#[test]
fn free_wonder_units_use_grant_origin_and_do_not_retrigger_training_rewards() {
    let (mut r, mut g, c) = fixture();
    policies(&mut r, &mut g, &["serfdom"]);
    completion(&mut g, &r, c, "pyramids", PlotId(1));
    let builders: Vec<_> = g
        .units
        .iter()
        .filter(|(_, u)| u.kind == "builder")
        .collect();
    assert_eq!(builders.len(), 1);
    assert_eq!(
        builders[0].1.charges, 4,
        "The Pyramids grants its Builder one extra charge"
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
            plaza_legacy_resolved: false,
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
            plaza_legacy_resolved: false,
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
        DistrictKind::Harbor,
        coast,
        &["lighthouse", "shipyard", "seaport"],
    );
    let worked_coast = PlotId(63);
    g.board.get_mut(worked_coast).unwrap().terrain = Terrain::Coast;
    let y = ordinary::plot_yields(&r, &g, c, worked_coast);
    assert_eq!((y.food, y.production, y.gold), (100, 100, 200));
    assert_eq!(ordinary::housing(&r, &g, c), 2);
    assert!(g.districts.get_mut(harbor).unwrap().buildings.pillage_all());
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
    district(&mut g, c, DistrictKind::HolySite, holy, &["temple"]);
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
    assert_eq!(
        g.systems.tactics.strongest_melee[&PlayerId(0)],
        r.units["warrior_monk"].melee,
    );
    assert_eq!(ordinary::city_yield_percent(&r, &g, c).faith, 20);
    let (r, mut g, c) = fixture();
    completion(&mut g, &r, c, "kotoku_in", wonder);
    assert!(g.units.iter().all(|(_, u)| u.kind != "warrior_monk"));
    assert!(ordinary::pending_unit_grants(&g, PlayerId(0)).is_empty());
    assert_eq!(ordinary::city_yield_percent(&r, &g, c).faith, 20);
}
#[test]
fn policy_projection_and_loadout_validation_share_slots_and_missing_effect_reasons() {
    let (r, mut g, c) = fixture();
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.civics.extend(["code_of_laws".into(), "cold_war".into()]);
    let rng = g.rng.clone();
    let view = ordinary::policy_loadout(&r, &g, PlayerId(0)).unwrap();
    assert_eq!(
        view.cards
            .iter()
            .find(|p| p.key == "cryptography")
            .unwrap()
            .unavailable_reason,
        None
    );
    assert_eq!(
        ordinary::policy_loadout_allowed(&r, &g, PlayerId(0), &["cryptography".into()]),
        Err("government has no matching policy slot".into())
    );
    assert!(
        ordinary::policy_loadout_allowed(
            &r,
            &g,
            PlayerId(0),
            &["discipline".into(), "urban_planning".into()]
        )
        .is_ok()
    );
    assert!(
        ordinary::policy_loadout_allowed(
            &r,
            &g,
            PlayerId(0),
            &["urban_planning".into(), "discipline".into()]
        )
        .is_ok()
    );
    assert!(
        ordinary::policy_loadout_allowed(
            &r,
            &g,
            PlayerId(0),
            &[
                "discipline".into(),
                "urban_planning".into(),
                "god_king".into()
            ]
        )
        .is_err()
    );
    assert!(
        ordinary::policy_loadout_allowed(
            &r,
            &g,
            PlayerId(0),
            &["discipline".into(), "discipline".into()]
        )
        .is_err()
    );
    let p = g.players.get_mut(PlayerId(0)).unwrap();
    p.civilization = "america".into();
    p.leader = "teddy_roosevelt".into();
    p.government = "democracy".into();
    p.government_history = c6_sim::government::initial_history(&p.government);
    p.last_adopted_government_by_tier = c6_sim::government::initial_tier_history(&r, &p.government);
    for key in ["alhambra", "big_ben", "potala_palace", "forbidden_city"] {
        g.world.wonders.insert(key.into(), c);
    }
    let gov = &r.governments["democracy"];
    assert_eq!(
        ordinary::policy_slots(&r, &g, PlayerId(0)).unwrap(),
        [
            gov.military_slots + 1,
            gov.economic_slots + 1,
            0,
            gov.wildcard_slots + gov.diplomatic_slots + 2
        ]
    );
    assert_eq!(rng, g.rng);
}
#[test]
fn projected_policy_status_does_not_reveal_hidden_opponent_state() {
    let (r, g, _) = fixture();
    let mut other = g.clone();
    let opponent = other.players.get_mut(PlayerId(1)).unwrap();
    opponent.gold.set_cents(123456);
    opponent.faith = 98765.into();
    opponent.policies.insert("cryptography".into());
    opponent.civics.extend(r.civics.keys().cloned());
    assert_eq!(
        ordinary::policy_loadout(&r, &g, PlayerId(0)).unwrap(),
        ordinary::policy_loadout(&r, &other, PlayerId(0)).unwrap()
    );
}
#[test]
fn dark_cards_use_world_era_and_capital_effects_use_current_capital_identity() {
    let (mut r, mut g, c) = fixture();
    g.world.era = Era::Classical;
    g.players.get_mut(PlayerId(0)).unwrap().era = Era::Future;
    g.systems
        .environment
        .eras
        .entry(PlayerId(0))
        .or_default()
        .age = c6_sim::environment::Age::Dark;
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "monasticism").is_ok());
    g.world.era = Era::Industrial;
    assert!(ordinary::policy_allowed(&r, &g, PlayerId(0), "monasticism").is_err());
    let former = g.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(1),
        plot: PlotId(3),
        ..City::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().cities.push(former);
    g.players.get_mut(PlayerId(1)).unwrap().capital_identity =
        Some(c6_sim::capital::CapitalIdentity {
            first_founded_plot: PlotId(3),
            domination_city: former,
        });
    policies(&mut r, &mut g, &["god_king"]);
    assert_eq!(ordinary::city_yields(&r, &g, c).gold, 100);
    assert_eq!(ordinary::city_yields(&r, &g, former).gold, 0);
}
#[test]
fn custom_wonder_history_survives_raze_and_still_triggers_apadana() {
    let (mut r, mut g, c) = fixture();
    r.wonders.insert(
        "fixture_wonder".into(),
        c6_sim::rules::WonderDef {
            name: "Fixture".into(),
            cost: 100,
            ..Default::default()
        },
    );
    g.world.wonders.insert("apadana".into(), c);
    completion(&mut g, &r, c, "fixture_wonder", PlotId(4));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().unassigned_envoys, 2);
    g.world.wonders.remove("fixture_wonder");
    assert!(ordinary::wonder_previously_built(&g, "fixture_wonder"));
    ordinary::on_event(
        &r,
        &mut g,
        &GameEvent::ProductionCompleted {
            actor: PlayerId(0),
            city: c,
            item: Production::Wonder {
                kind: "fixture_wonder".into(),
                plot: PlotId(4),
                layout: Default::default(),
            },
            source: ProductionSource::Production,
            plaza_legacy_resolved: false,
        },
    );
    assert_eq!(g.players.get(PlayerId(0)).unwrap().unassigned_envoys, 2);
}

#[test]
fn installed_wonder_replacement_drives_placement_effects_grants_and_production() {
    use c6_sim::ordinary_content::{CityCondition, WonderEffect, WonderGrant, WonderPlacement};
    use c6_sim::rules::{Requirements, UnitClass, WonderDef};
    use c6_sim::yields::Yields;

    let (mut rules, mut game, city) = fixture();
    let key = "statue_of_zeus";
    let plot = PlotId(64);
    let item = Production::Wonder {
        kind: key.into(),
        plot,
        layout: Default::default(),
    };
    assert!(query::can_produce(&rules, &game, city, &item).is_err());

    rules.wonders.insert(
        key.into(),
        WonderDef {
            name: "Custom statue".into(),
            cost: 100,
            requirements: Requirements {
                technology: Some("mining".into()),
                ..Default::default()
            },
            placement: vec![WonderPlacement::Hills],
            effects: vec![
                WonderEffect::CityYields(
                    CityCondition::All,
                    Yields {
                        science: 775,
                        ..Yields::ZERO
                    },
                ),
                WonderEffect::UnitProduction {
                    class: UnitClass::Melee,
                    percent: 35,
                },
            ],
            grants: vec![WonderGrant::Envoys(7)],
            ..Default::default()
        },
    );
    let rules: Ruleset = serde_json::from_str(&serde_json::to_string(&rules).unwrap()).unwrap();

    game.board.get_mut(plot).unwrap().hills = true;
    assert!(query::can_produce(&rules, &game, city, &item).is_err());
    let actor = PlayerId(0);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("mining".into());
    game.board.get_mut(plot).unwrap().hills = false;
    assert!(query::can_produce(&rules, &game, city, &item).is_err());
    game.board.get_mut(plot).unwrap().hills = true;
    let envoys = game.players.get(actor).unwrap().unassigned_envoys;
    let previous_science = ordinary::city_yields(&rules, &game, city).science;
    let cost = query::production_cost_in_city(&rules, &game, city, &item).unwrap();
    c6_sim::production::select(&rules, &mut game, city, item).unwrap();
    c6_sim::production::add(&rules, &mut game, city, cost).unwrap();
    assert!(engine::complete_city_production(
        &rules,
        &mut game,
        city,
        &mut Vec::new()
    ));
    let event = game.flow.pending_events.pop_back().unwrap();
    assert!(matches!(event, GameEvent::ProductionCompleted {
        item: Production::Wonder { ref kind, .. },
        ..
    } if kind == key));
    ordinary::on_event(&rules, &mut game, &event);
    assert_eq!(
        game.players.get(actor).unwrap().unassigned_envoys,
        envoys + 7
    );
    assert!(game.units.is_empty());
    assert!(ordinary::pending_unit_grants(&game, actor).is_empty());
    assert_eq!(
        ordinary::city_yields(&rules, &game, city).science,
        previous_science + 775
    );

    let breakdown = |unit| {
        c6_sim::production_rules::adapter::unit_production_breakdown(&rules, &game, city, unit, 100)
            .unwrap()
    };
    let wonder_percent = |unit| {
        breakdown(unit)
            .contributions
            .into_iter()
            .filter_map(|contribution| match contribution.source {
                c6_sim::production_rules::ProductionRuleSource::Wonder(ref source)
                    if source == key =>
                {
                    Some(contribution.percent)
                }
                _ => None,
            })
            .sum::<i32>()
    };
    assert_eq!(wonder_percent("warrior"), 35);
    assert_eq!(wonder_percent("spearman"), 0);
}

#[test]
fn snapshot_identity_includes_wonder_placement_effects_and_grants() {
    use c6_sim::engine::Simulator;
    use c6_sim::ordinary_content::{WonderEffect, WonderGrant, WonderPlacement};
    use std::sync::Arc;

    let rules = Arc::new(stock_ruleset());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let snapshot = Simulator::new(rules.clone(), game)
        .unwrap()
        .snapshot_json()
        .unwrap();
    let identical = serde_json::from_str(&serde_json::to_string(rules.as_ref()).unwrap()).unwrap();
    assert!(Simulator::from_snapshot_json(Arc::new(identical), &snapshot).is_ok());

    let mut changed = rules.as_ref().clone();
    changed
        .wonders
        .get_mut("pyramids")
        .unwrap()
        .placement
        .push(WonderPlacement::Hills);
    assert!(Simulator::from_snapshot_json(Arc::new(changed), &snapshot).is_err());
    let mut changed = rules.as_ref().clone();
    changed.wonders.get_mut("pyramids").unwrap().effects = vec![WonderEffect::BuilderCharges(3)];
    assert!(Simulator::from_snapshot_json(Arc::new(changed), &snapshot).is_err());
    let mut changed = rules.as_ref().clone();
    changed
        .wonders
        .get_mut("pyramids")
        .unwrap()
        .grants
        .push(WonderGrant::Envoys(1));
    assert!(Simulator::from_snapshot_json(Arc::new(changed), &snapshot).is_err());
}

#[test]
fn legacy_wonder_placement_field_cannot_silently_disappear() {
    let rules = stock_ruleset();
    let mut definition = serde_json::to_value(&rules.wonders["pyramids"]).unwrap();
    definition["required_terrain"] = serde_json::json!("Desert");
    assert!(serde_json::from_value::<c6_sim::rules::WonderDef>(definition).is_err());
}
