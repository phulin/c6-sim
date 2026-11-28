//! Approximate public-rule Mvemba completion rewards; no native parity claim.
use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    engine::{self, Command, Currency, Simulator},
    hex::Board,
    ids::*,
    model::*,
    production, query, religion,
    rules::Ruleset,
    setup::{self, GameConfig},
};
use std::sync::Arc;

fn fixture(leader: &str) -> (Simulator, CityId, ReligionId) {
    let rules = Ruleset::stock();
    let mut game = setup::new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            width: 12,
            height: 12,
            ..Default::default()
        },
    )
    .unwrap();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    game.board = Board::new(
        12,
        12,
        false,
        Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        },
    );
    game.units = Default::default();
    game.systems.geography = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
    }
    let actor = PlayerId(0);
    let plot = PlotId(65);
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        population: 8,
        hp: 200,
        loyalty: 100,
        ..Default::default()
    });
    let center = game.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::CityCenter,
        ..Default::default()
    });
    let territory: std::collections::BTreeSet<_> = (0..144)
        .map(PlotId)
        .filter(|p| game.board.distance(plot, *p).unwrap() <= 3)
        .collect();
    for id in &territory {
        game.board.get_mut(*id).unwrap().owner = Some(actor);
    }
    game.board.get_mut(plot).unwrap().city = Some(city);
    game.board.get_mut(plot).unwrap().district = Some(center);
    let faith = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Visitor".into(),
        ..Default::default()
    });
    let c = game.cities.get_mut(city).unwrap();
    c.territory = territory;
    c.districts.push(center);
    religion::force_majority(&mut game, city, faith);
    let p = game.players.get_mut(actor).unwrap();
    p.civilization = "kongo".into();
    p.leader = leader.into();
    p.cities.push(city);
    p.capital = Some(city);
    p.gold.set_cents(10_000_000);
    p.technologies.extend(rules.technologies.keys().cloned());
    p.civics.extend(rules.civics.keys().cloned());
    p.research = Default::default();
    p.civic_research = Default::default();
    p.visible.extend((0..144).map(PlotId));
    p.discovered.extend((0..144).map(PlotId));
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    configuration_fixture::repair(&mut sim, actor);
    (sim, city, faith)
}
fn item(sim: &Simulator, city: CityId, kind: DistrictKind) -> Production {
    let plot = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| query::can_place_district(&sim.rules, &sim.game, city, *p, kind).is_ok())
        .unwrap();
    Production::District {
        kind,
        plot,
        layout: Default::default(),
    }
}
fn complete(sim: &mut Simulator, city: CityId, item: Production) -> DistrictId {
    sim.execute(
        PlayerId(0),
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    production::add(&sim.rules, &mut sim.game, city, 1_000_000).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    let Production::District { plot, .. } = item else {
        unreachable!()
    };
    sim.game.board.get(plot).unwrap().district.unwrap()
}
fn apostles(sim: &Simulator) -> Vec<UnitId> {
    sim.game
        .units
        .iter()
        .filter(|(_, u)| u.kind == "apostle")
        .map(|(id, _)| id)
        .collect()
}
#[test]
fn both_districts_grant_initialized_apostles_and_external_promotions_once() {
    let (mut sim, city, faith) = fixture("mvemba_a_nzinga");
    let gold = sim.game.players.get(PlayerId(0)).unwrap().gold.cents();
    for kind in [DistrictKind::Mbanza, DistrictKind::TheaterSquare] {
        let target = item(&sim, city, kind);
        complete(&mut sim, city, target.clone());
        let id = *apostles(&sim).last().unwrap();
        let u = sim.game.units.get(id).unwrap();
        assert_eq!(u.religion, Some(faith));
        assert_eq!(u.charges, 3);
        assert_eq!(u.religious_strength, 110);
        assert_eq!(u.training_experience_percent, 0);
        assert!(u.promotions.is_empty());
        assert_eq!(religion::promotion_choices(&sim.game, id).len(), 3);
        assert!(
            sim.game
                .players
                .get(PlayerId(0))
                .unwrap()
                .units
                .contains(&id)
        );
        assert!(
            sim.execute(
                PlayerId(0),
                Command::SetProduction {
                    city,
                    production: target
                }
            )
            .is_err()
        );
    }
    assert_eq!(apostles(&sim).len(), 2);
    assert_eq!(
        sim.game.players.get(PlayerId(0)).unwrap().gold.cents(),
        gold
    );
    assert!(sim.game.systems.religion.purchase_counts.is_empty());
    let json = sim.snapshot_json().unwrap();
    let loaded = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    assert_eq!(loaded.snapshot_json().unwrap(), json);
    let id = apostles(&sim)[0];
    let promote = Command::System(c6_sim::systems::SystemCommand::Religion(
        religion::Command::Promote {
            apostle: id,
            promotion: religion::promotion_choices(&sim.game, id)[0].clone(),
        },
    ));
    assert!(
        sim.player_view()
            .unwrap()
            .religion_unit_options(id)
            .iter()
            .any(|family| family.choices.contains(&promote))
    );
    sim.execute(PlayerId(0), promote).unwrap();
}
#[test]
fn no_majority_no_retroactive_reward_and_other_kongo_leader_excluded() {
    for leader in ["mvemba_a_nzinga", "nzinga_mbande"] {
        let (mut sim, city, _) = fixture(leader);
        if leader == "mvemba_a_nzinga" {
            let state = sim.game.cities.get_mut(city).unwrap();
            state.religious_pressure.clear();
            religion::recompute_followers(state);
        }
        let target = item(&sim, city, DistrictKind::TheaterSquare);
        complete(&mut sim, city, target);
        assert!(apostles(&sim).is_empty());
        let faith = sim.game.world.religions.ids().next().unwrap();
        religion::force_majority(&mut sim.game, city, faith);
        religion::on_player_turn(&sim.rules, &mut sim.game, PlayerId(0));
        assert!(apostles(&sim).is_empty());
    }
}
#[test]
fn resumed_and_purchased_districts_complete_once() {
    let (mut sim, city, _) = fixture("mvemba_a_nzinga");
    let target = item(&sim, city, DistrictKind::TheaterSquare);
    sim.execute(
        PlayerId(0),
        Command::SetProduction {
            city,
            production: target.clone(),
        },
    )
    .unwrap();
    sim.execute(
        PlayerId(0),
        Command::SetProduction {
            city,
            production: Production::Building("monument".into()),
        },
    )
    .unwrap();
    assert!(apostles(&sim).is_empty());
    complete(&mut sim, city, target);
    assert_eq!(apostles(&sim).len(), 1);
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .governors
        .push(Governor {
            kind: "reyna".into(),
            city: Some(city),
            established_turn: sim.game.turn,
            promotions: ["harbormaster", "tax_collector", "contractor"]
                .map(str::to_owned)
                .into(),
            ..Governor::default()
        });
    sim.game.cities.get_mut(city).unwrap().governor = Some("reyna".into());
    let target = item(&sim, city, DistrictKind::Mbanza);
    let command = Command::Purchase {
        city,
        item: target,
        currency: Currency::Gold,
    };
    sim.execute(PlayerId(0), command.clone()).unwrap();
    assert_eq!(apostles(&sim).len(), 2);
    assert!(sim.execute(PlayerId(0), command).is_err());
    assert_eq!(apostles(&sim).len(), 2);
}

#[test]
fn blocked_reward_keeps_completion_faith_and_survives_city_transfer() {
    let (mut sim, city, faith) = fixture("mvemba_a_nzinga");
    let center = sim.game.cities.get(city).unwrap().plot;
    let mut blockers = Vec::new();
    for plot in std::iter::once(center).chain(sim.game.board.neighbors(center)) {
        let id = sim.game.units.insert(Unit {
            owner: PlayerId(0),
            plot,
            kind: "builder".into(),
            hp: 100,
            charges: 3,
            ..Default::default()
        });
        sim.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .units
            .push(id);
        blockers.push(id);
    }
    let target = item(&sim, city, DistrictKind::TheaterSquare);
    let rng = serde_json::to_string(&sim.game.rng).unwrap();
    complete(&mut sim, city, target);
    assert!(apostles(&sim).is_empty());
    assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
    let mut invalid = sim.game.clone();
    invalid.systems.religion.pending_unit_grants[0].religion = Some(ReligionId(u32::MAX));
    assert!(Simulator::new(sim.rules.clone(), invalid.clone()).is_err());
    let invalid_sim = Simulator {
        rules: sim.rules.clone(),
        game: invalid,
    };
    let invalid_json = invalid_sim.snapshot_json().unwrap();
    assert!(Simulator::from_snapshot_json(sim.rules.clone(), &invalid_json).is_err());
    let pending = &sim.game.systems.religion.pending_unit_grants;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].religion, Some(faith));
    {
        let view = sim.player_view().unwrap();
        let mut grants = view.pending_religious_unit_grants();
        assert_eq!(grants.next().unwrap().religion, Some(faith));
        assert!(grants.next().is_none());
    }
    let mut foreign = Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    };
    foreign.game.active_player = PlayerId(1);
    assert!(
        foreign
            .player_view()
            .unwrap()
            .pending_religious_unit_grants()
            .next()
            .is_none()
    );
    let other = sim.game.world.religions.insert(Religion {
        founder: PlayerId(0),
        name: "Later faith".into(),
        ..Default::default()
    });
    religion::force_majority(&mut sim.game, city, other);
    let json = sim.snapshot_json().unwrap();
    let mut loaded = Simulator::from_snapshot_json(sim.rules.clone(), &json).unwrap();
    for g in [&mut sim.game, &mut loaded.game] {
        let blocker = blockers[0];
        g.units.get_mut(blocker).unwrap().plot = PlotId(0);
    }
    religion::on_player_turn(&sim.rules, &mut sim.game, PlayerId(0));
    religion::on_player_turn(&loaded.rules, &mut loaded.game, PlayerId(0));
    assert_eq!(
        sim.snapshot_json().unwrap(),
        loaded.snapshot_json().unwrap()
    );
    let apostle = apostles(&sim)[0];
    assert_eq!(sim.game.units.get(apostle).unwrap().religion, Some(faith));
    assert_ne!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
    let choices = religion::promotion_choices(&sim.game, apostle);
    let rng = serde_json::to_string(&sim.game.rng).unwrap();
    religion::unit_created(&sim.rules, &mut sim.game, apostle, city);
    assert_eq!(religion::promotion_choices(&sim.game, apostle), choices);
    assert_eq!(serde_json::to_string(&sim.game.rng).unwrap(), rng);
    // A second blocked reward belongs to the completing owner even after capture.
    sim.game.units.get_mut(blockers[0]).unwrap().plot = center;
    let target = item(&sim, city, DistrictKind::Mbanza);
    complete(&mut sim, city, target);
    assert_eq!(sim.game.systems.religion.pending_unit_grants.len(), 1);
    engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(1)).unwrap();
    religion::on_player_turn(&sim.rules, &mut sim.game, PlayerId(0));
    assert_eq!(apostles(&sim).len(), 1);
    assert_eq!(
        sim.game.systems.religion.pending_unit_grants[0].owner,
        PlayerId(0)
    );
    engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(0)).unwrap();
    sim.game.units.get_mut(blockers[1]).unwrap().plot = PlotId(1);
    religion::on_player_turn(&sim.rules, &mut sim.game, PlayerId(0));
    assert_eq!(apostles(&sim).len(), 2);
    let new = *apostles(&sim).last().unwrap();
    assert_eq!(sim.game.units.get(new).unwrap().religion, Some(other));
    assert!(sim.game.systems.religion.pending_unit_grants.is_empty());
}

#[test]
fn repairs_and_city_ownership_changes_do_not_repeat_rewards() {
    let (mut sim, city, _) = fixture("mvemba_a_nzinga");
    let target = item(&sim, city, DistrictKind::TheaterSquare);
    let district = complete(&mut sim, city, target);
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    sim.execute(
        PlayerId(0),
        Command::SetProduction {
            city,
            production: Production::Repair(c6_sim::tactics::RepairTarget::District(district)),
        },
    )
    .unwrap();
    production::add(&sim.rules, &mut sim.game, city, 1_000_000).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    assert!(!sim.game.districts.get(district).unwrap().pillaged);
    engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(1)).unwrap();
    engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(0)).unwrap();
    religion::on_player_turn(&sim.rules, &mut sim.game, PlayerId(0));
    assert_eq!(apostles(&sim).len(), 1);
}

#[test]
fn faith_is_local_and_sampled_at_completion_instead_of_placement() {
    let (mut sim, city, first) = fixture("mvemba_a_nzinga");
    let target = item(&sim, city, DistrictKind::TheaterSquare);
    sim.execute(
        PlayerId(0),
        Command::SetProduction {
            city,
            production: target,
        },
    )
    .unwrap();
    assert!(apostles(&sim).is_empty());
    let second = sim.game.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Completion faith".into(),
        ..Default::default()
    });
    religion::force_majority(&mut sim.game, city, second);
    production::add(&sim.rules, &mut sim.game, city, 1_000_000).unwrap();
    assert!(engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    assert_eq!(
        sim.game.units.get(apostles(&sim)[0]).unwrap().religion,
        Some(second)
    );
    // An empire majority cannot substitute for the completing city's absent majority.
    for plot in [PlotId(0), PlotId(143)] {
        let other = sim.game.cities.insert(City {
            owner: PlayerId(0),
            founder: PlayerId(0),
            plot,
            population: 4,
            religion_followers: [(first, 4)].into(),
            ..Default::default()
        });
        sim.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .cities
            .push(other);
    }
    let state = sim.game.cities.get_mut(city).unwrap();
    state.religious_pressure.clear();
    religion::recompute_followers(state);
    assert_eq!(
        religion::effective_religion(&sim.game, PlayerId(0)),
        Some(first)
    );
    let target = item(&sim, city, DistrictKind::Mbanza);
    complete(&mut sim, city, target);
    assert_eq!(apostles(&sim).len(), 1);
}

#[test]
fn district_gift_uses_shared_charges_and_automatic_martyr_without_spending_faith() {
    let (mut sim, city, faith) = fixture("mvemba_a_nzinga");
    // Existing acquired worship infrastructure is permitted even though Mvemba cannot build it.
    let district = sim.game.districts.insert(District {
        city,
        plot: PlotId(63),
        kind: DistrictKind::HolySite,
        buildings: ["shrine", "temple", "mosque"].map(str::to_owned).into(),
        ..Default::default()
    });
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(district);
    sim.game.board.get_mut(PlotId(63)).unwrap().district = Some(district);
    sim.game.world.wonders.insert(WonderKind::HagiaSophia, city);
    sim.game
        .world
        .wonders
        .insert(WonderKind::MontStMichel, city);
    let before = sim
        .game
        .players
        .get(PlayerId(0))
        .unwrap()
        .faith
        .hundredths();
    let target = item(&sim, city, DistrictKind::TheaterSquare);
    complete(&mut sim, city, target);
    let id = apostles(&sim)[0];
    let unit = sim.game.units.get(id).unwrap();
    assert_eq!(unit.religion, Some(faith));
    assert_eq!(unit.charges, 5);
    assert!(unit.promotions.contains("martyr"));
    assert!(!religion::promotion_choices(&sim.game, id).contains(&"martyr".to_owned()));
    assert_eq!(religion::promotion_choices(&sim.game, id).len(), 3);
    assert_eq!(
        sim.game
            .players
            .get(PlayerId(0))
            .unwrap()
            .faith
            .hundredths(),
        before
    );
}
