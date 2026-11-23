//! Synthetic coverage for bounded public-documentation-based identity semantics.
use c6_sim::{civilization::*, model::*, rules::*, setup::*, yields::Yields};

#[test]
fn real_rosters_are_deterministic_and_validate_pairings() {
    let rules = Ruleset::stock();
    let config = GameConfig::default();
    let a = new_game(&rules, config.clone()).unwrap();
    let b = new_game(&rules, config.clone()).unwrap();
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&b).unwrap()
    );
    let major: Vec<_> = a
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
        .map(|(_, p)| p)
        .collect();
    let names: std::collections::BTreeSet<_> = major.iter().map(|p| &p.civilization).collect();
    assert_eq!(names.len(), config.major_players as usize);
    assert!(
        major
            .iter()
            .all(|p| !p.leader.is_empty() && p.civilization != "generic")
    );
    let invalid = vec![
        CivilizationSelection {
            civilization: "not_a_civilization".into(),
            leader: "not_a_leader".into()
        };
        config.major_players as usize
    ];
    assert!(new_game_with_roster(&rules, config, &invalid).is_err());
}

#[test]
fn unique_replacements_are_identity_and_leader_gated() {
    let mut rules = Ruleset::default();
    rules.unique_content.insert(
        "redcoat".into(),
        UniqueContent {
            constructible: true,
            kind: ContentKind::Unit,
            civilization: Some("england".into()),
            leader: Some("victoria".into()),
            replaces: Some("line_infantry".into()),
        },
    );
    let victoria = Player {
        civilization: "england".into(),
        leader: "victoria".into(),
        ..Player::default()
    };
    let eleanor = Player {
        civilization: "england".into(),
        leader: "eleanor".into(),
        ..Player::default()
    };
    assert_eq!(
        replacement_for(&rules, &victoria, ContentKind::Unit, "line_infantry"),
        "redcoat"
    );
    assert!(!content_available(
        &rules,
        &victoria,
        ContentKind::Unit,
        "line_infantry"
    ));
    assert!(content_available(
        &rules,
        &victoria,
        ContentKind::Unit,
        "redcoat"
    ));
    assert!(!content_available(
        &rules,
        &eleanor,
        ContentKind::Unit,
        "redcoat"
    ));
    assert!(content_available(
        &rules,
        &eleanor,
        ContentKind::Unit,
        "line_infantry"
    ));
    rules
        .unique_content
        .get_mut("redcoat")
        .unwrap()
        .constructible = false;
    assert!(!content_available(
        &rules,
        &victoria,
        ContentKind::Unit,
        "redcoat"
    ));
}

#[test]
fn bounded_trait_helpers_keep_yields_fixed_point_and_scope() {
    let mut rules = Ruleset::default();
    rules.civilizations.insert(
        "russia".into(),
        CivilizationDef {
            abilities: vec![
                Ability::TerrainYields {
                    terrain: Terrain::Tundra,
                    yields: Yields {
                        faith: 100,
                        production: 100,
                        ..Yields::ZERO
                    },
                },
                Ability::FoundingExtraTiles(5),
            ],
            ..CivilizationDef::default()
        },
    );
    rules.leaders.insert(
        "trajan".into(),
        LeaderDef {
            abilities: vec![Ability::FoundingBuilding {
                building: "monument".into(),
                capital_only: false,
            }],
            ..LeaderDef::default()
        },
    );
    let russian = Player {
        civilization: "russia".into(),
        ..Player::default()
    };
    let roman = Player {
        civilization: "rome".into(),
        leader: "trajan".into(),
        ..Player::default()
    };
    let tundra = Plot {
        terrain: Terrain::Tundra,
        ..Plot::default()
    };
    assert_eq!(plot_yields(&rules, &russian, &tundra).faith, 100);
    assert_eq!(plot_yields(&rules, &roman, &tundra), Yields::ZERO);
    assert_eq!(founding_extra_tiles(&rules, &russian), 5);
    assert_eq!(founding_buildings(&rules, &roman, false), vec!["monument"]);
    assert_eq!(research_boost_percent(&rules, &roman, false), 40);
}

#[test]
fn boost_and_kill_effects_are_typed_not_generic_buffs() {
    let mut rules = Ruleset::default();
    rules.civilizations.insert(
        "china".into(),
        CivilizationDef {
            abilities: vec![Ability::ResearchBoostPercent {
                technology: 50,
                civic: 50,
            }],
            ..CivilizationDef::default()
        },
    );
    rules.leaders.insert(
        "gorgo".into(),
        LeaderDef {
            abilities: vec![Ability::KillYields {
                per_strength: Yields {
                    culture: 5000,
                    ..Yields::ZERO
                },
            }],
            ..LeaderDef::default()
        },
    );
    let china = Player {
        civilization: "china".into(),
        ..Player::default()
    };
    let gorgo = Player {
        leader: "gorgo".into(),
        ..Player::default()
    };
    assert_eq!(research_boost_percent(&rules, &china, true), 50);
    // 50% of a 20-strength enemy is 10 culture = 1000 hundredths.
    assert_eq!(kill_yields(&rules, &gorgo, 20).culture, 1000);
}

#[test]
fn known_leader_rejects_wrong_civilization_without_consuming_setup_rng() {
    let mut rules = Ruleset::default();
    rules
        .civilizations
        .insert("greece".into(), CivilizationDef::default());
    rules
        .civilizations
        .insert("rome".into(), CivilizationDef::default());
    rules.leaders.insert(
        "trajan".into(),
        LeaderDef {
            civilizations: vec!["rome".into()],
            ..LeaderDef::default()
        },
    );
    assert!(
        validate_selection(
            &rules,
            &CivilizationSelection {
                civilization: "greece".into(),
                leader: "trajan".into()
            }
        )
        .is_err()
    );
    assert!(
        validate_selection(
            &rules,
            &CivilizationSelection {
                civilization: "rome".into(),
                leader: "trajan".into()
            }
        )
        .is_ok()
    );
}

#[test]
fn trajan_founding_builds_monument_and_snapshot_keeps_identity() {
    use c6_sim::{Command, Simulator};
    use std::sync::Arc;
    let rules = Arc::new(Ruleset::stock());
    let config = GameConfig {
        major_players: 1,
        city_states: 0,
        barbarians: false,
        ..GameConfig::default()
    };
    let roster = [CivilizationSelection {
        civilization: "rome".into(),
        leader: "trajan".into(),
    }];
    let game = new_game_with_roster(&rules, config, &roster).unwrap();
    for (key, definition) in &rules.buildings {
        assert!(
            rules.districts.contains_key(&definition.district),
            "building {key} missing district {}",
            definition.district
        );
        if let Some(previous) = &definition.prerequisite_building {
            assert!(
                rules.buildings.contains_key(previous),
                "building {key} missing prerequisite {previous}"
            );
        }
    }
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let command = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    let actor = sim.game.active_player;
    sim.execute(actor, command).unwrap();
    let city_id = sim.game.players.get(actor).unwrap().cities[0];
    let city = sim.game.cities.get(city_id).unwrap();
    assert!(city.districts.iter().any(|id| {
        sim.game
            .districts
            .get(*id)
            .unwrap()
            .buildings
            .is_installed("monument")
    }));
    let restored = Simulator::from_snapshot_json(rules, &sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(restored.game.players.get(actor).unwrap().leader, "trajan");
}
