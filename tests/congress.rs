use c6_sim::{
    congress::{self as c, *},
    content::stock_ruleset,
    engine::{Command as EngineCommand, Simulator},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};
use std::{collections::BTreeMap, sync::Arc};
fn fixture() -> (Ruleset, Game) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    g.turn = 0;
    g.world.era = Era::Modern;
    for (_, p) in g.players.iter_mut() {
        p.era = Era::Modern;
        p.diplomatic_favor = 1000;
        p.gold = 10000;
    }
    for a in 0..3 {
        for b in 0..3 {
            g.players
                .get_mut(PlayerId(a))
                .unwrap()
                .met
                .insert(PlayerId(b));
        }
    }
    (r, g)
}
fn session(g: &mut Game, resolution: Resolution) {
    g.systems.congress.session = Some(Session {
        opened: g.turn,
        participants: vec![PlayerId(0), PlayerId(1), PlayerId(2)],
        agenda: vec![Agenda {
            resolution,
            ballots: BTreeMap::new(),
        }],
    });
}
fn act(r: &Ruleset, g: &mut Game, actor: u32, cmd: Command) {
    let proposing = matches!(cmd, Command::Emergency(EmergencyCommand::Propose { .. }));
    c::validate(r, g, PlayerId(actor), &cmd).unwrap();
    c::apply(r, g, PlayerId(actor), cmd);
    if proposing {
        g.turn = g.systems.congress.competitions.last().unwrap().opens;
        c::on_round(r, g);
    }
}
fn vote(r: &Ruleset, g: &mut Game, actor: u32, side: Side, target: Target, votes: u32) {
    act(
        r,
        g,
        actor,
        Command::Vote {
            agenda: 0,
            side,
            target,
            votes,
        },
    );
}
#[test]
fn explicit_ballots_increasing_cost_refunds_and_outcome_target_tally() {
    let (r, mut g) = fixture();
    session(&mut g, Resolution::DiplomaticVictory);
    assert!(pending_decision(&g, PlayerId(0)).is_some());
    assert_eq!(vote_cost(4), 60);
    assert_eq!(vote_cost(u32::MAX), i64::MAX);
    vote(&r, &mut g, 0, Side::A, Target::Player(PlayerId(0)), 3);
    assert_eq!(g.players.get(PlayerId(0)).unwrap().diplomatic_favor, 970);
    assert!(c::validate(&r, &g, PlayerId(0), &Command::Abstain { agenda: 0 }).is_err());
    vote(&r, &mut g, 1, Side::A, Target::Player(PlayerId(1)), 2);
    vote(&r, &mut g, 2, Side::B, Target::Player(PlayerId(2)), 4);
    assert!(g.systems.congress.session.is_none());
    assert_eq!(
        g.players
            .get(PlayerId(0))
            .unwrap()
            .diplomatic_victory_points,
        3
    );
    assert_eq!(g.players.get(PlayerId(1)).unwrap().diplomatic_favor, 995);
    assert_eq!(g.players.get(PlayerId(2)).unwrap().diplomatic_favor, 1000);
    session(&mut g, Resolution::DiplomaticVictory);
    vote(&r, &mut g, 0, Side::B, Target::Player(PlayerId(0)), 1);
    act(&r, &mut g, 1, Command::Abstain { agenda: 0 });
    act(&r, &mut g, 2, Command::Abstain { agenda: 0 });
    assert_eq!(
        g.players
            .get(PlayerId(0))
            .unwrap()
            .diplomatic_victory_points,
        2
    );
}
#[test]
fn deterministic_ties_expiry_and_pure_legal_space() {
    let (r, mut g) = fixture();
    session(&mut g, Resolution::MilitaryAdvisory);
    let before = g.rng.gameplay.state;
    let o = ballot_options(&r, &g, PlayerId(0));
    assert!(o[0].max_votes > 10);
    assert!(!c::legal_commands(&r, &g, PlayerId(0)).is_empty());
    assert_eq!(before, g.rng.gameplay.state);
    g.players.get_mut(PlayerId(0)).unwrap().diplomatic_favor = 100;
    vote(&r, &mut g, 0, Side::B, Target::UnitClass("melee".into()), 2);
    vote(
        &r,
        &mut g,
        1,
        Side::A,
        Target::UnitClass("ranged".into()),
        2,
    );
    act(&r, &mut g, 2, Command::Abstain { agenda: 0 });
    assert_eq!(combat_modifier(&g, "melee"), -5);
    g.turn = 30;
    c::on_round(&r, &mut g);
    assert_eq!(combat_modifier(&g, "melee"), 0);
    assert!(g.systems.congress.session.is_some());
}
#[test]
fn snapshot_replay_preserves_unanswered_ballots() {
    let (r, mut g) = fixture();
    session(&mut g, Resolution::MercenaryCompanies);
    vote(&r, &mut g, 0, Side::B, Target::Currency("gold".into()), 1);
    let json = serde_json::to_string(&g).unwrap();
    let mut replay: Game = serde_json::from_str(&json).unwrap();
    for state in [&mut g, &mut replay] {
        vote(&r, state, 1, Side::B, Target::Currency("gold".into()), 1);
        act(&r, state, 2, Command::Abstain { agenda: 0 });
    }
    assert_eq!(
        serde_json::to_string(&g).unwrap(),
        serde_json::to_string(&replay).unwrap()
    );
    assert_eq!(purchase_percent(&g, "gold"), -50);
    assert_eq!(purchase_percent(&g, "faith"), 0);
}
#[test]
fn congress_obligation_blocks_end_turn_until_explicit_abstention() {
    let (r, mut g) = fixture();
    g.turn = 1;
    session(&mut g, Resolution::DiplomaticVictory);
    let mut sim = Simulator::new(Arc::new(r), g).unwrap();
    assert!(sim.execute(PlayerId(0), EngineCommand::EndTurn).is_err());
    sim.execute(
        PlayerId(0),
        EngineCommand::System(SystemCommand::Congress(Command::Abstain { agenda: 0 })),
    )
    .unwrap();
    assert!(pending_decision(&sim.game, PlayerId(0)).is_none());
}
#[test]
fn aid_requires_proposal_and_invitation_and_conserves_gold() {
    let (r, mut g) = fixture();
    g.turn = 20;
    g.systems.congress.last_session = 1;
    g.systems.congress.last_any_session = 1;
    c::disaster(&mut g, PlayerId(0));
    assert!(g.systems.congress.competitions.is_empty());
    act(
        &r,
        &mut g,
        0,
        Command::Emergency(EmergencyCommand::Propose { opportunity: 0 }),
    );
    assert!(pending_decision(&g, PlayerId(1)).is_some());
    for actor in [1, 2] {
        act(
            &r,
            &mut g,
            actor,
            Command::Emergency(EmergencyCommand::Respond {
                competition: 0,
                join: actor == 1,
            }),
        );
    }
    assert!(g.systems.congress.competitions[0].resolved); // tie rejects; no silent enrollment
    c::disaster(&mut g, PlayerId(0));
    act(
        &r,
        &mut g,
        0,
        Command::Emergency(EmergencyCommand::Propose { opportunity: 1 }),
    );
    for actor in [1, 2] {
        act(
            &r,
            &mut g,
            actor,
            Command::Emergency(EmergencyCommand::Respond {
                competition: 1,
                join: true,
            }),
        );
    }
    let before: i32 = g.players.iter().map(|(_, p)| p.gold).sum();
    act(
        &r,
        &mut g,
        1,
        Command::Emergency(EmergencyCommand::SendAid {
            competition: 1,
            gold: 1000,
        }),
    );
    assert_eq!(before, g.players.iter().map(|(_, p)| p.gold).sum::<i32>());
    g.turn = g.systems.congress.competitions[1].deadline;
    c::on_round(&r, &mut g);
    assert_eq!(
        g.players
            .get(PlayerId(1))
            .unwrap()
            .diplomatic_victory_points,
        2
    );
}
#[test]
fn military_emergency_requires_external_join_and_rewards_liberation() {
    let (r, mut g) = fixture();
    g.turn = 20;
    g.systems.congress.last_session = 1;
    g.systems.congress.last_any_session = 1;
    let city = g.cities.insert(City {
        owner: PlayerId(2),
        founder: PlayerId(0),
        ..Default::default()
    });
    c::city_captured(&mut g, city, PlayerId(0), PlayerId(2));
    act(
        &r,
        &mut g,
        0,
        Command::Emergency(EmergencyCommand::Propose { opportunity: 0 }),
    );
    assert!(
        !g.diplomacy
            .relation(PlayerId(1), PlayerId(2))
            .is_some_and(|r| r.at_war)
    );
    act(
        &r,
        &mut g,
        0,
        Command::Emergency(EmergencyCommand::Respond {
            competition: 0,
            join: true,
        }),
    );
    act(
        &r,
        &mut g,
        1,
        Command::Emergency(EmergencyCommand::Respond {
            competition: 0,
            join: true,
        }),
    );
    assert!(
        g.diplomacy
            .relation(PlayerId(1), PlayerId(2))
            .unwrap()
            .at_war
    );
    c::record_emergency_contribution(&mut g, PlayerId(1), PlayerId(2), 1);
    g.cities.get_mut(city).unwrap().owner = PlayerId(0);
    c::on_round(&r, &mut g);
    assert!(g.systems.congress.competitions[0].resolved);
    assert_eq!(g.players.get(PlayerId(1)).unwrap().diplomatic_favor, 1100);
}
#[test]
fn timed_effects_change_real_unit_stats_and_production_validation() {
    let (r, mut g) = fixture();
    let unit = g
        .players
        .get(PlayerId(0))
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| {
            g.units.get(*id).is_some_and(|u| {
                r.units
                    .get(&u.kind)
                    .is_some_and(|d| d.class == c6_sim::rules::UnitClass::Melee)
            })
        })
        .unwrap();
    let before = c6_sim::query::unit_stats(&r, &g, unit).unwrap();
    g.systems.congress.active.push(Enactment {
        resolution: Resolution::MilitaryAdvisory,
        side: Side::A,
        target: Target::UnitClass("melee".into()),
        expires: 10,
    });
    let after = c6_sim::query::unit_stats(&r, &g, unit).unwrap();
    assert_eq!(after.melee, before.melee + 5);
    let (k, b) = r.buildings.iter().next().unwrap();
    let item = Production::Building(k.clone());
    g.systems.congress.active.push(Enactment {
        resolution: Resolution::UrbanDevelopment,
        side: Side::A,
        target: Target::District(b.district.clone()),
        expires: 10,
    });
    assert_eq!(production_percent(&r, &g, &item), 100);
    g.systems.congress.active.last_mut().unwrap().side = Side::B;
    assert!(!production_allowed(&r, &g, &item));
    g.turn = 10;
    assert!(production_allowed(&r, &g, &item));
    assert_eq!(
        c6_sim::query::unit_stats(&r, &g, unit).unwrap().melee,
        before.melee
    );
}

#[test]
fn construction_facts_project_active_building_bans() {
    use c6_sim::query::construction::{PurchaseItem, observe_facts};

    let (rules, mut game) = fixture();
    let coal = "coal_power_plant";
    assert!(rules.buildings.contains_key(coal));
    game.systems.congress.active = vec![
        Enactment {
            resolution: Resolution::UrbanDevelopment,
            side: Side::B,
            target: Target::District("campus".into()),
            expires: 3,
        },
        Enactment {
            resolution: Resolution::GlobalEnergyTreaty,
            side: Side::B,
            target: Target::Building(coal.into()),
            expires: 5,
        },
        Enactment {
            resolution: Resolution::UrbanDevelopment,
            side: Side::A,
            target: Target::District("holy_site".into()),
            expires: 10,
        },
    ];

    assert!(rules.buildings.values().any(|def| def.district == "campus"));
    for turn in [0, 3, 5] {
        game.turn = turn;
        let facts = observe_facts(&rules, &game, PlayerId(0));
        assert!(facts.cities.is_empty());
        assert!(facts.blocked_projects.is_empty());
        let expected = rules
            .buildings
            .iter()
            .filter_map(|(kind, def)| {
                let banned = (def.district == "campus" && turn < 3) || (kind == coal && turn < 5);
                let item = Production::Building(kind.clone());
                assert_eq!(production_allowed(&rules, &game, &item), !banned);
                banned.then(|| PurchaseItem::Building(kind.clone()))
            })
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(facts.blocked_production, expected);
    }
}
