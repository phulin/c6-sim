//! Government return, Anarchy settlement, and snapshot compatibility.
use c6_sim::{
    Command, Simulator, engine,
    government::GovernmentPhase,
    ids::*,
    model::*,
    ordinary_content, production,
    research::{self, ResearchKind},
    rules::{GovernmentDef, ProjectDef, Ruleset},
    setup::{GameConfig, new_game},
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
fn return_chiefdom(s: &mut Simulator) {
    adopt(s, "test_a");
    adopt(s, "chiefdom");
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
