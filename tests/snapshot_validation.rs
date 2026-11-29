use c6_sim::action_space::resolves;
use c6_sim::model::PolicyKind;
use c6_sim::model::UnitKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::modifier::recipient::{
    CityModifier::ProductionOrderPercent, Modifier as RecipientModifier, OrderProductionRate,
    ProductionOrderModifier, ProductionOrderSelector,
};
use c6_sim::production_rules::UnitSelector;
use c6_sim::research::membership::TechnologyId;
use c6_sim::{
    Simulator,
    engine::{Command, Error},
    ids::*,
    model::PlayerKind,
    modifier::{
        Condition, Effect, Modifier, Operation, RecipientKind, Rule, Target, Value as ModifierValue,
    },
    rules::UnitClass,
    setup::{GameConfig, new_game},
    validation::validate_game,
    yields::Yields,
};
use serde_json::Value;
use std::sync::Arc;

fn simulator() -> Simulator {
    let rules = Arc::new(c6_sim::content::stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            seed: 7,
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 1,
            barbarians: true,
            turn_limit: 20,
            ..GameConfig::default()
        },
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn simulator_with_city_state_capital() -> Simulator {
    let mut sim = simulator();
    let city_state = sim
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::CityState)
        .unwrap()
        .0;
    crate::city_state_opening::found_city_state_capital(&mut sim, city_state);
    sim
}

#[test]
fn snapshot_preserves_the_current_gameplay_stream() {
    let mut sim = simulator();
    sim.game.rng.gameplay.below(216);
    let mut snapshot: Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let fields: Vec<_> = snapshot
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(fields, ["format", "game", "rules_digest", "version"]);
    let game = &snapshot["game"];
    assert_eq!(game["seed"], 7);
    assert_eq!(
        game["rng"]["gameplay"]["native_state"],
        sim.game.rng.gameplay.state
    );
    assert_ne!(sim.game.rng.gameplay.state, sim.game.seed);
    let mut restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &snapshot.to_string()).unwrap();
    assert_eq!(sim.game.rng, restored.game.rng);
    for bound in [12, 1, 216, 5000] {
        assert_eq!(
            sim.game.rng.gameplay.below(bound),
            restored.game.rng.gameplay.below(bound)
        );
    }
    assert_eq!(sim.game.rng, restored.game.rng);

    snapshot["game"]["rng"]["gameplay"] = serde_json::json!({ "state": 42 });
    let mut legacy = Simulator::from_snapshot_json(sim.rules, &snapshot.to_string()).unwrap();
    assert_eq!(legacy.game.rng.gameplay.below(12), Some(1));
}

#[test]
fn snapshot_preserves_stock_great_person_point_keys() {
    use c6_sim::culture::Class;

    let sim = simulator();
    let mut snapshot: Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let path = "/game/players/slots/0/great_people_points";
    let authored = serde_json::json!({"scientist": 100, "writer": 0});
    *snapshot.pointer_mut(path).unwrap() = authored.clone();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot.to_string()).unwrap();
    let points = &restored
        .game
        .players
        .get(PlayerId(0))
        .unwrap()
        .great_people_points;
    assert_eq!(points.get_class(Class::Writer), Some(&0));
    assert_eq!(points[Class::Scientist], 100);
    let saved: Value = serde_json::from_str(&restored.snapshot_json().unwrap()).unwrap();
    assert_eq!(saved.pointer(path), Some(&authored));

    for key in ["scientist", "writer"] {
        let mut malformed = snapshot.clone();
        malformed.pointer_mut(path).unwrap()[key] = (-1).into();
        let result = Simulator::from_snapshot_json(sim.rules.clone(), &malformed.to_string());
        assert!(matches!(
            result,
            Err(Error::Snapshot(message)) if message.contains("negative player progress or stock")
        ));
    }
}

#[test]
fn snapshot_preserves_explicit_river_order_and_rebuilds_the_selected_rivers_history() {
    use c6_sim::environment::{resolve_river_flood, river_flood_count};

    let sim = simulator();
    let mut legacy: Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let board = legacy["game"]["board"].as_object_mut().unwrap();
    assert!(board.remove("rivers").is_some());
    assert!(board.remove("river_registrations").is_some());
    legacy["game"]["systems"]["geography"]
        .as_object_mut()
        .unwrap()
        .remove("river_names");
    let mut legacy_loaded =
        Simulator::from_snapshot_json(sim.rules.clone(), &legacy.to_string()).unwrap();
    assert_eq!(
        legacy_loaded.game.board.river_edges,
        sim.game.board.river_edges
    );

    let (plot, across) = legacy_loaded
        .game
        .board
        .river_edges
        .iter()
        .flat_map(|&(a, b)| [(a, b), (b, a)])
        .find(|&(bank, _)| {
            legacy_loaded.game.board.get(bank).unwrap().feature
                == Some(c6_sim::model::Feature::Floodplains)
        })
        .unwrap();
    let first = RiverId(18);
    let second = RiverId(5);
    let board = &mut legacy_loaded.game.board;
    assert!(board.register_river(first));
    assert!(board.set_river_id(plot, across, second));
    assert!(board.set_river_floodplains(first, [plot]));
    assert!(board.set_river_floodplains(second, [plot]));
    assert!(resolve_river_flood(
        &sim.rules,
        &mut legacy_loaded.game,
        second,
        plot,
        1
    ));
    let saved = legacy_loaded.snapshot_json().unwrap();
    let mut without_history: Value = serde_json::from_str(&saved).unwrap();
    assert!(
        without_history["game"]["systems"]["environment"]
            .as_object_mut()
            .unwrap()
            .remove("explicit_river_flood_history")
            .is_some()
    );
    let rebuilt = Simulator::from_snapshot_json(sim.rules, &without_history.to_string()).unwrap();
    assert_eq!(rebuilt.game.board.river_ids_at(plot), [second]);
    assert_eq!(rebuilt.game.board.first_floodplain_river(plot), Some(first));
    assert_eq!(river_flood_count(&rebuilt.game, first), 0);
    assert_eq!(river_flood_count(&rebuilt.game, second), 1);
    assert_eq!(rebuilt.snapshot_json().unwrap(), saved);
}

struct SnapshotFixture {
    rules: Arc<c6_sim::rules::Ruleset>,
    valid: Value,
}

impl SnapshotFixture {
    fn new() -> Self {
        let sim = simulator_with_city_state_capital();
        Self {
            valid: serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap(),
            rules: sim.rules,
        }
    }

    #[track_caller]
    fn reject(&self, change: impl FnOnce(&mut Value)) -> Error {
        let mut value = self.valid.clone();
        change(&mut value);
        let json = value.to_string();
        let result =
            std::panic::catch_unwind(|| Simulator::from_snapshot_json(self.rules.clone(), &json));
        match result.expect("malformed import panicked") {
            Err(error) => error,
            Ok(_) => panic!("malformed snapshot was accepted"),
        }
    }
}

#[test]
fn snapshot_rejects_invalid_lysefjord_visit_keys() {
    let sim = simulator();
    let unit = sim.game.units.ids().next().unwrap();
    let fixture = SnapshotFixture {
        valid: serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap(),
        rules: sim.rules,
    };
    for (key, expected) in [
        ("0:invented_ship", "unknown unit invented_ship"),
        ("00:galley", "invalid Lysefjord visit"),
        ("galley", "invalid Lysefjord visit"),
        ("4294967295:galley", "invalid Lysefjord visit wonder"),
    ] {
        let error = fixture.reject(|snapshot| {
            snapshot["game"]["systems"]["geography"]["fjord_visits"][unit.0.to_string()] =
                serde_json::json!([key]);
        });
        assert!(matches!(error, Error::Snapshot(reason) if reason.contains(expected)));
    }
}

#[test]
fn malformed_board_and_schema_rejected_without_panicking() {
    let fixture = SnapshotFixture::new();
    fixture.reject(|v| v["game"]["board"]["width"] = 0.into());
    fixture.reject(|v| v["game"]["board"]["height"] = 0.into());
    fixture.reject(|v| v["game"]["board"]["width"] = u32::MAX.into());
    fixture.reject(|v| {
        v["game"]["board"]["plots"].as_array_mut().unwrap().pop();
    });
    fixture.reject(|v| v["game"]["schema_version"] = 0.into());
    fixture.reject(|v| v["game"]["schema_version"] = 1.into());
    fixture.reject(|v| v["version"] = 60.into());
    let previous_schema = c6_sim::engine::SNAPSHOT_VERSION - 1;
    assert!(matches!(
        fixture.reject(|v| v["version"] = previous_schema.into()),
        Error::Snapshot(_)
    ));
    assert!(matches!(
        fixture.reject(|v| v["game"]["schema_version"] = previous_schema.into()),
        Error::Snapshot(_)
    ));
    fixture.reject(|v| v["rules_digest"] = "invalid".into());
    fixture.reject(|v| v["game"]["board"]["river_edges"] = serde_json::json!([[1, 0]]));
    fixture.reject(|v| v["game"]["board"]["river_edges"] = serde_json::json!([[0, 300]]));
    fixture.reject(|v| {
        let p = &mut v["game"]["board"]["plots"][0]["river"];
        *p = (!p.as_bool().unwrap()).into();
    });
}

#[test]
fn malformed_explicit_river_registrations_are_rejected() {
    let fixture = SnapshotFixture::new();
    fixture.reject(|v| {
        v["game"]["board"]["rivers"][0][1] = serde_json::json!([0, 0]);
    });
    fixture.reject(|v| {
        let board = &mut v["game"]["board"];
        board["rivers"] = serde_json::json!([[3, []], [3, []]]);
    });
    fixture.reject(|v| {
        let board = &mut v["game"]["board"];
        board["rivers"] = serde_json::json!([[3, [999999]]]);
    });
    fixture.reject(|v| {
        let board = &mut v["game"]["board"];
        let edge = board["river_edges"][0].clone();
        board["rivers"] = serde_json::json!([[3, []]]);
        board["river_registrations"] = serde_json::json!([[edge, 3], [edge, 3]]);
    });
    fixture.reject(|v| {
        let board = &mut v["game"]["board"];
        let edge = board["river_edges"][0].clone();
        board["river_registrations"] = serde_json::json!([[edge, 3]]);
    });
    fixture.reject(|v| {
        let board = &mut v["game"]["board"];
        board["rivers"] = serde_json::json!([[3, []]]);
        board["river_registrations"] = serde_json::json!([[[0, 999999], 3]]);
    });
}

#[test]
fn malformed_membership_and_dangling_references_rejected() {
    let fixture = SnapshotFixture::new();
    fixture.reject(|v| v["game"]["active_player"] = 999.into());
    fixture.reject(|v| v["game"]["players"]["slots"][0]["alive"] = false.into());
    fixture.reject(|v| v["game"]["players"]["slots"][0]["units"] = serde_json::json!([0, 0, 1]));
    fixture.reject(|v| v["game"]["players"]["slots"][0]["units"] = serde_json::json!([0]));
    fixture.reject(|v| v["game"]["units"]["slots"][0]["plot"] = 999999.into());
    fixture.reject(|v| v["game"]["units"]["slots"][0]["owner"] = 999.into());
    fixture.reject(|v| {
        v["game"]["systems"]["ordinary_content"]["builder_charged_units"] =
            serde_json::json!({"pyramids": [999999]});
    });
    fixture.reject(|v| {
        v["game"]["systems"]["ordinary_content"]["builder_charged_units"] =
            serde_json::json!({"stonehenge": [0]});
    });
    fixture.reject(|v| v["game"]["units"]["slots"][0]["kind"] = "unknown".into());
    fixture.reject(|v| v["game"]["units"]["slots"][0]["hp"] = (-1).into());
    fixture.reject(|v| v["game"]["cities"]["slots"][0]["districts"] = serde_json::json!([]));
    fixture.reject(|v| v["game"]["cities"]["slots"][0]["territory"] = serde_json::json!([]));
    fixture
        .reject(|v| v["game"]["cities"]["slots"][0]["worked_plots"] = serde_json::json!([999999]));
    fixture.reject(|v| {
        v["game"]["cities"]["slots"][0]["production"] = serde_json::json!({"Building":"unknown"})
    });
    fixture.reject(|v| v["game"]["districts"]["slots"][0]["city"] = 999.into());
    fixture.reject(|v| v["game"]["players"]["slots"][0]["research"]["selected"] = "unknown".into());
    fixture.reject(|v| v["game"]["players"]["slots"][0]["research"]["selected"] = "writing".into());
    fixture.reject(|v| {
        v["game"]["players"]["slots"][0]["research"]["overflow"] =
            serde_json::json!({"units": i64::MAX});
    });
    fixture.reject(|v| {
        v["game"]["players"]["slots"][0]["research"]["additional_completions"] = 1.into()
    });
    fixture.reject(|v| {
        v["game"]["players"]["slots"][0]["boosted_civics"] = serde_json::json!(["unknown_civic"])
    });
    fixture.reject(|v| {
        v["game"]["players"]["slots"][0]["research"]["investments"] =
            serde_json::json!({"pottery": 0})
    });
    fixture.reject(|v| {
        let player = &mut v["game"]["players"]["slots"][0];
        player["technologies"] = serde_json::json!(["pottery"]);
        player["research"]["investments"] = serde_json::json!({"pottery": 1});
    });
    fixture.reject(|v| v["version"] = 8.into());
    fixture
        .reject(|v| v["game"]["districts"]["slots"][0]["buildings"]["unknown"] = "Pillaged".into());
    fixture
        .reject(|v| v["game"]["districts"]["slots"][0]["buildings"]["library"] = "Pillaged".into());
    fixture.reject(|v| v["game"]["players"]["slots"][0]["religion"] = 999.into());
    fixture.reject(|v| v["game"]["players"]["slots"][0]["visible"] = serde_json::json!([999999]));
    fixture.reject(|v| v["game"]["phase"] = "Finished".into());
    fixture.reject(|v| {
        v["game"]["systems"]["pending_captures"] =
            serde_json::json!({"999":{"captor":0,"previous_owner":1}})
    });
}

#[test]
fn generated_and_executed_states_roundtrip() {
    let mut sim = simulator();
    for _ in 0..80 {
        validate_game(&sim.rules, &sim.game).unwrap();
        sim = Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap())
            .unwrap();
        let view = sim.player_view().unwrap();
        let priority = |c: &Command| match c {
            Command::FoundCity { .. } => 0,
            _ if view.obligations().iter().any(|need| resolves(need, c)) => 1,
            Command::EndTurn => 3,
            _ => 10,
        };
        let command = view
            .action_space()
            .unwrap()
            .representative_commands()
            .into_iter()
            .min_by_key(|c| priority(c));
        if let Some(c) = command {
            sim.execute(view.player(), c).unwrap();
        } else {
            break;
        }
    }
    validate_game(&sim.rules, &sim.game).unwrap();
    assert!(!sim.game.cities.is_empty());
    assert!(sim.game.turn > 1);
}

#[test]
fn stores_ownership_and_stale_memories_are_distinct() {
    let mut sim = simulator();
    let unit = UnitId(0);
    let plot = sim.game.units.get(unit).unwrap().plot;
    // Frozen knowledge deliberately keeps an old reference while live state changes.
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .known_plots
        .get_mut(&plot)
        .unwrap()
        .city = Some(CityId(999));
    validate_game(&sim.rules, &sim.game).unwrap();
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .retain(|id| *id != unit);
    assert!(validate_game(&sim.rules, &sim.game).is_err());
}

#[test]
fn invalid_rules_fail_at_constructor_boundary() {
    let sim = simulator();
    let mut rules = (*sim.rules).clone();
    rules.units.remove(UnitKind::Settler);
    assert!(Simulator::new(Arc::new(rules), sim.game.clone()).is_err());
    let mut rules = (*sim.rules).clone();
    rules.policies.remove(PolicyKind::TwilightValor);
    rules
        .policies
        .get_mut(PolicyKind::Colonization)
        .unwrap()
        .eligibility
        .obsolete_by = vec![PolicyKind::TwilightValor];
    assert!(
        Simulator::new(Arc::new(rules), sim.game.clone())
            .err()
            .is_some_and(|error| error.to_string().contains("invalid policy eligibility"))
    );
    let mut rules = (*sim.rules).clone();
    rules
        .policies
        .get_mut(PolicyKind::Colonization)
        .unwrap()
        .modifiers = vec![RecipientModifier::City(ProductionOrderPercent(
        ProductionOrderModifier {
            conditions: Vec::new(),
            selector: ProductionOrderSelector::Units(UnitSelector::Key(UnitKind::GreatScientist)),
            rate: OrderProductionRate(50),
        },
    ))];
    assert!(
        Simulator::new(Arc::new(rules), sim.game.clone())
            .err()
            .is_some_and(|error| error
                .to_string()
                .contains("invalid or unsupported recipient modifier"))
    );
    let mut rules = (*sim.rules).clone();
    rules.buildings.values_mut().next().unwrap().district = DistrictKind::Aqueduct;
    rules.districts.remove(DistrictKind::Aqueduct);
    assert!(Simulator::new(Arc::new(rules), sim.game).is_err());
}

#[test]
fn legacy_modifier_admission_preserves_supported_effects_and_item_conditions() {
    let sim = simulator_with_city_state_capital();
    let mut rules = (*sim.rules).clone();
    let mut game = sim.game;
    let modifier = |target, condition, effect| Modifier {
        target,
        condition,
        effect,
    };
    rules
        .governments
        .get_mut(c6_sim::model::GovernmentKind::Chiefdom)
        .unwrap()
        .modifiers = vec![
        modifier(Target::Player, Condition::Always, Effect::TradeCapacity(-1)),
        modifier(
            Target::Player,
            Condition::HasTechnology(TechnologyId::Pottery),
            Effect::YieldPercent(Yields {
                science: -20,
                ..Yields::ZERO
            }),
        ),
        modifier(
            Target::Player,
            Condition::Always,
            Effect::YieldPercent(Yields::ZERO),
        ),
        modifier(
            Target::City,
            Condition::Always,
            Effect::FlatYields(Yields::ZERO),
        ),
        modifier(
            Target::City,
            Condition::Always,
            Effect::YieldPercent(Yields {
                gold: 20,
                culture: 10,
                ..Yields::ZERO
            }),
        ),
        modifier(Target::City, Condition::Always, Effect::Amenities(2)),
        modifier(
            Target::City,
            Condition::PopulationAtLeast(3),
            Effect::Housing(3),
        ),
        modifier(
            Target::City,
            Condition::Capital,
            Effect::ProductionPercent(10),
        ),
        modifier(
            Target::City,
            Condition::UnitClass(UnitClass::Melee.into()),
            Effect::ProductionPercent(20),
        ),
        modifier(
            Target::City,
            Condition::District(DistrictKind::Campus),
            Effect::ProductionPercent(30),
        ),
    ];
    use c6_sim::modifier::recipient::{
        Adjustment, DistrictCondition, DistrictModifier, Modifier as RecipientModifier,
    };
    use c6_sim::rules::DistrictFamily;
    let adjustment = Adjustment {
        conditions: vec![DistrictCondition::Family(DistrictFamily::Campus)],
        value: 25,
    };
    rules
        .policies
        .get_mut(PolicyKind::Colonization)
        .unwrap()
        .modifiers = vec![RecipientModifier::District(
        DistrictModifier::AdjacencyPercent(adjustment.clone()),
    )];
    game.cities
        .iter_mut()
        .next()
        .unwrap()
        .1
        .district_adjacency_modifiers
        .push(adjustment.clone());
    rules
        .wonders
        .get_mut(WonderKind::Pyramids)
        .unwrap()
        .modifier_rules
        .push(Rule {
            recipient: RecipientKind::Plot,
            conditions: vec![],
            operations: vec![Operation::Add(ModifierValue::Food(100))],
        });
    game.cities.iter_mut().next().unwrap().1.modifiers.extend([
        modifier(Target::Unit, Condition::AtWar, Effect::CombatStrength(5)),
        modifier(Target::Unit, Condition::Always, Effect::Movement(1)),
        modifier(
            Target::Unit,
            Condition::UnitClass(UnitClass::Religious.into()),
            Effect::ReligiousStrength(5),
        ),
        modifier(
            Target::Unit,
            serde_json::from_value(serde_json::json!({ "UnitClass": "legacy_unknown" })).unwrap(),
            Effect::CombatStrength(50),
        ),
    ]);

    let admitted = Simulator::new(Arc::new(rules), game).unwrap();
    let snapshot = admitted.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(admitted.rules, &snapshot).unwrap();
    let city = restored.game.cities.iter().next().unwrap().1;
    assert_eq!(city.district_adjacency_modifiers, vec![adjustment]);
    assert_eq!(
        serde_json::to_value(&city.modifiers.last().unwrap().condition).unwrap(),
        serde_json::json!({ "UnitClass": "legacy_unknown" })
    );
}

fn modifier_admission_error(result: Result<Simulator, Error>) -> String {
    let Err(Error::Snapshot(error)) = result else {
        panic!("expected a modifier admission error");
    };
    error
}

#[test]
fn unsupported_legacy_modifier_definitions_report_their_source_and_supported_scope() {
    let sim = simulator();
    for (target, effect, guidance) in [
        (
            Target::Plot,
            Effect::FlatYields(Yields::ZERO),
            "RecipientKind::Plot",
        ),
        (
            Target::Player,
            Effect::YieldPercent(Yields {
                gold: 15,
                ..Yields::ZERO
            }),
            "recurring Science only",
        ),
        (
            Target::Player,
            Effect::YieldPercent(Yields {
                science: 10,
                gold: 15,
                ..Yields::ZERO
            }),
            "recurring Science only",
        ),
    ] {
        let mut rules = (*sim.rules).clone();
        rules
            .wonders
            .get_mut(WonderKind::Pyramids)
            .unwrap()
            .modifiers = vec![Modifier {
            target,
            condition: Condition::Always,
            effect,
        }];
        let error = modifier_admission_error(Simulator::new(Arc::new(rules), sim.game.clone()));
        assert!(
            error.contains("wonder \"pyramids\" modifier [0]"),
            "{error}"
        );
        assert!(error.contains(guidance), "{error}");
    }
}

#[test]
fn unsupported_legacy_modifiers_in_state_fail_construction_and_snapshot_import() {
    let sim = simulator_with_city_state_capital();
    let (city, _) = sim.game.cities.iter().next().unwrap();
    let modifier = Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::ReligiousStrength(20),
    };
    let mut game = sim.game.clone();
    game.cities.get_mut(city).unwrap().modifiers = vec![modifier.clone()];
    let expected = format!(
        "city {} modifier [0]: unsupported legacy modifier target City with effect ReligiousStrength",
        city.0
    );
    let error = modifier_admission_error(Simulator::new(Arc::clone(&sim.rules), game));
    assert!(error.contains(&expected), "{error}");

    let mut snapshot: Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    snapshot["game"]["cities"]["slots"][city.index()]["modifiers"] = serde_json::json!([modifier]);
    let error = modifier_admission_error(Simulator::from_snapshot_json(
        sim.rules,
        &snapshot.to_string(),
    ));
    assert!(error.contains(&expected), "{error}");
}

#[test]
fn placed_wonders_require_consistent_unique_city_links() {
    let mut sim = simulator_with_city_state_capital();
    let (city_id, city) = sim.game.cities.iter().next().unwrap();
    let plot = *city.territory.iter().find(|&&p| p != city.plot).unwrap();
    let other = *city
        .territory
        .iter()
        .find(|&&p| p != plot && p != city.plot)
        .unwrap();
    let kind = sim.rules.wonders.keys().next().unwrap().clone();
    sim.game.board.get_mut(plot).unwrap().wonder = Some(kind);
    sim.game.world.wonders.insert(kind, city_id);
    validate_game(&sim.rules, &sim.game).unwrap();
    let json = sim.snapshot_json().unwrap();
    Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();

    // A remembered wonder can outlive its old owner and live world reference.
    let player = sim.game.active_player;
    let mut memory = sim.game.board.get(plot).unwrap().clone();
    memory.owner = Some(PlayerId(999));
    sim.game
        .players
        .get_mut(player)
        .unwrap()
        .known_plots
        .insert(plot, memory);
    validate_game(&sim.rules, &sim.game).unwrap();

    let mut game = sim.game.clone();
    game.board.get_mut(plot).unwrap().wonder = None;
    game.world.wonders.remove(&kind);
    validate_game(&sim.rules, &game).unwrap();

    let mut game = sim.game.clone();
    game.board.get_mut(other).unwrap().wonder = Some(kind);
    assert!(validate_game(&sim.rules, &game).is_err());
    let mut game = sim.game.clone();
    game.world.wonders.remove(&kind);
    assert!(validate_game(&sim.rules, &game).is_err());
    let mut game = sim.game.clone();
    game.board.get_mut(plot).unwrap().wonder = None;
    assert!(validate_game(&sim.rules, &game).is_err());
    let mut game = sim.game.clone();
    game.world.wonders.insert(kind, CityId(999));
    assert!(validate_game(&sim.rules, &game).is_err());
    let mut game = sim.game.clone();
    game.board.get_mut(plot).unwrap().owner = Some(PlayerId(0));
    assert!(validate_game(&sim.rules, &game).is_err());
    let game = sim.game.clone();
    let mut invalid = serde_json::to_value(game.board.get(plot).unwrap()).unwrap();
    invalid["wonder"] = serde_json::json!("unknown");
    assert!(serde_json::from_value::<c6_sim::model::Plot>(invalid).is_err());
    let mut invalid = serde_json::to_value(game.board.get(plot).unwrap()).unwrap();
    invalid["wonder"] = serde_json::Value::Null;
    invalid["improvement"] = serde_json::json!({
        "kind": format!("wonder:{kind}"),
        "pillaged": false,
    });
    assert!(serde_json::from_value::<c6_sim::model::Plot>(invalid).is_err());
}

#[test]
fn no_surviving_major_is_a_terminal_snapshot_without_a_winner() {
    use c6_sim::model::{Phase, PlayerKind};
    let mut sim = simulator();
    let majors: Vec<_> = sim
        .game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
        .map(|(id, _)| id)
        .collect();
    for id in majors {
        let units = std::mem::take(&mut sim.game.players.get_mut(id).unwrap().units);
        for unit in units {
            sim.game.units.remove(unit);
            // This fixture removes records directly instead of executing a unit death.
            sim.game.systems.geography.unit_gifts.remove(&unit);
            sim.game.systems.geography.fjord_visits.remove(&unit);
        }
        sim.game.players.get_mut(id).unwrap().alive = false;
    }
    sim.game.active_player = sim
        .game
        .players
        .iter()
        .find(|(_, p)| p.alive)
        .map(|(id, _)| id)
        .unwrap();
    assert!(validate_game(&sim.rules, &sim.game).is_err());
    sim.game.phase = Phase::Finished;
    validate_game(&sim.rules, &sim.game).unwrap();
    let restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(restored.game.phase, Phase::Finished);
    assert!(restored.game.world.winner.is_none());
    assert!(matches!(restored.player_view(), Err(Error::GameOver)));

    sim.game.players.get_mut(PlayerId(0)).unwrap().alive = true;
    assert!(validate_game(&sim.rules, &sim.game).is_err());
}
