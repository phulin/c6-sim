//! Public-rule simulator regressions; these do not establish native game parity.
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::{
    Command, Simulator,
    civilization::complete,
    engine::{self, GameEvent},
    hex::Board,
    ids::*,
    model::*,
    production::{self, ConstructionStatus, ProductionInvestment},
    religion,
    rules::Ruleset,
    setup::{self, GameConfig},
    systems::SystemCommand,
    tactics::{self, EngineerWork},
};
use std::sync::Arc;

const POLAND: PlayerId = PlayerId(0);
const FOREIGN: PlayerId = PlayerId(1);
const ORIGIN: PlotId = PlotId(60); // Row four, column four.
const TRIGGER: PlotId = PlotId(62);
const STOLEN: PlotId = PlotId(63);
const EXPELLED: &str = "A unit was expelled after a tile was annexed";

fn city(g: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let id = g.cities.insert(City {
        owner,
        founder: owner,
        plot,
        // Every City Center in this arena is inland.
        naval_access: Some(false),
        population: 6,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    district(
        g,
        id,
        plot,
        DistrictKind::CityCenter,
        ConstructionStatus::Complete,
    );
    g.board.get_mut(plot).unwrap().city = Some(id);
    let p = g.players.get_mut(owner).unwrap();
    p.cities.push(id);
    p.capital = Some(id);
    id
}
fn claim(g: &mut Game, city: CityId, plot: PlotId) {
    let owner = g.cities.get(city).unwrap().owner;
    for (_, c) in g.cities.iter_mut() {
        c.territory.remove(&plot);
        c.worked_plots.remove(&plot);
    }
    g.board.get_mut(plot).unwrap().owner = Some(owner);
    g.cities.get_mut(city).unwrap().territory.insert(plot);
}
fn district(
    g: &mut Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
    construction: ConstructionStatus,
) -> DistrictId {
    claim(g, city, plot);
    let id = g.districts.insert(District {
        city,
        plot,
        kind,
        fortification: matches!(
            kind,
            DistrictKind::Encampment
                | DistrictKind::Ikanda
                | DistrictKind::Thanh
                | DistrictKind::Oppidum
        )
        .then(Default::default),
        construction,
        construction_cost: 100,
        ..Default::default()
    });
    g.cities.get_mut(city).unwrap().districts.push(id);
    g.board.get_mut(plot).unwrap().district = Some(id);
    id
}
fn fixture() -> (Simulator, CityId, CityId, UnitId) {
    let rules = Arc::new(Ruleset::stock());
    let mut g = setup::new_game(
        &rules,
        GameConfig {
            width: 14,
            height: 10,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    g.board = Board::new(14, 10, false, Plot::default());
    g.units = Default::default();
    g.systems.geography = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.visible.extend((0..140).map(PlotId));
    }
    let p = g.players.get_mut(POLAND).unwrap();
    p.civilization = "poland".into();
    p.leader = "jadwiga".into();
    p.technologies
        .extend(["siege_tactics".into(), "bronze_working".into()]);
    let own = city(&mut g, POLAND, ORIGIN);
    let foreign = city(&mut g, FOREIGN, PlotId(65));
    claim(&mut g, own, TRIGGER);
    claim(&mut g, foreign, STOLEN);
    g.cities
        .get_mut(foreign)
        .unwrap()
        .worked_plots
        .insert(STOLEN);
    let engineer = g.units.insert(Unit {
        owner: POLAND,
        kind: "military_engineer".into(),
        plot: TRIGGER,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        charges: 2,
        ..Default::default()
    });
    g.players.get_mut(POLAND).unwrap().units.push(engineer);
    let known: std::collections::BTreeMap<_, _> = g
        .board
        .plots
        .iter()
        .enumerate()
        .map(|(i, p)| (PlotId(i as u32), p.clone()))
        .collect();
    for (_, p) in g.players.iter_mut() {
        p.discovered.extend((0..140).map(PlotId));
        p.known_plots = known.clone().into();
    }
    (Simulator { rules, game: g }, own, foreign, engineer)
}
fn religion(g: &mut Game, founder: PlayerId, city: CityId, name: &str) -> ReligionId {
    let id = g.world.religions.insert(Religion {
        founder,
        holy_city: Some(city),
        name: name.into(),
        beliefs: Default::default(),
    });
    g.players.get_mut(founder).unwrap().religion = Some(id);
    religion::force_majority(g, city, id);
    g.flow.pending_events.clear();
    id
}
fn fort(engineer: UnitId) -> Command {
    Command::System(SystemCommand::Tactics(tactics::Command::Engineer {
        unit: engineer,
        work: EngineerWork::Fort,
    }))
}

fn foreign_warrior(game: &mut Game) -> UnitId {
    let player = game.players.get_mut(POLAND).unwrap();
    player
        .civics
        .extend(["code_of_laws".into(), "early_empire".into()]);
    player.policies = ["discipline".into(), "urban_planning".into()].into();
    // Keep the first legal landing outside the plots that the Culture Bomb will claim.
    let shared_neighbor = game.board.neighbors(TRIGGER)[1];
    game.board.get_mut(shared_neighbor).unwrap().terrain = Terrain::Mountain;
    let unit = game.units.insert(Unit {
        owner: FOREIGN,
        kind: "warrior".into(),
        plot: STOLEN,
        hp: 100,
        ..Default::default()
    });
    game.players.get_mut(FOREIGN).unwrap().units.push(unit);
    unit
}

#[test]
fn fort_reports_expulsion_and_village_reward_in_annexation_order() {
    let (mut sim, _, _, engineer) = fixture();
    let warrior = foreign_warrior(&mut sim.game);
    let neighbors = sim.game.board.neighbors(TRIGGER);
    assert_eq!(neighbors[0], STOLEN);
    let village = neighbors[2];
    c6_sim::npc::place_village(&mut sim.game, village).unwrap();
    sim.game
        .players
        .get_mut(POLAND)
        .unwrap()
        .technologies
        .remove("bronze_working");
    sim.game.rng.gameplay = c6_sim::rng::Rng::stock_gameplay(2);
    let mut expected_rng = sim.game.rng.clone();
    expected_rng.gameplay.next_u64();
    expected_rng.gameplay.next_u64();

    let report = sim.execute(POLAND, fort(engineer)).unwrap();

    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(POLAND));
    assert_ne!(sim.game.units.get(warrior).unwrap().plot, STOLEN);
    assert_eq!(sim.game.board.get(village).unwrap().owner, Some(POLAND));
    assert!(!sim.game.systems.npc.villages.contains(&village));
    assert_eq!(sim.game.rng, expected_rng);
    let expected = [
        "tactical action completed",
        EXPELLED,
        "Tribal Village reward: Strategic Resources",
        "civilization history effects resolved",
    ];
    let reported: Vec<_> = report
        .events
        .iter()
        .map(String::as_str)
        .filter(|event| expected.contains(event))
        .collect();
    assert_eq!(reported, expected);
}

#[test]
fn district_purchases_report_expulsion_at_the_culture_bomb_boundary() {
    use c6_sim::{
        congress::{Enactment, Resolution, Side, Target},
        culture::EmpireBonusKind,
        engine::Currency,
    };

    for (kind, tech) in [
        (DistrictKind::Encampment, "bronze_working"),
        (DistrictKind::Campus, "writing"),
        (DistrictKind::IndustrialZone, "apprenticeship"),
        (DistrictKind::HolySite, "astrology"),
    ] {
        let (mut sim, own, _, _) = fixture();
        let warrior = foreign_warrior(&mut sim.game);
        let player = sim.game.players.get_mut(POLAND).unwrap();
        player.technologies.insert(tech.into());
        player.gold.set_cents(100_000);
        player.governors.push(Governor {
            kind: "reyna".into(),
            city: Some(own),
            established_turn: sim.game.turn,
            promotions: ["harbormaster", "tax_collector", "contractor"]
                .map(str::to_owned)
                .into(),
            ..Governor::default()
        });
        sim.game.cities.get_mut(own).unwrap().governor = Some("reyna".into());
        match kind {
            DistrictKind::Campus => sim.game.systems.congress.active.push(Enactment {
                resolution: Resolution::BorderControl,
                side: Side::A,
                target: Target::Player(POLAND),
                expires: sim.game.turn + 10,
            }),
            DistrictKind::IndustrialZone => {
                sim.game
                    .systems
                    .culture
                    .people_effects
                    .empire
                    .insert(POLAND, [(EmpireBonusKind::IndustrialCultureBomb, 1)].into());
            }
            DistrictKind::HolySite => {
                let faith = religion(&mut sim.game, POLAND, own, "Polish faith");
                sim.game
                    .world
                    .religions
                    .get_mut(faith)
                    .unwrap()
                    .beliefs
                    .insert("warrior_monks".into());
            }
            _ => {}
        }
        let rng = sim.game.rng.clone();
        let report = sim
            .execute(
                POLAND,
                Command::Purchase {
                    city: own,
                    item: Production::District {
                        kind: kind.into(),
                        plot: TRIGGER,
                        layout: Default::default(),
                    },
                    currency: Currency::Gold,
                },
            )
            .unwrap_or_else(|error| panic!("could not purchase {kind}: {error}"));

        assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(POLAND));
        assert_ne!(sim.game.units.get(warrior).unwrap().plot, STOLEN);
        assert_eq!(sim.game.rng, rng);
        let completed = format!("Completed {kind}");
        let mut expected = [completed.as_str(), EXPELLED];
        if kind == DistrictKind::HolySite {
            expected.swap(0, 1);
        }
        let reported: Vec<_> = report
            .events
            .iter()
            .map(String::as_str)
            .filter(|event| expected.contains(event))
            .collect();
        assert_eq!(reported, expected, "reported completion events for {kind}");
    }
}

#[test]
fn engineer_fort_converts_founded_faith_with_lifecycle_and_snapshot_determinism() {
    let (mut sim, own, foreign, engineer) = fixture();
    let founded = religion(&mut sim.game, POLAND, own, "Polish faith");
    let rival = religion(&mut sim.game, FOREIGN, foreign, "Foreign faith");
    assert_eq!(
        religion::majority(sim.game.cities.get(foreign).unwrap()),
        Some(rival)
    );
    // An accepted Stop Converting undertaking must survive this ability;
    // the shared profile reserves its offense/emergency callback for Spread.
    c6_sim::diplomacy::record_diplomatic_incident(
        &mut sim.game,
        POLAND,
        FOREIGN,
        c6_sim::diplomacy::PromiseKind::StopConverting,
    );
    sim.game
        .systems
        .diplomacy
        .promises
        .push(c6_sim::diplomacy::Promise {
            by: POLAND,
            to: FOREIGN,
            kind: c6_sim::diplomacy::PromiseKind::StopConverting,
            requested: sim.game.turn,
            source_occurrence: 1,
            expires: sim.game.turn + 100,
            accepted: Some(true),
            accepted_turn: Some(sim.game.turn),
            broken: None,
            offenses: 0,
            refunded: false,
        });
    let promises = serde_json::to_value(&sim.game.systems.diplomacy.promises).unwrap();
    let incidents = serde_json::to_value(&sim.game.systems.diplomacy.incidents).unwrap();
    let era = sim.game.systems.environment.eras.entry(POLAND).or_default();
    era.age = c6_sim::environment::Age::Normal;
    era.dedications = [c6_sim::environment::Dedication::Exodus].into();
    let score = sim.game.players.get(POLAND).unwrap().era_score;
    let before = sim.snapshot_json().unwrap();
    let _ = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    sim.validate(POLAND, &fort(engineer)).unwrap();
    assert_eq!(
        sim.snapshot_json().unwrap(),
        before,
        "queries must stay pure"
    );
    let mut resumed = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    let rng = serde_json::to_string(&sim.game.rng).unwrap();
    sim.execute(POLAND, fort(engineer)).unwrap();
    resumed.execute(POLAND, fort(engineer)).unwrap();
    assert_eq!(
        sim.snapshot_json().unwrap(),
        resumed.snapshot_json().unwrap()
    );
    assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(POLAND));
    assert!(
        sim.game
            .cities
            .get(own)
            .unwrap()
            .territory
            .contains(&STOLEN)
    );
    assert!(
        !sim.game
            .cities
            .get(foreign)
            .unwrap()
            .territory
            .contains(&STOLEN)
    );
    assert!(
        !sim.game
            .cities
            .get(foreign)
            .unwrap()
            .worked_plots
            .contains(&STOLEN)
    );
    assert_eq!(
        religion::majority(sim.game.cities.get(foreign).unwrap()),
        Some(founded)
    );
    assert!(
        sim.game
            .systems
            .religion
            .converted
            .contains(&(founded, foreign))
    );
    assert!(
        sim.game
            .systems
            .diplomacy
            .fez_converted
            .contains(&(POLAND, foreign))
    );
    assert_eq!(
        sim.game.players.get(POLAND).unwrap().era_score - score,
        6,
        "first founded-faith Exodus (+2) and rival holy-city moment (+4) survive"
    );
    assert!(
        sim.game.systems.environment.historic_moments[&POLAND]
            .contains(&format!("religion-conversion-holy:{}", foreign.0))
    );
    assert!(sim.game.systems.diplomacy.conversions.is_empty());
    assert_eq!(
        serde_json::to_value(&sim.game.systems.diplomacy.promises).unwrap(),
        promises
    );
    assert_eq!(
        serde_json::to_value(&sim.game.systems.diplomacy.incidents).unwrap(),
        incidents
    );
    assert_eq!(c6_sim::diplomacy::grievances(&sim.game, FOREIGN, POLAND), 0);
    assert!(
        sim.game
            .systems
            .congress
            .opportunities
            .iter()
            .all(|o| !matches!(o.kind, c6_sim::congress::EmergencyKind::Religious { .. }))
    );
    let after = sim.snapshot_json().unwrap();
    assert!(sim.execute(POLAND, fort(engineer)).is_err());
    assert_eq!(
        sim.snapshot_json().unwrap(),
        after,
        "repeat construction must reject atomically"
    );
    Simulator::from_snapshot_json(sim.rules.clone(), &after).unwrap();
}

#[test]
fn encampment_waits_for_actual_completion_and_does_not_repeat() {
    let (mut sim, own, foreign, engineer) = fixture();
    let faith = religion(&mut sim.game, POLAND, own, "Polish faith");
    let item = Production::District {
        kind: DistrictKind::Encampment,
        plot: TRIGGER,
        layout: Default::default(),
    };
    assert!(
        sim.game
            .cities
            .get(own)
            .unwrap()
            .territory
            .contains(&TRIGGER)
    );
    assert_eq!(sim.game.board.distance(ORIGIN, TRIGGER), Some(2));
    sim.execute(
        POLAND,
        Command::SetProduction {
            city: own,
            production: item.clone(),
        },
    )
    .unwrap();
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(FOREIGN));
    let cost = c6_sim::query::production_cost_in_city(&sim.rules, &sim.game, own, &item).unwrap();
    production::add(&sim.rules, &mut sim.game, own, cost).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        own,
        &mut vec![]
    ));
    sim.execute(POLAND, Command::SkipUnit { unit: engineer })
        .unwrap();
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(POLAND));
    assert_eq!(
        religion::majority(sim.game.cities.get(foreign).unwrap()),
        Some(faith)
    );
    assert!(!engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        own,
        &mut vec![]
    ));
    let conversions = sim.game.systems.diplomacy.conversions.len();
    sim.execute(POLAND, Command::SkipUnit { unit: engineer })
        .unwrap_err();
    assert_eq!(sim.game.systems.diplomacy.conversions.len(), conversions);
}

#[test]
fn bomb_destroys_unfinished_sites_and_only_their_investment() {
    let (mut sim, own, foreign, engineer) = fixture();
    let placed = district(
        &mut sim.game,
        foreign,
        STOLEN,
        DistrictKind::Campus,
        ConstructionStatus::Placed,
    );
    let incomplete = Production::District {
        kind: DistrictKind::Campus,
        plot: STOLEN,
        layout: Default::default(),
    };
    let wonder_plot = sim
        .game
        .board
        .neighbors(TRIGGER)
        .into_iter()
        .find(|&p| p != STOLEN && p != ORIGIN && sim.game.board.distance(ORIGIN, p).unwrap() <= 3)
        .unwrap();
    claim(&mut sim.game, foreign, wonder_plot);
    let wonder = Production::Wonder {
        kind: WonderKind::Pyramids,
        plot: wonder_plot,
        layout: Default::default(),
    };
    let unrelated = Production::Unit("warrior".into());
    let c = sim.game.cities.get_mut(foreign).unwrap();
    c.production = Some(incomplete.clone());
    for item in [&incomplete, &wonder, &unrelated] {
        c.production_bank.investments.push(ProductionInvestment {
            item: item.clone(),
            invested: 70.into(),
            completion_overflow: None,
            upfront_resources: Default::default(),
            pending_unit_carbon_payer: None,
            started_turn: 0,
        });
    }
    sim.execute(POLAND, fort(engineer)).unwrap();
    assert!(!sim.game.districts.contains(placed));
    assert_eq!(sim.game.board.get(STOLEN).unwrap().district, None);
    let c = sim.game.cities.get(foreign).unwrap();
    assert!(c.production.is_none());
    assert!(c.production_bank.investment(&incomplete).is_none());
    assert!(c.production_bank.investment(&wonder).is_none());
    assert_eq!(c.production_bank.invested(&unrelated), 70);
    assert_eq!(
        c.production_bank.overflow, 0,
        "destruction does not refund investment"
    );
    assert_eq!(sim.game.board.get(wonder_plot).unwrap().owner, Some(POLAND));
    assert!(
        sim.game
            .cities
            .get(own)
            .unwrap()
            .territory
            .contains(&STOLEN)
    );
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn protected_sites_radius_identity_and_founding_are_respected() {
    let (mut sim, own, foreign, _) = fixture();
    let completed = district(
        &mut sim.game,
        foreign,
        STOLEN,
        DistrictKind::Campus,
        ConstructionStatus::Complete,
    );
    let neighbors = sim.game.board.neighbors(TRIGGER);
    let wonder = neighbors
        .iter()
        .copied()
        .find(|&p| p != STOLEN && p != ORIGIN)
        .unwrap();
    claim(&mut sim.game, foreign, wonder);
    sim.game.board.get_mut(wonder).unwrap().wonder = Some(WonderKind::Pyramids);
    sim.game.world.wonders.insert(WonderKind::Pyramids, foreign);
    complete::culture_bomb(&sim.rules, &mut sim.game, POLAND, TRIGGER, true);
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(FOREIGN));
    assert!(sim.game.districts.contains(completed));
    assert_eq!(sim.game.board.get(wonder).unwrap().owner, Some(FOREIGN));
    assert_eq!(
        religion::majority(sim.game.cities.get(foreign).unwrap()),
        None
    );
    assert!(sim.game.systems.diplomacy.conversions.is_empty());
    // No religion was founded by Poland: a foreign faith followed at home is not exported.
    let faith = religion(&mut sim.game, FOREIGN, foreign, "Foreign faith");
    religion::force_majority(&mut sim.game, own, faith);
    sim.game.board.get_mut(STOLEN).unwrap().district = None;
    sim.game.districts.remove(completed);
    sim.game
        .cities
        .get_mut(foreign)
        .unwrap()
        .districts
        .retain(|d| *d != completed);
    complete::culture_bomb(&sim.rules, &mut sim.game, POLAND, TRIGGER, true);
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(POLAND));
    assert!(sim.game.systems.diplomacy.conversions.is_empty());
    let outside = PlotId(64);
    claim(&mut sim.game, foreign, outside);
    claim(&mut sim.game, own, STOLEN);
    complete::culture_bomb(&sim.rules, &mut sim.game, POLAND, STOLEN, true);
    assert_eq!(
        sim.game.board.get(outside).unwrap().owner,
        Some(FOREIGN),
        "fourth ring remains foreign"
    );
}

#[test]
fn neutral_only_bombs_stay_neutral_only_and_non_polish_forts_do_not_bomb() {
    let (mut sim, _, foreign, engineer) = fixture();
    let neutral = sim
        .game
        .board
        .neighbors(TRIGGER)
        .into_iter()
        .find(|&p| sim.game.board.get(p).unwrap().owner.is_none())
        .unwrap();
    complete::culture_bomb(&sim.rules, &mut sim.game, POLAND, TRIGGER, false);
    assert_eq!(sim.game.board.get(neutral).unwrap().owner, Some(POLAND));
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(FOREIGN));
    sim.game.players.get_mut(POLAND).unwrap().civilization = "rome".into();
    sim.game.players.get_mut(POLAND).unwrap().leader = "trajan".into();
    sim.execute(POLAND, fort(engineer)).unwrap();
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(FOREIGN));
    assert!(
        sim.game
            .cities
            .get(foreign)
            .unwrap()
            .territory
            .contains(&STOLEN)
    );
}

#[test]
fn culture_allies_are_protected_and_jadwiga_is_separate_from_polish_identity() {
    let (mut sim, own, foreign, _) = fixture();
    religion(&mut sim.game, POLAND, own, "Polish faith");
    sim.game.systems.diplomacy.alliances.insert(
        Diplomacy::key(POLAND, FOREIGN),
        c6_sim::diplomacy::Alliance {
            a: POLAND,
            b: FOREIGN,
            kind: c6_sim::diplomacy::AllianceKind::Cultural,
            experience: 0,
            until: 100,
            boost_elapsed: 0,
        },
    );
    complete::culture_bomb(&sim.rules, &mut sim.game, POLAND, TRIGGER, true);
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(FOREIGN));
    assert_eq!(
        religion::majority(sim.game.cities.get(foreign).unwrap()),
        None
    );
    sim.game.systems.diplomacy.alliances.clear();
    sim.game.players.get_mut(POLAND).unwrap().leader = "trajan".into();
    complete::on_event(
        &sim.rules,
        &mut sim.game,
        GameEvent::ImprovementBuilt {
            actor: POLAND,
            plot: TRIGGER,
            kind: "fort".into(),
        },
    );
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(POLAND));
    assert_eq!(
        religion::majority(sim.game.cities.get(foreign).unwrap()),
        None
    );
}

#[test]
fn citystate_conversion_semantic_event_grants_quest_and_religious_unity_once() {
    let (mut sim, own, foreign, engineer) = fixture();
    sim.game.players.get_mut(FOREIGN).unwrap().kind = PlayerKind::CityState;
    // The opening carbon sample still names the fixture's former major player.
    sim.game.systems.environment.carbon = Default::default();
    sim.game
        .players
        .get_mut(POLAND)
        .unwrap()
        .met
        .insert(FOREIGN);
    sim.game
        .players
        .get_mut(FOREIGN)
        .unwrap()
        .met
        .insert(POLAND);
    sim.game.systems.diplomacy.city_states.insert(
        FOREIGN,
        c6_sim::diplomacy::CityState {
            identity: c6_sim::diplomacy::CityStateIdentity::Geneva,
            category: c6_sim::diplomacy::CityStateCategory::Scientific,
            quests: [(POLAND, c6_sim::diplomacy::Quest::ConvertReligion)].into(),
        },
    );
    let faith = religion(&mut sim.game, POLAND, own, "Polish faith");
    sim.game
        .world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("religious_unity".into());
    let mut restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    let territory = sim.game.cities.get(foreign).unwrap().territory.clone();
    let mut expected_rng = sim.game.rng.clone();
    // The quest Envoy awards a free border tile, with a tie among candidates.
    expected_rng.gameplay.next_u64();
    sim.execute(POLAND, fort(engineer)).unwrap();
    restored.execute(POLAND, fort(engineer)).unwrap();
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(sim.game.rng, expected_rng);
    assert_eq!(
        sim.game
            .cities
            .get(foreign)
            .unwrap()
            .territory
            .difference(&territory)
            .count(),
        1
    );
    assert_eq!(
        sim.game.players.get(POLAND).unwrap().envoys.get(&FOREIGN),
        Some(&2)
    );
    assert!(
        !sim.game.systems.diplomacy.city_states[&FOREIGN]
            .quests
            .contains_key(&POLAND)
    );
    assert!(sim.game.systems.diplomacy.quest_completed_era.contains(&(
        FOREIGN,
        POLAND,
        sim.game.world.era
    )));
    // A later fresh claim from the same city does not duplicate first-conversion grants.
    claim(&mut sim.game, foreign, STOLEN);
    complete::culture_bomb(&sim.rules, &mut sim.game, POLAND, TRIGGER, true);
    assert_eq!(
        sim.game.players.get(POLAND).unwrap().envoys.get(&FOREIGN),
        Some(&2)
    );
    assert_eq!(
        religion::majority(sim.game.cities.get(foreign).unwrap()),
        Some(faith)
    );
    assert!(
        sim.game
            .systems
            .religion
            .converted
            .contains(&(faith, foreign))
    );
    assert!(
        sim.game
            .systems
            .diplomacy
            .fez_converted
            .contains(&(POLAND, foreign))
    );
    assert!(sim.game.systems.diplomacy.conversions.is_empty());
    assert!(sim.game.systems.diplomacy.incidents.is_empty());
    assert!(
        sim.game
            .systems
            .congress
            .opportunities
            .iter()
            .all(|o| !matches!(o.kind, c6_sim::congress::EmergencyKind::Religious { .. }))
    );
    Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
}

#[test]
fn jadwiga_holy_site_adjacency_is_already_executable() {
    let (mut sim, own, _, _) = fixture();
    assert!(
        !sim.rules.civilizations["poland"]
            .unsupported
            .iter()
            .any(|gap| gap.starts_with("Golden Liberty:"))
    );
    assert!(
        !sim.rules.leaders["jadwiga"]
            .unsupported
            .iter()
            .any(|gap| gap.starts_with("Lithuanian Union:"))
    );
    let holy = sim.game.board.neighbors(ORIGIN)[0];
    district(
        &mut sim.game,
        own,
        holy,
        DistrictKind::HolySite,
        ConstructionStatus::Complete,
    );
    assert_eq!(
        c6_sim::query::district_adjacency(&sim.rules, &sim.game, holy, DistrictKind::HolySite)
            .faith,
        100
    );
    sim.game.players.get_mut(POLAND).unwrap().leader = "trajan".into();
    assert_eq!(
        c6_sim::query::district_adjacency(&sim.rules, &sim.game, holy, DistrictKind::HolySite)
            .faith,
        0
    );
}

#[test]
fn jadwiga_relic_bonus_persists_through_district_and_building_pillage() {
    use c6_sim::culture::{self, Slot, Work, WorkKind};
    let (mut sim, own, _, _) = fixture();
    let holy = sim.game.board.neighbors(ORIGIN)[0];
    let temple = district(
        &mut sim.game,
        own,
        holy,
        DistrictKind::HolySite,
        ConstructionStatus::Complete,
    );
    sim.game
        .districts
        .get_mut(temple)
        .unwrap()
        .buildings
        .install("temple".into());
    sim.game.systems.culture.works.push(Work {
        name: "Relic".into(),
        creator: "martyr".into(),
        kind: WorkKind::Relic,
        era: Era::Ancient,
        origin: POLAND,
        location: Slot {
            city: own,
            building: "temple".into(),
            index: 0,
        }
        .into(),
    });
    let polish = culture::city_yields(&sim.rules, &sim.game, own);
    sim.game.players.get_mut(POLAND).unwrap().leader = "trajan".into();
    let ordinary = culture::city_yields(&sim.rules, &sim.game, own);
    assert_eq!(
        (
            polish.gold - ordinary.gold,
            polish.culture - ordinary.culture,
            polish.faith - ordinary.faith
        ),
        (400, 200, 200)
    );
    sim.game.players.get_mut(POLAND).unwrap().leader = "jadwiga".into();
    sim.game.districts.get_mut(temple).unwrap().pillaged = true;
    assert_eq!(culture::city_yields(&sim.rules, &sim.game, own), polish);
    let district = sim.game.districts.get_mut(temple).unwrap();
    district.pillaged = false;
    district.buildings.set_pillaged("temple", true);
    assert_eq!(culture::city_yields(&sim.rules, &sim.game, own), polish);
}

#[test]
fn fort_beyond_workable_radius_claims_only_neighbors_in_its_city_radius() {
    let (mut sim, own, _, engineer) = fixture();
    let distant = PlotId(64);
    claim(&mut sim.game, own, distant);
    sim.game.units.get_mut(engineer).unwrap().plot = distant;
    assert_eq!(sim.game.board.distance(ORIGIN, distant), Some(4));
    assert_eq!(sim.game.board.distance(ORIGIN, STOLEN), Some(3));
    sim.execute(POLAND, fort(engineer)).unwrap();
    assert_eq!(sim.game.board.get(STOLEN).unwrap().owner, Some(POLAND));
    assert_eq!(sim.game.board.get(PlotId(65)).unwrap().owner, Some(FOREIGN));
}
