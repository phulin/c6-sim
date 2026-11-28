use c6_sim::model::DistrictKind;
#[path = "support/city_state_opening.rs"]
mod city_state_opening;
use c6_sim::{
    content::stock_ruleset,
    ids::*,
    model::*,
    production::ConstructionStatus,
    research_boosts::{self as boosts, Boost, Condition, Event, Historical},
    rules::{Ruleset, UnitClass},
    setup::{GameConfig, new_game},
};
fn fixture() -> (Ruleset, Game, PlayerId, CityId) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let actor = PlayerId(0);
    let city = g.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: PlotId(0),
        population: 1,
        ..City::default()
    });
    g.players.get_mut(actor).unwrap().cities.push(city);
    (r, g, actor, city)
}
fn has(r: &Ruleset, g: &Game, a: PlayerId, key: &str, civic: bool) -> bool {
    boosts::eligible(r, g, a)
        .iter()
        .any(|b| b.key == key && b.civic == civic)
}
fn district(
    g: &mut Game,
    city: CityId,
    kind: DistrictKind,
    buildings: &[&str],
    plot: PlotId,
) -> DistrictId {
    let id = g.districts.insert(District {
        city,
        kind: kind,
        plot,
        buildings: buildings.iter().map(|s| (*s).into()).collect(),
        ..District::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(id);
    id
}
#[test]
fn every_full_tree_condition_has_valid_references_and_declared_inputs() {
    let r = stock_ruleset();
    let defs = boosts::definitions(&r);
    assert_eq!(defs.iter().filter(|d| !d.civic).count(), 77);
    assert_eq!(defs.iter().filter(|d| d.civic).count(), 61);
    for d in defs {
        assert!(
            boosts::missing_references(&r, &d.condition).is_empty(),
            "{} {:?}",
            d.key,
            boosts::missing_references(&r, &d.condition)
        );
        assert!(
            !boosts::input_requirements(&d.condition).is_empty(),
            "{}",
            d.key
        );
    }
    assert!(matches!(
        boosts::catalog::condition("future_tech", false),
        Condition::Unavailable(_)
    ));
    assert!(matches!(
        boosts::catalog::condition("advanced_ai", false),
        Condition::ExternalOnly(_)
    ));
}
#[test]
fn combat_history_survives_death_and_serialization_and_triggers_only_once() {
    let (r, mut g, a, _) = fixture();
    assert!(!has(&r, &g, a, "archery", false));
    for _ in 0..3 {
        boosts::record(
            &mut g,
            a,
            Event::CombatKill {
                attacker_kind: "slinger".into(),
                attacker_class: UnitClass::Ranged,
                victim_kind: "warrior".into(),
                victim_class: UnitClass::Melee,
                victim_barbarian: true,
            },
        );
    }
    assert!(has(&r, &g, a, "archery", false));
    assert!(has(&r, &g, a, "bronze_working", false));
    assert_eq!(
        g.systems.research_boosts.players[&a].kills_by_class,
        [(UnitClass::Ranged, 3)]
    );
    let encoded = serde_json::to_string(&g).unwrap();
    let mut restored: Game = serde_json::from_str(&encoded).unwrap();
    let rng = serde_json::to_string(&restored.rng).unwrap();
    let result = boosts::apply(&r, &mut restored, a);
    assert!(result.iter().any(|b| b.key == "archery"));
    assert!(boosts::apply(&r, &mut restored, a).is_empty());
    assert_eq!(rng, serde_json::to_string(&restored.rng).unwrap());
}
#[test]
fn improvements_require_threshold_and_historical_farm_requires_resource() {
    let (mut r, mut g, a, _) = fixture();
    r.id = "authored".into();
    for n in 0..2 {
        let t = &mut g.board.plots[n];
        t.owner = Some(a);
        t.improvement = Some(Improvement {
            kind: "mine".into(),
            pillaged: false,
        });
    }
    assert!(!has(&r, &g, a, "apprenticeship", false));
    g.board.plots[2].owner = Some(a);
    g.board.plots[2].improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    assert!(has(&r, &g, a, "apprenticeship", false));
    assert!(has(&r, &g, a, "craftsmanship", true));
    assert!(!has(&r, &g, a, "irrigation", false));
    boosts::record(&mut g, a, Event::Occurred(Historical::ResourceFarmBuilt));
    assert!(has(&r, &g, a, "irrigation", false));
    boosts::apply(&r, &mut g, a);
    g.board.plots[2].improvement = None;
    assert!(
        g.players
            .get(a)
            .unwrap()
            .boosted_techs
            .contains("apprenticeship")
    );
}
#[test]
fn authored_improvement_boosts_require_owned_operating_improvements() {
    let (mut rules, mut game, actor, _) = fixture();
    rules.id = "authored".into();
    let plots = [PlotId(1), PlotId(17), PlotId(125)];
    for plot in plots {
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.improvement = Some(Improvement {
            kind: "mine".into(),
            pillaged: false,
        });
    }
    let plot = plots[2];
    let eligible = |game: &Game| has(&rules, game, actor, "apprenticeship", false);
    assert!(eligible(&game));

    game.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    assert!(!eligible(&game));

    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(actor);
    tile.improvement.as_mut().unwrap().pillaged = true;
    assert!(!eligible(&game));

    game.board
        .get_mut(plot)
        .unwrap()
        .improvement
        .as_mut()
        .unwrap()
        .pillaged = false;
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .flooded = true;
    assert!(!eligible(&game));

    game.systems
        .environment
        .hazards
        .get_mut(&plot)
        .unwrap()
        .flooded = false;
    game.systems.air.fallout.insert(plot, game.turn + 1);
    assert!(!eligible(&game));

    game.systems.air.fallout.remove(&plot);
    assert!(eligible(&game));
}

#[test]
fn captured_unique_replacements_count_in_completed_operating_districts() {
    let (r, mut g, a, city) = fixture();
    let unique = r
        .unique_content
        .iter()
        .find(|(_, u)| u.replaces.as_deref() == Some("university"))
        .map(|(k, _)| k.clone())
        .expect("unique university");
    district(&mut g, city, DistrictKind::Campus, &[&unique], PlotId(0));
    let d = district(
        &mut g,
        city,
        DistrictKind::Campus,
        &["university"],
        PlotId(1),
    );
    assert!(has(&r, &g, a, "printing", false));

    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged("university", true);
    assert!(!has(&r, &g, a, "printing", false));
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .set_pillaged("university", false);
    assert!(has(&r, &g, a, "printing", false));

    g.districts.get_mut(d).unwrap().pillaged = true;
    assert!(!has(&r, &g, a, "printing", false));
}

#[test]
fn stock_unit_counts_require_the_owners_exact_build_type() {
    let (mut rules, mut game, actor, _) = fixture();
    for kind in ["galley", "viking_longship"] {
        let unit = game.units.insert(Unit {
            owner: actor,
            kind: kind.into(),
            hp: 100,
            ..Unit::default()
        });
        game.players.get_mut(actor).unwrap().units.push(unit);
    }
    assert!(!has(&rules, &game, actor, "shipbuilding", false));

    rules.id = "authored".into();
    assert!(has(&rules, &game, actor, "shipbuilding", false));
}

#[test]
fn current_assets_follow_ownership_and_district_back_references() {
    let (mut rules, mut game, actor, city) = fixture();
    rules.id = "authored".into();
    let rival = PlayerId(1);
    game.cities.get_mut(city).unwrap().population = 5;
    let foreign = game.cities.insert(City {
        owner: rival,
        population: 10,
        ..City::default()
    });
    game.players.get_mut(rival).unwrap().cities.push(foreign);
    let aqueduct = district(&mut game, foreign, DistrictKind::Aqueduct, &[], PlotId(1));
    let rock_band = game.units.insert(Unit {
        owner: rival,
        kind: "rock_band".into(),
        hp: 100,
        ..Unit::default()
    });
    game.players.get_mut(rival).unwrap().units.push(rock_band);

    // Simulate stale references in the queried player's rosters.
    let player = game.players.get_mut(actor).unwrap();
    player.cities.extend([foreign, CityId(u32::MAX)]);
    player.units.extend([rock_band, UnitId(u32::MAX)]);
    game.cities.get_mut(city).unwrap().districts.push(aqueduct);
    assert!(!has(&rules, &game, actor, "early_empire", true));
    assert!(!has(&rules, &game, actor, "civil_service", true));
    assert!(!has(&rules, &game, actor, "military_engineering", false));
    assert!(!has(&rules, &game, actor, "digital_democracy", true));

    game.cities.get_mut(city).unwrap().population = 10;
    assert!(has(&rules, &game, actor, "early_empire", true));
    assert!(has(&rules, &game, actor, "civil_service", true));

    let aqueduct = district(&mut game, city, DistrictKind::Aqueduct, &[], PlotId(2));
    game.districts.get_mut(aqueduct).unwrap().construction = ConstructionStatus::Placed;
    assert!(!has(&rules, &game, actor, "military_engineering", false));
    game.districts.get_mut(aqueduct).unwrap().construction = ConstructionStatus::Complete;
    assert!(has(&rules, &game, actor, "military_engineering", false));

    let rock_band = game.units.insert(Unit {
        owner: actor,
        kind: "rock_band".into(),
        hp: 100,
        ..Unit::default()
    });
    assert!(!has(&rules, &game, actor, "digital_democracy", true));
    game.players.get_mut(actor).unwrap().units.push(rock_band);
    assert!(has(&rules, &game, actor, "digital_democracy", true));
}

#[test]
fn stock_granted_armory_triggers_gunpowder_in_a_pillaged_encampment() {
    use c6_sim::{Command, Simulator, engine::grant_building};

    let (rules, mut game, actor, city) = fixture();
    let encampment = district(
        &mut game,
        city,
        DistrictKind::Encampment,
        &["barracks"],
        PlotId(1),
    );
    game.districts.get_mut(encampment).unwrap().pillaged = true;
    assert!(grant_building(&rules, &mut game, city, "armory").unwrap());
    assert!(!has(&rules, &game, actor, "gunpowder", false));

    let unit = game.players.get(actor).unwrap().units[0];
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let report = sim.execute(actor, Command::SkipUnit { unit }).unwrap();
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "Research boost: gunpowder")
    );
    assert!(
        sim.game
            .players
            .get(actor)
            .unwrap()
            .boosted_techs
            .contains("gunpowder")
    );
}

#[test]
fn stock_specialty_threshold_counts_completed_installed_types_even_when_pillaged() {
    use c6_sim::{
        Command, Simulator,
        engine::{GameEvent, ProductionSource, emit_game_event},
    };

    let (rules, mut game, actor, city) = fixture();
    let mut authored = rules.clone();
    authored.id = "authored".into();
    district(&mut game, city, DistrictKind::Campus, &[], PlotId(0));
    district(&mut game, city, DistrictKind::Seowon, &[], PlotId(1));
    district(&mut game, city, DistrictKind::Campus, &[], PlotId(2));
    let harbor = district(&mut game, city, DistrictKind::Harbor, &[], PlotId(3));
    let data = game.districts.get_mut(harbor).unwrap();
    data.construction = ConstructionStatus::Placed;
    data.pillaged = true;
    assert!(!has(&rules, &game, actor, "mathematics", false));

    game.districts.get_mut(harbor).unwrap().construction = ConstructionStatus::Complete;
    assert!(has(&rules, &game, actor, "mathematics", false));
    assert!(!has(&authored, &game, actor, "mathematics", false));
    assert!(!has(&rules, &game, actor, "civil_engineering", true));

    for (offset, kind) in [
        DistrictKind::HolySite,
        DistrictKind::Encampment,
        DistrictKind::CommercialHub,
        DistrictKind::TheaterSquare,
    ]
    .into_iter()
    .enumerate()
    {
        district(&mut game, city, kind, &[], PlotId(4 + offset as u32));
    }
    assert!(has(&rules, &game, actor, "civil_engineering", true));
    assert!(!has(&authored, &game, actor, "civil_engineering", true));

    district(&mut game, city, DistrictKind::Aqueduct, &[], PlotId(8));
    let unit = game.players.get(actor).unwrap().units[0];
    let rules = std::sync::Arc::new(rules);
    let tracked = [
        "Research boost: state_workforce",
        "Research boost: recorded_history",
        "Research boost: civil_engineering",
        "Research boost: mathematics",
        "Research boost: military_engineering",
    ];
    for (completion, expected) in [
        (None, Vec::new()),
        (
            Some((DistrictKind::Campus, PlotId(2))),
            tracked[..4].to_vec(),
        ),
        (
            Some((DistrictKind::Aqueduct, PlotId(8))),
            vec![tracked[0], tracked[2], tracked[3], tracked[4]],
        ),
    ] {
        let mut game = game.clone();
        if let Some((kind, plot)) = completion {
            emit_game_event(
                &mut game,
                GameEvent::ProductionCompleted {
                    actor,
                    city,
                    item: Production::District {
                        kind: kind.into(),
                        plot,
                        layout: Default::default(),
                    },
                    source: ProductionSource::Production,
                    plaza_legacy_resolved: false,
                },
            );
        }
        let report = Simulator {
            rules: rules.clone(),
            game,
        }
        .execute(actor, Command::SkipUnit { unit })
        .unwrap();
        let observed: Vec<_> = report
            .events
            .iter()
            .map(String::as_str)
            .filter(|event| tracked.contains(event))
            .collect();
        assert_eq!(observed, expected);
    }
}

#[test]
fn stock_named_district_boosts_require_matching_completion_events() {
    use c6_sim::{
        Command, Simulator,
        engine::{GameEvent, ProductionSource, emit_game_event},
    };

    for (key, civic, kind, count) in [
        ("military_training", true, DistrictKind::Encampment, 1),
        ("recorded_history", true, DistrictKind::Seowon, 2),
        (
            "professional_sports",
            true,
            DistrictKind::EntertainmentComplex,
            2,
        ),
        ("space_race", true, DistrictKind::Spaceport, 1),
        ("military_engineering", false, DistrictKind::Aqueduct, 1),
        ("cartography", false, DistrictKind::Harbor, 2),
        ("sanitation", false, DistrictKind::Neighborhood, 2),
        ("synthetic_materials", false, DistrictKind::Aerodrome, 2),
    ] {
        let (rules, mut game, actor, city) = fixture();
        let unrelated = if kind == DistrictKind::Seowon {
            let player = game.players.get_mut(actor).unwrap();
            player.civilization = "korea".into();
            player.leader = "seondeok".into();
            DistrictKind::Campus
        } else {
            DistrictKind::HolySite
        };
        let unrelated_plot = PlotId(3);
        district(&mut game, city, unrelated, &[], unrelated_plot);
        for plot in 1..count {
            district(&mut game, city, kind, &[], PlotId(plot));
        }
        let plot = PlotId(count);
        let latest = district(&mut game, city, kind, &[], plot);
        let data = game.districts.get_mut(latest).unwrap();
        data.pillaged = true;
        data.construction = ConstructionStatus::Placed;
        assert!(!has(&rules, &game, actor, key, civic), "{key}");

        game.districts.get_mut(latest).unwrap().construction = ConstructionStatus::Complete;
        assert!(has(&rules, &game, actor, key, civic), "{key}");

        let unit = game.players.get(actor).unwrap().units[0];
        let rules = std::sync::Arc::new(rules);
        for (completion, expected) in [
            (None, false),
            (Some((unrelated, unrelated_plot)), false),
            (Some((kind, plot)), true),
        ] {
            let mut game = game.clone();
            if let Some((event_kind, plot)) = completion {
                emit_game_event(
                    &mut game,
                    GameEvent::ProductionCompleted {
                        actor,
                        city,
                        item: Production::District {
                            kind: event_kind.into(),
                            plot,
                            layout: Default::default(),
                        },
                        source: ProductionSource::Production,
                        plaza_legacy_resolved: false,
                    },
                );
            }
            let report = Simulator {
                rules: rules.clone(),
                game,
            }
            .decision_session()
            .execute(actor, Command::SkipUnit { unit })
            .unwrap();
            assert_eq!(
                report.events.contains(&format!("Research boost: {key}")),
                expected,
                "{key} with completion {completion:?}"
            );
        }
    }
}

#[test]
fn indexed_trigger_bounds_preserve_district_and_history_thresholds() {
    use c6_sim::{Command, Simulator};

    let (mut rules, mut game, actor, city) = fixture();
    rules.id = "authored".into();
    game.ruleset_id = rules.id.clone();
    let campuses = [PlotId(0), PlotId(1)]
        .map(|plot| district(&mut game, city, DistrictKind::Campus, &[], plot));
    game.systems
        .research_boosts
        .players
        .entry(actor)
        .or_default()
        .counters
        .insert(Historical::QuarryBuilt, 0);
    boosts::record(&mut game, actor, Event::Occurred(Historical::FortBuilt));
    boosts::record(&mut game, actor, Event::Occurred(Historical::CoalMineBuilt));

    let rules = std::sync::Arc::new(rules);
    let command = Command::SkipUnit {
        unit: game.players.get(actor).unwrap().units[0],
    };
    for meets_thresholds in [false, true] {
        let mut game = game.clone();
        for district in campuses {
            game.districts.get_mut(district).unwrap().pillaged = !meets_thresholds;
        }
        if meets_thresholds {
            boosts::record(&mut game, actor, Event::Occurred(Historical::FortBuilt));
        }
        let mut named = Simulator {
            rules: rules.clone(),
            game: game.clone(),
        };
        let mut indexed = Simulator {
            rules: rules.clone(),
            game,
        };
        let expected = named.execute(actor, command.clone()).unwrap();
        let actual = indexed
            .decision_session()
            .execute(actor, command.clone())
            .unwrap();
        assert_eq!(actual.events, expected.events);
        let granted = |key: &str| actual.events.contains(&format!("Research boost: {key}"));
        assert!(granted("state_workforce"));
        assert_eq!(granted("recorded_history"), meets_thresholds);
        assert_eq!(granted("ballistics"), meets_thresholds);
        assert!(!granted("masonry"));
        assert!(!granted("steel"));
        assert_eq!(
            serde_json::to_vec(&indexed.game).unwrap(),
            serde_json::to_vec(&named.game).unwrap()
        );
    }
}

#[test]
fn contacts_religion_government_and_terrain_are_cross_domain_inputs() {
    let (r, mut g, a, city) = fixture();
    g.players.get_mut(a).unwrap().met.insert(PlayerId(1));
    assert!(has(&r, &g, a, "writing", false));
    g.players.get_mut(a).unwrap().government = "democracy".into();
    g.players.get_mut(a).unwrap().government_history =
        c6_sim::government::initial_history(&g.players.get_mut(a).unwrap().government);
    g.players
        .get_mut(a)
        .unwrap()
        .last_adopted_government_by_tier =
        c6_sim::government::initial_tier_history(&r, &g.players.get_mut(a).unwrap().government);
    assert!(has(&r, &g, a, "castles", false));
    assert!(has(&r, &g, a, "computers", false));
    g.players.get_mut(a).unwrap().pantheon = Some("divine_spark".into());
    assert!(has(&r, &g, a, "mysticism", true));
    district(
        &mut g,
        city,
        DistrictKind::Campus,
        &["university"],
        PlotId(0),
    );
    let adjacent = g.board.neighbors(PlotId(0))[0];
    g.board.get_mut(adjacent).unwrap().terrain = Terrain::Mountain;
    assert!(has(&r, &g, a, "astronomy", false));
    g.board.get_mut(adjacent).unwrap().terrain = Terrain::Plains;
    assert!(!has(&r, &g, a, "astronomy", false));
}

#[test]
fn eligibility_uses_cross_player_facts_and_preserves_catalog_order() {
    let (r, mut g, actor, origin) = fixture();
    let rival = PlayerId(1);
    let religion = ReligionId(0);
    let player = g.players.get_mut(actor).unwrap();
    player.religion = Some(religion);
    player.met.insert(rival);
    player.technologies.insert("writing".into());
    player.boosted_civics.insert("theology".into());
    g.cities
        .get_mut(origin)
        .unwrap()
        .religion_followers
        .insert(religion, 1);
    let mut destination = origin;
    for followers in [2, 2, 2, 2, 1] {
        destination = g.cities.insert(City {
            owner: rival,
            population: 2,
            religion_followers: [(religion, followers)].into(),
            ..City::default()
        });
        g.players.get_mut(rival).unwrap().cities.push(destination);
    }
    let trader = g.units.insert(Unit {
        owner: rival,
        kind: "trader".into(),
        ..Unit::default()
    });
    g.players.get_mut(rival).unwrap().units.push(trader);
    let route = g.trade_routes.insert(c6_sim::trade::TradeRoute {
        owner: rival,
        origin,
        destination,
        trader,
        path: vec![],
        path_domains: vec![],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    });
    let ironclad = g.units.insert(Unit {
        owner: actor,
        kind: "ironclad".into(),
        // Trigger evaluation counts a unit until it leaves the arena.
        hp: 0,
        ..Unit::default()
    });
    g.players.get_mut(actor).unwrap().units.push(ironclad);
    assert!(boosts::eligible(&r, &g, actor).is_empty());

    g.trade_routes.get_mut(route).unwrap().owner = actor;
    g.units.get_mut(trader).unwrap().owner = actor;
    g.players
        .get_mut(rival)
        .unwrap()
        .units
        .retain(|id| *id != trader);
    g.players.get_mut(actor).unwrap().units.push(trader);
    g.cities
        .get_mut(destination)
        .unwrap()
        .religion_followers
        .insert(religion, 2);
    boosts::record(&mut g, actor, Event::Occurred(Historical::CoalMineBuilt));
    assert!(!has(&r, &g, actor, "steel", false));
    let coal = &mut g.board.plots[2];
    coal.owner = Some(actor);
    coal.resource = Some("coal".into());
    coal.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: true,
    });
    let expected = [
        Boost {
            key: "currency".into(),
            civic: false,
        },
        Boost {
            key: "steel".into(),
            civic: false,
        },
        Boost {
            key: "reformed_church".into(),
            civic: true,
        },
    ];
    let rng = g.rng.clone();
    assert_eq!(boosts::eligible(&r, &g, actor), expected);
    assert_eq!(boosts::apply(&r, &mut g, actor), expected);
    assert!(boosts::apply(&r, &mut g, actor).is_empty());
    assert_eq!(g.rng, rng);
}

#[test]
fn wonder_era_history_is_not_inferred_from_current_owner() {
    let (r, mut g, a, city) = fixture();
    boosts::record(&mut g, a, Event::WonderCompleted { era: Era::Ancient });
    assert!(!has(&r, &g, a, "drama_and_poetry", true));
    g.world.wonders.insert("pyramids".into(), city);
    assert!(has(&r, &g, a, "drama_and_poetry", true));
    assert!(!has(&r, &g, a, "buttress", false));
    boosts::record(
        &mut g,
        a,
        Event::WonderCompleted {
            era: Era::Classical,
        },
    );
    assert!(has(&r, &g, a, "buttress", false));
    assert!(!has(&r, &g, a, "flight", false));
}

#[test]
fn public_engine_resource_farm_awards_once_and_completes_selected_research() {
    check_resource_farm_eureka(true);
}

#[test]
fn resource_farm_eureka_completes_unselected_irrigation_without_pottery() {
    check_resource_farm_eureka(false);
}

fn check_resource_farm_eureka(selected_irrigation: bool) {
    use c6_sim::{
        engine::{Command, Error, Simulator},
        research::{self, ResearchKind::Technology},
        setup::new_game,
    };
    use std::sync::Arc;
    let rules = Arc::new(stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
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
    let city = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = *sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .find(|p| **p != center)
        .unwrap();
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.terrain = Terrain::Grassland;
    tile.hills = false;
    tile.feature = None;
    tile.resource = Some("wheat".into());
    tile.improvement = None;
    let builder = sim.game.units.insert(Unit {
        owner: actor,
        kind: "builder".into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        charges: 1,
        ..Unit::default()
    });
    let key = "irrigation";
    let price = research::full_cost(&sim.rules, &sim.game, Technology, key).unwrap();
    let p = sim.game.players.get_mut(actor).unwrap();
    p.units.push(builder);
    p.known_plots.get_mut(&plot).unwrap().resource = Some("wheat".into());
    if selected_irrigation {
        p.technologies.insert("pottery".into());
        p.research.selected = Some(key.into());
    } else {
        p.research.selected = Some("mining".into());
        p.research.investments.insert("mining".into(), 125);
        p.research.overflow = 13.into();
    }
    let mut expected_research = p.research.clone();
    if selected_irrigation {
        expected_research.selected = None;
    }
    // Seed a saved balance for the completion rule, including when Pottery is missing.
    p.research.investments.insert(key.into(), price - 1850);
    if !selected_irrigation {
        let choose = Command::ChooseResearch {
            technology: key.into(),
        };
        assert_eq!(
            sim.validate(actor, &choose),
            Err(Error::Invalid("technology unavailable".into()))
        );
    }
    let report = sim
        .execute(
            actor,
            Command::ImproveTile {
                builder,
                plot,
                improvement: "farm".into(),
            },
        )
        .unwrap();
    let p = sim.game.players.get(actor).unwrap();
    assert!(p.boosted_techs.contains(key));
    assert!(p.technologies.contains(key));
    assert_eq!(p.technologies.contains("pottery"), selected_irrigation);
    assert_eq!(p.research, expected_research);
    let expected_events = ["Research boost: irrigation", "Researched irrigation"];
    assert!(
        report
            .events
            .iter()
            .map(String::as_str)
            .filter(|event| expected_events.contains(event))
            .eq(expected_events)
    );
    assert!(!sim.game.units.contains(builder));
    assert_eq!(
        sim.game.systems.research_boosts.players[&actor].counters[&Historical::ResourceFarmBuilt],
        1
    );
}

fn public_engine_with_two_cities() -> (c6_sim::Simulator, PlayerId, [CityId; 2]) {
    use c6_sim::{Command, Simulator};

    let rules = stock_ruleset();
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules.into(), game).unwrap();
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
    let first = sim.game.players.get(actor).unwrap().cities[0];
    let center = sim.game.cities.get(first).unwrap().plot;
    let plot = sim
        .game
        .board
        .ids()
        .find(|plot| {
            let tile = sim.game.board.get(*plot).unwrap();
            tile.owner.is_none()
                && matches!(tile.terrain, Terrain::Grassland | Terrain::Plains)
                && sim.game.board.distance(center, *plot).unwrap() == 4
                && !sim.game.units.iter().any(|(_, unit)| unit.plot == *plot)
        })
        .unwrap();
    let settler = sim.game.units.insert(Unit {
        owner: actor,
        kind: "settler".into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Unit::default()
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.units.push(settler);
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Second city".into(),
        },
    )
    .unwrap();
    let second = sim.game.players.get(actor).unwrap().cities[1];
    (sim, actor, [first, second])
}

fn place_improvement_worker(game: &mut Game, owner: PlayerId, plot: PlotId, kind: &str) -> UnitId {
    let unit = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        charges: 1,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(unit);
    unit
}

#[test]
fn stock_steel_uses_owned_improvement_creation_and_the_current_coal_mine() {
    use c6_sim::{Command, Simulator, systems::SystemCommand, tactics};

    let (mut sim, actor, [city, _]) = public_engine_with_two_cities();
    let first = sim.game.cities.get(city).unwrap();
    let mut territory = first.territory.iter().copied().filter(|&p| p != first.plot);
    let [mine, farm] = std::array::from_fn(|_| territory.next().unwrap());
    let neutral = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.owner.is_none() && matches!(tile.terrain, Terrain::Grassland | Terrain::Plains)
        })
        .unwrap();
    let water = sim
        .game
        .board
        .ids()
        .find(|&plot| sim.game.board.get(plot).unwrap().terrain == Terrain::Coast)
        .unwrap();
    let ironclad = sim.game.units.insert(Unit {
        owner: actor,
        kind: "ironclad".into(),
        plot: water,
        hp: 100,
        ..Unit::default()
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.units.push(ironclad);
    player.technologies.insert("siege_tactics".into());

    let tile = sim.game.board.get_mut(mine).unwrap();
    tile.resource = Some("coal".into());
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: true,
    });
    for plot in [farm, neutral] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        tile.feature = None;
        tile.resource = None;
        tile.improvement = None;
    }
    let engineer = place_improvement_worker(&mut sim.game, actor, neutral, "military_engineer");
    let steel_boosted = |game: &Game| {
        game.players
            .get(actor)
            .unwrap()
            .boosted_techs
            .contains("steel")
    };
    assert!(has(&sim.rules, &sim.game, actor, "steel", false));

    sim.execute(actor, Command::SkipUnit { unit: ironclad })
        .unwrap();
    assert!(!steel_boosted(&sim.game));

    let fort = |unit| {
        Command::System(SystemCommand::Tactics(tactics::Command::Engineer {
            unit,
            work: tactics::EngineerWork::Fort,
        }))
    };
    sim.execute(actor, fort(engineer)).unwrap();
    assert!(!steel_boosted(&sim.game));

    let mut owned_fort = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    let engineer = place_improvement_worker(&mut owned_fort.game, actor, farm, "military_engineer");
    let report = owned_fort.execute(actor, fort(engineer)).unwrap();
    assert!(steel_boosted(&owned_fort.game));
    assert!(report.events.iter().any(|s| s == "Research boost: steel"));

    let builder = place_improvement_worker(&mut sim.game, actor, farm, "builder");
    let report = sim
        .execute(
            actor,
            Command::ImproveTile {
                builder,
                plot: farm,
                improvement: "farm".into(),
            },
        )
        .unwrap();
    assert!(steel_boosted(&sim.game));
    assert!(report.events.iter().any(|s| s == "Research boost: steel"));
}

#[test]
fn stock_mine_creation_and_repair_apply_their_own_boosts() {
    use c6_sim::Command;

    for (repair, resource) in [
        (false, None),
        (true, None),
        (false, Some("copper")),
        (true, Some("copper")),
    ] {
        let (mut sim, actor, [city, _]) = public_engine_with_two_cities();
        let city = sim.game.cities.get(city).unwrap();
        let mut plots = city.territory.iter().copied().filter(|&p| p != city.plot);
        let [first, second, target] = std::array::from_fn(|_| plots.next().unwrap());
        for plot in [first, second, target] {
            let tile = sim.game.board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Grassland;
            tile.hills = true;
            tile.feature = None;
            tile.resource = (plot == target)
                .then_some(resource)
                .flatten()
                .map(Into::into);
            tile.improvement = (plot != target || repair).then(|| Improvement {
                kind: "mine".into(),
                pillaged: plot == target,
            });
        }
        let player = sim.game.players.get_mut(actor).unwrap();
        player.technologies.insert("mining".into());
        player.known_plots.get_mut(&target).unwrap().resource = resource.map(Into::into);
        let builder = place_improvement_worker(&mut sim.game, actor, target, "builder");
        assert!(!has(&sim.rules, &sim.game, actor, "apprenticeship", false));

        let command = if repair {
            Command::RepairTile { builder }
        } else {
            Command::ImproveTile {
                builder,
                plot: target,
                improvement: "mine".into(),
            }
        };
        let report = sim.execute(actor, command).unwrap();
        let mut expected = Vec::new();
        if !repair {
            expected.push("Research boost: craftsmanship");
        }
        if resource.is_some() {
            expected.push("Research boost: wheel");
        }
        expected.push("Research boost: apprenticeship");
        let boosts: Vec<_> = report
            .events
            .iter()
            .map(String::as_str)
            .filter(|event| event.starts_with("Research boost:"))
            .collect();
        assert_eq!(boosts, expected);
    }
}

const STOCK_RESOURCE_BOOSTS: [(&str, bool, &str, &str, &str); 5] = [
    ("iron_working", false, "mine", "iron", "bronze_working"),
    ("rifling", false, "mine", "niter", "military_engineering"),
    ("plastics", false, "oil_well", "oil", "refining"),
    ("nanotechnology", false, "mine", "aluminum", "radio"),
    (
        "corporate_libertarianism",
        true,
        "mine",
        "uranium",
        "combined_arms",
    ),
];

#[test]
fn stock_exact_resource_boosts_use_the_created_improvement_and_revealed_deposit() {
    use c6_sim::Command;

    for (key, civic, improvement, resource, technology) in STOCK_RESOURCE_BOOSTS {
        for (revealed, repair) in [(false, false), (true, true), (true, false)] {
            if improvement == "oil_well" && !revealed {
                continue;
            }
            let (mut sim, actor, [city, _]) = public_engine_with_two_cities();
            let state = sim.game.cities.get(city).unwrap();
            let mut territory = state.territory.iter().copied().filter(|&p| p != state.plot);
            let [plot, first, second] = std::array::from_fn(|_| territory.next().unwrap());
            for supporting in [first, second] {
                sim.game.board.get_mut(supporting).unwrap().improvement = Some(Improvement {
                    kind: "mine".into(),
                    pillaged: false,
                });
            }
            let tile = sim.game.board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Desert;
            tile.hills = improvement == "mine";
            tile.feature = None;
            tile.resource = Some(resource.into());
            tile.improvement = repair.then(|| Improvement {
                kind: improvement.into(),
                pillaged: true,
            });
            let player = sim.game.players.get_mut(actor).unwrap();
            player.technologies.insert("mining".into());
            if revealed {
                player.technologies.insert(technology.into());
            }
            player.known_plots.get_mut(&plot).unwrap().resource = revealed.then(|| resource.into());

            let builder = place_improvement_worker(&mut sim.game, actor, plot, "builder");
            let command = if repair {
                Command::RepairTile { builder }
            } else {
                Command::ImproveTile {
                    builder,
                    plot,
                    improvement: improvement.into(),
                }
            };
            let report = sim.execute(actor, command).unwrap();
            let receipt = format!("Research boost: {key}");
            assert_eq!(
                report.events.contains(&receipt),
                revealed && !repair,
                "{key}"
            );
            assert!(!has(&sim.rules, &sim.game, actor, key, civic));
            if key == "iron_working" && revealed && !repair {
                let boosts: Vec<_> = report
                    .events
                    .iter()
                    .filter_map(|event| event.strip_prefix("Research boost: "))
                    .collect();
                assert_eq!(boosts, ["craftsmanship", "wheel", key, "apprenticeship"]);
            }
        }
    }
}

#[test]
fn stock_explicit_resource_reveals_boost_only_explored_owned_operating_extractors() {
    use c6_sim::{Command, engine::grant_research};

    for (key, civic, improvement, resource, technology) in STOCK_RESOURCE_BOOSTS {
        let (mut sim, actor, _) = public_engine_with_two_cities();
        let plot = sim
            .game
            .board
            .ids()
            .find(|plot| {
                !sim.game
                    .players
                    .get(actor)
                    .unwrap()
                    .discovered
                    .contains(plot)
            })
            .unwrap();
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = if resource == "oil" {
            Terrain::Coast
        } else {
            Terrain::Plains
        };
        tile.resource = Some(resource.into());
        let kind = if resource == "oil" {
            "offshore_oil_rig"
        } else {
            improvement
        };
        for (explored, owned, pillaged, matching, cached) in [
            (false, true, false, true, false),
            (true, false, false, true, false),
            (true, true, true, true, false),
            (true, true, false, false, false),
            (true, true, false, true, false),
            (true, true, false, true, true),
        ] {
            let mut sim = c6_sim::Simulator {
                rules: sim.rules.clone(),
                game: sim.game.clone(),
            };
            let tile = sim.game.board.get_mut(plot).unwrap();
            tile.owner = Some(if owned { actor } else { PlayerId(1) });
            tile.improvement = Some(Improvement {
                kind: if matching { kind } else { "farm" }.into(),
                pillaged,
            });
            if explored {
                let player = sim.game.players.get_mut(actor).unwrap();
                player.discovered.insert(plot);
                player.known_plots.entry(plot).or_default().resource =
                    cached.then(|| resource.into());
            }
            assert!(!sim.player_view().unwrap().is_visible(plot));
            assert!(!has(&sim.rules, &sim.game, actor, key, civic));
            assert!(grant_research(&sim.rules, &mut sim.game, actor, technology, false).unwrap());
            let report = sim
                .execute(
                    actor,
                    Command::ChooseResearch {
                        technology: "pottery".into(),
                    },
                )
                .unwrap();
            let expected = explored && owned && !pillaged && matching;
            assert_eq!(
                report.events.contains(&format!("Research boost: {key}")),
                expected,
                "{key} {explored} {owned} {pillaged} {matching} {cached}"
            );
            let player = sim.game.players.get(actor).unwrap();
            let boosted = if civic {
                player.boosted_civics.contains(key)
            } else {
                player.boosted_techs.contains(key)
            };
            assert_eq!(boosted, expected);
            assert_eq!(
                player
                    .known_plots
                    .get(&plot)
                    .and_then(|known| known.resource.as_deref()),
                explored.then_some(resource)
            );
        }
    }
}

#[test]
fn stock_prior_oil_snapshots_keep_research_deposits_and_plot_knowledge() {
    use c6_sim::{Command, Simulator, engine::grant_research, ordinary_content::WonderEffect};
    use std::sync::Arc;

    let (mut sim, actor, [city, _]) = public_engine_with_two_cities();
    let state = sim.game.cities.get(city).unwrap();
    let plot = state
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            plot != state.plot
                && matches!(
                    sim.game.board.get(plot).unwrap().terrain,
                    Terrain::Grassland | Terrain::Plains
                )
        })
        .unwrap();
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.resource = Some("oil".into());
    tile.improvement = Some(Improvement {
        kind: "oil_well".into(),
        pillaged: false,
    });
    let player = sim.game.players.get_mut(actor).unwrap();
    player.technologies.insert("combustion".into());
    player.resources.insert("oil".into(), 3);
    player.known_plots.get_mut(&plot).unwrap().resource = Some("oil".into());
    boosts::record(
        &mut sim.game,
        actor,
        Event::Occurred(Historical::OilWellBuilt),
    );

    for prior_fortification in [false, true] {
        let mut prior_rules = (*sim.rules).clone();
        prior_rules
            .resources
            .get_mut("oil")
            .unwrap()
            .reveal_technology = Some("combustion".into());
        if prior_fortification {
            for wonder in ["alhambra", "mont_st_michel"] {
                assert!(matches!(
                    prior_rules.wonders.get_mut(wonder).unwrap().effects.pop(),
                    Some(WonderEffect::GrantFortification(2))
                ));
            }
        }
        let legacy = Simulator {
            rules: Arc::new(prior_rules),
            game: sim.game.clone(),
        };
        let mut loaded =
            Simulator::from_snapshot_json(sim.rules.clone(), &legacy.snapshot_json().unwrap())
                .unwrap();
        let player = loaded.game.players.get(actor).unwrap();
        assert_eq!(player.known_plots[&plot].resource.as_deref(), Some("oil"));
        assert_eq!(player.available_resource("oil"), 3);
        assert!(!player.boosted_techs.contains("plastics"));
        assert_eq!(
            loaded.game.systems.research_boosts.players[&actor].counters[&Historical::OilWellBuilt],
            1
        );

        assert!(grant_research(&loaded.rules, &mut loaded.game, actor, "refining", false).unwrap());
        let report = loaded
            .execute(
                actor,
                Command::ChooseResearch {
                    technology: "pottery".into(),
                },
            )
            .unwrap();
        assert!(
            report
                .events
                .iter()
                .any(|event| event == "Research boost: plastics")
        );
        assert_eq!(
            loaded
                .game
                .players
                .get(actor)
                .unwrap()
                .available_resource("oil"),
            4
        );
    }
}

fn check_stock_gold_plot_purchase_boosts(already_owned: bool, expected_boosts: [&[&str]; 2]) {
    use c6_sim::{Command, city_economy, query::is_passable_land, systems::SystemCommand};

    let (mut sim, actor, [city, _]) = public_engine_with_two_cities();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(100_000);
    let city_state = sim.game.cities.get(city).unwrap();
    let plots: Vec<_> = city_state
        .territory
        .iter()
        .copied()
        .filter(|&p| p != city_state.plot)
        .take(3)
        .collect();
    assert_eq!(plots.len(), 3);
    for plot in plots {
        sim.game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
            kind: "mine".into(),
            pillaged: false,
        });
    }
    let plot = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.owner.is_none()
                && is_passable_land(tile)
                && sim
                    .game
                    .players
                    .get(actor)
                    .unwrap()
                    .discovered
                    .contains(&plot)
                && city_economy::tile_purchase_cost(&sim.rules, &sim.game, city, plot).is_some()
        })
        .unwrap();
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.hills = true;
    tile.feature = None;
    tile.resource = Some("copper".into());
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: true,
    });
    if already_owned {
        sim.game.systems.improvement_ownership.insert(
            plot,
            ImprovementOwnership {
                kind: "mine".into(),
                owner: Some(actor),
                original_builder: None,
            },
        );
    }
    assert!(has(&sim.rules, &sim.game, actor, "apprenticeship", false));
    for (revealed, expected) in [false, true].into_iter().zip(expected_boosts) {
        let mut sim = c6_sim::Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        let player = sim.game.players.get_mut(actor).unwrap();
        player.known_plots.get_mut(&plot).unwrap().resource = revealed.then(|| "copper".into());
        let report = sim
            .execute(
                actor,
                Command::System(SystemCommand::CityEconomy(city_economy::Command::BuyTile {
                    city,
                    plot,
                })),
            )
            .unwrap();
        let boosts: Vec<_> = report
            .events
            .iter()
            .filter_map(|event| event.strip_prefix("Research boost: "))
            .collect();
        assert_eq!(boosts, expected, "copper revealed: {revealed}");

        let tile = sim.game.board.get(plot).unwrap();
        let improvement = tile.improvement.as_ref().unwrap();
        assert_eq!(tile.owner, Some(actor));
        assert_eq!(improvement.kind, "mine");
        assert_eq!(improvement.pillaged, already_owned);
        let ownership = &sim.game.systems.improvement_ownership[&plot];
        assert_eq!(ownership.owner, Some(actor));
        assert_eq!(
            ownership.original_builder,
            (!already_owned).then_some(actor)
        );
    }
}

#[test]
fn stock_gold_plot_purchase_rechecks_the_matching_improvement_even_if_pillaged() {
    check_stock_gold_plot_purchase_boosts(
        true,
        [&["apprenticeship"], &["wheel", "apprenticeship"]],
    );
}

#[test]
fn stock_gold_plot_purchase_rebuilds_an_unowned_improvement_and_triggers_creation_boosts() {
    check_stock_gold_plot_purchase_boosts(
        false,
        [
            &["craftsmanship", "apprenticeship"],
            &["craftsmanship", "wheel", "apprenticeship"],
        ],
    );
}

#[test]
fn stock_resource_gated_boosts_use_the_repaired_plots_revealed_resource() {
    use c6_sim::Command;

    for (key, improvement, resource, minimum) in [
        ("irrigation", "farm", "wheat", 1),
        ("masonry", "quarry", "stone", 1),
        ("horseback_riding", "pasture", "cattle", 1),
        ("celestial_navigation", "fishing_boats", "fish", 2),
    ] {
        let (mut sim, actor, [city, _]) = public_engine_with_two_cities();
        let city = sim.game.cities.get(city).unwrap();
        let mut plots = city.territory.iter().copied().filter(|&p| p != city.plot);
        let target = plots.next().unwrap();
        let water = improvement == "fishing_boats";
        for plot in std::iter::once(target).chain(plots.take(minimum - 1)) {
            let tile = sim.game.board.get_mut(plot).unwrap();
            tile.terrain = if water {
                Terrain::Coast
            } else {
                Terrain::Grassland
            };
            tile.hills = false;
            tile.feature = None;
            tile.resource = (plot == target).then(|| resource.into());
            tile.improvement = Some(Improvement {
                kind: improvement.into(),
                pillaged: plot == target,
            });
        }
        let builder = place_improvement_worker(&mut sim.game, actor, target, "builder");
        sim.game.units.get_mut(builder).unwrap().embarked = water;
        for revealed in [false, true] {
            let mut sim = c6_sim::Simulator {
                rules: sim.rules.clone(),
                game: sim.game.clone(),
            };
            let player = sim.game.players.get_mut(actor).unwrap();
            player.known_plots.get_mut(&target).unwrap().resource =
                revealed.then(|| resource.into());
            let report = sim.execute(actor, Command::RepairTile { builder }).unwrap();
            assert_eq!(
                report.events.contains(&format!("Research boost: {key}")),
                revealed,
                "{key}"
            );
        }
    }
}

#[test]
fn stock_ungated_improvement_boosts_count_current_owned_exact_types() {
    use c6_sim::Command;

    for (key, improvement, minimum, civic) in [
        ("feudalism", "farm", 6, true),
        ("mass_production", "lumber_mill", 1, false),
        ("ballistics", "fort", 2, false),
        ("environmentalism", "solar_farm", 2, true),
    ] {
        let (mut sim, actor, cities) = public_engine_with_two_cities();
        let mut plots = cities.into_iter().flat_map(|city| {
            let city = sim.game.cities.get(city).unwrap();
            city.territory
                .iter()
                .copied()
                .filter(|&plot| plot != city.plot)
        });
        let target = plots.next().unwrap();
        let supporting: Vec<_> = plots.take(minimum - 1).collect();
        assert_eq!(supporting.len(), minimum - 1);
        for plot in std::iter::once(target).chain(supporting.iter().copied()) {
            let tile = sim.game.board.get_mut(plot).unwrap();
            tile.terrain = Terrain::Grassland;
            tile.feature = None;
            tile.resource = None;
            tile.improvement = Some(Improvement {
                kind: improvement.into(),
                pillaged: plot == target,
            });
        }
        assert!(!has(&sim.rules, &sim.game, actor, key, civic));
        let builder = place_improvement_worker(&mut sim.game, actor, target, "builder");
        for meets_threshold in [false, true] {
            let mut sim = c6_sim::Simulator {
                rules: sim.rules.clone(),
                game: sim.game.clone(),
            };
            if !meets_threshold {
                if let Some(plot) = supporting.last() {
                    sim.game.board.get_mut(*plot).unwrap().owner = Some(PlayerId(1));
                } else {
                    sim.game
                        .board
                        .get_mut(target)
                        .unwrap()
                        .improvement
                        .as_mut()
                        .unwrap()
                        .kind = "farm".into();
                }
            }
            let report = sim.execute(actor, Command::RepairTile { builder }).unwrap();
            assert_eq!(
                report.events.contains(&format!("Research boost: {key}")),
                meets_threshold,
                "{key}"
            );
        }
    }
}

#[test]
fn stock_production_boosts_complete_research_before_the_next_city() {
    use c6_sim::{
        Command, production, query,
        research::{self, ResearchKind},
    };

    for (kind, key, asset, remaining) in [
        (
            ResearchKind::Technology,
            "engineering",
            "ancient_walls",
            6_000,
        ),
        (
            ResearchKind::Technology,
            "construction",
            "water_mill",
            6_000,
        ),
        (ResearchKind::Technology, "machinery", "archer", 6_000),
        (ResearchKind::Technology, "flight", "eiffel_tower", 6_000),
        (
            ResearchKind::Civic,
            "state_workforce",
            DistrictKind::Campus.as_str(),
            2_000,
        ),
        (
            ResearchKind::Civic,
            "recorded_history",
            DistrictKind::Campus.as_str(),
            2_000,
        ),
    ] {
        let (mut sim, actor, [first, second]) = public_engine_with_two_cities();
        let rival = PlayerId(1);
        let free_cities = sim
            .game
            .players
            .iter()
            .find_map(|(id, p)| (p.kind == PlayerKind::FreeCities).then_some(id))
            .unwrap();
        let price = research::full_cost(&sim.rules, &sim.game, kind, key).unwrap();
        for owner in [actor, rival] {
            let player = sim.game.players.get_mut(owner).unwrap();
            player.research.selected = Some("pottery".into());
            player.civic_research.selected = Some("code_of_laws".into());
        }
        let player = sim.game.players.get_mut(actor).unwrap();
        player.technologies.extend([
            "masonry".into(),
            "wheel".into(),
            "horseback_riding".into(),
            "writing".into(),
        ]);
        let first_order = if kind.is_civic() {
            player.civics.insert("craftsmanship".into());
            if key == "recorded_history" {
                player
                    .civics
                    .extend(["political_philosophy", "drama_and_poetry"].map(str::to_owned));
            }
            player.civic_research.selected = Some(key.into());
            player
                .civic_research
                .investments
                .insert(key.into(), price - remaining);
            let plot = sim
                .game
                .cities
                .get(first)
                .unwrap()
                .territory
                .iter()
                .copied()
                .find(|plot| {
                    query::can_place_district(
                        &sim.rules,
                        &sim.game,
                        first,
                        *plot,
                        DistrictKind::from_key(asset).unwrap(),
                    )
                    .is_ok()
                })
                .unwrap();
            if key == "recorded_history" {
                let other = sim.game.cities.get(second).unwrap();
                let other_plot = other
                    .territory
                    .iter()
                    .copied()
                    .find(|&plot| plot != other.plot)
                    .unwrap();
                let campus = district(
                    &mut sim.game,
                    second,
                    DistrictKind::from_key(asset).unwrap(),
                    &[],
                    other_plot,
                );
                sim.game.districts.get_mut(campus).unwrap().pillaged = true;
                sim.game.board.get_mut(other_plot).unwrap().district = Some(campus);
            }
            Production::District {
                kind: DistrictKind::from_key(asset).unwrap(),
                plot,
                layout: Default::default(),
            }
        } else {
            player.research.selected = Some(key.into());
            player
                .research
                .investments
                .insert(key.into(), price - remaining);
            if asset == "water_mill" {
                let center = sim.game.cities.get(first).unwrap().plot;
                let neighbor = sim.game.board.neighbors(center)[0];
                assert!(sim.game.board.set_river(center, neighbor, true));
            }
            if asset == "archer" {
                player.technologies.extend([
                    "archery".into(),
                    "engineering".into(),
                    "iron_working".into(),
                ]);
                let plots: Vec<_> = sim
                    .game
                    .board
                    .ids()
                    .filter(|plot| {
                        query::is_passable_land(sim.game.board.get(*plot).unwrap())
                            && sim.game.cities.get(first).unwrap().plot != *plot
                            && !sim.game.units.iter().any(|(_, unit)| unit.plot == *plot)
                    })
                    .take(2)
                    .collect();
                assert_eq!(plots.len(), 2);
                for plot in plots {
                    let id = sim.game.units.insert(Unit {
                        owner: actor,
                        kind: asset.into(),
                        plot,
                        hp: 100,
                        ..Unit::default()
                    });
                    sim.game.players.get_mut(actor).unwrap().units.push(id);
                }
                Production::Unit(asset.into())
            } else if asset == "eiffel_tower" {
                player.technologies.extend([
                    "steel".into(),
                    "industrialization".into(),
                    "scientific_theory".into(),
                ]);
                let host = sim.game.cities.get(first).unwrap();
                let plot = host
                    .territory
                    .iter()
                    .copied()
                    .find(|&plot| {
                        sim.game.board.distance(host.plot, plot) == Some(1)
                            && c6_sim::geography::natural_wonder_at(&sim.game, plot).is_none()
                    })
                    .unwrap();
                let tile = sim.game.board.get_mut(plot).unwrap();
                tile.terrain = Terrain::Grassland;
                tile.hills = false;
                tile.feature = None;
                tile.original_vegetation = OriginalVegetation::Absent;
                tile.resource = None;
                tile.improvement = None;
                Production::Wonder {
                    kind: asset.into(),
                    plot,
                    layout: WonderLayout::SinglePlot,
                }
            } else {
                Production::Building(asset.into())
            }
        };
        if kind.is_civic() {
            sim.execute(
                actor,
                Command::SetPolicies {
                    policies: vec!["agoge".into(), "ilkum".into()],
                },
            )
            .unwrap();
        }
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        for (city, item) in [
            (first, first_order),
            (second, Production::Building("monument".into())),
        ] {
            sim.execute(
                actor,
                Command::SetProduction {
                    city,
                    production: item.clone(),
                },
            )
            .unwrap();
            let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
            production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
        }
        sim.execute(actor, Command::EndTurn).unwrap();
        sim.execute(rival, Command::EndTurn).unwrap();
        let report = sim.execute(free_cities, Command::EndTurn).unwrap();
        let (produced, researched) = if kind.is_civic() {
            (
                format!("Completed {asset}"),
                format!("Completed civic {key}"),
            )
        } else if asset == "eiffel_tower" {
            (
                format!("Completed wonder {asset}"),
                format!("Researched {key}"),
            )
        } else {
            (
                format!("City {} completed {asset}", first.0),
                format!("Researched {key}"),
            )
        };
        let mut expected = vec![produced];
        if asset == "eiffel_tower" {
            expected.push("Research boost: drama_and_poetry".into());
        }
        expected.push(format!("Research boost: {key}"));
        if asset == "eiffel_tower" {
            expected.push("Research boost: buttress".into());
        }
        expected.push(researched);
        if key == "construction" {
            expected.push("Research boost: games_and_recreation".into());
        }
        expected.push(format!("City {} completed monument", second.0));
        let observed: Vec<_> = report
            .events
            .iter()
            .filter(|event| expected.contains(event))
            .cloned()
            .collect();
        assert_eq!(observed, expected, "{:?}", report.events);

        if asset == "eiffel_tower" {
            sim.game.world.victory_conditions = VictoryConditions::from_enabled([]);
            c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, first, rival).unwrap();
            assert!(has(&sim.rules, &sim.game, rival, "drama_and_poetry", true));
            let report = sim
                .decision_session()
                .execute(
                    actor,
                    Command::SetProduction {
                        city: second,
                        production: Production::Unit("warrior".into()),
                    },
                )
                .unwrap();
            assert!(
                !report
                    .events
                    .iter()
                    .any(|event| event == "Research boost: drama_and_poetry")
            );

            assert!(
                c6_sim::engine::grant_building(&sim.rules, &mut sim.game, first, "monument")
                    .unwrap()
            );
            let report = sim
                .execute(
                    actor,
                    Command::SetProduction {
                        city: second,
                        production: Production::Unit("builder".into()),
                    },
                )
                .unwrap();
            assert!(
                report
                    .events
                    .iter()
                    .any(|event| event == "Research boost: drama_and_poetry")
            );
            let rival = sim.game.players.get(rival).unwrap();
            assert!(rival.boosted_civics.contains("drama_and_poetry"));
            assert!(!rival.boosted_techs.contains("flight"));
            assert!(!rival.boosted_techs.contains("buttress"));
        }
    }
}

#[test]
fn public_engine_industrialization_eureka_fires_once_on_second_workshop_completion() {
    use c6_sim::{Command, production, query};

    let (mut sim, actor, [first, second]) = public_engine_with_two_cities();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("apprenticeship".into());
    let workshop = Production::Building("workshop".into());
    for city in [first, second] {
        let city_data = sim.game.cities.get(city).unwrap();
        let plot = city_data
            .territory
            .iter()
            .copied()
            .find(|plot| {
                query::can_place_district(
                    &sim.rules,
                    &sim.game,
                    city,
                    *plot,
                    DistrictKind::IndustrialZone,
                )
                .is_ok()
            })
            .unwrap();
        let zone = district(&mut sim.game, city, DistrictKind::IndustrialZone, &[], plot);
        sim.game.board.get_mut(plot).unwrap().district = Some(zone);
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: workshop.clone(),
            },
        )
        .unwrap();
    }

    let rival = PlayerId(1);
    let free_cities = sim
        .game
        .players
        .iter()
        .find_map(|(id, p)| (p.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap();
    for owner in [actor, rival] {
        let player = sim.game.players.get_mut(owner).unwrap();
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    let eureka_event = "Research boost: industrialization";
    for (city, expected_boosts) in [(first, 0), (second, 1)] {
        let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &workshop).unwrap();
        production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
        let report = sim.execute(actor, Command::EndTurn).unwrap();
        assert!(!report.events.iter().any(|event| event == eureka_event));
        sim.execute(rival, Command::EndTurn).unwrap();
        let report = sim.execute(free_cities, Command::EndTurn).unwrap();
        assert!(
            report
                .events
                .contains(&format!("City {} completed workshop", city.0))
        );
        let player = sim.game.players.get(actor).unwrap();
        assert_eq!(
            player.boosted_techs.contains("industrialization"),
            expected_boosts == 1,
        );
        assert_eq!(
            report
                .events
                .iter()
                .filter(|event| event.as_str() == eureka_event)
                .count(),
            expected_boosts,
        );
        if city == first {
            sim.execute(
                actor,
                Command::SetProduction {
                    city: first,
                    production: Production::Building("monument".into()),
                },
            )
            .unwrap();
        }
    }
}

#[test]
fn quest_border_claim_changes_stock_improvement_counts_without_dispatching_boosts() {
    use c6_sim::{
        Command, Simulator, city_economy,
        diplomacy::Quest,
        research::{ResearchKind, full_cost},
    };

    let rules = stock_ruleset();
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = game.active_player;
    let city_state = PlayerId(2);
    let mut opening = Simulator {
        rules: rules.into(),
        game,
    };
    opening
        .game
        .players
        .get_mut(actor)
        .unwrap()
        .met
        .insert(city_state);
    opening
        .game
        .players
        .get_mut(city_state)
        .unwrap()
        .met
        .insert(actor);
    let capital = city_state_opening::found_city_state_capital(&mut opening, city_state);
    let Simulator { rules, mut game } = opening;
    let city = game.cities.get(capital).unwrap();
    let mut territory = city.territory.iter().copied().filter(|p| *p != city.plot);
    let [capital_mine, pillaged] = std::array::from_fn(|_| territory.next().unwrap());
    let unassigned = game
        .board
        .ids()
        .find(|&p| {
            game.board.get(p).unwrap().owner.is_none()
                && game.board.distance(p, city.plot).unwrap() > 5
        })
        .unwrap();
    let fresh_claim = |game: &c6_sim::model::Game| {
        let mut preview = game.clone();
        city_economy::advance_borders(&rules, &mut preview, capital, 0);
        city_economy::next_border_tile(&rules, &preview, capital).unwrap()
    };
    let claimed = fresh_claim(&game);
    for plot in [capital_mine, pillaged, unassigned, claimed] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.improvement = Some(Improvement {
            kind: "mine".into(),
            pillaged: plot == pillaged,
        });
    }
    game.board.get_mut(unassigned).unwrap().owner = Some(city_state);
    assert_eq!(fresh_claim(&game), claimed);
    assert!(!has(&rules, &game, city_state, "apprenticeship", false));
    assert!(!has(&rules, &game, city_state, "craftsmanship", true));

    let skip = Command::SkipUnit {
        unit: game.players.get(actor).unwrap().units[0],
    };
    let mut no_claim = Simulator {
        rules: rules.clone(),
        game: game.clone(),
    };
    no_claim.execute(actor, skip.clone()).unwrap();
    let p = no_claim.game.players.get(city_state).unwrap();
    assert!(!p.boosted_techs.contains("apprenticeship"));
    assert!(!p.boosted_civics.contains("craftsmanship"));

    let masonry_cost = full_cost(&rules, &game, ResearchKind::Technology, "masonry").unwrap();
    let p = game.players.get_mut(actor).unwrap();
    p.technologies.insert("mining".into());
    p.research
        .investments
        .insert("masonry".into(), masonry_cost - 1);
    p.envoys.insert(city_state, 1);
    game.systems
        .diplomacy
        .first_meet_envoys
        .insert(city_state, actor);
    game.systems
        .diplomacy
        .city_states
        .get_mut(&city_state)
        .unwrap()
        .quests
        .insert(actor, Quest::BoostTechnology("masonry".into()));
    boosts::record(&mut game, actor, Event::Occurred(Historical::QuarryBuilt));
    assert!(!has(&rules, &game, actor, "masonry", false));

    let quarry = game
        .players
        .get(actor)
        .unwrap()
        .visible
        .iter()
        .copied()
        .find(|&plot| {
            plot != claimed
                && game.board.get(plot).unwrap().owner.is_none()
                && !game.units.iter().any(|(_, unit)| unit.plot == plot)
                && c6_sim::geography::natural_wonder_at(&game, plot).is_none()
        })
        .unwrap();
    let tile = game.board.get_mut(quarry).unwrap();
    tile.owner = Some(actor);
    tile.terrain = Terrain::Grassland;
    tile.feature = None;
    tile.resource = Some("stone".into());
    tile.improvement = None;
    let builder = place_improvement_worker(&mut game, actor, quarry, "builder");
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .get_mut(&quarry)
        .unwrap()
        .resource = Some("stone".into());

    let mut direct = game.clone();
    direct.board.get_mut(quarry).unwrap().improvement = Some(Improvement {
        kind: "quarry".into(),
        pillaged: false,
    });
    assert!(has(&rules, &direct, actor, "masonry", false));
    let mut publication = Simulator {
        rules: rules.clone(),
        game: direct.clone(),
    };
    let report = publication.execute(actor, skip).unwrap();
    assert!(
        !report
            .events
            .iter()
            .any(|event| event == "Research boost: masonry")
    );
    assert_eq!(publication.game.board.get(claimed).unwrap().owner, None);

    let actor_grants = boosts::apply(&rules, &mut direct, actor);
    assert!(actor_grants.iter().any(|b| b.key == "masonry"));
    assert_eq!(direct.board.get(claimed).unwrap().owner, Some(city_state));
    let city_state_grants = boosts::apply(&rules, &mut direct, city_state);
    assert_eq!(
        city_state_grants
            .iter()
            .map(|b| b.key.as_str())
            .collect::<Vec<_>>(),
        ["apprenticeship", "wheel", "craftsmanship"]
    );

    let mut sim = Simulator { rules, game };
    let report = sim
        .execute(
            actor,
            Command::ImproveTile {
                builder,
                plot: quarry,
                improvement: "quarry".into(),
            },
        )
        .unwrap();
    assert_eq!(sim.game.board.get(claimed).unwrap().owner, Some(city_state));
    let expected = [
        "Research boost: masonry",
        "Research boost: apprenticeship",
        "Research boost: craftsmanship",
        "Research boost: wheel",
        "Researched masonry",
    ];
    let resolution: Vec<_> = report
        .events
        .iter()
        .map(String::as_str)
        .filter(|event| expected.contains(event))
        .collect();
    assert_eq!(
        resolution,
        ["Research boost: masonry", "Researched masonry"]
    );
    assert!(has(
        &sim.rules,
        &sim.game,
        city_state,
        "apprenticeship",
        false
    ));
    assert!(has(
        &sim.rules,
        &sim.game,
        city_state,
        "craftsmanship",
        true
    ));
}
