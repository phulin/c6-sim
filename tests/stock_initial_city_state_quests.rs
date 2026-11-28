use super::city_state_opening::found_city_state_capital;
use c6_sim::model::DistrictKind;
use c6_sim::{
    Command, Simulator,
    diplomacy::{self, Quest},
    engine::GameEvent,
    environment,
    ids::{CityId, PlayerId, PlotId},
    model::{Era, Religion},
    npc, query, religion,
    research::{self, ResearchKind},
    rng::Rng,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
};
use std::sync::Arc;

const MAJOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const ISSUER: PlayerId = PlayerId(2);

fn fixture(seed: u64) -> Simulator {
    let mut rules = Ruleset::stock();
    // This supplemental district falls outside the verified definition order.
    rules
        .districts
        .get_mut(DistrictKind::Preserve)
        .unwrap()
        .specialty = false;
    let rules = Arc::new(rules);
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!game.players.get(MAJOR).unwrap().met.contains(&ISSUER));
    assert!(!game.players.get(ISSUER).unwrap().met.contains(&MAJOR));
    game.rng.gameplay = Rng::stock_gameplay(seed);
    Simulator::new(rules, game).unwrap()
}

fn founded_fixture(seed: u64) -> Simulator {
    let mut sim = fixture(seed);
    found_city_state_capital(&mut sim, ISSUER);
    assert!(!sim.game.players.get(MAJOR).unwrap().met.contains(&ISSUER));
    assert!(!sim.game.players.get(RIVAL).unwrap().met.contains(&ISSUER));
    sim.game.rng.gameplay = Rng::stock_gameplay(seed);
    sim
}

fn encounter(sim: &mut Simulator, observer: PlayerId, target: PlayerId) {
    assert!(
        sim.game
            .players
            .get_mut(observer)
            .unwrap()
            .met
            .insert(target)
    );
    diplomacy::on_players_met(&sim.rules, &mut sim.game, observer, target);
}

fn envoys(sim: &Simulator) -> u32 {
    sim.game
        .players
        .get(MAJOR)
        .unwrap()
        .envoys
        .get(&ISSUER)
        .copied()
        .unwrap_or(0)
}

fn quest(sim: &Simulator) -> Option<&Quest> {
    sim.player_view().unwrap().city_state_quest(ISSUER)
}

fn capital(sim: &Simulator) -> (CityId, PlotId) {
    let id = sim.game.players.get(ISSUER).unwrap().capital.unwrap();
    (id, sim.game.cities.get(id).unwrap().plot)
}

#[test]
fn contact_in_either_direction_draws_once_and_survives_reload() {
    for (observer, target) in [(MAJOR, ISSUER), (ISSUER, MAJOR)] {
        let mut sim = fixture(0);
        let rng = sim.game.rng.clone();
        assert_eq!(quest(&sim), None);
        assert_eq!(envoys(&sim), 0);
        encounter(&mut sim, observer, target);
        assert!(
            sim.game
                .players
                .get(target)
                .unwrap()
                .met
                .contains(&observer)
        );
        assert_eq!(quest(&sim), Some(&Quest::TradeRoute));
        assert_eq!(envoys(&sim), 1);
        assert_eq!(sim.game.rng.gameplay.state, 12_345);
        assert_eq!(sim.game.rng.map, rng.map);
        assert_eq!(sim.game.rng.policy, rng.policy);

        let snapshot = sim.snapshot_json().unwrap();
        let mut loaded = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
        diplomacy::on_players_met(&loaded.rules, &mut loaded.game, target, observer);
        assert_eq!(loaded.snapshot_json().unwrap(), snapshot);
        assert_eq!(quest(&loaded), Some(&Quest::TradeRoute));
    }
}

#[test]
fn a_checked_move_publishes_the_quest_during_first_contact() {
    let mut sim = fixture(0);
    assert_eq!(sim.game.players.get(ISSUER).unwrap().capital, None);
    let major_unit = sim.game.players.get(MAJOR).unwrap().units[0];
    let start = sim.game.units.get(major_unit).unwrap().plot;
    let unit = sim.game.players.get(ISSUER).unwrap().units[0];
    let open = |plot| {
        let tile = sim.game.board.get(plot).unwrap();
        query::is_passable_land(tile)
            && tile.owner.is_none()
            && !sim.game.units.iter().any(|(_, unit)| unit.plot == plot)
    };
    let (from, to) = sim
        .game
        .board
        .neighbors(start)
        .into_iter()
        .filter(|&plot| open(plot))
        .find_map(|to| {
            sim.game
                .board
                .neighbors(to)
                .into_iter()
                .find(|&from| open(from) && sim.game.board.distance(start, from) == Some(2))
                .map(|from| (from, to))
        })
        .unwrap();
    sim.game.units.get_mut(unit).unwrap().plot = from;
    sim.game.active_player = ISSUER;
    sim.decision_session()
        .execute(ISSUER, Command::MoveUnit { unit, to })
        .unwrap();
    assert!(sim.game.players.get(ISSUER).unwrap().met.contains(&MAJOR));
    assert_eq!(sim.game.players.get(ISSUER).unwrap().capital, None);
    sim.game.active_player = MAJOR;
    assert!(quest(&sim).is_some());
    assert_eq!(envoys(&sim), 1);
}

#[test]
fn parameter_draws_use_stock_definition_order() {
    for (seed, requested, rng_state) in [
        (1, Quest::TrainUnit("spearman".into()), 2_524_885_223),
        (
            13,
            Quest::ConstructDistrict(DistrictKind::Encampment),
            3_055_414_739,
        ),
        (2, Quest::BoostTechnology("archery".into()), 1_495_354_192),
        (3, Quest::BoostCivic("craftsmanship".into()), 465_823_161),
    ] {
        let mut sim = fixture(seed);
        let player = sim.game.players.get(MAJOR).unwrap();
        // Opening sight triggers the Astrology Eureka, so it drops out of the pool.
        assert!(player.boosted_techs.contains("astrology"));
        assert!(!player.technologies.contains("bronze_working"));
        assert!(player.cities.is_empty());
        let mut expected_rng = sim.game.rng.clone();
        expected_rng.gameplay = Rng::stock_gameplay(rng_state);
        encounter(&mut sim, MAJOR, ISSUER);
        assert_eq!(quest(&sim), Some(&requested), "seed {seed}");
        assert_eq!(sim.game.rng, expected_rng, "seed {seed}");
    }
}

#[test]
fn eureka_completes_before_founding_and_envoy_credit_requires_contact() {
    for has_contact in [true, false] {
        let mut sim = fixture(2);
        encounter(&mut sim, MAJOR, ISSUER);
        let objective = Quest::BoostTechnology("archery".into());
        assert_eq!(quest(&sim), Some(&objective));
        if !has_contact {
            sim.game.players.get_mut(MAJOR).unwrap().met.remove(&ISSUER);
            sim.game.players.get_mut(ISSUER).unwrap().met.remove(&MAJOR);
        }

        assert!(
            research::grant_boost(
                &sim.rules,
                &mut sim.game,
                MAJOR,
                "archery",
                ResearchKind::Technology,
            )
            .unwrap()
        );

        assert_eq!(sim.game.players.get(ISSUER).unwrap().capital, None);
        assert_eq!(envoys(&sim), 1 + u32::from(has_contact));
        let diplomacy = &sim.game.systems.diplomacy;
        assert!(diplomacy.city_states[&ISSUER].quests.is_empty());
        assert!(
            diplomacy
                .quest_completed_era
                .contains(&(ISSUER, MAJOR, Era::Ancient))
        );
        assert!(
            !diplomacy
                .quest_failed_era
                .contains(&(ISSUER, MAJOR, Era::Ancient))
        );
    }
}

#[test]
fn declaring_war_cancels_a_quest_from_an_unfounded_city_state() {
    let mut sim = fixture(0);
    encounter(&mut sim, MAJOR, ISSUER);
    assert_eq!(quest(&sim), Some(&Quest::TradeRoute));

    sim.execute(
        MAJOR,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::DeclareWar {
            target: ISSUER,
            casus_belli: diplomacy::CasusBelli::Surprise,
        })),
    )
    .unwrap();

    assert_eq!(quest(&sim), None);
    let diplomacy = &sim.game.systems.diplomacy;
    assert!(
        diplomacy
            .quest_failed_era
            .contains(&(ISSUER, MAJOR, Era::Ancient))
    );
    assert!(diplomacy.quest_war_suspended.contains(&(ISSUER, MAJOR)));
}

#[test]
fn losing_the_last_unit_clears_an_unfounded_city_states_quests_and_envoys() {
    let mut sim = fixture(0);
    encounter(&mut sim, ISSUER, MAJOR);
    assert_eq!(quest(&sim), Some(&Quest::TradeRoute));
    encounter(&mut sim, ISSUER, RIVAL);
    assert_eq!(
        sim.game.systems.diplomacy.city_states[&ISSUER].quests.len(),
        2
    );
    let player = sim.game.players.get(ISSUER).unwrap();
    assert_eq!(player.capital, None);
    let roster = player.units.clone();
    let opening_unit = |kind: &str| {
        roster
            .iter()
            .copied()
            .find(|&unit| sim.game.units.get(unit).unwrap().kind == kind)
            .unwrap()
    };
    let settler = opening_unit("settler");
    let warrior = opening_unit("warrior");
    for unit in roster
        .into_iter()
        .filter(|&unit| unit != settler && unit != warrior)
    {
        sim.game.units.remove(unit);
    }
    sim.game.players.get_mut(ISSUER).unwrap().units = vec![settler, warrior];
    let unassigned = sim.game.players.get(MAJOR).unwrap().unassigned_envoys;

    sim.game.active_player = ISSUER;
    sim.execute(ISSUER, Command::DisbandUnit { unit: settler })
        .unwrap();
    let player = sim.game.players.get(ISSUER).unwrap();
    assert!(player.alive);
    assert_eq!(player.units, vec![warrior]);
    assert_eq!(
        sim.game.systems.diplomacy.city_states[&ISSUER].quests.len(),
        2
    );
    assert_eq!(envoys(&sim), 1);

    sim.execute(ISSUER, Command::DisbandUnit { unit: warrior })
        .unwrap();

    assert!(!sim.game.players.get(ISSUER).unwrap().alive);
    let diplomacy = &sim.game.systems.diplomacy;
    assert!(diplomacy.city_states[&ISSUER].quests.is_empty());
    assert!(diplomacy.quest_completed_era.is_empty());
    assert!(diplomacy.quest_failed_era.is_empty());
    assert_eq!(envoys(&sim), 0);
    assert_eq!(
        sim.game.players.get(MAJOR).unwrap().unassigned_envoys,
        unassigned
    );
}

fn levy_fixture() -> Simulator {
    let mut sim = fixture(0);
    encounter(&mut sim, MAJOR, ISSUER);
    diplomacy::grant_envoys(&sim.rules, &mut sim.game, MAJOR, ISSUER, 2);
    assert_eq!(diplomacy::suzerain(&sim.game, ISSUER), Some(MAJOR));
    sim.game
        .players
        .get_mut(MAJOR)
        .unwrap()
        .gold
        .set_cents(100_000);
    let army: Vec<_> = sim
        .game
        .players
        .get(ISSUER)
        .unwrap()
        .units
        .iter()
        .copied()
        .filter(|&id| sim.game.units.get(id).unwrap().kind == "warrior")
        .collect();
    let open: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.owner.is_none()
                && query::is_passable_land(tile)
                && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .take(army.len())
        .collect();
    assert_eq!(open.len(), army.len());
    for (id, plot) in army.into_iter().zip(open) {
        sim.game.units.get_mut(id).unwrap().plot = plot;
    }
    sim
}

fn levy_issuer(sim: &mut Simulator) {
    sim.execute(
        MAJOR,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::LevyArmy {
            city_state: ISSUER,
        })),
    )
    .unwrap();
}

#[test]
fn losing_the_last_levied_unit_defeats_its_unfounded_controller() {
    for city_state_survives in [true, false] {
        let mut sim = levy_fixture();
        let opening = sim.game.players.get(MAJOR).unwrap().units.clone();
        levy_issuer(&mut sim);
        let levied = sim.game.systems.diplomacy.levies[0].units.clone();
        assert_eq!(levied.len(), 2);
        for unit in opening {
            sim.execute(MAJOR, Command::DisbandUnit { unit }).unwrap();
        }
        assert!(sim.game.players.get(MAJOR).unwrap().alive);

        sim.game.active_player = ISSUER;
        if city_state_survives {
            sim.game.systems.diplomacy.levies[0].stock_turns_remaining = Some(1);
            diplomacy::on_player_turn(&sim.rules, &mut sim.game, ISSUER);
        } else {
            let roster = &sim.game.players.get(ISSUER).unwrap().units;
            let [settler] = roster[..] else {
                panic!("the levy should leave only the City-State's Settler");
            };
            sim.execute(ISSUER, Command::DisbandUnit { unit: settler })
                .unwrap();
        }
        assert!(!sim.game.players.get(MAJOR).unwrap().alive);
        assert_eq!(
            sim.game.players.get(ISSUER).unwrap().alive,
            city_state_survives
        );
        assert!(sim.game.systems.diplomacy.levies[0].returned);
        for unit in levied {
            assert_eq!(
                sim.game.units.get(unit).map(|unit| unit.owner),
                city_state_survives.then_some(ISSUER)
            );
        }
    }
}

#[test]
fn a_levy_that_defeats_an_unfounded_city_state_retains_its_army() {
    let mut sim = levy_fixture();
    let units = &sim.game.players.get(ISSUER).unwrap().units;
    let settler = *units
        .iter()
        .find(|&&id| sim.game.units.get(id).unwrap().kind == "settler")
        .unwrap();
    sim.game.active_player = ISSUER;
    sim.execute(ISSUER, Command::DisbandUnit { unit: settler })
        .unwrap();
    assert!(sim.game.players.get(ISSUER).unwrap().alive);
    let army = sim.game.players.get(ISSUER).unwrap().units.clone();
    assert_eq!(army.len(), 2);

    sim.game.active_player = MAJOR;
    let price = diplomacy::levy_price(&sim.rules, &sim.game, MAJOR, ISSUER);
    levy_issuer(&mut sim);

    assert!(!sim.game.players.get(ISSUER).unwrap().alive);
    assert_eq!(envoys(&sim), 0);
    assert_eq!(
        sim.game.players.get(MAJOR).unwrap().gold.cents(),
        100_000 - price
    );
    let levy = &sim.game.systems.diplomacy.levies[0];
    assert_eq!(levy.city_state, ISSUER);
    assert_eq!(levy.units, army);
    assert!(!levy.returned);
    assert_eq!(levy.stock_turns_remaining, Some(0));

    let snapshot = sim.snapshot_json().unwrap();
    let mut loaded = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
    loaded.game.turn = levy.expires + 1;
    assert!(diplomacy::advance_levies(&loaded.rules, &mut loaded.game).is_empty());
    for unit in army {
        assert_eq!(loaded.game.units.get(unit).unwrap().owner, MAJOR);
        assert!(diplomacy::is_levied_unit(&loaded.game, unit));
        assert!(
            loaded
                .validate(MAJOR, &Command::DisbandUnit { unit })
                .is_err()
        );
    }
}

#[test]
fn wartime_contact_and_an_existing_offer_skip_the_lottery() {
    let mut at_war = fixture(1);
    at_war.game.diplomacy.relation_mut(MAJOR, ISSUER).at_war = true;
    encounter(&mut at_war, ISSUER, MAJOR);
    assert_eq!(quest(&at_war), None);
    assert_eq!(at_war.game.rng.gameplay.state, 1);

    let mut offered = fixture(2);
    let authored = Quest::Research("pottery".into());
    offered
        .game
        .systems
        .diplomacy
        .city_states
        .get_mut(&ISSUER)
        .unwrap()
        .quests
        .insert(MAJOR, authored.clone());
    encounter(&mut offered, MAJOR, ISSUER);
    assert_eq!(quest(&offered), Some(&authored));
    assert_eq!(offered.game.rng.gameplay.state, 2);
}

#[test]
fn world_era_retries_peaceful_pairs_and_excludes_the_last_completed_kind() {
    let mut sim = founded_fixture(0);
    encounter(&mut sim, MAJOR, ISSUER);
    assert_eq!(quest(&sim), Some(&Quest::TradeRoute));
    let (destination, _) = capital(&sim);
    // The completed route has since expired, so Trade Route would otherwise be feasible.
    diplomacy::on_citystate_event(
        &sim.rules,
        &mut sim.game,
        &GameEvent::TradeEstablished {
            actor: MAJOR,
            origin: CityId(999),
            destination,
        },
    );
    assert_eq!(quest(&sim), None);
    assert_eq!(envoys(&sim), 2);
    encounter(&mut sim, ISSUER, RIVAL);
    let rival_quest = sim.game.systems.diplomacy.city_states[&ISSUER].quests[&RIVAL].clone();
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
    sim.game.systems.environment.world_era_transition_turn = Some(sim.game.turn + 1);
    environment::on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.world.era, Era::Ancient);
    assert_eq!(quest(&sim), None);

    let mut at_war = Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    };
    at_war.game.diplomacy.relation_mut(MAJOR, ISSUER).at_war = true;
    for game in [&mut sim, &mut at_war] {
        game.game.turn += 1;
        game.game.rng.gameplay = Rng::stock_gameplay(3);
        environment::on_round(&game.rules, &mut game.game);
        assert_eq!(game.game.world.era, Era::Classical);
        assert_eq!(
            game.game.systems.diplomacy.city_states[&ISSUER].quests[&RIVAL],
            rival_quest
        );
    }
    assert_eq!(quest(&sim), Some(&Quest::TrainUnit("galley".into())));
    assert_eq!(sim.game.rng.gameplay.state, 679_304_702);
    assert_eq!(quest(&at_war), None);
    assert_eq!(at_war.game.rng.gameplay.state, 3_310_558_080);
}

#[test]
fn world_era_can_reissue_the_same_kind_after_war_cancels_it() {
    let mut sim = founded_fixture(0);
    encounter(&mut sim, MAJOR, ISSUER);
    assert_eq!(quest(&sim), Some(&Quest::TradeRoute));
    diplomacy::enact_war_obligation(&mut sim.game, ISSUER, MAJOR).unwrap();
    assert_eq!(quest(&sim), None);
    assert!(
        sim.game
            .systems
            .diplomacy
            .quest_failed_era
            .contains(&(ISSUER, MAJOR, Era::Ancient))
    );
    diplomacy::peace_after_liberation(&mut sim.game, MAJOR, ISSUER);
    assert_eq!(quest(&sim), None);

    sim.game.turn += 1;
    sim.game.systems.environment.world_era_transition_turn = Some(sim.game.turn);
    sim.game.rng.gameplay = Rng::stock_gameplay(3);
    environment::on_round(&sim.rules, &mut sim.game);
    assert_eq!(sim.game.world.era, Era::Classical);
    assert_eq!(quest(&sim), Some(&Quest::TradeRoute));
    assert_eq!(sim.game.rng.gameplay.state, 465_823_161);
}

#[test]
fn only_unit_clearing_checks_whether_an_outpost_quest_has_become_impossible() {
    let mut sim = founded_fixture(1);
    let (_, center) = capital(&sim);
    let sites: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&plot| {
            sim.game
                .board
                .distance(center, plot)
                .is_some_and(|d| (2..=5).contains(&d))
        })
        .collect();
    let mut placed = sites
        .into_iter()
        .filter(|&plot| npc::place_camp(&mut sim.game, plot).is_ok());
    let first = placed.next().unwrap();
    let second = placed.next().unwrap();
    encounter(&mut sim, MAJOR, ISSUER);
    assert_eq!(quest(&sim), Some(&Quest::ClearBarbarianOutpost));
    assert_eq!(sim.game.rng.gameplay.state, 1_103_527_590);
    assert!(npc::remove_camp(&mut sim.game, first));
    assert_eq!(quest(&sim), Some(&Quest::ClearBarbarianOutpost));
    assert!(npc::remove_camp(&mut sim.game, second));
    diplomacy::on_round(&sim.rules, &mut sim.game);
    assert_eq!(quest(&sim), Some(&Quest::ClearBarbarianOutpost));
    assert_eq!(sim.game.rng.gameplay.state, 1_103_527_590);

    let distant_sites: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&plot| sim.game.board.distance(center, plot).is_some_and(|d| d > 5))
        .collect();
    let distant = distant_sites
        .into_iter()
        .find(|&plot| npc::place_camp(&mut sim.game, plot).is_ok())
        .unwrap();
    let unit = sim.game.players.get(RIVAL).unwrap().units[0];
    sim.game.units.get_mut(unit).unwrap().plot = distant;
    assert!(c6_sim::tactics::clear_outpost(
        &sim.rules,
        &mut sim.game,
        unit,
        distant
    ));
    let event = sim.game.flow.pending_events.pop_back().unwrap();
    diplomacy::on_citystate_event(&sim.rules, &mut sim.game, &event);
    assert_eq!(quest(&sim), None);
    assert!(sim.game.systems.diplomacy.quest_failed_era.contains(&(
        ISSUER,
        MAJOR,
        sim.game.world.era
    )));
    assert_eq!(envoys(&sim), 1);
}

#[test]
fn clearing_range_uses_the_unit_position_at_clearing() {
    for (unit_distance, rewarded) in [(5, true), (6, false)] {
        let mut sim = founded_fixture(1);
        let (_, center) = capital(&sim);
        let nearest_sites: Vec<_> = sim
            .game
            .board
            .ids()
            .filter(|&plot| {
                sim.game
                    .board
                    .distance(center, plot)
                    .is_some_and(|d| (2..=5).contains(&d))
            })
            .collect();
        let camp = nearest_sites
            .into_iter()
            .find(|&plot| npc::place_camp(&mut sim.game, plot).is_ok())
            .unwrap();
        encounter(&mut sim, MAJOR, ISSUER);
        assert_eq!(quest(&sim), Some(&Quest::ClearBarbarianOutpost));

        let unit = sim.game.players.get(MAJOR).unwrap().units[0];
        let position = sim
            .game
            .board
            .ids()
            .find(|&plot| sim.game.board.distance(center, plot) == Some(unit_distance))
            .unwrap();
        sim.game.units.get_mut(unit).unwrap().plot = position;
        assert!(c6_sim::tactics::clear_outpost(
            &sim.rules,
            &mut sim.game,
            unit,
            camp
        ));
        let event = sim.game.flow.pending_events.pop_back().unwrap();
        let encoded = serde_json::to_string(&event).unwrap();
        let event = serde_json::from_str(&encoded).unwrap();
        // The raider can move or disappear before an outstanding clearing event settles.
        let later_position = sim
            .game
            .board
            .ids()
            .find(|&plot| sim.game.board.distance(center, plot) == Some(11 - unit_distance))
            .unwrap();
        sim.game.units.get_mut(unit).unwrap().plot = later_position;
        diplomacy::on_citystate_event(&sim.rules, &mut sim.game, &event);
        assert_eq!(quest(&sim), None);
        assert_eq!(envoys(&sim), 1 + u32::from(rewarded));
    }
}

#[test]
fn the_founded_religion_must_convert_the_city_state_capital() {
    let mut sim = founded_fixture(0);
    let faith = sim.game.world.religions.insert(Religion {
        founder: MAJOR,
        name: "Test Religion".into(),
        ..Default::default()
    });
    sim.game.players.get_mut(MAJOR).unwrap().religion = Some(faith);
    encounter(&mut sim, MAJOR, ISSUER);
    assert_eq!(quest(&sim), Some(&Quest::ConvertCityStateReligion(faith)));
    assert_eq!(sim.game.rng.gameplay.state, 12_345);

    let (city, _) = capital(&sim);
    let event = GameEvent::ReligionConverted {
        actor: Some(RIVAL),
        source: religion::ConversionSource::Spread,
        city,
        city_owner: ISSUER,
        religion: faith,
    };
    diplomacy::on_citystate_event(&sim.rules, &mut sim.game, &event);
    assert_eq!(quest(&sim), Some(&Quest::ConvertCityStateReligion(faith)));
    religion::force_majority(&mut sim.game, city, faith);
    diplomacy::on_citystate_event(&sim.rules, &mut sim.game, &event);
    assert_eq!(quest(&sim), None);
    assert_eq!(envoys(&sim), 2);
}
