//! Government return, Anarchy settlement, and snapshot compatibility.
use c6_sim::model::DistrictKind;
use c6_sim::{
    Command, Simulator, engine,
    government::{self, GovernmentPhase},
    ids::*,
    model::*,
    modifier::{Condition, Effect, Modifier, Target},
    ordinary_content, production, query,
    research::{self, ResearchKind},
    rules::{GovernmentDef, ProjectDef, Ruleset},
    setup::{GameConfig, new_game},
    yields::Yields,
};
use std::sync::Arc;

fn fixture() -> (Simulator, CityId) {
    fixture_with_rules(Ruleset::stock())
}

fn fixture_with_rules(mut r: Ruleset) -> (Simulator, CityId) {
    r.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    r.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
    r.governments
        .insert("test_a".into(), GovernmentDef::default());
    r.governments
        .insert("test_b".into(), GovernmentDef::default());
    r.projects.insert(
        "test_project".into(),
        ProjectDef {
            cost: 1_000_000,
            ..Default::default()
        },
    );
    let g = new_game(
        &r,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut s = Simulator::new(Arc::new(r), g).unwrap();
    let actor = s.game.active_player;
    let cmd = s
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    s.execute(actor, cmd).unwrap();
    let city = s.game.players.get(actor).unwrap().cities[0];
    for (_, p) in s.game.players.iter_mut() {
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
        p.gold.set_cents(1_000_000);
    }
    s.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Project("test_project".into()),
        },
    )
    .unwrap();
    (s, city)
}
fn adopt(s: &mut Simulator, key: &str) {
    // Fixture adoptions build the comparison state without settling a world turn.
    let player = s.game.players.get_mut(s.game.active_player).unwrap();
    player.free_configuration = true;
    player.last_government_adoption_turn = None;
    s.execute(
        s.game.active_player,
        Command::SetGovernment {
            government: key.into(),
        },
    )
    .unwrap();
}
fn end(s: &mut Simulator) {
    s.execute(s.game.active_player, Command::EndTurn).unwrap();
    crate::end_free_cities_turn_if_active(s);
}
fn phase(s: &Simulator) -> &GovernmentPhase {
    &s.game.players.get(PlayerId(0)).unwrap().government_phase
}
fn return_chiefdom(s: &mut Simulator) {
    adopt(s, "test_a");
    adopt(s, "chiefdom");
}

#[test]
fn stock_repeated_returns_always_end_three_turns_later() {
    for speed in [50, 67, 100, 150, 300] {
        let (mut s, _) = fixture();
        s.game.systems.environment.speed_percent = speed;
        assert_eq!(
            s.game.players.get(PlayerId(0)).unwrap().government_history["chiefdom"],
            1
        );
        adopt(&mut s, "test_a");
        adopt(&mut s, "test_b");
        assert_eq!(phase(&s), &GovernmentPhase::Stable);
        for destination in ["test_a", "test_b", "test_a", "test_b", "test_a"] {
            adopt(&mut s, destination);
            let end_turn = s.game.turn + 3;
            let anarchy = GovernmentPhase::StockAnarchy { end_turn };
            assert_eq!(phase(&s), &anarchy);
            let before = serde_json::to_string(&s.game).unwrap();
            for command in [
                Command::SetGovernment {
                    government: "test_b".into(),
                },
                Command::SetGovernment {
                    government: "test_a".into(),
                },
                Command::SetPolicies { policies: vec![] },
            ] {
                assert!(s.execute(PlayerId(0), command).is_err());
                assert_eq!(before, serde_json::to_string(&s.game).unwrap());
            }
            while s.game.turn < end_turn {
                assert_eq!(phase(&s), &anarchy);
                end(&mut s);
                assert_eq!(phase(&s), &anarchy);
                assert_eq!(s.game.active_player, PlayerId(1));
                end(&mut s);
            }
            assert_eq!(phase(&s), &GovernmentPhase::Stable);
        }
        assert_eq!(
            s.game.players.get(PlayerId(0)).unwrap().government_history["test_a"],
            4
        );
    }
}

#[test]
fn authored_repeated_returns_keep_the_owner_settlement_countdown() {
    let mut rules = Ruleset::stock();
    rules.id = "authored-anarchy".into();
    let (mut s, _) = fixture_with_rules(rules);
    adopt(&mut s, "test_a");
    adopt(&mut s, "test_b");
    for (destination, duration) in [("test_a", 3), ("test_b", 3), ("test_a", 4)] {
        adopt(&mut s, destination);
        for remaining_owner_settlements in (1..=duration).rev() {
            let expected = GovernmentPhase::Anarchy {
                remaining_owner_settlements,
            };
            assert_eq!(phase(&s), &expected);
            end(&mut s);
            assert_eq!(phase(&s), &expected);
            end(&mut s);
        }
        assert_eq!(phase(&s), &GovernmentPhase::Stable);
    }
    assert_eq!(government::return_duration(u32::MAX), u32::MAX);
}

#[test]
fn stock_anarchy_is_still_active_on_its_end_turn_before_the_owners_activation() {
    let (mut s, _) = fixture();
    end(&mut s);
    let owner = s.game.active_player;
    assert_eq!(owner, PlayerId(1));
    return_chiefdom(&mut s);
    let end_turn = s.game.turn + 3;
    end(&mut s);
    while s.game.turn < end_turn {
        end(&mut s);
        end(&mut s);
    }
    let player = s.game.players.get(owner).unwrap();
    assert_eq!(s.game.active_player, PlayerId(0));
    assert_eq!(
        player.government_phase,
        GovernmentPhase::StockAnarchy { end_turn }
    );
    assert!(player.in_anarchy());
    assert_eq!(player.active_government(), None);

    let mut s =
        Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    end(&mut s);
    let player = s.game.players.get(owner).unwrap();
    assert_eq!(s.game.active_player, owner);
    assert_eq!(s.game.turn, end_turn);
    assert_eq!(player.government_phase, GovernmentPhase::Stable);
    assert_eq!(player.active_government(), Some("chiefdom"));
}

#[test]
fn stock_expiry_restores_culture_faith_and_city_production_before_science_and_gold() {
    for legacy in [false, true] {
        check_stock_expiry(legacy);
    }
}

fn check_stock_expiry(legacy: bool) {
    let mut rules = Ruleset::stock();
    // Rough Rider leaves the starting city's Culture independent of tile Appeal.
    rules
        .civilizations
        .get_mut("america")
        .unwrap()
        .default_leader = "rough_rider_teddy".into();
    rules
        .governments
        .get_mut("chiefdom")
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::FlatYields(Yields {
                culture: 100,
                faith: 200,
                production: 300,
                ..Yields::ZERO
            }),
        });
    let (mut s, city) = fixture_with_rules(rules);
    let actor = PlayerId(0);
    let initial = query::city_yields(&s.rules, &s.game, city);
    assert!(
        initial.food > 0
            && initial.production > 0
            && initial.gold > 0
            && initial.science > 0
            && initial.culture > 0
            && initial.faith > 0
    );
    return_chiefdom(&mut s);
    let expiry_turn = s.game.turn + 3;
    if legacy {
        s.game.players.get_mut(actor).unwrap().government_phase = GovernmentPhase::Anarchy {
            remaining_owner_settlements: 3,
        };
        s = Simulator::from_snapshot_json(s.rules.clone(), &s.snapshot_json().unwrap()).unwrap();
    }
    let view = s.player_view().unwrap();
    let (gold, faith) = (view.gold(), view.faith());
    let p = s.game.players.get(actor).unwrap();
    let science_before = serde_json::to_string(&p.research).unwrap();
    let culture_before = p.civic_research.investments.clone();
    let border_culture_q8 = |s: &Simulator| {
        s.game
            .systems
            .city_economy
            .cities
            .get(&city)
            .map_or(0, |economy| economy.border_culture.raw_q8())
    };
    let mut expected_border_q8 = 0;
    let mut previous_progress = production::progress(&s.game, city);
    let mut suppressed_production = 0;
    for settlement_turn in (s.game.turn + 1)..=expiry_turn {
        let y = query::city_yields(&s.rules, &s.game, city);
        assert_eq!((y.gold, y.science, y.culture, y.faith), (0, 0, 0, 0));
        assert!(y.food > 0 && y.production > 0);
        assert!(
            s.player_view()
                .unwrap()
                .obligations()
                .iter()
                .all(|o| !matches!(o, engine::Obligation::PolicyLoadout))
        );
        assert!(
            !s.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .representative_commands()
                .iter()
                .any(|c| matches!(
                    c,
                    Command::SetGovernment { .. } | Command::SetPolicies { .. }
                ))
        );
        end(&mut s);
        assert!(s.game.players.get(actor).unwrap().in_anarchy());
        let frozen = query::city_yields(&s.rules, &s.game, city);
        assert_eq!(
            (frozen.gold, frozen.science, frozen.culture, frozen.faith),
            (0, 0, 0, 0)
        );
        assert_eq!(border_culture_q8(&s), expected_border_q8);
        end(&mut s);
        assert_eq!(s.game.turn, settlement_turn);
        let expired = settlement_turn == expiry_turn;
        assert_eq!(s.game.players.get(actor).unwrap().in_anarchy(), !expired);
        // The Palace grants 1 Culture and each citizen contributes 0.3. Chiefdom
        // adds another 1 Culture on expiry. The total stays below the first claim.
        let population = i64::from(s.game.cities.get(city).unwrap().population);
        expected_border_q8 += 256 + population * 30 * 256 / 100 + i64::from(expired) * 256;
        assert_eq!(border_culture_q8(&s), expected_border_q8);
        let progress = production::progress(&s.game, city);
        if !expired {
            let p = s.game.players.get(actor).unwrap();
            let view = s.player_view().unwrap();
            assert_eq!((view.gold(), view.faith()), (gold, faith));
            assert_eq!(p.civic_research.investments, culture_before);
            suppressed_production = progress - previous_progress;
        } else {
            assert!(progress - previous_progress > suppressed_production);
        }
        previous_progress = progress;
    }
    let p = s.game.players.get(actor).unwrap();
    let view = s.player_view().unwrap();
    assert_eq!(view.gold(), gold);
    assert!(view.faith() > faith);
    assert_ne!(p.civic_research.investments, culture_before);
    assert_eq!(serde_json::to_string(&p.research).unwrap(), science_before);
    assert!(
        ordinary_content::policy_slots(&s.rules, &s.game, actor)
            .unwrap()
            .iter()
            .sum::<u32>()
            > 0
    );
    end(&mut s);
    end(&mut s);
    assert!(s.player_view().unwrap().gold() > gold);
    let p = s.game.players.get(actor).unwrap();
    assert_ne!(serde_json::to_string(&p.research).unwrap(), science_before);
}

#[test]
fn snapshots_and_invalid_history_are_strict_and_boosts_are_non_yield_grants() {
    let (mut s, _) = fixture();
    return_chiefdom(&mut s);
    end(&mut s);
    let json = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    for _ in 0..7 {
        end(&mut s);
        end(&mut restored);
    }
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    // Alter through typed state to avoid relying on arena wire representation.
    let mut invalid = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    let player = invalid.game.players.get_mut(PlayerId(0)).unwrap();
    let valid_phase = std::mem::replace(
        &mut player.government_phase,
        GovernmentPhase::StockAnarchy {
            end_turn: invalid.game.turn + 2,
        },
    );
    assert!(matches!(
        Simulator::from_snapshot_json(s.rules.clone(), &invalid.snapshot_json().unwrap()),
        Err(engine::Error::Snapshot(reason)) if reason == "invalid stock anarchy end turn"
    ));
    invalid
        .game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .government_phase = valid_phase;
    invalid
        .game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .government_history
        .clear();
    assert!(
        Simulator::from_snapshot_json(s.rules.clone(), &invalid.snapshot_json().unwrap()).is_err()
    );
    value.as_object_mut().unwrap().remove("format");
    assert!(Simulator::from_snapshot_json(s.rules.clone(), &value.to_string()).is_err());
    let (mut a, _) = fixture();
    return_chiefdom(&mut a);
    let before = a
        .game
        .players
        .get(PlayerId(0))
        .unwrap()
        .research
        .investments
        .clone();
    research::credit_income(
        &a.rules,
        &mut a.game,
        PlayerId(0),
        ResearchKind::Technology,
        1000,
    )
    .unwrap();
    assert_eq!(
        a.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .research
            .investments,
        before
    );
    assert!(
        research::grant_boost(
            &a.rules,
            &mut a.game,
            PlayerId(0),
            "pottery",
            ResearchKind::Technology
        )
        .unwrap()
    );
    assert!(
        a.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .research
            .investments["pottery"]
            > c6_sim::research::ResearchWork::ZERO
    );
    engine::grant_research(&a.rules, &mut a.game, PlayerId(0), "mining", false).unwrap();
    assert!(
        a.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .technologies
            .contains("mining")
    );
}

#[test]
fn project_completion_rewards_suppressed_but_points_and_callback_survive() {
    let (mut s, city) = fixture();
    let mut rules = (*s.rules).clone();
    let d = rules.projects.get_mut("test_project").unwrap();
    d.cost = 100;
    d.completion_yields = Yields {
        gold: 1000,
        faith: 1000,
        science: 1000,
        culture: 1000,
        ..Yields::ZERO
    };
    d.great_person_class = Some("great_scientist".into());
    d.great_person_points = 100;
    s.rules = Arc::new(rules);
    return_chiefdom(&mut s);
    let actor = PlayerId(0);
    let gold = s.game.players.get(actor).unwrap().gold.cents();
    production::add(&s.rules, &mut s.game, city, 100).unwrap();
    assert!(engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut vec![]
    ));
    let p = s.game.players.get(actor).unwrap();
    assert_eq!(p.gold.cents(), gold);
    assert_eq!(p.faith.hundredths(), 0);
    assert_eq!(p.great_people_points["great_scientist"], 100);
    assert_eq!(
        s.game.cities.get(city).unwrap().completed_projects["test_project"],
        1
    );
}

#[test]
fn government_generic_modifiers_policy_effects_and_earned_legacy_are_inactive() {
    let (mut s, city) = fixture();
    let mut rules = (*s.rules).clone();
    let g = rules.governments.get_mut("test_a").unwrap();
    g.economic_slots = 2;
    g.modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::Housing(4),
    });
    s.rules = Arc::new(rules);
    let actor = PlayerId(0);
    let baseline = query::housing(&s.rules, &s.game, city);
    adopt(&mut s, "test_a");
    assert_eq!(query::housing(&s.rules, &s.game, city), baseline + 4);
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("code_of_laws".into());
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .civic_research
        .selected = Some("foreign_trade".into());
    s.execute(
        actor,
        Command::SetPolicies {
            policies: vec!["god_king".into(), "urban_planning".into()],
        },
    )
    .unwrap();
    assert!(
        ordinary_content::active_policy_effects(&s.rules, &s.game, actor)
            .next()
            .is_some()
    );
    s.game
        .systems
        .ordinary_content
        .legacy_cards
        .entry(actor)
        .or_default()
        .insert("gov_classical_republic".into());
    adopt(&mut s, "test_b");
    adopt(&mut s, "test_a");
    assert_eq!(query::housing(&s.rules, &s.game, city), baseline);
    assert_eq!(
        ordinary_content::active_policy_effects(&s.rules, &s.game, actor).count(),
        0
    );
    assert!(
        s.game.systems.ordinary_content.legacy_cards[&actor].contains("gov_classical_republic")
    );
    assert!(ordinary_content::policy_allowed(&s.rules, &s.game, actor, "god_king").is_err());
    assert!(
        s.player_view()
            .unwrap()
            .policy_loadout_options()
            .unwrap()
            .is_none()
    );
    for _ in 0..3 {
        end(&mut s);
        end(&mut s);
    }
    assert_eq!(query::housing(&s.rules, &s.game, city), baseline + 4);
    assert!(s.game.players.get(actor).unwrap().policies.is_empty());
    assert!(ordinary_content::policy_allowed(&s.rules, &s.game, actor, "god_king").is_ok());
}

#[test]
fn maintenance_strategic_upkeep_and_stored_investments_survive() {
    let (mut s, city) = fixture();
    let actor = PlayerId(0);
    let mut rules = (*s.rules).clone();
    let unit = rules.units.get_mut("warrior").unwrap();
    unit.maintenance = 300;
    unit.resource_cost = Some(c6_sim::unit_economy::UnitResourceCost {
        resource: "iron".into(),
        acquisition: 0,
        upkeep: 2,
    });
    s.rules = Arc::new(rules);
    let p = s.game.players.get_mut(actor).unwrap();
    p.resources.insert("iron".into(), 10);
    p.research.investments.insert("pottery".into(), 1234);
    p.faith = 1000.into();
    production::add(&s.rules, &mut s.game, city, 2345).unwrap();
    return_chiefdom(&mut s);
    let gold = s.game.players.get(actor).unwrap().gold.cents();
    let maintenance = c6_sim::unit_economy::total_gold_maintenance(&s.rules, &s.game, actor);
    end(&mut s);
    assert_eq!(s.game.players.get(actor).unwrap().gold.cents(), gold);
    end(&mut s);
    let p = s.game.players.get(actor).unwrap();
    assert_eq!(p.gold.cents(), gold - maintenance);
    assert_eq!(p.faith.hundredths(), 1000);
    assert_eq!(p.resources["iron"], 8);
    assert_eq!(p.research.investments["pottery"], 1234);
    assert!(production::progress(&s.game, city) > 2345);
}

#[test]
fn processes_filter_generated_income_and_government_completion_keeps_legacy_association() {
    let (mut s, city) = fixture();
    let actor = PlayerId(0);
    let mut r = (*s.rules).clone();
    r.projects.get_mut("test_project").unwrap().process = Some(c6_sim::rules::ProjectProcess::Gold);
    s.rules = Arc::new(r);
    let before = query::city_yields(&s.rules, &s.game, city);
    assert_eq!(before.production, 0);
    return_chiefdom(&mut s);
    let after = query::city_yields(&s.rules, &s.game, city);
    assert_eq!(
        (
            after.production,
            after.gold,
            after.faith,
            after.science,
            after.culture
        ),
        (0, 0, 0, 0, 0)
    );
    let (mut s, city) = fixture();
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("political_philosophy".into());
    adopt(&mut s, "classical_republic");
    adopt(&mut s, "oligarchy");
    adopt(&mut s, "classical_republic");
    let plot = s
        .game
        .board
        .neighbors(s.game.cities.get(city).unwrap().plot)[0];
    let d = s.game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::GovernmentPlaza,
        ..Default::default()
    });
    s.game.cities.get_mut(city).unwrap().districts.push(d);
    s.game.board.get_mut(plot).unwrap().district = Some(d);
    assert!(engine::grant_building(&s.rules, &mut s.game, city, "ancestral_hall").unwrap());
    end(&mut s); // Resolve the real queued completion callback in the interval.
    assert_eq!(s.game.players.get(actor).unwrap().governor_titles, 1);
    assert!(
        s.game.systems.ordinary_content.legacy_cards[&actor].contains("gov_classical_republic")
    );
    assert!(s.game.players.get(actor).unwrap().in_anarchy());
    assert!(
        ordinary_content::policy_allowed(&s.rules, &s.game, actor, "gov_classical_republic")
            .is_err()
    );
}

#[test]
fn founding_fathers_favor_uses_effective_slots_during_anarchy() {
    let (mut s, _) = fixture();
    let actor = PlayerId(0);
    s.game.players.get_mut(actor).unwrap().civilization = "america".into();
    let mut rules = (*s.rules).clone();
    rules.governments.get_mut("test_a").unwrap().wildcard_slots = 2;
    rules
        .governments
        .get_mut("test_a")
        .unwrap()
        .diplomatic_slots = 1;
    s.rules = Arc::new(rules);
    adopt(&mut s, "test_a");
    let before = s.game.players.get(actor).unwrap().diplomatic_favor;
    let slots = ordinary_content::policy_slots(&s.rules, &s.game, actor).unwrap();
    end(&mut s);
    end(&mut s);
    assert_eq!(
        s.game.players.get(actor).unwrap().diplomatic_favor - before,
        (slots[2] + slots[3]) as i32
    );
    adopt(&mut s, "test_b");
    adopt(&mut s, "test_a");
    let before = s.game.players.get(actor).unwrap().diplomatic_favor;
    end(&mut s);
    end(&mut s);
    assert_eq!(s.game.players.get(actor).unwrap().diplomatic_favor, before);
}
