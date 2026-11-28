//! Military-only aftermath and peaceful negative controls for this simulator profile.
use c6_sim::model::DistrictKind;
#[path = "support/fortified_sites.rs"]
mod support;
use c6_sim::{
    diplomacy,
    engine::{AttackMode, AttackTarget, Command, Error, Simulator},
    fortifications::{self as f, FortifiedSiteId as S},
    ids::*,
    model::{Diplomacy, Player, PlayerKind},
    production,
    systems::{CaptureDisposition, SystemCommand},
};
use support::*;

fn capture_for_disposition(sim: &mut Simulator, target: CityId) {
    crate::disable_domination(&mut sim.game);
    let state = sim.game.cities.get_mut(target).unwrap();
    state.hp = 1;
    let from = sim
        .game
        .board
        .neighbors(state.plot)
        .into_iter()
        .find(|p| sim.game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    let attacker = unit(sim, 0, "tank", from);
    sim.execute(
        PlayerId(0),
        attack(attacker, AttackTarget::City(target), AttackMode::Melee),
    )
    .unwrap();
    assert!(sim.game.systems.pending_captures.contains_key(&target));
}

#[test]
fn stock_raze_uses_the_owner_before_occupation_and_settles_in_player_order() {
    let (mut sim, _, target, _, _) = fixture();
    let (captor, occupier) = (PlayerId(0), PlayerId(1));
    let mut met_major = sim.game.players.get(occupier).unwrap().clone();
    met_major.cities.clear();
    met_major.met.insert(captor);
    let previous = sim.game.players.insert(met_major.clone());
    let friend = sim.game.players.insert(met_major);
    city(&mut sim.game, previous.0, PlotId(80));
    let state = sim.game.cities.get_mut(target).unwrap();
    state.occupied = true;
    state.owner_before_occupation = Some(previous);
    sim.game.diplomacy.relation_mut(captor, previous).at_war = true;
    capture_for_disposition(&mut sim, target);

    assert_eq!(
        sim.game.systems.pending_captures[&target].previous_owner,
        occupier
    );
    assert_eq!(
        sim.game.cities.get(target).unwrap().owner_before_occupation,
        Some(previous)
    );
    assert!(sim.game.systems.diplomacy.grievances.is_empty());
    sim.game
        .players
        .get_mut(occupier)
        .unwrap()
        .met
        .insert(captor);
    diplomacy::add_grievances(
        &mut sim.game,
        captor,
        previous,
        220,
        "earlier transgression",
    );
    diplomacy::add_grievances(&mut sim.game, previous, captor, 20, "city occupied");
    sim.game.diplomacy.relation_mut(occupier, previous).alliance = true;
    sim.game.diplomacy.relation_mut(friend, previous).friendship = true;
    sim.game.systems.diplomacy.occupations.insert(
        target,
        diplomacy::Occupation {
            occupier: captor,
            victim: previous,
            grievances: 20,
        },
    );

    sim.execute(
        captor,
        Command::System(SystemCommand::ResolveCapturedCity {
            city: target,
            disposition: CaptureDisposition::Raze,
        }),
    )
    .unwrap();

    let awards: Vec<_> = sim.game.systems.diplomacy.grievances[2..]
        .iter()
        .map(|g| (g.victim, g.offender, g.remaining, g.reason.as_str()))
        .collect();
    assert_eq!(
        awards,
        [
            (occupier, captor, 28, "city razed"),
            (previous, captor, 225, "city razed"),
            (friend, captor, 56, "city razed"),
        ]
    );
    assert_eq!(diplomacy::grievances(&sim.game, previous, captor), 25);
    assert!(!sim.game.systems.diplomacy.occupations.contains_key(&target));
}

#[test]
fn active_alliance_with_a_citys_founder_or_previous_owner_blocks_stock_raze() {
    for allied_founder in [false, true] {
        let (mut sim, _, target, _, _) = fixture();
        let (captor, enemy) = (PlayerId(0), PlayerId(1));
        let mut ally = sim.game.players.get(enemy).unwrap().clone();
        ally.cities.clear();
        ally.met.insert(captor);
        let ally = sim.game.players.insert(ally);
        city(&mut sim.game, ally.0, PlotId(80));
        let state = sim.game.cities.get_mut(target).unwrap();
        state.founder = if allied_founder { ally } else { enemy };
        state.occupied = !allied_founder;
        state.owner_before_occupation = (!allied_founder).then_some(ally);
        sim.game.systems.diplomacy.alliances.insert(
            Diplomacy::key(captor, ally),
            diplomacy::Alliance {
                a: captor,
                b: ally,
                kind: diplomacy::AllianceKind::Economic,
                experience: 0,
                until: sim.game.turn + 1,
                boost_elapsed: 0,
            },
        );
        capture_for_disposition(&mut sim, target);

        let raze = Command::System(SystemCommand::ResolveCapturedCity {
            city: target,
            disposition: CaptureDisposition::Raze,
        });
        let view = sim.player_view().unwrap();
        assert!(
            !view
                .captured_city_dispositions(target)
                .any(|choice| choice == CaptureDisposition::Raze)
        );
        assert_eq!(
            sim.execute(captor, raze.clone()).unwrap_err(),
            Error::Invalid(
                "cannot raze a city whose founder or owner before occupation is an ally".into()
            )
        );
        assert!(sim.game.systems.pending_captures.contains_key(&target));

        sim.game.turn += 1;
        assert!(
            sim.player_view()
                .unwrap()
                .captured_city_dispositions(target)
                .any(|choice| choice == CaptureDisposition::Raze)
        );
        sim.execute(captor, raze).unwrap();
        assert!(!sim.game.cities.contains(target));
    }
}

#[test]
fn stock_raze_grievances_follow_free_city_ownership_independently_of_the_founder() {
    let (mut sim, _, target, _, _) = fixture();
    let captor = PlayerId(0);
    let free_cities = sim.game.players.insert(Player {
        kind: PlayerKind::FreeCities,
        alive: true,
        met: [captor].into(),
        ..Default::default()
    });
    let state = sim.game.cities.get_mut(target).unwrap();
    state.occupied = true;
    state.owner_before_occupation = Some(free_cities);
    capture_for_disposition(&mut sim, target);
    sim.execute(
        captor,
        Command::System(SystemCommand::ResolveCapturedCity {
            city: target,
            disposition: CaptureDisposition::Raze,
        }),
    )
    .unwrap();
    assert!(sim.game.systems.diplomacy.grievances.is_empty());
    assert!(!sim.game.cities.contains(target));
}
#[test]
fn actual_capture_all_era_matrix_inventory_clock_and_disposition() {
    let (mut origin, _, c, d1, d2) = fixture();
    origin.game.systems.npc.villages.clear();
    for old_steel in [false, true] {
        for new_steel in [false, true] {
            for tier in 0..=4 {
                for depleted in [false, true] {
                    let mut s = Simulator {
                        rules: origin.rules.clone(),
                        game: origin.game.clone(),
                    };
                    walls(&mut s.game, c, tier);
                    // Tsikhe is normalized using the real owner/replacement graph during transfer.
                    if tier == 4 {
                        s.game.players.get_mut(PlayerId(1)).unwrap().civilization =
                            "georgia".into();
                        s.game.players.get_mut(PlayerId(1)).unwrap().leader = "tamar".into();
                    }
                    if old_steel {
                        s.game
                            .players
                            .get_mut(PlayerId(1))
                            .unwrap()
                            .technologies
                            .insert("steel".into());
                    }
                    if new_steel {
                        s.game
                            .players
                            .get_mut(PlayerId(0))
                            .unwrap()
                            .technologies
                            .insert("steel".into());
                    }
                    let oldcap = f::capacity(&s.rules, &s.game, c);
                    if depleted {
                        for site in [S::City(c), S::District(d1), S::District(d2)] {
                            f::outer_mut(&mut s.game, site).unwrap().damage = oldcap;
                        }
                    }
                    let center_id = center(&s.game, c);
                    for key in ["monument", "granary", "sewer"] {
                        s.game
                            .districts
                            .get_mut(center_id)
                            .unwrap()
                            .buildings
                            .install(key.into());
                    }
                    s.game
                        .districts
                        .get_mut(d1)
                        .unwrap()
                        .buildings
                        .install("barracks".into());
                    s.game.cities.get_mut(c).unwrap().hp = 1;
                    let to = s.game.cities.get(c).unwrap().plot;
                    let from = s
                        .game
                        .board
                        .neighbors(to)
                        .into_iter()
                        .find(|p| s.game.board.get(*p).unwrap().district.is_none())
                        .unwrap();
                    let a = unit(&mut s, 0, "tank", from);
                    let before_rng = s.game.rng.clone();
                    let mut expected = before_rng.clone();
                    expected.gameplay.below(12).unwrap();
                    expected.gameplay.below(12).unwrap();
                    expected.gameplay.below(12).unwrap();
                    let snap = s.snapshot_json().unwrap();
                    let cmd = attack(a, AttackTarget::City(c), AttackMode::Melee);
                    s.execute(PlayerId(0), cmd.clone()).unwrap();
                    let mut replay = Simulator::from_snapshot_json(s.rules.clone(), &snap).unwrap();
                    replay.execute(PlayerId(0), cmd).unwrap();
                    assert_eq!(s.snapshot_json().unwrap(), replay.snapshot_json().unwrap());
                    assert_eq!(s.game.rng, expected);
                    assert_eq!(s.game.cities.get(c).unwrap().owner, PlayerId(0));
                    assert_eq!(s.game.cities.get(c).unwrap().hp, 100);
                    assert!(s.game.systems.pending_captures.contains_key(&c));
                    let expected_hp = if new_steel {
                        400u32.saturating_sub(oldcap)
                    } else {
                        0
                    };
                    for id in [S::City(c), S::District(d1), S::District(d2)] {
                        assert_eq!(
                            f::site(&s.rules, &s.game, id).unwrap().remaining,
                            expected_hp,
                            "steel {old_steel}/{new_steel} tier{tier} depleted{depleted}"
                        );
                    }
                    let center = s.game.districts.get(center_id).unwrap();
                    for key in ["monument", "granary", "sewer"] {
                        assert!(center.buildings.is_pillaged(key));
                    }
                    assert_eq!(
                        center
                            .buildings
                            .installed()
                            .any(|k| f::wall_family(&s.rules, k)),
                        new_steel && tier > 0
                    );
                    assert!(!s.game.districts.get(d1).unwrap().pillaged);
                    assert!(
                        s.game
                            .districts
                            .get(d1)
                            .unwrap()
                            .buildings
                            .is_unpillaged("barracks")
                    );
                    assert_eq!(
                        s.game.cities.get(c).unwrap().outer_defense.last_damage_turn,
                        Some(s.game.turn)
                    );
                }
            }
        }
    }
}
#[test]
fn peaceful_transfer_capacity_down_up_preserves_damage_history_and_inventory() {
    let (mut s, _, c, d, _) = fixture();
    walls(&mut s.game, c, 1);
    s.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .technologies
        .insert("steel".into());
    s.game.cities.get_mut(c).unwrap().outer_defense.damage = 250;
    s.game
        .cities
        .get_mut(c)
        .unwrap()
        .outer_defense
        .last_damage_turn = Some(0);
    f::outer_mut(&mut s.game, S::District(d)).unwrap().damage = 230;
    // Existing common transfer API underlies peaceful command families.
    c6_sim::engine::transfer_city(&s.rules, &mut s.game, c, PlayerId(0)).unwrap();
    assert_eq!(f::site(&s.rules, &s.game, S::City(c)).unwrap().remaining, 0);
    assert_eq!(s.game.cities.get(c).unwrap().outer_defense.damage, 250);
    c6_sim::engine::transfer_city(&s.rules, &mut s.game, c, PlayerId(1)).unwrap();
    assert_eq!(
        f::site(&s.rules, &s.game, S::City(c)).unwrap().remaining,
        150
    );
    assert_eq!(
        f::site(&s.rules, &s.game, S::District(d))
            .unwrap()
            .remaining,
        170
    );
    assert_eq!(
        s.game.cities.get(c).unwrap().outer_defense.last_damage_turn,
        Some(0)
    );
    assert!(
        s.game
            .districts
            .get(center(&s.game, c))
            .unwrap()
            .buildings
            .is_unpillaged("ancient_walls")
    );
    let _ = production::progress(&s.game, c);
}
#[test]
fn actual_capture_cleans_old_defensive_occupants_after_role_loss_once() {
    let (mut s, _, c, d, _) = fixture();
    // An Oppidum loses its defensive role under Roman normalization.
    s.game.players.get_mut(PlayerId(1)).unwrap().civilization = "gaul".into();
    s.game.players.get_mut(PlayerId(1)).unwrap().leader = "ambiorix".into();
    s.game.districts.get_mut(d).unwrap().kind = DistrictKind::Oppidum;
    let dp = s.game.districts.get(d).unwrap().plot;
    let guard = unit(&mut s, 1, "warrior", dp);
    let cityplot = s.game.cities.get(c).unwrap().plot;
    let from = s
        .game
        .board
        .neighbors(cityplot)
        .into_iter()
        .find(|p| s.game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    let a = unit(&mut s, 0, "tank", from);
    s.game.cities.get_mut(c).unwrap().hp = 1;
    s.execute(
        PlayerId(0),
        attack(a, AttackTarget::City(c), AttackMode::Melee),
    )
    .unwrap();
    assert_eq!(
        s.game.districts.get(d).unwrap().kind,
        DistrictKind::IndustrialZone
    );
    assert!(s.game.districts.get(d).unwrap().fortification.is_none());
    assert!(!s.game.units.contains(guard));
    assert!(s.game.systems.pending_captures.contains_key(&c));
}
#[test]
fn liberation_adds_no_second_damage_and_raze_removes_real_site_state() {
    for disposition in [CaptureDisposition::Liberate, CaptureDisposition::Raze] {
        let (mut s, _, c, d1, d2) = fixture();
        crate::disable_domination(&mut s.game);
        walls(&mut s.game, c, 1);
        s.game
            .players
            .get_mut(PlayerId(0))
            .unwrap()
            .technologies
            .insert("steel".into());
        let center = center(&s.game, c);
        s.game
            .districts
            .get_mut(center)
            .unwrap()
            .buildings
            .install("monument".into());
        s.game.cities.get_mut(c).unwrap().hp = 1;
        let plot = s.game.cities.get(c).unwrap().plot;
        let from = s
            .game
            .board
            .neighbors(plot)
            .into_iter()
            .find(|p| s.game.board.get(*p).unwrap().district.is_none())
            .unwrap();
        let a = unit(&mut s, 0, "tank", from);
        s.execute(
            PlayerId(0),
            attack(a, AttackTarget::City(c), AttackMode::Melee),
        )
        .unwrap();
        let injury = s.game.cities.get(c).unwrap().outer_defense.clone();
        s.execute(
            PlayerId(0),
            Command::System(SystemCommand::ResolveCapturedCity {
                city: c,
                disposition,
            }),
        )
        .unwrap();
        if disposition == CaptureDisposition::Raze {
            assert!(!s.game.cities.contains(c));
            assert!(!s.game.districts.contains(d1));
            assert!(!s.game.districts.contains(d2));
            assert!(f::site(&s.rules, &s.game, S::District(d1)).is_none());
        } else {
            assert_eq!(s.game.cities.get(c).unwrap().owner, PlayerId(1));
            assert_eq!(s.game.cities.get(c).unwrap().outer_defense, injury);
            assert!(
                s.game
                    .districts
                    .get(center)
                    .unwrap()
                    .buildings
                    .is_pillaged("monument")
            );
            assert!(
                s.game
                    .districts
                    .get(center)
                    .unwrap()
                    .buildings
                    .is_installed("ancient_walls")
            );
        }
    }
}
#[test]
fn actual_peaceful_trade_and_external_loyalty_acceptance_preserve_damage() {
    use c6_sim::diplomacy::{self as d, Command as D, DefectionKind, Terms};
    let (mut s, _, c, district, _) = fixture();
    s.game.systems.npc.villages.clear();
    walls(&mut s.game, c, 1);
    let center = center(&s.game, c);
    s.game
        .districts
        .get_mut(center)
        .unwrap()
        .buildings
        .install("monument".into());
    f::outer_mut(&mut s.game, S::District(district))
        .unwrap()
        .damage = 80;
    f::outer_mut(&mut s.game, S::District(district))
        .unwrap()
        .last_damage_turn = Some(0);
    s.game
        .diplomacy
        .relation_mut(PlayerId(0), PlayerId(1))
        .at_war = false;
    for a in [PlayerId(0), PlayerId(1)] {
        s.game
            .players
            .get_mut(a)
            .unwrap()
            .met
            .insert(PlayerId(1 - a.0));
    }
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("steel".into());
    let rng = s.game.rng.clone();
    d::apply_checked(
        &s.rules,
        &mut s.game,
        PlayerId(1),
        D::Propose {
            target: PlayerId(0),
            give: Terms {
                cities: vec![c],
                ..Default::default()
            },
            receive: Default::default(),
            duration: 30,
        },
    )
    .unwrap();
    d::apply_checked(
        &s.rules,
        &mut s.game,
        PlayerId(0),
        D::Respond {
            offer: 0,
            accept: true,
        },
    )
    .unwrap();
    assert_eq!(
        f::site(&s.rules, &s.game, S::District(district))
            .unwrap()
            .remaining,
        320
    );
    assert!(
        s.game
            .districts
            .get(center)
            .unwrap()
            .buildings
            .is_unpillaged("monument")
    );
    assert_eq!(s.game.rng, rng);
    let source = city(&mut s.game, 1, PlotId(40));
    s.game.cities.get_mut(source).unwrap().population = 100;
    let recipient = s.game.players.get_mut(PlayerId(1)).unwrap();
    recipient.civilization = "france".into();
    recipient.leader = "eleanor".into();
    s.game.cities.get_mut(c).unwrap().loyalty = 0;
    d::settle_city_loyalty(&s.rules, &mut s.game, c);
    assert_eq!(s.game.cities.get(c).unwrap().owner, PlayerId(1));
    assert_eq!(
        s.game.systems.diplomacy.defections[&c].kind,
        DefectionKind::CourtOfLove
    );
    assert!(!s.game.systems.pending_captures.contains_key(&c));
    d::apply_checked(
        &s.rules,
        &mut s.game,
        PlayerId(1),
        D::RespondDefection {
            city: c,
            accept: true,
        },
    )
    .unwrap();
    assert_eq!(s.game.cities.get(c).unwrap().owner, PlayerId(1));
    assert_eq!(
        f::outer_mut(&mut s.game, S::District(district))
            .unwrap()
            .damage,
        80
    );
    assert!(
        s.game
            .districts
            .get(center)
            .unwrap()
            .buildings
            .is_unpillaged("monument")
    );
}
#[test]
fn capture_created_oppidum_uses_old_parent_capacity_and_preserves_the_industrial_zone_guard() {
    let (mut s, _, c, _, _) = fixture();
    walls(&mut s.game, c, 1);
    s.game.players.get_mut(PlayerId(0)).unwrap().civilization = "gaul".into();
    s.game.players.get_mut(PlayerId(0)).unwrap().leader = "ambiorix".into();
    s.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("steel".into());
    let new_role = district(
        &s.rules,
        &mut s.game,
        c,
        DistrictKind::IndustrialZone,
        PlotId(72),
        true,
    );
    let guard = unit(&mut s, 1, "warrior", PlotId(72));
    assert!(
        s.game
            .districts
            .get(new_role)
            .unwrap()
            .fortification
            .is_none()
    );
    let plot = s.game.cities.get(c).unwrap().plot;
    let from = s
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| s.game.board.get(*p).unwrap().district.is_none())
        .unwrap();
    let a = unit(&mut s, 0, "tank", from);
    s.game.cities.get_mut(c).unwrap().hp = 1;
    s.execute(
        PlayerId(0),
        attack(a, AttackTarget::City(c), AttackMode::Melee),
    )
    .unwrap();
    let site = f::site(&s.rules, &s.game, S::District(new_role)).unwrap();
    assert_eq!(
        s.game.districts.get(new_role).unwrap().kind,
        DistrictKind::Oppidum
    );
    assert_eq!(site.remaining, 300);
    assert_eq!(site.damage, 100);
    assert_eq!(s.game.units.get(guard).unwrap().plot, site.plot);
    assert!(s.game.systems.pending_captures.contains_key(&c));
}
