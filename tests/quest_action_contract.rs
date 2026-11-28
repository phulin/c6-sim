use c6_sim::research::membership::CivicId;
use c6_sim::research::membership::TechnologyId;
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, Simulator, action_space,
    action_space::Availability,
    content::stock_ruleset,
    diplomacy::{self as d, Quest},
    ids::PlayerId,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};

const MAJOR: PlayerId = PlayerId(0);
const OTHER: PlayerId = PlayerId(1);
const ISSUER: PlayerId = PlayerId(2);

fn fixture() -> Simulator {
    fixture_with_issuer(1, ISSUER)
}

fn fixture_with_issuer(city_states: u32, issuer: PlayerId) -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    // The manual quest contracts start after contact, without first-meet rewards or quests.
    for a in [MAJOR, OTHER, issuer] {
        for b in [MAJOR, OTHER, issuer] {
            if a != b {
                game.players.get_mut(a).unwrap().met.insert(b);
            }
        }
    }
    game.active_player = issuer;
    let (settler, _) = game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == issuer && unit.kind == UnitKind::Settler)
        .expect("city-state starting Settler");
    let name = game.players.get(issuer).unwrap().name.clone();
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.execute(issuer, Command::FoundCity { settler, name })
        .unwrap();
    sim
}

fn issue(target: PlayerId, quest: Quest) -> Command {
    Command::System(SystemCommand::Diplomacy(d::Command::IssueQuest {
        target,
        quest,
    }))
}
fn space(sim: &Simulator) -> action_space::ActionSpace {
    sim.player_view().unwrap().action_space().unwrap()
}
fn offers(sim: &Simulator) -> Vec<Command> {
    let view = sim.player_view().unwrap();
    [MAJOR, OTHER]
        .into_iter()
        .flat_map(|target| view.diplomatic_quest_options(target))
        .flat_map(|family| {
            let action_space::ActionFamily::Diplomacy(choices) = family.choices else {
                panic!("expected a quest choice");
            };
            choices
                .into_iter()
                .map(|choice| Command::System(SystemCommand::Diplomacy(choice)))
        })
        .collect()
}

#[test]
fn city_state_advertises_only_executable_owned_quest_offers() {
    let mut sim = fixture();
    // Actual replay failure: a religion conversion request for a recipient with no religion.
    assert!(sim.game.players.get(MAJOR).unwrap().religion.is_none());
    let impossible = issue(MAJOR, Quest::ConvertReligion);
    let available = space(&sim);
    assert!(!available.contains(&impossible));
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ISSUER, impossible.clone()).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let choices = offers(&sim);
    assert!(!choices.is_empty());
    let available = space(&sim);
    for command in choices {
        assert_eq!(available.availability(&command), Some(&Availability::Known));
        if let Command::System(SystemCommand::Diplomacy(ref q)) = command {
            d::validate(&sim.rules, &sim.game, ISSUER, q).unwrap();
        }
    }
    let command = issue(MAJOR, Quest::TrainUnit(UnitKind::Archer));
    assert!(space(&sim).contains(&command));
    {
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        assert!(view.allows(&command).unwrap());
        assert!(!view.allows(&impossible).unwrap());
        assert!(view.diplomatic_quest_options(ISSUER).is_empty());
        let named = view.diplomatic_quest_options(MAJOR);
        assert!(named.iter().any(|family| family.choices.contains(&command)));
        for family in named {
            let action_space::ActionFamily::Diplomacy(choices) = family.choices else {
                panic!("expected a quest choice");
            };
            for choice in choices {
                assert!(matches!(
                    choice,
                    d::Command::IssueQuest { target: MAJOR, .. }
                ));
                assert_eq!(
                    view.diplomatic_availability(&choice),
                    Some(Availability::Known)
                );
                assert_eq!(
                    available.availability(&Command::System(SystemCommand::Diplomacy(choice))),
                    Some(&Availability::Known)
                );
            }
        }
    }
    sim.execute(ISSUER, command).unwrap();
    assert!(!offers(&sim).iter().any(|command| matches!(command,
        Command::System(SystemCommand::Diplomacy(d::Command::IssueQuest { target, .. })) if *target == MAJOR)));
}

#[test]
fn researched_and_boosted_targets_are_absent_and_stale_orders_reject_atomically() {
    let mut sim = fixture();
    let key = TechnologyId::Pottery;
    let stale = issue(MAJOR, Quest::BoostTechnology(key));
    assert!(space(&sim).contains(&stale));
    sim.game
        .players
        .get_mut(MAJOR)
        .unwrap()
        .technologies
        .insert(key);
    assert!(!space(&sim).contains(&stale));
    assert!(!space(&sim).contains(&issue(MAJOR, Quest::Research(key))));
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ISSUER, stale).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
    sim.game
        .players
        .get_mut(MAJOR)
        .unwrap()
        .boosted_civics
        .insert(CivicId::Craftsmanship);
    assert!(!space(&sim).contains(&issue(MAJOR, Quest::BoostCivic(CivicId::Craftsmanship))));
}
