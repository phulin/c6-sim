//! Independent public-rules regression coverage; not original-engine parity.
use c6_sim::{
    MovementPoints,
    action_space::{ActionFamily, Knowledge},
    congress::{Enactment, Resolution, Side, Target},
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
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for tile in &mut game.board.plots {
        *tile = Plot::default();
    }
    game.board.clear_rivers();
    game.systems.geography.river_names.clear();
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

fn accept_deal(sim: &mut Simulator, proposer: PlayerId, target: PlayerId, proposal: d::Command) {
    let offer = sim.game.systems.diplomacy.offers.len() as u32;
    d::apply_checked(&sim.rules, &mut sim.game, proposer, proposal).unwrap();
    d::apply_checked(
        &sim.rules,
        &mut sim.game,
        target,
        d::Command::Respond {
            offer,
            accept: true,
        },
    )
    .unwrap();
    assert_eq!(
        sim.game.systems.diplomacy.offers[offer as usize].outcome,
        Some(d::OfferOutcome::Accepted)
    );
}

fn cede_proposal(recipient: PlayerId, city: CityId, peace: bool) -> d::Command {
    d::Command::Propose {
        target: recipient,
        give: d::Terms {
            ceded_cities: vec![city],
            peace,
            ..Default::default()
        },
        receive: d::Terms {
            peace,
            ..Default::default()
        },
        duration: 10,
    }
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
    for (cyrus, declaration, total) in [(true, 100, 225), (false, 150, 225)] {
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
        let mut legacy: serde_json::Value =
            serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
        legacy["game"]["systems"]["diplomacy"]["conquests"][0]
            .as_object_mut()
            .unwrap()
            .remove("grievances_at_disposition")
            .unwrap();
        let json = serde_json::to_string(&legacy).unwrap();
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
                205
            } else {
                0
            }
        );
        assert_eq!(restored.game.systems.diplomacy.conquests.len(), 1);
    }
}

#[test]
fn city_state_keep_and_raze_check_contact_at_disposition() {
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
    assert_eq!(d::grievances(&sim.game, witness, captor), 0);
    assert_eq!(d::grievances(&sim.game, late_witness, captor), 0);
    assert_eq!(d::grievances(&sim.game, victim, captor), 0);
    let json = sim.snapshot_json().unwrap();
    let mut kept = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    resolve(&mut kept, city, CaptureDisposition::Keep);
    assert_eq!(d::grievances(&kept.game, victim, captor), 0);
    assert_eq!(d::grievances(&kept.game, witness, captor), 50);
    assert_eq!(d::grievances(&kept.game, late_witness, captor), 50);

    // Keep requires both contacts, while Raze only checks contact with the conqueror.
    sim.game
        .players
        .get_mut(witness)
        .unwrap()
        .met
        .remove(&captor);
    sim.game
        .players
        .get_mut(late_witness)
        .unwrap()
        .met
        .remove(&victim);
    let mut razed = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    razed.game.players.get_mut(late_witness).unwrap().kind = PlayerKind::CityState;
    razed.game.systems.congress.active.push(Enactment {
        resolution: Resolution::PublicRelations,
        side: Side::B,
        target: Target::Player(captor),
        expires: razed.game.turn + 10,
    });
    resolve(&mut sim, city, CaptureDisposition::Keep);
    assert_eq!(d::grievances(&sim.game, witness, captor), 0);
    assert_eq!(d::grievances(&sim.game, late_witness, captor), 0);
    resolve(&mut razed, city, CaptureDisposition::Raze);
    assert_eq!(d::grievances(&razed.game, victim, captor), 50);
    assert_eq!(d::grievances(&razed.game, witness, captor), 0);
    assert_eq!(d::grievances(&razed.game, late_witness, captor), 50);
    assert_eq!(event_cost(&razed, "city-state razed"), 50);
    assert_eq!(event_cost(&razed, "city-state conquered"), 0);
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
fn defeated_major_grievances_follow_disposition_and_city_size() {
    let (mut sim, city, attacker) = fixture(true);
    let (captor, victim, observer, stranger) = (PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3));
    let spare = sim.game.players.get(victim).unwrap().cities[1];
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, spare, observer).unwrap();
    sim.game.cities.get_mut(spare).unwrap().population = 11;
    c6_sim::city_economy::assign_citizens(&sim.rules, &mut sim.game, spare);
    sim.game
        .players
        .get_mut(observer)
        .unwrap()
        .met
        .remove(&victim);
    sim.game
        .players
        .get_mut(stranger)
        .unwrap()
        .met
        .remove(&captor);
    declare(&mut sim);

    capture(&mut sim, city, attacker);

    assert!(!sim.game.players.get(victim).unwrap().alive);
    assert_eq!(d::grievances(&sim.game, observer, captor), 0);
    assert_eq!(event_cost(&sim, "city occupied"), 0);
    let mut razed =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    let dead_observer = razed.game.players.insert(Player {
        met: [captor].into(),
        ..Default::default()
    });
    let city_state = razed.game.players.insert(Player {
        kind: PlayerKind::CityState,
        met: [captor].into(),
        ..Default::default()
    });
    // A stale war relation and denouncement are present when the disposition is resolved.
    sim.game.diplomacy.relation_mut(observer, victim).at_war = true;
    sim.game.systems.diplomacy.denouncements.insert(
        d::directed_key(victim, observer),
        d::Denouncement {
            by: victim,
            since: 5,
            until: 30,
        },
    );
    resolve(&mut sim, city, CaptureDisposition::Keep);
    // The integer average of populations 4 and 11 is 7. Keep rounds the
    // reduction before doubling the charge and applying the wartime discount.
    assert_eq!(d::grievances(&sim.game, observer, captor), 52);
    assert_eq!(event_cost(&sim, "civilization eliminated"), 86);
    assert_eq!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .capture_grievance_penalties,
        Some([(victim, 86), (observer, 52)].into())
    );
    assert_eq!(d::grievances(&sim.game, stranger, captor), 0);
    assert_eq!(d::grievances(&sim.game, captor, captor), 0);

    resolve(&mut razed, city, CaptureDisposition::Raze);
    assert_eq!(d::grievances(&razed.game, observer, captor), 129);
    assert_eq!(d::grievances(&razed.game, dead_observer, captor), 129);
    assert_eq!(d::grievances(&razed.game, city_state, captor), 0);
    assert_eq!(event_cost(&razed, "city razed"), 129);
    assert_eq!(event_cost(&razed, "civilization eliminated"), 0);
    assert_eq!(d::grievances(&razed.game, stranger, captor), 0);
}

#[test]
fn legacy_pending_final_capture_keeps_its_existing_elimination_award() {
    let (mut sim, city, unit) = fixture(true);
    let (captor, victim, witness) = (PlayerId(0), PlayerId(1), PlayerId(2));
    let spare = sim.game.players.get(victim).unwrap().cities[1];
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, spare, witness).unwrap();
    declare(&mut sim);
    capture(&mut sim, city, unit);
    d::add_grievances(
        &mut sim.game,
        witness,
        captor,
        150,
        "civilization eliminated",
    );
    let mut legacy: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    legacy["game"]["systems"]["diplomacy"]["conquests"][0]
        .as_object_mut()
        .unwrap()
        .remove("grievances_at_disposition")
        .unwrap();
    let legacy = serde_json::to_string(&legacy).unwrap();

    let mut kept = Simulator::from_snapshot_json(sim.rules.clone(), &legacy).unwrap();
    resolve(&mut kept, city, CaptureDisposition::Keep);
    assert_eq!(d::grievances(&kept.game, witness, captor), 150);
    assert_eq!(event_cost(&kept, "city occupied"), 20);

    let mut razed = Simulator::from_snapshot_json(sim.rules.clone(), &legacy).unwrap();
    resolve(&mut razed, city, CaptureDisposition::Raze);
    assert_eq!(d::grievances(&razed.game, witness, captor), 150);
    assert_eq!(event_cost(&razed, "city razed"), 60);
}

#[test]
fn joint_war_partner_receives_no_grievances_for_keeping_the_last_capital() {
    let (mut sim, city, attacker) = fixture(false);
    let (captor, victim, partner, witness) = (PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3));
    let spare = sim.game.players.get(victim).unwrap().cities[1];
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, spare, partner).unwrap();
    let founder = sim.game.players.get_mut(victim).unwrap();
    founder.capital = Some(city);
    founder.capital_identity = Some(c6_sim::capital::CapitalIdentity {
        first_founded_plot: sim.game.cities.get(city).unwrap().plot,
        domination_city: city,
    });
    sim.game.world.victory_conditions = VictoryConditions::from_enabled(
        VictoryKind::ALL
            .into_iter()
            .filter(|&kind| kind != VictoryKind::Domination),
    );
    for player in [captor, partner] {
        sim.game
            .players
            .get_mut(player)
            .unwrap()
            .civics
            .insert("foreign_trade".into());
    }
    super::configuration_fixture::repair(&mut sim, captor);
    declare(&mut sim);
    let terms = d::Terms {
        joint_wars: vec![victim],
        ..Default::default()
    };
    d::apply_checked(
        &sim.rules,
        &mut sim.game,
        captor,
        d::Command::Propose {
            target: partner,
            give: terms.clone(),
            receive: terms,
            duration: 10,
        },
    )
    .unwrap();
    d::apply_checked(
        &sim.rules,
        &mut sim.game,
        partner,
        d::Command::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    sim.game
        .players
        .get_mut(witness)
        .unwrap()
        .met
        .remove(&victim);

    capture(&mut sim, city, attacker);

    assert!(!sim.game.players.get(victim).unwrap().alive);
    assert_eq!(d::grievances(&sim.game, witness, captor), 0);
    assert_eq!(d::grievances(&sim.game, partner, captor), 0);
    let mut restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    assert!(
        !restored
            .player_view()
            .unwrap()
            .captured_city_dispositions(city)
            .any(|d| d == CaptureDisposition::Raze)
    );
    resolve(&mut restored, city, CaptureDisposition::Keep);

    assert!(!restored.game.cities.get(city).unwrap().occupied);
    assert_eq!(d::grievances(&restored.game, partner, captor), 0);
    assert_eq!(d::grievances(&restored.game, witness, captor), 150);
    assert_eq!(event_cost(&restored, "civilization eliminated"), 150);
}

#[test]
fn raw_surprise_snapshot_keeps_its_capture_penalty_after_a_leader_change() {
    let (mut sim, city, unit) = fixture(false);
    declare(&mut sim);
    sim.game.players.get_mut(PlayerId(0)).unwrap().civilization = "persia".into();
    sim.game.players.get_mut(PlayerId(0)).unwrap().leader = "cyrus".into();
    let json = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    capture(&mut restored, city, unit);
    resolve(&mut restored, city, CaptureDisposition::Keep);
    assert_eq!(event_cost(&restored, "city occupied"), 75);
    assert_eq!(event_cost(&restored, "war declaration"), 150);
    assert_eq!(
        restored.game.systems.diplomacy.wars[&Diplomacy::key(PlayerId(0), PlayerId(1))].casus_belli,
        CasusBelli::Surprise
    );
}
#[test]
fn surprise_capture_penalty_preserves_the_opponents_declaration() {
    let (mut sim, city, unit) = fixture(false);
    sim.game.players.get_mut(PlayerId(1)).unwrap().civilization = "persia".into();
    sim.game.players.get_mut(PlayerId(1)).unwrap().leader = "cyrus".into();
    sim.game.systems.diplomacy.wars.insert(
        Diplomacy::key(PlayerId(0), PlayerId(1)),
        d::War {
            aggressor: PlayerId(1),
            started: 10,
            casus_belli: CasusBelli::Surprise,
            kind: Default::default(),
        },
    );
    sim.game
        .diplomacy
        .relation_mut(PlayerId(0), PlayerId(1))
        .at_war = true;
    capture(&mut sim, city, unit);
    resolve(&mut sim, city, CaptureDisposition::Keep);
    assert_eq!(balance(&sim), 75);
}

#[test]
fn ordinary_capture_and_raze_use_separate_casus_belli_percentages() {
    for (casus, kept_points, razed_points) in [
        (CasusBelli::Surprise, 75, 225),
        (CasusBelli::Formal, 50, 150),
        (CasusBelli::HolyWar, 25, 25),
        (CasusBelli::Liberation, 50, 150),
        (CasusBelli::Reconquest, 50, 150),
        (CasusBelli::Protectorate, 50, 150),
        (CasusBelli::Colonial, 25, 150),
        (CasusBelli::TerritorialExpansion, 37, 75),
        (CasusBelli::GoldenAge, 12, 150),
        (CasusBelli::Retribution, 25, 100),
        (CasusBelli::Ideological, 25, 75),
    ] {
        let (mut sim, city, unit) = fixture(false);
        let (captor, victim) = (PlayerId(0), PlayerId(1));
        sim.game.systems.diplomacy.wars.insert(
            Diplomacy::key(captor, victim),
            d::War {
                aggressor: captor,
                started: 10,
                casus_belli: casus,
                kind: Default::default(),
            },
        );
        sim.game.diplomacy.relation_mut(captor, victim).at_war = true;
        capture(&mut sim, city, unit);
        let mut razed =
            Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap())
                .unwrap();

        resolve(&mut sim, city, CaptureDisposition::Keep);
        resolve(&mut razed, city, CaptureDisposition::Raze);

        assert_eq!(event_cost(&sim, "city occupied"), kept_points, "{casus:?}");
        assert_eq!(event_cost(&razed, "city razed"), razed_points, "{casus:?}");
    }
}

#[test]
fn joint_war_raze_uses_the_joint_rate_when_a_partner_supplied_the_war_cause() {
    let (mut sim, city, unit) = fixture(false);
    let (captor, victim) = (PlayerId(0), PlayerId(1));
    sim.game.diplomacy.relation_mut(captor, victim).at_war = true;
    sim.game.systems.diplomacy.wars.insert(
        Diplomacy::key(captor, victim),
        d::War {
            aggressor: captor,
            started: sim.game.turn,
            casus_belli: CasusBelli::HolyWar,
            kind: d::WarKind::Joint,
        },
    );
    capture(&mut sim, city, unit);

    resolve(&mut sim, city, CaptureDisposition::Raze);

    assert_eq!(event_cost(&sim, "city razed"), 150);
}

#[test]
fn ordinary_raze_checks_conqueror_contact_and_scales_sympathy_separately() {
    for (defensive_points, sympathy) in [(200, 18), (100, 75)] {
        let (mut sim, city, unit) = fixture(false);
        let (captor, victim, ally, stranger) = (PlayerId(0), PlayerId(1), PlayerId(2), PlayerId(3));
        sim.game.diplomacy.relation_mut(captor, victim).at_war = true;
        sim.game.systems.diplomacy.wars.insert(
            Diplomacy::key(captor, victim),
            d::War {
                aggressor: captor,
                started: sim.game.turn,
                casus_belli: CasusBelli::Formal,
                kind: Default::default(),
            },
        );
        sim.game.diplomacy.relation_mut(ally, victim).alliance = true;
        sim.game.diplomacy.relation_mut(stranger, victim).friendship = true;
        sim.game.players.get_mut(ally).unwrap().met.remove(&victim);
        sim.game
            .players
            .get_mut(stranger)
            .unwrap()
            .met
            .remove(&captor);
        d::add_grievances(
            &mut sim.game,
            captor,
            victim,
            defensive_points,
            "test Grievances",
        );
        capture(&mut sim, city, unit);

        resolve(&mut sim, city, CaptureDisposition::Raze);

        assert_eq!(
            d::grievances(&sim.game, captor, victim),
            (defensive_points - 150).max(0)
        );
        assert_eq!(d::grievances(&sim.game, ally, captor), sympathy);
        assert_eq!(d::grievances(&sim.game, stranger, captor), 0);
    }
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
fn peace_ceding_retains_the_occupation_cost() {
    for (cyrus, declaration, occupied) in [(true, 100, 75), (false, 150, 75)] {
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
                receive: d::Terms {
                    ceded_cities: vec![city],
                    ..terms
                },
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
        assert_eq!(event_cost(&sim, "city ceded"), occupied);
        assert!(!sim.game.systems.diplomacy.occupations.contains_key(&city));
    }
}

#[test]
fn cede_city_reuses_each_observers_raw_penalty_after_peace_and_reload() {
    let (mut sim, city, unit) = fixture(true);
    let [captor, victim, ally, friend] = [0, 1, 2, 3].map(PlayerId);
    sim.game.diplomacy.relation_mut(ally, victim).alliance = true;
    sim.game.diplomacy.relation_mut(friend, victim).friendship = true;
    declare(&mut sim);
    capture(&mut sim, city, unit);
    resolve(&mut sim, city, CaptureDisposition::Keep);
    let raw = Some([(victim, 75), (ally, 37), (friend, 18)].into());
    assert_eq!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .capture_grievance_penalties,
        raw
    );

    sim.game.turn += 10;
    sim.game.active_player = victim;
    let cede = cede_proposal(captor, city, true);
    let options = sim
        .player_view()
        .unwrap()
        .diplomatic_scope_options(d::DecisionScope::Deal(captor));
    assert!(options.iter().any(|family| {
        matches!(&family.choices, ActionFamily::NegotiatedDeal(options)
            if options.give.ceded_cities == Knowledge::Known(vec![city]) && options.contains(&cede))
    }));
    let mut duplicate = cede.clone();
    if let d::Command::Propose { receive, .. } = &mut duplicate {
        receive.cities.push(city);
    }
    assert!(d::apply_checked(&sim.rules, &mut sim.game, victim, duplicate).is_err());

    let mut sim =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    sim.game.players.get_mut(ally).unwrap().alive = false;
    sim.game.diplomacy.relation_mut(ally, victim).alliance = false;
    sim.game
        .players
        .get_mut(friend)
        .unwrap()
        .met
        .remove(&captor);
    for (player, side) in [(captor, Side::A), (ally, Side::B)] {
        sim.game.systems.congress.active.push(Enactment {
            resolution: Resolution::PublicRelations,
            side,
            target: Target::Player(player),
            expires: sim.game.turn + 10,
        });
    }
    let history = sim.game.systems.diplomacy.grievances.len();
    accept_deal(&mut sim, victim, captor, cede);
    let state = sim.game.cities.get(city).unwrap();
    assert_eq!(state.owner, captor);
    assert_eq!(state.owner_before_occupation, Some(victim));
    assert!(!state.occupied);
    assert_eq!(state.capture_grievance_penalties, raw);
    let cessions: Vec<_> = sim.game.systems.diplomacy.grievances[history..]
        .iter()
        .filter(|event| event.reason == "city ceded")
        .map(|event| (event.victim, event.offender, event.remaining))
        .collect();
    assert_eq!(cessions, [(victim, captor, 150), (ally, captor, 55)]);

    let repeated = cede_proposal(captor, city, false);
    let view = sim.player_view().unwrap();
    assert!(view.diplomatic_availability(&repeated).is_some());
    let options = view.diplomatic_scope_options(d::DecisionScope::Deal(captor));
    assert!(options.iter().any(|family| {
        matches!(&family.choices, ActionFamily::NegotiatedDeal(options)
            if options.give.ceded_cities == Knowledge::Known(vec![]))
    }));
    accept_deal(&mut sim, victim, captor, repeated);
    assert_eq!(event_cost(&sim, "city ceded"), 300);
}

#[test]
fn signed_cession_can_reverse_the_balance_and_survives_reload() {
    let (mut sim, city, unit) = fixture(true);
    let [captor, victim] = [0, 1].map(PlayerId);
    declare(&mut sim);
    capture(&mut sim, city, unit);
    resolve(&mut sim, city, CaptureDisposition::Keep);
    assert_eq!(balance(&sim), 175);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .capture_grievance_penalties = Some([(victim, -200)].into());
    sim.game.turn += 10;
    let cede = cede_proposal(captor, city, true);
    accept_deal(&mut sim, victim, captor, cede);
    let sim =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(balance(&sim), 0);
    assert_eq!(d::grievances(&sim.game, captor, victim), 25);
    assert_eq!(event_cost(&sim, "city ceded"), -200);
    assert_eq!(event_cost(&sim, "city occupied"), 75);
}

#[test]
fn a_missing_legacy_cache_does_not_recreate_cession_grievances() {
    let (mut sim, city, unit) = fixture(true);
    let [captor, victim] = [0, 1].map(PlayerId);
    declare(&mut sim);
    capture(&mut sim, city, unit);
    resolve(&mut sim, city, CaptureDisposition::Keep);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .capture_grievance_penalties = None;
    assert_eq!(sim.game.systems.diplomacy.occupations[&city].grievances, 75);
    let mut sim =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    sim.game.turn += 10;
    let cede = cede_proposal(captor, city, true);
    accept_deal(&mut sim, victim, captor, cede);
    let state = sim.game.cities.get(city).unwrap();
    assert!(!state.occupied);
    assert!(state.capture_grievance_penalties.is_none());
    assert_eq!(event_cost(&sim, "city ceded"), 0);
    assert_eq!(balance(&sim), 175);
}

#[test]
fn cede_city_can_clear_an_occupied_original_capital_once() {
    let (mut sim, city, unit) = fixture(true);
    let [captor, victim] = [0, 1].map(PlayerId);
    declare(&mut sim);
    capture(&mut sim, city, unit);
    resolve(&mut sim, city, CaptureDisposition::Keep);
    sim.game.players.get_mut(victim).unwrap().capital_identity =
        Some(c6_sim::capital::CapitalIdentity {
            first_founded_plot: sim.game.cities.get(city).unwrap().plot,
            domination_city: city,
        });
    sim.game.turn += 10;
    accept_deal(&mut sim, victim, captor, cede_proposal(captor, city, true));
    assert_eq!(event_cost(&sim, "city ceded"), 75);
    assert!(
        d::apply_checked(
            &sim.rules,
            &mut sim.game,
            victim,
            cede_proposal(captor, city, false),
        )
        .is_err()
    );
}

#[test]
fn a_nonzero_cached_penalty_can_post_zero_grievances() {
    let (mut sim, city, unit) = fixture(true);
    let [captor, victim] = [0, 1].map(PlayerId);
    sim.game.diplomacy.relation_mut(captor, victim).at_war = true;
    for player in [captor, victim] {
        sim.game.systems.congress.active.push(Enactment {
            resolution: Resolution::PublicRelations,
            side: Side::B,
            target: Target::Player(player),
            expires: sim.game.turn + 10,
        });
    }
    capture(&mut sim, city, unit);
    resolve(&mut sim, city, CaptureDisposition::Keep);
    assert_eq!(
        sim.game
            .cities
            .get(city)
            .unwrap()
            .capture_grievance_penalties
            .as_ref()
            .unwrap()[&victim],
        75
    );
    accept_deal(&mut sim, victim, captor, cede_proposal(captor, city, true));
    let ledger = &sim.game.systems.diplomacy;
    let balance = ledger.grievance_balances[&Diplomacy::key(captor, victim)];
    assert_eq!((balance.holder, balance.amount), (Some(victim), 0));
    assert_eq!(
        ledger
            .grievances
            .iter()
            .filter(|event| event.victim == victim && event.offender == captor)
            .map(|event| (event.reason.as_str(), event.remaining))
            .collect::<Vec<_>>(),
        [("city occupied", 0), ("city ceded", 0)]
    );
}

#[test]
fn peace_with_the_former_owner_leaves_the_capture_disposition_pending() {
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
    let view = sim.player_view().unwrap();
    assert!(view.allows(&accept).unwrap());
    assert!(view.action_space().unwrap().contains(&accept));
    sim.validate(PlayerId(0), &accept).unwrap();
    sim.execute(PlayerId(0), accept).unwrap();
    assert!(!c6_sim::systems::is_at_war(
        &sim.game,
        PlayerId(0),
        PlayerId(1)
    ));
    assert!(sim.game.systems.pending_captures.contains_key(&city));
    assert_eq!(event_cost(&sim, "city occupied"), 0);

    resolve(&mut sim, city, CaptureDisposition::Keep);
    assert!(!sim.game.systems.pending_captures.contains_key(&city));
    assert!(!sim.game.cities.get(city).unwrap().occupied);
    assert!(!sim.game.systems.diplomacy.occupations.contains_key(&city));
}
