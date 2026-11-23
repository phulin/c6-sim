//! Independent public-rules regression coverage; not original-engine parity.
use c6_sim::{
    MovementPoints,
    content::stock_ruleset,
    diplomacy::{self as d, CasusBelli},
    engine::{AttackTarget, Command, Simulator},
    ids::*,
    model::*,
    setup::{GameConfig, new_game},
    systems::{CaptureDisposition, SystemCommand},
    visibility,
};
use std::sync::Arc;

fn fixture(cyrus: bool) -> (Simulator, CityId, UnitId) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 4,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.cities = Default::default();
    game.districts = Default::default();
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
    for tile in &mut game.board.plots {
        *tile = Plot::default();
    }
    game.board.river_edges.clear();
    game.board.cliff_edges.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.cities.clear();
        p.capital = None;
        p.capital_identity = None;
        p.visible.clear();
        p.discovered.clear();
        p.known_plots.clear();
        p.met.extend((0..3).map(PlayerId));
        p.research.selected = Some("pottery".into());
        p.civic_research.selected = Some("code_of_laws".into());
    }
    let actor = game.players.get_mut(PlayerId(0)).unwrap();
    actor.civilization = if cyrus { "persia" } else { "rome" }.into();
    actor.leader = if cyrus { "cyrus" } else { "trajan" }.into();
    game.turn = 10;
    game.active_player = PlayerId(0);
    let city = game.cities.insert(City {
        owner: PlayerId(1),
        founder: PlayerId(1),
        plot: PlotId(2),
        population: 5,
        hp: 1,
        loyalty: 100,
        territory: [PlotId(2)].into(),
        ..Default::default()
    });
    game.players.get_mut(PlayerId(1)).unwrap().cities.push(city);
    let center = game.districts.insert(District {
        city,
        kind: "city_center".into(),
        plot: PlotId(2),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    let tile = game.board.get_mut(PlotId(2)).unwrap();
    tile.district = Some(center);
    tile.city = Some(city);
    tile.owner = Some(PlayerId(1));
    // Keep the victim alive for peace negotiations after losing the target city.
    let reserve = game.cities.insert(City {
        owner: PlayerId(1),
        founder: PlayerId(1),
        plot: PlotId(10),
        population: 4,
        hp: 200,
        loyalty: 100,
        territory: [PlotId(10)].into(),
        ..Default::default()
    });
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .cities
        .push(reserve);
    let center = game.districts.insert(District {
        city: reserve,
        kind: "city_center".into(),
        plot: PlotId(10),
        ..Default::default()
    });
    game.cities.get_mut(reserve).unwrap().districts.push(center);
    let tile = game.board.get_mut(PlotId(10)).unwrap();
    tile.city = Some(reserve);
    tile.owner = Some(PlayerId(1));
    tile.district = Some(center);
    let unit = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: "tank".into(),
        plot: PlotId(1),
        hp: 100,
        movement: MovementPoints::from_whole(4),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(PlayerId(0)).unwrap().units.push(unit);
    visibility::refresh_visibility(&rules, &mut game);
    (Simulator::new(Arc::new(rules), game).unwrap(), city, unit)
}
fn declare(sim: &mut Simulator) {
    sim.execute(
        PlayerId(0),
        Command::System(SystemCommand::DeclareWar {
            target: PlayerId(1),
        }),
    )
    .unwrap();
}
fn capture(sim: &mut Simulator, city: CityId, unit: UnitId) {
    sim.execute(
        PlayerId(0),
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker: unit,
            target: AttackTarget::City(city),
        },
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().owner, PlayerId(0));
}
fn balance(sim: &Simulator) -> i32 {
    d::grievances(&sim.game, PlayerId(1), PlayerId(0))
}
fn event_cost(sim: &Simulator, reason: &str) -> i32 {
    sim.game
        .systems
        .diplomacy
        .grievances
        .iter()
        .filter(|g| g.victim == PlayerId(1) && g.offender == PlayerId(0) && g.reason == reason)
        .map(|g| g.remaining)
        .sum()
}

fn resolve(sim: &mut Simulator, city: CityId, disposition: CaptureDisposition) {
    sim.execute(
        PlayerId(0),
        Command::System(SystemCommand::ResolveCapturedCity { city, disposition }),
    )
    .unwrap();
}

#[test]
fn declaration_keeps_surprise_identity_and_movement_callback() {
    for (cyrus, expected) in [(true, 100), (false, 150)] {
        let (mut sim, _, unit) = fixture(cyrus);
        declare(&mut sim);
        assert_eq!(balance(&sim), expected);
        assert_eq!(
            sim.game.systems.diplomacy.wars[&Diplomacy::key(PlayerId(0), PlayerId(1))].casus_belli,
            CasusBelli::Surprise
        );
        assert_eq!(
            c6_sim::civilization::complete::movement_bonus(&sim.rules, &sim.game, unit),
            if cyrus { 2 } else { 0 }
        );
        if cyrus {
            assert_eq!(
                sim.game.systems.civilization.players[&PlayerId(0)].movement_until,
                20
            );
        }
    }
}
#[test]
fn combat_capture_then_raze_charges_only_the_raze_cost() {
    for (cyrus, declaration, total) in [(true, 100, 60), (false, 150, 90)] {
        let (mut sim, city, unit) = fixture(cyrus);
        declare(&mut sim);
        capture(&mut sim, city, unit);
        assert_eq!(event_cost(&sim, "city occupied"), 0);
        assert!(!sim.game.cities.get(city).unwrap().occupied);
        assert!(!sim.game.systems.diplomacy.occupations.contains_key(&city));
        assert_eq!(sim.game.systems.diplomacy.conquests.len(), 1);
        resolve(&mut sim, city, CaptureDisposition::Raze);
        assert!(!sim.game.cities.contains(city));
        assert_eq!(balance(&sim), declaration + total);
        assert_eq!(event_cost(&sim, "city razed"), total);
        assert_eq!(event_cost(&sim, "city occupied"), 0);
        assert!(!sim.game.systems.diplomacy.occupations.contains_key(&city));
        assert_eq!(sim.game.systems.diplomacy.conquests.len(), 1);
    }
}
#[test]
fn liberation_applies_its_reduction_without_an_occupation_charge() {
    for (cyrus, declaration) in [(true, 100), (false, 150)] {
        let (mut sim, city, unit) = fixture(cyrus);
        declare(&mut sim);
        capture(&mut sim, city, unit);
        assert_eq!(balance(&sim), declaration);
        resolve(&mut sim, city, CaptureDisposition::Liberate);
        assert_eq!(sim.game.cities.get(city).unwrap().owner, PlayerId(1));
        assert_eq!(balance(&sim), declaration - 20);
        assert_eq!(event_cost(&sim, "city occupied"), 0);
        assert!(!sim.game.systems.diplomacy.occupations.contains_key(&city));
    }
}

#[test]
fn pending_capture_with_legacy_occupation_keeps_its_existing_charge() {
    for disposition in [CaptureDisposition::Keep, CaptureDisposition::Raze] {
        let (mut sim, city, unit) = fixture(true);
        declare(&mut sim);
        capture(&mut sim, city, unit);
        let state = sim.game.cities.get_mut(city).unwrap();
        state.occupied = true;
        state.owner_before_occupation = None;
        sim.game.systems.diplomacy.occupations.insert(
            city,
            d::Occupation {
                occupier: PlayerId(0),
                victim: PlayerId(1),
                grievances: 20,
            },
        );
        d::add_grievances(&mut sim.game, PlayerId(1), PlayerId(0), 20, "city occupied");
        let json = sim.snapshot_json().unwrap();
        let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();

        resolve(&mut restored, city, disposition);

        assert_eq!(event_cost(&restored, "city occupied"), 20);
        if disposition == CaptureDisposition::Keep {
            assert_eq!(
                restored
                    .game
                    .cities
                    .get(city)
                    .unwrap()
                    .owner_before_occupation,
                Some(PlayerId(1)),
            );
        }
        assert_eq!(
            event_cost(&restored, "city razed"),
            if disposition == CaptureDisposition::Raze {
                40
            } else {
                0
            }
        );
        assert_eq!(restored.game.systems.diplomacy.conquests.len(), 1);
    }
}

#[test]
fn city_state_conquest_and_raze_use_contacts_from_before_capture_visibility() {
    use c6_sim::engine::transfer_city;

    let (mut sim, city, attacker) = fixture(false);
    let (captor, victim, witness) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let spare = sim.game.players.get(victim).unwrap().cities[1];
    transfer_city(&sim.rules, &mut sim.game, spare, witness).unwrap();
    sim.game.players.get_mut(victim).unwrap().kind = PlayerKind::CityState;
    sim.game.systems.environment.carbon = Default::default();
    let late_witness = PlayerId(3);
    sim.game
        .players
        .get_mut(late_witness)
        .unwrap()
        .met
        .remove(&victim);
    sim.game.diplomacy.relation_mut(victim, captor).at_war = true;
    sim.game
        .diplomacy
        .relation_mut(late_witness, witness)
        .friendship = true;
    // These units become visible to each other at the capture's visibility checkpoint.
    let meeting = PlotId(100);
    for (owner, plot) in [
        (victim, meeting),
        (late_witness, sim.game.board.neighbors(meeting)[0]),
    ] {
        let id = sim.game.units.insert(Unit {
            owner,
            kind: "warrior".into(),
            plot,
            hp: 100,
            ..Default::default()
        });
        sim.game.players.get_mut(owner).unwrap().units.push(id);
    }
    assert!(sim.game.players.get(witness).unwrap().met.contains(&victim));
    assert!(
        !sim.game
            .players
            .get(late_witness)
            .unwrap()
            .met
            .contains(&victim)
    );

    capture(&mut sim, city, attacker);

    assert!(
        sim.game
            .players
            .get(late_witness)
            .unwrap()
            .met
            .contains(&victim)
    );
    assert_eq!(d::grievances(&sim.game, witness, captor), 50);
    assert_eq!(d::grievances(&sim.game, late_witness, captor), 0);
    assert_eq!(d::grievances(&sim.game, victim, captor), 0);
    let json = sim.snapshot_json().unwrap();
    let mut kept = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    resolve(&mut kept, city, CaptureDisposition::Keep);
    assert_eq!(d::grievances(&kept.game, victim, captor), 20);
    assert_eq!(d::grievances(&kept.game, witness, captor), 50);
    assert_eq!(d::grievances(&kept.game, late_witness, captor), 0);

    let mut razed = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    resolve(&mut razed, city, CaptureDisposition::Raze);
    assert_eq!(d::grievances(&razed.game, victim, captor), 60);
    assert_eq!(d::grievances(&razed.game, witness, captor), 100);
    assert_eq!(d::grievances(&razed.game, late_witness, captor), 0);
    assert_eq!(razed.game.systems.diplomacy.conquests.len(), 1);
    assert_eq!(kept.game.active_player, captor);
    let view = kept.player_view().unwrap();
    let report = view.conquest_reports().next().unwrap();
    assert_eq!(
        (report.city, report.conqueror, report.victim),
        (city, captor, victim)
    );
    assert!(
        serde_json::to_value(report)
            .unwrap()
            .get("city_state_observers")
            .is_none()
    );
}

#[test]
fn defeating_a_major_charges_elimination_at_capture_and_occupation_at_keep() {
    let (mut sim, city, attacker) = fixture(true);
    let (captor, victim, observer) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let spare = sim.game.players.get(victim).unwrap().cities[1];
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, spare, observer).unwrap();
    sim.game
        .players
        .get_mut(observer)
        .unwrap()
        .met
        .remove(&victim);
    declare(&mut sim);

    capture(&mut sim, city, attacker);

    assert!(!sim.game.players.get(victim).unwrap().alive);
    assert_eq!(d::grievances(&sim.game, observer, captor), 150);
    assert_eq!(event_cost(&sim, "city occupied"), 0);
    resolve(&mut sim, city, CaptureDisposition::Keep);
    assert_eq!(event_cost(&sim, "city occupied"), 20);
    assert_eq!(d::grievances(&sim.game, observer, captor), 150);
}

#[test]
fn raw_surprise_snapshot_uses_current_identity_for_future_capture_penalties() {
    let (mut sim, city, unit) = fixture(false);
    declare(&mut sim);
    sim.game.players.get_mut(PlayerId(0)).unwrap().civilization = "persia".into();
    sim.game.players.get_mut(PlayerId(0)).unwrap().leader = "cyrus".into();
    let json = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    capture(&mut restored, city, unit);
    resolve(&mut restored, city, CaptureDisposition::Keep);
    assert_eq!(event_cost(&restored, "city occupied"), 20);
    assert_eq!(event_cost(&restored, "war declaration"), 150);
    assert_eq!(
        restored.game.systems.diplomacy.wars[&Diplomacy::key(PlayerId(0), PlayerId(1))].casus_belli,
        CasusBelli::Surprise
    );
}
#[test]
fn penalty_normalization_uses_captor_not_opponent_identity() {
    let (mut sim, city, unit) = fixture(false);
    sim.game.players.get_mut(PlayerId(1)).unwrap().civilization = "persia".into();
    sim.game.players.get_mut(PlayerId(1)).unwrap().leader = "cyrus".into();
    sim.game.systems.diplomacy.wars.insert(
        Diplomacy::key(PlayerId(0), PlayerId(1)),
        d::War {
            aggressor: PlayerId(1),
            started: 10,
            casus_belli: CasusBelli::Surprise,
        },
    );
    sim.game
        .diplomacy
        .relation_mut(PlayerId(0), PlayerId(1))
        .at_war = true;
    capture(&mut sim, city, unit);
    resolve(&mut sim, city, CaptureDisposition::Keep);
    assert_eq!(balance(&sim), 30);
}

#[test]
fn formal_and_advanced_war_penalties_are_unchanged_for_cyrus() {
    let (sim, _, _) = fixture(true);
    for cause in [
        CasusBelli::Formal,
        CasusBelli::HolyWar,
        CasusBelli::Liberation,
        CasusBelli::Reconquest,
        CasusBelli::Protectorate,
        CasusBelli::Colonial,
        CasusBelli::TerritorialExpansion,
        CasusBelli::GoldenAge,
        CasusBelli::Retribution,
        CasusBelli::Ideological,
    ] {
        assert_eq!(
            c6_sim::civilization::complete::effective_war_penalties(&sim.game, PlayerId(0), cause),
            cause
        );
    }
}

#[test]
fn peace_ceding_retains_normalized_occupation_cost() {
    for (cyrus, declaration, occupied) in [(true, 100, 20), (false, 150, 30)] {
        let (mut sim, city, unit) = fixture(cyrus);
        declare(&mut sim);
        capture(&mut sim, city, unit);
        assert_eq!(balance(&sim), declaration);
        assert!(!sim.game.cities.get(city).unwrap().occupied);
        let keep = Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Keep,
        });
        sim.execute(PlayerId(0), keep.clone()).unwrap();
        assert!(sim.execute(PlayerId(0), keep).is_err());
        assert!(sim.game.cities.get(city).unwrap().occupied);
        assert_eq!(event_cost(&sim, "city occupied"), occupied);
        assert_eq!(
            sim.game.systems.diplomacy.occupations[&city].grievances,
            occupied
        );
        assert_eq!(sim.game.systems.diplomacy.conquests.len(), 1);
        sim.game.turn += 10;
        let terms = d::Terms {
            peace: true,
            ..Default::default()
        };
        d::apply_checked(
            &sim.rules,
            &mut sim.game,
            PlayerId(0),
            d::Command::Propose {
                target: PlayerId(1),
                give: terms.clone(),
                receive: terms,
                duration: 10,
            },
        )
        .unwrap();
        d::apply_checked(
            &sim.rules,
            &mut sim.game,
            PlayerId(1),
            d::Command::Respond {
                offer: 0,
                accept: true,
            },
        )
        .unwrap();
        assert_eq!(balance(&sim), declaration + occupied * 2);
        assert_eq!(event_cost(&sim, "city ceded at peace"), occupied);
        assert!(!sim.game.systems.diplomacy.occupations.contains_key(&city));
    }
}

#[test]
fn pending_capture_blocks_peace_until_the_disposition_is_resolved() {
    let (mut sim, city, unit) = fixture(true);
    declare(&mut sim);
    sim.game.turn += 10;
    let terms = d::Terms {
        peace: true,
        ..Default::default()
    };
    sim.game.active_player = PlayerId(1);
    sim.execute(
        PlayerId(1),
        Command::System(SystemCommand::Diplomacy(d::Command::Propose {
            target: PlayerId(0),
            give: terms.clone(),
            receive: terms,
            duration: 10,
        })),
    )
    .unwrap();
    sim.game.active_player = PlayerId(0);
    capture(&mut sim, city, unit);
    let accept = Command::System(SystemCommand::Diplomacy(d::Command::Respond {
        offer: 0,
        accept: true,
    }));
    let pending = sim.snapshot_json().unwrap();
    assert_eq!(
        sim.execute(PlayerId(0), accept.clone()).unwrap_err(),
        c6_sim::engine::Error::Invalid(
            "resolve captured city disposition before other actions".into()
        ),
    );
    assert_eq!(sim.snapshot_json().unwrap(), pending);

    resolve(&mut sim, city, CaptureDisposition::Keep);
    sim.execute(PlayerId(0), accept).unwrap();

    assert_eq!(event_cost(&sim, "city occupied"), 20);
    assert_eq!(event_cost(&sim, "city ceded at peace"), 20);
    assert_eq!(balance(&sim), 140);
    assert!(!sim.game.cities.get(city).unwrap().occupied);
    assert!(!sim.game.systems.diplomacy.occupations.contains_key(&city));
}
