use std::sync::Arc;

use c6_sim::{
    Command, Simulator,
    engine::{AttackMode, AttackTarget},
    ids::{PlayerId, PlotId},
    model::{Phase, Terrain, VictoryKind},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::{self, CaptureDisposition, SystemCommand},
    tactics,
    visibility::refresh_visibility,
};

fn end_turn(sim: &mut Simulator, actor: PlayerId) {
    for _ in 0..16 {
        let decision = sim.decision();
        if decision.mandatory.is_empty() {
            sim.execute(actor, Command::EndTurn).unwrap();
            return;
        }
        let command = decision
            .legal_commands
            .iter()
            .find(|command| decision.is_required_command(command))
            .unwrap();
        sim.execute(actor, command.clone()).unwrap();
    }
    panic!("mandatory choices failed to make progress");
}

#[test]
fn domination_after_an_unfounded_rival_loses_its_starting_settler() {
    let [unfounded, conqueror, rival] = [PlayerId(0), PlayerId(1), PlayerId(2)];
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            natural_wonder_pool: Some(vec![]),
            turn_limit: 3,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let setup = [
        (unfounded, 100, 132),
        (conqueror, 110, 99),
        (rival, 300, 308),
    ];
    let attack_plot = PlotId(299);
    sim.game.board.cliff_edges.clear();
    for plot in setup
        .into_iter()
        .flat_map(|(_, settler, warrior)| [PlotId(settler), PlotId(warrior)])
        .chain([attack_plot])
    {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.hills = false;
    }
    let starting_units = setup.map(|(actor, settler_plot, warrior_plot)| {
        let units = sim.game.players.get(actor).unwrap().units.clone();
        let [settler, warrior] = [true, false].map(|can_found| {
            units
                .iter()
                .copied()
                .find(|&unit| {
                    let kind = &sim.game.units.get(unit).unwrap().kind;
                    sim.rules.units[kind].can_found == can_found
                })
                .unwrap()
        });
        sim.game.units.get_mut(settler).unwrap().plot = PlotId(settler_plot);
        sim.game.units.get_mut(warrior).unwrap().plot = PlotId(warrior_plot);
        (settler, warrior)
    });
    let [
        (lost_settler, last_warrior),
        (own_settler, attacker),
        (rival_settler, _),
    ] = starting_units;
    sim.game.diplomacy.relation_mut(conqueror, unfounded).at_war = true;
    sim.game.diplomacy.relation_mut(conqueror, rival).at_war = true;
    refresh_visibility(&sim.rules, &mut sim.game);

    end_turn(&mut sim, unfounded);
    sim.execute(
        conqueror,
        Command::FoundCity {
            settler: own_settler,
            name: "Conqueror Capital".into(),
        },
    )
    .unwrap();
    sim.execute(
        conqueror,
        Command::System(SystemCommand::Tactics(tactics::Command::CaptureCivilian {
            unit: attacker,
            target: lost_settler,
        })),
    )
    .unwrap();
    assert_eq!(sim.game.units.get(lost_settler).unwrap().owner, conqueror);
    let eliminated = sim.game.players.get(unfounded).unwrap();
    assert!(!eliminated.alive);
    assert!(eliminated.capital_identity.is_none());
    assert!(!sim.game.units.contains(last_warrior));
    assert_eq!(sim.game.turn, 1);
    assert_eq!(sim.game.active_player, conqueror);
    end_turn(&mut sim, conqueror);

    sim.execute(
        rival,
        Command::FoundCity {
            settler: rival_settler,
            name: "Rival Capital".into(),
        },
    )
    .unwrap();
    let rival_capital = sim.game.players.get(rival).unwrap().capital.unwrap();
    end_turn(&mut sim, rival);

    assert_eq!(sim.game.active_player, conqueror);
    assert_eq!(sim.game.phase, Phase::Decisions);
    assert!(sim.game.world.winner.is_none());
    assert!(systems::victories(&sim.rules, &sim.game).is_empty());

    sim.game.units.get_mut(attacker).unwrap().plot = attack_plot;
    sim.game.cities.get_mut(rival_capital).unwrap().hp = 1;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        conqueror,
        Command::Attack {
            mode: AttackMode::Melee,
            attacker,
            target: AttackTarget::City(rival_capital),
        },
    )
    .unwrap();
    sim.execute(
        conqueror,
        Command::System(SystemCommand::ResolveCapturedCity {
            city: rival_capital,
            disposition: CaptureDisposition::Keep,
        }),
    )
    .unwrap();
    assert!(!sim.game.players.get(rival).unwrap().alive);
    assert!(sim.game.world.winner.is_none());

    end_turn(&mut sim, conqueror);
    assert_eq!(sim.game.phase, Phase::Finished);
    let victory = sim.game.world.winner.unwrap();
    assert_eq!(victory.player, conqueror);
    assert_eq!(victory.kind, VictoryKind::Domination);
    assert_eq!(victory.turn, sim.game.world.turn_limit);
}
