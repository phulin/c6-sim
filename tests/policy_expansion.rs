use c6_sim::{
    content::stock_ruleset,
    engine::{AttackTarget, Command, Decision, Obligation},
    ids::{CityId, PlayerId, UnitId},
    model::PlayerKind,
    policy::{NpcPolicy, Policy, RandomPolicy},
    setup::{GameConfig, new_game},
    visibility::observe,
};

fn refresh(d: &mut Decision) {
    d.action_space = Default::default();
    d.action_space
        .extend_finite(d.legal_commands.clone(), &d.mandatory);
}

#[test]
fn free_cities_defend_without_conquering_a_second_city() {
    let rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let mut observation = observe(&rules, &game, PlayerId(0)).unwrap();
    observation.player.kind = PlayerKind::FreeCities;
    let mut d = Decision {
        player: PlayerId(0),
        turn: 1,
        mandatory: vec![],
        legal_commands: vec![
            Command::Attack {
                mode: c6_sim::engine::AttackMode::Melee,
                attacker: UnitId(0),
                target: AttackTarget::City(CityId(99)),
            },
            Command::EndTurn,
        ],

        action_space: Default::default(),
    };
    refresh(&mut d);
    assert_eq!(
        NpcPolicy::new(7).choose(&observation, &d),
        Some(Command::EndTurn)
    );
}

#[test]
fn all_supplied_domain_choices_are_supported_by_both_policies() {
    use c6_sim::{culture, diplomacy, environment, religion, systems::SystemCommand, tactics};
    let rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let observation = observe(&rules, &game, PlayerId(0)).unwrap();
    let commands = [
        SystemCommand::Religion(religion::Command::SelectPantheon {
            belief: "divine_spark".into(),
        }),
        SystemCommand::Culture(culture::Command::Pass {
            class: culture::Class::Writer,
        }),
        SystemCommand::Diplomacy(diplomacy::Command::Respond {
            offer: 0,
            accept: false,
        }),
        SystemCommand::Environment(environment::Command::ChooseDedication {
            dedication: environment::Dedication::FreeInquiry,
        }),
        SystemCommand::Tactics(tactics::Command::Promote {
            unit: UnitId(0),
            promotion: "battlecry".into(),
        }),
    ];
    // Policy selection consumes a supplied decision, rather than reconstructing legality
    // from hidden authoritative state. Each new domain must remain selectable.
    for system in commands {
        let command = Command::System(system);
        let mut d = Decision {
            player: PlayerId(0),
            turn: 1,
            mandatory: vec![],
            legal_commands: vec![command.clone()],

            action_space: Default::default(),
        };
        refresh(&mut d);
        assert_eq!(
            RandomPolicy::new(3).choose(&observation, &d),
            Some(command.clone())
        );
        assert_eq!(NpcPolicy::new(3).choose(&observation, &d), Some(command));
    }
}

#[test]
fn mandatory_selection_survives_budget_exhaustion_and_optional_domain_actions() {
    use c6_sim::{environment, systems::SystemCommand};
    let rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let observation = observe(&rules, &game, PlayerId(0)).unwrap();
    let mut policy = RandomPolicy::with_budget(3, 1);
    let dedication = Command::System(SystemCommand::Environment(
        environment::Command::ChooseDedication {
            dedication: environment::Dedication::FreeInquiry,
        },
    ));
    let mut d = Decision {
        player: PlayerId(0),
        turn: 1,
        mandatory: vec![],
        legal_commands: vec![dedication.clone()],

        action_space: Default::default(),
    };
    refresh(&mut d);
    assert_eq!(policy.choose(&observation, &d), Some(dedication.clone()));
    d.mandatory = vec![Obligation::Dedication];
    refresh(&mut d);
    d.legal_commands = vec![dedication.clone(), Command::EndTurn];
    refresh(&mut d);
    assert!(d.is_required_command(&dedication));
    assert_eq!(policy.choose(&observation, &d), Some(dedication));
    let research = Command::ChooseResearch {
        technology: "pottery".into(),
    };
    d.legal_commands = vec![research.clone(), Command::EndTurn];
    refresh(&mut d);
    d.mandatory = vec![Obligation::Research];
    refresh(&mut d);
    assert!(d.is_required_command(&research));
    assert!(!d.is_required_command(&Command::EndTurn));
    assert_eq!(policy.choose(&observation, &d), Some(research));
    d.mandatory.clear();
    refresh(&mut d);
    assert_eq!(policy.choose(&observation, &d), Some(Command::EndTurn));
}

#[test]
fn cli_exposes_honest_catalog_and_validates_selected_rosters() {
    use std::process::Command as Process;
    let binary = env!("CARGO_BIN_EXE_c6-sim");
    let listing = Process::new(binary)
        .args(["--list-civilizations", "--list-leaders"])
        .output()
        .unwrap();
    assert!(listing.status.success());
    let text = String::from_utf8(listing.stdout).unwrap();
    assert!(text.contains("partial abilities"));
    assert!(text.contains("unsupported="));
    assert!(text.contains("rome:"));
    assert!(text.contains("trajan:"));
    let bad = Process::new(binary)
        .args([
            "--players",
            "2",
            "--civilizations",
            "rome,china",
            "--leaders",
            "qin_shi_huang,trajan",
            "--turns",
            "1",
        ])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    let selected = Process::new(binary)
        .args([
            "--players",
            "2",
            "--civilizations",
            "rome,china",
            "--leaders",
            "trajan,qin_shi_huang",
            "--city-states",
            "0",
            "--barbarians",
            "false",
            "--turns",
            "2",
            "--profile",
            "gs",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        selected.status.success(),
        "{}",
        String::from_utf8_lossy(&selected.stderr)
    );
    let summary: serde_json::Value = serde_json::from_slice(&selected.stdout).unwrap();
    assert_eq!(summary["games"][0]["finished"], true);
    assert_eq!(summary["model"], "approximate; no native parity");
}

#[test]
fn barbarian_pillages_before_moving_away_from_the_target() {
    use c6_sim::{
        ids::PlotId,
        systems::SystemCommand,
        tactics::{Command as Tactical, PillageTarget},
    };
    let rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let mut observation = observe(&rules, &game, PlayerId(0)).unwrap();
    observation.player.kind = PlayerKind::Barbarian;
    let (unit, current) = observation.units.first().unwrap();
    let pillage = Command::System(SystemCommand::Tactics(Tactical::Pillage {
        unit: *unit,
        target: PillageTarget::Improvement,
    }));
    let mut d = Decision {
        player: PlayerId(0),
        turn: 1,
        mandatory: vec![],
        legal_commands: vec![
            Command::MoveUnit {
                unit: *unit,
                to: PlotId(current.plot.0 + 1),
            },
            pillage.clone(),
            Command::EndTurn,
        ],

        action_space: Default::default(),
    };
    refresh(&mut d);
    assert_eq!(NpcPolicy::new(2).choose(&observation, &d), Some(pillage));
}
