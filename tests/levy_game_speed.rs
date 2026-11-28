use super::city_state_opening::found_city_state_capital;
use crate::owner_activation;
use c6_sim::{
    Command, Simulator,
    action_space::Availability,
    content::stock_ruleset,
    diplomacy::{self, Command as DiplomaticCommand},
    engine::Error,
    ids::{PlayerId, UnitId},
    model::{Terrain, Treasury, Unit},
    query,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
};

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const CITY_STATE: PlayerId = PlayerId(2);

fn fixture(speed: GameSpeed) -> (Simulator, [UnitId; 3]) {
    fixture_with_city_state(speed, true)
}

fn fixture_with_city_state(speed: GameSpeed, founded: bool) -> (Simulator, [UnitId; 3]) {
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
    let mut sim = Simulator::new(rules.into(), game).unwrap();
    if founded {
        found_city_state_capital(&mut sim, CITY_STATE);
    }
    diplomacy::grant_envoys(&sim.rules, &mut sim.game, ACTOR, CITY_STATE, 3);

    let game = &mut sim.game;
    let warriors: Vec<_> = game
        .units
        .iter()
        .filter_map(|(id, unit)| (unit.owner == CITY_STATE && unit.kind == "warrior").then_some(id))
        .collect();
    let [warrior, second_warrior] = warriors[..] else {
        panic!("expected two starting Warriors");
    };
    let [first_plot, second_plot, third_plot] = game
        .board
        .ids()
        .filter(|&plot| {
            game.board
                .get(plot)
                .is_some_and(|tile| tile.owner.is_none() && query::is_passable_land(tile))
        })
        .filter(|&plot| game.units.iter().all(|(_, unit)| unit.plot != plot))
        .take(3)
        .collect::<Vec<_>>()[..]
    else {
        panic!("expected three open plots");
    };
    game.units.get_mut(warrior).unwrap().plot = first_plot;
    game.units.get_mut(second_warrior).unwrap().plot = second_plot;
    let slinger = game.units.insert(Unit {
        owner: CITY_STATE,
        kind: "slinger".into(),
        plot: third_plot,
        hp: 77,
        experience: 12,
        ..Default::default()
    });
    game.players
        .get_mut(CITY_STATE)
        .unwrap()
        .units
        .push(slinger);
    (sim, [warrior, second_warrior, slinger])
}

fn levy_command() -> Command {
    Command::System(SystemCommand::Diplomacy(DiplomaticCommand::LevyArmy {
        city_state: CITY_STATE,
    }))
}

fn assert_levy_offer(sim: &Simulator, price: Option<i32>) {
    let view = sim.player_view().unwrap();
    assert_eq!(view.levy_quote(CITY_STATE), price);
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
        (GameSpeed::Online, 5700, 15),
        (GameSpeed::Quick, 7500, 20),
        (GameSpeed::Standard, 11500, 30),
        (GameSpeed::Epic, 17200, 45),
        (GameSpeed::Marathon, 34500, 90),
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
        sim.game
            .players
            .get_mut(ACTOR)
            .unwrap()
            .gold
            .set_cents(price);
        assert_levy_offer(&sim, None);
        let before = sim.snapshot_json().unwrap();
        assert!(matches!(
            sim.execute(ACTOR, levy_command()),
            Err(Error::Invalid(message)) if message == "no eligible army or insufficient levy gold"
        ));
        assert_eq!(sim.snapshot_json().unwrap(), before);
        let raw_price = price / 100 * 256;
        sim.game.players.get_mut(ACTOR).unwrap().gold = Treasury::from_stock_q8(raw_price + 1);
        assert_levy_offer(&sim, Some(price));

        let expires = sim.game.turn + duration - 1;
        sim.execute(ACTOR, levy_command()).unwrap();
        assert_eq!(
            sim.game.players.get(ACTOR).unwrap().gold,
            Treasury::from_stock_q8(1)
        );
        assert_levy_offer(&sim, None);
        let levy = &sim.game.systems.diplomacy.levies[0];
        assert_eq!((levy.paid, levy.expires), (price, expires));
        assert_eq!(levy.stock_turns_remaining, Some(duration));
        assert_eq!(levy.units, units);
        for id in units {
            assert_eq!(sim.game.units.get(id).unwrap().owner, ACTOR);
        }

        let snapshot = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
        assert_eq!(sim.snapshot_json().unwrap(), snapshot);
        sim.game.turn = expires;
        assert!(diplomacy::advance_levies(&sim.rules, &mut sim.game).is_empty());
        assert!(diplomacy::on_player_turn(&sim.rules, &mut sim.game, ACTOR).is_empty());
        for _ in 1..duration {
            assert!(diplomacy::on_player_turn(&sim.rules, &mut sim.game, CITY_STATE).is_empty());
        }
        assert_eq!(
            sim.game.systems.diplomacy.levies[0].stock_turns_remaining,
            Some(1)
        );
        assert_eq!(
            diplomacy::on_player_turn(&sim.rules, &mut sim.game, CITY_STATE).len(),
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
fn levy_expires_before_city_state_readiness_at_its_own_activation() {
    let (mut sim, units) = fixture(GameSpeed::Standard);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .gold
        .set_cents(20_000);
    sim.execute(ACTOR, levy_command()).unwrap();
    sim.game.systems.diplomacy.levies[0].stock_turns_remaining = Some(1);
    for id in units {
        let unit = sim.game.units.get(id).unwrap();
        assert_eq!(unit.owner, ACTOR);
        assert!(unit.movement.is_empty());
        assert_eq!(unit.attacks_remaining, 1);
    }

    owner_activation::next_activation(&mut sim, ACTOR);

    assert!(sim.game.systems.diplomacy.levies[0].returned);
    for id in units {
        let unit = sim.game.units.get(id).unwrap();
        assert_eq!(unit.owner, CITY_STATE);
        assert!(!unit.movement.is_empty());
    }
}

#[test]
fn stock_levy_checks_combat_support_and_original_ownership_after_import() {
    let (mut sim, starting) = fixture(GameSpeed::Standard);
    let plots: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.owner.is_none()
                && query::is_passable_land(tile)
                && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .take(4)
        .collect();
    let mut add = |owner, kind: &str, plot| {
        let id = sim.game.units.insert(Unit {
            owner,
            kind: kind.into(),
            plot,
            hp: 100,
            ..Unit::default()
        });
        sim.game.players.get_mut(owner).unwrap().units.push(id);
        id
    };
    let scout = add(CITY_STATE, "scout", plots[0]);
    let engineer = add(CITY_STATE, "military_engineer", plots[1]);
    let builder = add(CITY_STATE, "builder", plots[2]);
    let transferred = add(RIVAL, "warrior", plots[3]);
    c6_sim::engine::transfer_unit(&sim.rules, &mut sim.game, transferred, CITY_STATE).unwrap();
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .gold
        .set_cents(31_501);
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();

    assert_levy_offer(&sim, Some(31_500));
    sim.execute(ACTOR, levy_command()).unwrap();
    let record = &sim.game.systems.diplomacy.levies[0];
    assert_eq!(
        record.units,
        [starting.as_slice(), &[scout, engineer]].concat()
    );
    for id in [builder, transferred] {
        assert_eq!(sim.game.units.get(id).unwrap().owner, CITY_STATE);
    }
}

#[test]
fn stock_levy_rechecks_a_defended_foreign_city_center() {
    let (sim, [warrior, ..]) = fixture(GameSpeed::Standard);
    let capital = sim.game.players.get(CITY_STATE).unwrap().capital.unwrap();
    let center = sim.game.cities.get(capital).unwrap().plot;
    let fallback = sim
        .game
        .board
        .neighbors(center)
        .into_iter()
        .find(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.owner.is_none_or(|owner| owner == CITY_STATE)
                && query::is_passable_land(tile)
                && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    for exit in [None, Some(fallback)] {
        let mut game = sim.game.clone();
        game.units.get_mut(warrior).unwrap().plot = center;
        let actor = game.players.get_mut(ACTOR).unwrap();
        actor.gold.set_cents(11_501);
        actor.discovered = exit.into_iter().collect();
        diplomacy::apply_checked(
            &sim.rules,
            &mut game,
            ACTOR,
            DiplomaticCommand::LevyArmy {
                city_state: CITY_STATE,
            },
        )
        .unwrap();
        assert_eq!(game.players.get(ACTOR).unwrap().gold.cents(), 1);
        assert_eq!(
            game.units.get(warrior).map(|u| (u.owner, u.plot)),
            exit.map(|plot| (ACTOR, plot))
        );
    }
}

#[test]
fn a_field_upgraded_levy_can_return_and_be_levied_again() {
    let (mut sim, [warrior, ..]) = fixture(GameSpeed::Standard);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .gold
        .set_cents(100_000);
    sim.execute(ACTOR, levy_command()).unwrap();
    let plot = sim.game.units.get(warrior).unwrap().plot;
    sim.game.board.get_mut(plot).unwrap().owner = Some(ACTOR);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .resources
        .insert("iron".into(), 50);
    c6_sim::engine::grant_research(&sim.rules, &mut sim.game, ACTOR, "iron_working", false)
        .unwrap();
    owner_activation::next_activation(&mut sim, ACTOR);

    sim.execute(ACTOR, Command::UpgradeUnit { unit: warrior })
        .unwrap();
    let replacement = sim.game.systems.diplomacy.levies[0].units[0];
    assert_ne!(replacement, warrior);
    assert!(diplomacy::is_levied_unit(&sim.game, replacement));
    sim.game.board.get_mut(plot).unwrap().owner = None;
    sim.game.systems.diplomacy.levies[0].stock_turns_remaining = Some(1);
    diplomacy::on_player_turn(&sim.rules, &mut sim.game, CITY_STATE);
    assert_eq!(sim.game.units.get(replacement).unwrap().owner, CITY_STATE);

    sim.execute(ACTOR, levy_command()).unwrap();
    assert!(diplomacy::is_levied_unit(&sim.game, replacement));
    assert_eq!(sim.game.units.get(replacement).unwrap().owner, ACTOR);
}

fn apply_failed_levied_upgrade(sim: &mut Simulator, warrior: UnitId) -> UnitId {
    let unit = sim.game.units.get_mut(warrior).unwrap();
    let origin = unit.plot;
    unit.movement = c6_sim::MovementPoints::ONE;
    unit.hp = 63;
    unit.experience = 12;
    c6_sim::tactics::grant_formation(
        &sim.rules,
        &mut sim.game,
        warrior,
        c6_sim::tactics::Formation::CorpsOrFleet,
    )
    .unwrap();
    // A Mountain under the source forces placement failure. Limit revealed plots
    // so the test also works with the older upgrade placement search.
    let tile = sim.game.board.get_mut(origin).unwrap();
    tile.terrain = Terrain::Mountain;
    tile.owner = Some(ACTOR);
    let actor = sim.game.players.get_mut(ACTOR).unwrap();
    actor.discovered = [origin].into_iter().collect();
    actor.resources.insert("iron".into(), 50);
    c6_sim::engine::grant_research(&sim.rules, &mut sim.game, ACTOR, "iron_working", false)
        .unwrap();

    let before = sim.game.systems.diplomacy.levies[0].units.clone();
    let report = sim
        .execute(ACTOR, Command::UpgradeUnit { unit: warrior })
        .unwrap();
    let prefix = format!("Unit {} upgraded to unit ", warrior.0);
    let replacement = UnitId(
        report
            .events
            .iter()
            .find_map(|event| event.strip_prefix(&prefix))
            .unwrap()
            .parse()
            .unwrap(),
    );
    let after = &sim.game.systems.diplomacy.levies[0].units;
    assert_eq!(after.len(), before.len());
    for (&old, &new) in before.iter().zip(after) {
        assert_eq!(new, if old == warrior { replacement } else { old });
    }
    assert!(!sim.game.units.contains(replacement));
    assert!(diplomacy::is_levied_unit(&sim.game, replacement));
    let snapshot = sim.snapshot_json().unwrap();
    *sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert!(diplomacy::is_levied_unit(&sim.game, replacement));
    assert_eq!(sim.snapshot_json().unwrap(), snapshot);
    replacement
}

fn owner_roster(sim: &Simulator, owner: PlayerId) -> serde_json::Value {
    serde_json::to_value(&sim.game.units).unwrap()["owner_rosters"][owner.0.to_string()].take()
}

fn held_unplaced_slots(sim: &Simulator, owner: PlayerId) -> Vec<(usize, serde_json::Value)> {
    owner_roster(sim, owner)["slots"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, slot)| slot.get("unplaced").is_some())
        .map(|(index, slot)| (index, slot.clone()))
        .collect()
}

#[test]
fn unplaced_levied_upgrade_is_recalled_on_schedule_or_lost_suzerainty() {
    for (interrupted, retained) in [(false, false), (true, false), (false, true)] {
        let (mut sim, [warrior, ..]) = fixture(GameSpeed::Standard);
        sim.game
            .players
            .get_mut(ACTOR)
            .unwrap()
            .gold
            .set_cents(100_000);
        sim.execute(ACTOR, levy_command()).unwrap();
        let upgrade = apply_failed_levied_upgrade(&mut sim, warrior);
        let total = c6_sim::unit_economy::total_gold_maintenance(&sim.rules, &sim.game, ACTOR);
        let mut unlinked = sim.game.clone();
        unlinked.systems.diplomacy.levies[0]
            .units
            .retain(|&id| id != upgrade);
        assert!(c6_sim::unit_economy::total_gold_maintenance(&sim.rules, &unlinked, ACTOR) > total);

        if retained {
            // A revived City-State can have both a retained and a scheduled levy.
            let levies = &mut sim.game.systems.diplomacy.levies;
            let mut old = levies[0].clone();
            old.stock_turns_remaining = Some(0);
            old.units = levies[0].units.drain(..2).collect();
            levies.push(old);
            let snapshot = sim.snapshot_json().unwrap();
            sim = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
        }
        if interrupted {
            diplomacy::grant_envoys(&sim.rules, &mut sim.game, RIVAL, CITY_STATE, 2);
            sim.game.players.get_mut(RIVAL).unwrap().unassigned_envoys = 1;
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
        } else {
            sim.game.systems.diplomacy.levies[0].stock_turns_remaining = Some(1);
            assert_eq!(
                diplomacy::on_player_turn(&sim.rules, &mut sim.game, CITY_STATE),
                ["City-state 2 levy returned"]
            );
        }

        assert!(sim.game.systems.diplomacy.levies[0].returned);
        if retained {
            let old = &sim.game.systems.diplomacy.levies[1];
            assert!(!old.returned);
            assert!(old.units.is_empty());
        }
        assert!(!diplomacy::is_levied_unit(&sim.game, upgrade));
        let [(source_index, source)]: [(usize, serde_json::Value); 1] =
            held_unplaced_slots(&sim, ACTOR).try_into().unwrap();
        let [(destination_index, destination)]: [(usize, serde_json::Value); 1] =
            held_unplaced_slots(&sim, CITY_STATE).try_into().unwrap();
        assert_eq!(source["id"], upgrade.0);
        assert_eq!(source["unplaced"]["upgrade"]["hp"], 63);
        assert_eq!(source["unplaced"]["upgrade"]["experience"], 12);
        assert_eq!(source["unplaced"]["formation"], "CorpsOrFleet");
        assert_eq!(source["unplaced"]["original_owner"], CITY_STATE.0);
        assert!(destination["id"].as_u64().unwrap() > u64::from(upgrade.0));
        assert_eq!(destination["unplaced"]["kind"], "legion");
        assert_eq!(destination["unplaced"]["owner"], CITY_STATE.0);
        assert_eq!(destination["unplaced"]["original_owner"], CITY_STATE.0);
        assert_eq!(destination["unplaced"]["formation"], "Single");
        assert!(destination["unplaced"].get("upgrade").is_none());
        assert!(destination["unplaced"].get("plot").is_none());

        // The upgraded unit is last in the controller's roster, although its
        // levy link still occupies the old Warrior's first position.
        let ids = &owner_roster(&sim, CITY_STATE)["stock_ids"];
        assert!(ids["counter"].is_number());
        assert_eq!(ids["epochs"][destination_index], ids["counter"]);
        let snapshot = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(sim.rules, &snapshot).unwrap();
        assert_eq!(held_unplaced_slots(&sim, ACTOR), [(source_index, source)]);
        assert_eq!(
            held_unplaced_slots(&sim, CITY_STATE),
            [(destination_index, destination)]
        );
        owner_activation::next_activation(&mut sim, ACTOR);
        assert!(held_unplaced_slots(&sim, ACTOR).is_empty());
        assert!(held_unplaced_slots(&sim, CITY_STATE).is_empty());
    }
}

#[test]
fn defeating_the_city_state_retires_its_scheduled_unplaced_levy_without_a_recipient() {
    let (mut sim, [warrior, ..]) = fixture_with_city_state(GameSpeed::Standard, false);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .gold
        .set_cents(100_000);
    sim.execute(ACTOR, levy_command()).unwrap();
    let upgrade = apply_failed_levied_upgrade(&mut sim, warrior);
    let before = owner_roster(&sim, CITY_STATE);

    let [settler] = sim.game.players.get(CITY_STATE).unwrap().units[..] else {
        panic!("the unfounded City-State should only have its Settler after the levy");
    };
    sim.game.active_player = CITY_STATE;
    sim.execute(CITY_STATE, Command::DisbandUnit { unit: settler })
        .unwrap();
    assert!(!sim.game.players.get(CITY_STATE).unwrap().alive);
    assert!(sim.game.systems.diplomacy.levies[0].returned);
    assert!(!diplomacy::is_levied_unit(&sim.game, upgrade));
    assert!(held_unplaced_slots(&sim, CITY_STATE).is_empty());
    assert_eq!(
        owner_roster(&sim, CITY_STATE)["stock_ids"]["counter"],
        before["stock_ids"]["counter"]
    );
    let [(_, source)]: [(usize, serde_json::Value); 1] =
        held_unplaced_slots(&sim, ACTOR).try_into().unwrap();
    assert_eq!(source["id"], upgrade.0);
}

#[test]
fn an_unscheduled_levy_keeps_its_unplaced_upgrade_after_city_state_defeat() {
    let (mut sim, [warrior, ..]) = fixture_with_city_state(GameSpeed::Standard, false);
    let settler = sim
        .game
        .players
        .get(CITY_STATE)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&id| sim.game.units.get(id).unwrap().kind == "settler")
        .unwrap();
    sim.game.active_player = CITY_STATE;
    sim.execute(CITY_STATE, Command::DisbandUnit { unit: settler })
        .unwrap();
    sim.game.active_player = ACTOR;
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .gold
        .set_cents(100_000);
    sim.execute(ACTOR, levy_command()).unwrap();
    assert!(!sim.game.players.get(CITY_STATE).unwrap().alive);
    let upgrade = apply_failed_levied_upgrade(&mut sim, warrior);

    sim.game.turn = sim.game.systems.diplomacy.levies[0].expires + 1;
    assert!(diplomacy::advance_levies(&sim.rules, &mut sim.game).is_empty());
    let levy = &sim.game.systems.diplomacy.levies[0];
    assert_eq!(levy.stock_turns_remaining, Some(0));
    assert!(!levy.returned);
    assert!(diplomacy::is_levied_unit(&sim.game, upgrade));
    assert!(held_unplaced_slots(&sim, ACTOR).is_empty());
}

#[test]
fn a_legacy_levy_returns_on_its_saved_round_and_can_be_levied_again() {
    let (mut sim, units) = fixture(GameSpeed::Standard);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .gold
        .set_cents(100_000);
    sim.execute(ACTOR, levy_command()).unwrap();
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let saved = &mut snapshot["game"];
    saved["systems"]["diplomacy"]["levies"][0]
        .as_object_mut()
        .unwrap()
        .remove("stock_turns_remaining");
    for unit in units {
        saved["units"]["slots"][unit.0 as usize]
            .as_object_mut()
            .unwrap()
            .remove("original_owner");
    }
    let mut sim = Simulator::from_snapshot_json(sim.rules, &snapshot.to_string()).unwrap();
    sim.game.turn = sim.game.systems.diplomacy.levies[0].expires;
    assert!(diplomacy::advance_levies(&sim.rules, &mut sim.game).is_empty());
    assert_eq!(
        diplomacy::on_player_turn(&sim.rules, &mut sim.game, CITY_STATE).len(),
        1
    );
    assert!(sim.game.systems.diplomacy.levies[0].returned);
    assert_levy_offer(&sim, Some(11_500));
}

#[test]
fn quick_levy_uses_whole_gold_and_expires_on_the_city_states_activation() {
    let (mut sim, [warrior, ..]) = fixture(GameSpeed::Quick);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .gold
        .set_cents(7709);
    let unit = sim.game.units.get_mut(warrior).unwrap();
    unit.movement = c6_sim::MovementPoints::ONE;
    unit.attacks_remaining = 2;

    assert_levy_offer(&sim, Some(7500));
    let round = sim.game.turn;
    sim.execute(ACTOR, levy_command()).unwrap();
    let levy = &sim.game.systems.diplomacy.levies[0];
    assert_eq!(
        (levy.paid, levy.expires, levy.stock_turns_remaining),
        (7500, round + 19, Some(20))
    );
    let unit = sim.game.units.get(warrior).unwrap();
    assert_eq!(
        (unit.owner, unit.movement, unit.attacks_remaining),
        (ACTOR, c6_sim::MovementPoints::ZERO, 1)
    );
    sim.game.turn = round + 19;
    assert!(diplomacy::advance_levies(&sim.rules, &mut sim.game).is_empty());
    for _ in 0..19 {
        assert!(diplomacy::on_player_turn(&sim.rules, &mut sim.game, CITY_STATE).is_empty());
    }
    assert_eq!(
        diplomacy::on_player_turn(&sim.rules, &mut sim.game, CITY_STATE).len(),
        1
    );
    assert_eq!(sim.game.units.get(warrior).unwrap().owner, CITY_STATE);
}

#[test]
fn discounted_levy_keeps_its_paid_terms_when_suzerainty_ends_early() {
    let (mut sim, units) = fixture(GameSpeed::Quick);
    let actor = sim.game.players.get_mut(ACTOR).unwrap();
    actor.civilization = "sumeria".into();
    actor.leader = "gilgamesh".into();
    actor.gold.set_cents(3701);
    assert_eq!(
        diplomacy::levy_price(&sim.rules, &sim.game, ACTOR, CITY_STATE),
        3700
    );
    assert_levy_offer(&sim, Some(3700));
    let expires = sim.game.turn + 19;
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
        (3700, expires, false)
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
        (3700, expires, true)
    );
    assert_eq!(sim.game.players.get(ACTOR).unwrap().gold.cents(), 1);
    assert_eq!(sim.game.players.get(CITY_STATE).unwrap().units, units);
    assert_levy_offer(&sim, None);
}

#[test]
fn levy_commands_finish_diplomacy_and_keep_public_reports() {
    let (mut sim, units) = fixture(GameSpeed::Quick);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .gold
        .set_cents(7501);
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
        assert_eq!(game.players.get(ACTOR).unwrap().gold.cents(), 1);
        let record = &game.systems.diplomacy.levies[0];
        assert_eq!((record.paid, record.expires), (7500, game.turn + 19));
        assert_eq!(record.units, units);
    }
}
