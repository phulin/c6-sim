use c6_sim::{
    Simulator,
    action_space::ActionSpace,
    content::stock_ruleset,
    engine::{Command, Obligation},
    ids::{PlayerId, UnitId},
    model::{Era, Improvement, PlayerKind, Production},
    policy::{NpcPolicy, Policy, RandomPolicy},
    research::ResearchKind,
    rng::Rng,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility::refresh_visibility,
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);

fn fixture() -> Simulator {
    let rules = Arc::new(stock_ruleset());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let mut sim = Simulator { rules, game };
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    sim
}

#[test]
fn action_space_samples_each_supplied_domain_choice() {
    use c6_sim::{culture, diplomacy, environment, religion, tactics};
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
    for system in commands {
        let command = Command::System(system);
        let mut space = ActionSpace::default();
        space.extend_finite([command.clone()], &[]);
        assert_eq!(space.sample(&mut Rng::new(3)), Some(command));
    }
}

#[test]
fn mandatory_selection_survives_budget_exhaustion() {
    let mut sim = fixture();
    let mut policy = RandomPolicy::with_budget(3, 1);
    let view = sim.player_view().unwrap();
    let founder = policy.choose_view(&view).unwrap().unwrap();
    assert!(matches!(founder, Command::FoundCity { .. }));
    sim.execute(ACTOR, founder).unwrap();
    let city = sim.game.players.get(ACTOR).unwrap().cities[0];
    sim.execute(
        ACTOR,
        Command::SetProduction {
            city,
            production: Production::Building("monument".into()),
        },
    )
    .unwrap();

    sim.game.world.era = Era::Classical;
    let era = sim.game.systems.environment.eras.get_mut(&ACTOR).unwrap();
    era.pending_dedication = true;
    era.remaining_dedications = 1;
    let view = sim.player_view().unwrap();
    assert_eq!(view.obligations(), [Obligation::Dedication]);
    let dedication = policy.choose_view(&view).unwrap().unwrap();
    assert!(matches!(
        dedication,
        Command::System(SystemCommand::Environment(
            c6_sim::environment::Command::ChooseDedication { .. }
        ))
    ));
    sim.execute(ACTOR, dedication).unwrap();

    sim.game.players.get_mut(ACTOR).unwrap().research.selected = None;
    let view = sim.player_view().unwrap();
    assert_eq!(view.obligations(), [Obligation::Research]);
    let research = policy.choose_view(&view).unwrap().unwrap();
    assert!(matches!(
        research,
        Command::ChooseResearch { .. }
            | Command::ChooseResearchDestination {
                kind: ResearchKind::Technology,
                ..
            }
            | Command::AppendResearchDestination {
                kind: ResearchKind::Technology,
                ..
            }
    ));
    sim.execute(ACTOR, research).unwrap();
    assert_eq!(
        policy.choose_view(&sim.player_view().unwrap()).unwrap(),
        Some(Command::EndTurn)
    );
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
    use c6_sim::tactics::{Command as Tactical, PillageTarget};
    let mut sim = fixture();
    let actor = sim.game.players.get_mut(ACTOR).unwrap();
    actor.kind = PlayerKind::Barbarian;
    let unit = actor
        .units
        .iter()
        .copied()
        .find(|&id| sim.game.units.get(id).unwrap().kind == "warrior")
        .unwrap();
    actor.units.retain(|&id| id == unit);
    let others: Vec<_> = sim
        .game
        .units
        .iter()
        .filter(|&(id, u)| u.owner == ACTOR && id != unit)
        .map(|(id, _)| id)
        .collect();
    for id in others {
        sim.game.units.remove(id);
    }
    let plot = sim.game.units.get(unit).unwrap().plot;
    let enemy = PlayerId(1);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.owner = Some(enemy);
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    sim.game.diplomacy.relation_mut(ACTOR, enemy).at_war = true;
    refresh_visibility(&sim.rules, &mut sim.game);
    let pillage = Command::System(SystemCommand::Tactics(Tactical::Pillage {
        unit,
        target: PillageTarget::Improvement,
    }));
    let view = sim.player_view().unwrap();
    assert!(view.allows(&pillage).unwrap());
    assert!(!view.move_unit_destinations(unit).is_empty());
    assert_eq!(NpcPolicy::new(2).choose_view(&view).unwrap(), Some(pillage));
}
