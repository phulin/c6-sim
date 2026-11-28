//! Synthetic coverage for bounded public-documentation-based identity semantics.
use c6_sim::{civilization::*, model::*, rules::*, yields::Yields};

#[test]
fn boost_and_kill_effects_are_typed_not_generic_buffs() {
    let mut rules = Ruleset::default();
    rules.civilizations.insert(
        CivilizationKind::China,
        CivilizationDef {
            abilities: vec![Ability::ResearchBoostPercent {
                technology: 50,
                civic: 50,
            }],
            ..CivilizationDef::default()
        },
    );
    rules.leaders.insert(
        LeaderKind::Gorgo,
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
        civilization: Some(PlayerCivilization::Major(CivilizationKind::China)),
        ..Player::default()
    };
    let gorgo = Player {
        leader: Some(LeaderKind::Gorgo),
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
        .insert(CivilizationKind::Greece, CivilizationDef::default());
    rules
        .civilizations
        .insert(CivilizationKind::Rome, CivilizationDef::default());
    rules.leaders.insert(
        LeaderKind::Trajan,
        LeaderDef {
            civilizations: vec![CivilizationKind::Rome],
            ..LeaderDef::default()
        },
    );
    assert!(
        validate_selection(
            &rules,
            &CivilizationSelection {
                civilization: CivilizationKind::Greece,
                leader: LeaderKind::Trajan
            }
        )
        .is_err()
    );
    assert!(
        validate_selection(
            &rules,
            &CivilizationSelection {
                civilization: CivilizationKind::Rome,
                leader: LeaderKind::Trajan
            }
        )
        .is_ok()
    );
}
