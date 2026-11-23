use c6_sim::{
    Command, Simulator,
    action_space::Availability,
    content::stock_ruleset,
    diplomacy::{self, Command as DiplomaticCommand},
    engine::Error,
    ids::{PlayerId, UnitId},
    model::Unit,
    query,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
};

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const CITY_STATE: PlayerId = PlayerId(2);

fn fixture(speed: GameSpeed) -> (Simulator, [UnitId; 3]) {
    let mut rules = stock_ruleset();
    rules.units.get_mut("warrior").unwrap().cost = 4001;
    rules.units.get_mut("slinger").unwrap().cost = 3504;
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            game_speed: speed,
            ..Default::default()
        },
    )
    .unwrap();
    for (id, player) in game.players.iter_mut() {
        player.met.extend(
            [ACTOR, RIVAL, CITY_STATE]
                .into_iter()
                .filter(|&other| other != id),
        );
    }
    let actor = game.players.get_mut(ACTOR).unwrap();
    actor.civilization = "rome".into();
    actor.leader = "trajan".into();
    diplomacy::grant_envoys(&rules, &mut game, ACTOR, CITY_STATE, 3);

    let [warrior, second_warrior] = game.players.get(CITY_STATE).unwrap().units[..] else {
        panic!("expected two starting Warriors");
    };
    let center = game.units.get(warrior).unwrap().plot;
    let plot = game
        .board
        .neighbors(center)
        .into_iter()
        .find(|&plot| {
            game.board.get(plot).is_some_and(query::is_passable_land)
                && game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    let slinger = game.units.insert(Unit {
        owner: CITY_STATE,
        kind: "slinger".into(),
        plot,
        hp: 77,
        experience: 12,
        ..Default::default()
    });
    game.players
        .get_mut(CITY_STATE)
        .unwrap()
        .units
        .push(slinger);
    (
        Simulator::new(rules.into(), game).unwrap(),
        [warrior, second_warrior, slinger],
    )
}

fn levy_command() -> Command {
    Command::System(SystemCommand::Diplomacy(DiplomaticCommand::LevyArmy {
        city_state: CITY_STATE,
    }))
}

fn assert_levy_offer(sim: &Simulator, price: Option<i32>) {
    let view = sim.player_view().unwrap();
    let diplomacy = diplomacy::observe_with_rules(&sim.rules, &sim.game, view.player());
    let city_state = diplomacy
        .governors_citystates
        .city_states
        .iter()
        .find(|state| state.player == CITY_STATE)
        .unwrap();
    assert_eq!(city_state.levy_gold, price);
    assert_eq!(
        view.diplomatic_availability(&DiplomaticCommand::LevyArmy {
            city_state: CITY_STATE
        }),
        price.map(|_| Availability::Known)
    );
}

#[test]
fn levy_quotes_and_saved_terms_scale_at_each_game_speed() {
    for (speed, price, duration) in [
        (GameSpeed::Online, 5753, 15),
        (GameSpeed::Quick, 7709, 20),
        (GameSpeed::Standard, 11506, 30),
        (GameSpeed::Epic, 17259, 45),
        (GameSpeed::Marathon, 34518, 90),
    ] {
        let (mut sim, units) = fixture(speed);
        assert_eq!(
            diplomacy::levy_cost(&sim.rules, &sim.game, CITY_STATE),
            11506
        );
        assert_eq!(
            diplomacy::levy_price(&sim.rules, &sim.game, ACTOR, CITY_STATE),
            price
        );
        sim.game.players.get_mut(ACTOR).unwrap().gold = price - 1;
        assert_levy_offer(&sim, None);
        let before = sim.snapshot_json().unwrap();
        assert!(matches!(
            sim.execute(ACTOR, levy_command()),
            Err(Error::Invalid(message)) if message == "no eligible army or insufficient levy gold"
        ));
        assert_eq!(sim.snapshot_json().unwrap(), before);
        sim.game.players.get_mut(ACTOR).unwrap().gold = price;
        assert_levy_offer(&sim, Some(price));

        let expires = sim.game.turn + duration;
        sim.execute(ACTOR, levy_command()).unwrap();
        assert_eq!(sim.game.players.get(ACTOR).unwrap().gold, 0);
        assert_levy_offer(&sim, None);
        let levy = &sim.game.systems.diplomacy.levies[0];
        assert_eq!((levy.paid, levy.expires), (price, expires));
        assert_eq!(levy.units, units);
        for id in units {
            assert_eq!(sim.game.units.get(id).unwrap().owner, ACTOR);
        }

        let snapshot = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
        assert_eq!(sim.snapshot_json().unwrap(), snapshot);
        sim.game.turn = expires - 1;
        assert!(diplomacy::advance_levies(&sim.rules, &mut sim.game).is_empty());
        assert!(!sim.game.systems.diplomacy.levies[0].returned);
        sim.game.turn = expires;
        assert_eq!(
            diplomacy::advance_levies(&sim.rules, &mut sim.game).len(),
            1
        );
        let levy = &sim.game.systems.diplomacy.levies[0];
        assert_eq!(
            (levy.paid, levy.expires, levy.returned),
            (price, expires, true)
        );
        assert_eq!(sim.game.players.get(CITY_STATE).unwrap().units, units);
        for id in units {
            assert_eq!(sim.game.units.get(id).unwrap().owner, CITY_STATE);
        }
        let slinger = sim.game.units.get(units[2]).unwrap();
        assert_eq!((slinger.hp, slinger.experience), (77, 12));
    }
}

#[test]
fn discounted_levy_keeps_its_paid_terms_when_suzerainty_ends_early() {
    let (mut sim, units) = fixture(GameSpeed::Quick);
    let actor = sim.game.players.get_mut(ACTOR).unwrap();
    actor.civilization = "sumeria".into();
    actor.leader = "gilgamesh".into();
    actor.gold = 3854;
    assert_eq!(
        diplomacy::levy_price(&sim.rules, &sim.game, ACTOR, CITY_STATE),
        3854
    );
    assert_levy_offer(&sim, Some(3854));
    let expires = sim.game.turn + 20;
    sim.execute(ACTOR, levy_command()).unwrap();

    // A hand-authored save can carry a different speed from the one used at purchase.
    // An existing levy still keeps its recorded expiry and charge after import.
    sim.game.systems.environment.speed_percent = GameSpeed::Marathon.percent();
    diplomacy::grant_envoys(&sim.rules, &mut sim.game, RIVAL, CITY_STATE, 2);
    sim.game.players.get_mut(RIVAL).unwrap().unassigned_envoys = 1;
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    let levy = &sim.game.systems.diplomacy.levies[0];
    assert_eq!(
        (levy.paid, levy.expires, levy.returned),
        (3854, expires, false)
    );

    diplomacy::apply_checked(
        &sim.rules,
        &mut sim.game,
        RIVAL,
        DiplomaticCommand::SendEnvoy {
            city_state: CITY_STATE,
        },
    )
    .unwrap();
    assert_eq!(diplomacy::suzerain(&sim.game, CITY_STATE), None);
    assert!(sim.game.turn < expires);
    let levy = &sim.game.systems.diplomacy.levies[0];
    assert_eq!(
        (levy.paid, levy.expires, levy.returned),
        (3854, expires, true)
    );
    assert_eq!(sim.game.players.get(ACTOR).unwrap().gold, 0);
    assert_eq!(sim.game.players.get(CITY_STATE).unwrap().units, units);
    assert_levy_offer(&sim, None);
}

#[test]
fn levy_commands_finish_diplomacy_and_keep_public_reports() {
    let (mut sim, units) = fixture(GameSpeed::Quick);
    sim.game.players.get_mut(ACTOR).unwrap().gold = 7709;
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    let mut checked = sim.game.clone();
    let mut raw = sim.game.clone();
    let mut helper = sim.game.clone();
    let command = DiplomaticCommand::LevyArmy {
        city_state: CITY_STATE,
    };

    let report = sim.execute(ACTOR, levy_command()).unwrap();
    let checked_report =
        diplomacy::apply_checked(&sim.rules, &mut checked, ACTOR, command.clone()).unwrap();
    let raw_report = diplomacy::apply(&sim.rules, &mut raw, ACTOR, command);
    assert_eq!(checked_report, ["Diplomatic action completed"]);
    assert_eq!(raw_report, checked_report);
    assert!(report.events.starts_with(&checked_report));
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "Research boost: defensive_tactics")
    );
    assert_eq!(
        diplomacy::levy_army(&sim.rules, &mut helper, ACTOR, CITY_STATE),
        ["City-state 2 army levied for 20 rounds"]
    );

    for game in [&sim.game, &checked, &raw] {
        assert!(c6_sim::systems::is_at_war(game, CITY_STATE, RIVAL));
    }
    assert!(!c6_sim::systems::is_at_war(&helper, CITY_STATE, RIVAL));
    for game in [&sim.game, &checked, &raw, &helper] {
        assert_eq!(game.players.get(ACTOR).unwrap().gold, 0);
        let record = &game.systems.diplomacy.levies[0];
        assert_eq!((record.paid, record.expires), (7709, game.turn + 20));
        assert_eq!(record.units, units);
    }
}
