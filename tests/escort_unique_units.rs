use c6_sim::tactics::PromotionId;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::membership::TechnologyId;
#[path = "support/upgrade_replacement.rs"]
mod upgrade_replacement;
use c6_sim::model::ResourceKind;
use c6_sim::{
    MovementPoints as Mp, Simulator,
    content::stock_ruleset,
    engine::{AttackTarget, Command},
    ids::*,
    model::*,
    query,
    rules::*,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics::{self, Command as Tactical},
};
use std::sync::Arc;
fn fixture(water: bool) -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.npc.villages.clear();
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
        p.visible
            .extend((0..game.board.plots.len()).map(|i| PlotId(i as u32)));
        p.discovered = (*p.visible).clone();
        p.technologies
            .extend([TechnologyId::Shipbuilding, TechnologyId::Cartography]);
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for p in &mut game.board.plots {
        p.terrain = if water {
            Terrain::Coast
        } else {
            Terrain::Grassland
        };
        p.feature = None;
        p.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        p.hills = false;
        p.owner = None;
        p.city = None;
        p.district = None;
        p.improvement = None;
        p.road = Default::default();
    }
    Simulator {
        rules: Arc::new(rules),
        game,
    }
}
fn add(s: &mut Simulator, kind: UnitKind, remaining: Mp) -> UnitId {
    add_at(s, PlayerId(0), kind, PlotId(0), remaining)
}
fn add_at(
    s: &mut Simulator,
    owner: PlayerId,
    kind: UnitKind,
    plot: PlotId,
    remaining: Mp,
) -> UnitId {
    let d = &s.rules.units[kind];
    let id = s.game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: remaining,
        movement_start: Some(Mp::from_whole(d.movement)),
        attacks_remaining: 1,
        embarked: d.domain == Domain::Land && query::is_water(s.game.board.get(plot).unwrap()),
        ..Default::default()
    });
    s.game.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn order(s: &mut Simulator, c: Tactical) {
    s.execute(PlayerId(0), Command::System(SystemCommand::Tactics(c)))
        .unwrap();
}
fn linked(s: &mut Simulator, a: UnitId, b: UnitId) {
    order(
        s,
        Tactical::LinkEscort {
            military: a,
            civilian: b,
        },
    );
}
#[test]
fn keshig_moves_exhausted_support_and_relinks_without_refilling_it() {
    let mut s = fixture(false);
    let k = add(&mut s, UnitKind::Keshig, Mp::from_quarters(13));
    let c = add(&mut s, UnitKind::BatteringRam, Mp::ZERO);
    let rng = s.game.rng.clone();
    linked(&mut s, k, c);
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, c).unwrap().movement,
        Mp::from_whole(4)
    );
    assert_eq!(s.game.units.get(c).unwrap().movement, Mp::ZERO);
    let next = s.game.board.neighbors(PlotId(0))[0];
    s.game.board.get_mut(next).unwrap().hills = true;
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let command = Command::MoveUnit { unit: c, to: next };
    let view = s.player_view().unwrap();
    assert!(view.allows(&command).unwrap());
    assert!(view.move_unit_destinations(c).contains(&next));
    assert_eq!(
        view.move_unit_remaining(c, next),
        Some(Mp::from_quarters(5))
    );
    assert_eq!(
        view.move_unit_remaining(k, next),
        Some(Mp::from_quarters(5))
    );
    let outcome = s.execute(PlayerId(0), command).unwrap().movement.unwrap();
    assert_eq!(outcome.remaining, Some(Mp::from_quarters(5)));
    assert_eq!(s.game.units.get(k).unwrap().movement, Mp::from_quarters(5));
    assert_eq!(s.game.units.get(c).unwrap().movement, Mp::ZERO);
    for _ in 0..3 {
        order(&mut s, Tactical::UnlinkEscort { unit: c });
        linked(&mut s, k, c);
        assert_eq!(s.game.units.get(c).unwrap().movement, Mp::ZERO);
    }
    let third = s
        .game
        .board
        .neighbors(next)
        .into_iter()
        .find(|p| *p != PlotId(0))
        .unwrap();
    s.game.board.get_mut(next).unwrap().road = c6_sim::movement::RouteTier::Railroad;
    s.game.board.get_mut(third).unwrap().road = c6_sim::movement::RouteTier::Railroad;
    s.execute(PlayerId(0), Command::MoveUnit { unit: k, to: third })
        .unwrap();
    assert_eq!(s.game.units.get(k).unwrap().movement, Mp::from_quarters(4));
    assert_eq!(s.game.units.get(c).unwrap().movement, Mp::ZERO);
    assert_eq!(s.game.rng, rng);
}
#[test]
fn formation_mobility_uses_the_providers_effective_movement_after_an_attack() {
    let mut s = fixture(false);
    let actor = PlayerId(0);
    let provider = add(&mut s, UnitKind::Keshig, Mp::from_whole(4));
    let civilian = add(&mut s, UnitKind::Builder, Mp::from_whole(2));
    linked(&mut s, provider, civilian);
    let to = s.game.board.neighbors(PlotId(0))[0];
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let command = Command::MoveUnit { unit: civilian, to };
    assert!(s.validate(actor, &command).is_ok());

    let unit = s.game.units.get_mut(provider).unwrap();
    unit.activity = UnitActivity::Attacked;
    unit.attacks_remaining = 0;
    assert!(s.validate(actor, &command).is_err());
    assert!(!s.player_view().unwrap().allows(&command).unwrap());
    assert_eq!(
        s.game.units.get(provider).unwrap().movement,
        Mp::from_whole(4)
    );

    s.game
        .units
        .get_mut(provider)
        .unwrap()
        .promotions
        .insert_id(PromotionId::EliteGuard);
    assert!(s.validate(actor, &command).is_ok());
    assert!(s.player_view().unwrap().allows(&command).unwrap());
}

#[test]
fn linked_civilian_keeps_its_own_movement_budget() {
    let mut s = fixture(false);
    let provider = add(&mut s, UnitKind::Keshig, Mp::from_whole(4));
    let civilian = add(&mut s, UnitKind::Builder, Mp::ZERO);
    linked(&mut s, provider, civilian);
    assert_eq!(s.game.units.get(civilian).unwrap().movement, Mp::ZERO);
    s.game.units.get_mut(provider).unwrap().standing_order = StandingOrder::Hold;
    let command = Command::System(SystemCommand::Tactics(Tactical::UnlinkEscort {
        unit: civilian,
    }));
    let report = s.execute(PlayerId(0), command).unwrap();
    assert_eq!(report.events, ["tactical action completed"]);
    assert!(report.movement.is_none());
    assert_eq!(
        s.game.units.get(provider).unwrap().standing_order,
        StandingOrder::Hold
    );
    assert_eq!(s.game.units.get(civilian).unwrap().movement, Mp::ZERO);
}

#[test]
fn escort_terrain_feature_and_river_discounts_are_shared_independently() {
    for mobility in [false, true] {
        let mut s = fixture(false);
        let actor = PlayerId(0);
        let full = Mp::from_whole(2);
        let military = add(&mut s, UnitKind::Warrior, full);
        let civilian = add(&mut s, UnitKind::Builder, full);
        s.game
            .units
            .get_mut(military)
            .unwrap()
            .promotions
            .insert_id(PromotionId::Alpine);
        s.game
            .units
            .get_mut(military)
            .unwrap()
            .promotions
            .insert_id(PromotionId::Amphibious);
        s.game
            .units
            .get_mut(civilian)
            .unwrap()
            .promotions
            .insert_id(PromotionId::Ranger);
        Arc::make_mut(&mut s.rules)
            .units
            .get_mut(UnitKind::Warrior)
            .unwrap()
            .escort_mobility = mobility;
        let to = s.game.board.neighbors(PlotId(0))[0];
        s.game.board.clear_rivers();
        s.game.board.set_river(PlotId(0), to, true);
        let tile = s.game.board.get_mut(to).unwrap();
        tile.hills = true;
        tile.feature = Some(Feature::Woods);
        linked(&mut s, military, civilian);
        c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
        let price = Mp::from_whole(if mobility { 2 } else { 5 });
        for unit in [military, civilian] {
            assert_eq!(
                query::movement_cost(&s.rules, &s.game, unit, to).unwrap(),
                price
            );
            assert_eq!(
                s.player_view().unwrap().move_unit_remaining(unit, to),
                Some(Mp::ZERO)
            );
        }
        s.execute(actor, Command::MoveUnit { unit: civilian, to })
            .unwrap();
        assert_eq!(s.game.units.get(military).unwrap().plot, to);
        assert_eq!(s.game.units.get(civilian).unwrap().plot, to);
    }
}

#[test]
fn solo_land_movement_prices_terrain_feature_and_river_independently() {
    let cases = [
        (UnitKind::Scout, &[][..], Some(Feature::Woods), false, 3, 3),
        (
            UnitKind::Scout,
            &[PromotionId::Alpine][..],
            Some(Feature::Woods),
            false,
            2,
            1,
        ),
        (
            UnitKind::Scout,
            &[PromotionId::Ranger][..],
            Some(Feature::Woods),
            false,
            2,
            1,
        ),
        (
            UnitKind::Scout,
            &[PromotionId::Ranger][..],
            Some(Feature::Rainforest),
            false,
            2,
            1,
        ),
        (
            UnitKind::Scout,
            &[PromotionId::Alpine, PromotionId::Ranger][..],
            Some(Feature::Woods),
            false,
            1,
            1,
        ),
        (
            UnitKind::Scout,
            &[PromotionId::Ranger][..],
            Some(Feature::Woods),
            true,
            4,
            1,
        ),
        (UnitKind::Warrior, &[][..], None, true, 3, 3),
        (UnitKind::Warrior, &[PromotionId::Amphibious][..], None, true, 1, 3),
        (
            UnitKind::Warrior,
            &[PromotionId::Amphibious][..],
            Some(Feature::Woods),
            true,
            3,
            5,
        ),
        (UnitKind::Helicopter, &[][..], Some(Feature::Woods), true, 1, 5),
    ];
    for (kind, promotions, feature, river, stock_cost, authored_cost) in cases {
        {
            let cost = stock_cost;
            let mut s = fixture(false);
            s.game.systems.geography = Default::default();
            let rules = Arc::make_mut(&mut s.rules);
            // Make each price observable in the remaining movement after the step.
            rules.units.get_mut(kind).unwrap().movement = 6;
            let budget = Mp::from_whole(6);
            let unit = add(&mut s, kind, budget);
            s.game
                .units
                .get_mut(unit)
                .unwrap()
                .promotions
                .extend(promotions.iter().copied());
            let from = PlotId(0);
            let to = s.game.board.neighbors(from)[0];
            s.game.board.clear_rivers();
            s.game.board.set_river(from, to, river);
            let tile = s.game.board.get_mut(to).unwrap();
            tile.hills = feature.is_some();
            tile.feature = feature;
            c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);

            let price = Mp::from_whole(cost);
            let remaining = budget.spend(price);
            let command = Command::MoveUnit { unit, to };
            let view = s.player_view().unwrap();
            assert_eq!(
                query::movement_cost(&s.rules, &s.game, unit, to).unwrap(),
                price,
                "{kind} with {promotions:?} on {feature:?}, river {river}, "
            );
            assert!(view.allows(&command).unwrap());
            assert_eq!(view.move_unit_remaining(unit, to), Some(remaining));
            let outcome = s.execute(PlayerId(0), command).unwrap().movement.unwrap();
            assert_eq!(outcome.remaining, Some(remaining));
            let moved = s.game.units.get(unit).unwrap();
            assert_eq!(moved.plot, to);
            assert_eq!(moved.movement, remaining);
        }
    }
}

#[test]
fn solo_stock_melee_attack_spends_the_same_phased_land_price() {
    let mut s = fixture(false);
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let from = PlotId(0);
    let to = s.game.board.neighbors(from)[0];
    s.game.systems.geography = Default::default();
    s.game.board.clear_rivers();
    s.game.board.set_river(from, to, true);
    let tile = s.game.board.get_mut(to).unwrap();
    tile.hills = true;
    tile.feature = Some(Feature::Woods);
    s.game.diplomacy.relation_mut(actor, rival).at_war = true;
    Arc::make_mut(&mut s.rules)
        .units
        .get_mut(UnitKind::Swordsman)
        .unwrap()
        .movement = 4;
    let attacker = add(&mut s, UnitKind::Swordsman, Mp::from_whole(4));
    let defender = add_at(&mut s, rival, UnitKind::Swordsman, to, Mp::from_whole(4));
    s.game
        .units
        .get_mut(attacker)
        .unwrap()
        .promotions
        .extend([PromotionId::Amphibious, PromotionId::EliteGuard]);
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);

    let command = Command::Attack {
        attacker,
        target: AttackTarget::Unit(defender),
        mode: AttackMode::Melee,
    };
    assert!(s.player_view().unwrap().allows(&command).unwrap());
    s.execute(actor, command).unwrap();
    assert_eq!(s.game.units.get(attacker).unwrap().movement, Mp::ONE);
}

#[test]
fn escort_retains_moved_status_when_an_exhausted_member_leaves() {
    let mut s = fixture(false);
    let actor = PlayerId(0);
    let full = Mp::from_whole(2);
    let military = add(&mut s, UnitKind::Warrior, full);
    let civilian = add(&mut s, UnitKind::Builder, full);
    let support = add(&mut s, UnitKind::BatteringRam, full);
    linked(&mut s, military, civilian);
    linked(&mut s, military, support);
    let to = s.game.board.neighbors(PlotId(0))[0];
    let tile = s.game.board.get_mut(to).unwrap();
    tile.hills = true;
    tile.feature = Some(Feature::Woods);
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let command = Command::MoveUnit { unit: civilian, to };
    assert!(s.validate(actor, &command).is_ok());
    s.game.units.get_mut(support).unwrap().movement = Mp::ZERO;
    order(&mut s, Tactical::UnlinkEscort { unit: support });
    for member in [military, civilian] {
        assert_eq!(s.game.units.get(member).unwrap().movement, full);
    }
    let snapshot = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &snapshot).unwrap();
    assert!(restored.validate(actor, &command).is_err());
    assert!(!restored.player_view().unwrap().allows(&command).unwrap());

    order(&mut restored, Tactical::UnlinkEscort { unit: civilian });
    let solo = Command::MoveUnit { unit: military, to };
    assert!(restored.validate(actor, &solo).is_err());
    assert!(!restored.player_view().unwrap().allows(&solo).unwrap());
    assert!(restored.validate(actor, &command).is_ok());
}

#[test]
fn joining_wakes_only_the_ordered_pair_and_preserves_the_other_members_route() {
    let mut s = fixture(false);
    let actor = PlayerId(0);
    let military = add(&mut s, UnitKind::Warrior, Mp::ZERO);
    let civilian = add(&mut s, UnitKind::Builder, Mp::ZERO);
    let support = add(&mut s, UnitKind::BatteringRam, Mp::ZERO);
    linked(&mut s, military, civilian);
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let destination = s.game.board.neighbors(PlotId(0))[0];
    s.execute(
        actor,
        Command::MoveTo {
            unit: civilian,
            destination,
        },
    )
    .unwrap();
    s.execute(actor, Command::SkipUnit { unit: military })
        .unwrap();
    s.execute(actor, Command::SleepUnit { unit: support })
        .unwrap();
    linked(&mut s, military, support);

    for unit in [military, support] {
        assert_eq!(
            s.game.units.get(unit).unwrap().standing_order,
            StandingOrder::None
        );
    }
    assert_eq!(
        s.game.units.get(civilian).unwrap().standing_order,
        StandingOrder::MoveTo {
            destination,
            allow_attack: true
        }
    );
    let explore = Command::AutomateExploration { unit: civilian };
    assert!(s.validate(actor, &explore).is_err());
    assert!(!s.player_view().unwrap().allows(&explore).unwrap());
    tactics::validate_state(&s.rules, &s.game).unwrap();
}

#[test]
fn leaving_an_escort_preserves_the_route_and_other_members_waiting_order() {
    for driver_leaves in [false, true] {
        let mut s = fixture(false);
        let actor = PlayerId(0);
        let military = add(&mut s, UnitKind::Warrior, Mp::ZERO);
        let civilian = add(&mut s, UnitKind::Builder, Mp::ZERO);
        linked(&mut s, military, civilian);
        c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
        let destination = s.game.board.neighbors(PlotId(0))[0];
        s.execute(
            actor,
            Command::MoveTo {
                unit: civilian,
                destination,
            },
        )
        .unwrap();
        s.execute(actor, Command::SkipUnit { unit: military })
            .unwrap();
        let selected = if driver_leaves { civilian } else { military };
        order(&mut s, Tactical::UnlinkEscort { unit: selected });

        assert_eq!(
            s.game.units.get(civilian).unwrap().standing_order,
            StandingOrder::MoveTo {
                destination,
                allow_attack: true
            }
        );
        assert_eq!(
            s.game.units.get(military).unwrap().standing_order,
            StandingOrder::Hold
        );
        for unit in [military, civilian] {
            assert!(tactics::escort_members(&s.game, unit).is_empty());
        }
    }
}

#[test]
fn formation_embarkation_clips_personal_movement_before_charging_the_edge() {
    for (technologies, remaining) in [
        (&[][..], Mp::ZERO),
        (
            &[TechnologyId::SquareRigging, TechnologyId::SteamPower][..],
            Mp::ONE,
        ),
    ] {
        let mut s = fixture(false);
        let actor = PlayerId(0);
        let military = add(&mut s, UnitKind::Keshig, Mp::from_whole(4));
        let civilian = add(&mut s, UnitKind::Builder, Mp::from_whole(2));
        s.game
            .players
            .get_mut(actor)
            .unwrap()
            .technologies
            .extend(technologies.iter().copied());
        linked(&mut s, military, civilian);
        let to = s.game.board.neighbors(PlotId(0))[0];
        s.game.board.get_mut(to).unwrap().terrain = Terrain::Coast;
        c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
        let command = Command::MoveUnit { unit: civilian, to };
        assert_eq!(
            s.player_view().unwrap().move_unit_remaining(civilian, to),
            Some(remaining)
        );
        assert_eq!(
            s.execute(actor, command)
                .unwrap()
                .movement
                .unwrap()
                .remaining,
            Some(remaining)
        );
        assert_eq!(s.game.units.get(military).unwrap().movement, remaining);
        assert_eq!(s.game.units.get(civilian).unwrap().movement, Mp::ZERO);
    }
}

#[test]
fn jong_escorts_embarked_military_and_snapshot_keeps_action_contract() {
    let mut s = fixture(true);
    let j = add(&mut s, UnitKind::Jong, Mp::from_whole(5));
    let c = add(&mut s, UnitKind::Warrior, Mp::ZERO);
    let cmd = Command::System(SystemCommand::Tactics(Tactical::LinkEscort {
        military: j,
        civilian: c,
    }));
    assert!(s.player_view().unwrap().allows(&cmd).unwrap());
    s.execute(PlayerId(0), cmd).unwrap();
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, c).unwrap().movement,
        Mp::from_whole(5)
    );
    assert_eq!(
        c6_sim::civilization::complete::strength(&s.rules, &s.game, j, None, true, PlotId(0)),
        5
    );
    let blocked = s.game.board.neighbors(PlotId(0))[1];
    s.game.board.get_mut(blocked).unwrap().terrain = Terrain::Grassland;
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let cannot_disembark = Command::MoveUnit {
        unit: c,
        to: blocked,
    };
    assert!(s.validate(PlayerId(0), &cannot_disembark).is_err());
    assert!(!s.player_view().unwrap().allows(&cannot_disembark).unwrap());
    let json = s.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(s.rules.clone(), &json).unwrap();
    let next = s.game.board.neighbors(PlotId(0))[0];
    let cmd = Command::MoveUnit { unit: c, to: next };
    assert!(s.player_view().unwrap().allows(&cmd).unwrap());
    s.execute(PlayerId(0), cmd.clone()).unwrap();
    restored.execute(PlayerId(0), cmd).unwrap();
    assert_eq!(
        s.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    order(&mut s, Tactical::UnlinkEscort { unit: j });
    assert_eq!(
        c6_sim::civilization::complete::strength(&s.rules, &s.game, j, None, false, next),
        0
    );
    s.game.systems.tactics.units.entry(j).or_default().formation = 2;
    assert_eq!(
        c6_sim::civilization::complete::strength(&s.rules, &s.game, j, None, false, next),
        0
    );
}
#[test]
fn installed_capabilities_not_unit_names_control_formation() {
    let mut s = fixture(false);
    let r = Arc::make_mut(&mut s.rules);
    let mut custom = r.units[UnitKind::Warrior].clone();
    custom.movement = 6;
    custom.escort_mobility = true;
    custom.escort_strength = 9;
    r.units.insert(UnitKind::Slinger, custom);
    let k = add(&mut s, UnitKind::Slinger, Mp::from_whole(6));
    let c = add(&mut s, UnitKind::Builder, Mp::from_whole(2));
    linked(&mut s, k, c);
    assert_eq!(
        query::unit_stats(&s.rules, &s.game, c).unwrap().movement,
        Mp::from_whole(6)
    );
    assert_eq!(
        c6_sim::civilization::complete::strength(&s.rules, &s.game, k, None, true, PlotId(0)),
        9
    );
    c6_sim::engine::transfer_unit(&s.rules, &mut s.game, k, PlayerId(1)).unwrap();
    assert_eq!(tactics::escort(&s.game, c), None);
    assert!(s.game.units.get(c).unwrap().movement <= Mp::from_whole(2));
}
#[test]
fn invalid_domain_and_religious_links_are_rejected() {
    let mut s = fixture(false);
    let k = add(&mut s, UnitKind::Keshig, Mp::from_whole(4));
    let c = add(&mut s, UnitKind::Warrior, Mp::from_whole(2));
    assert!(
        tactics::validate(
            &s.rules,
            &s.game,
            PlayerId(0),
            &Tactical::LinkEscort {
                military: k,
                civilian: c
            }
        )
        .is_err()
    );
    let c = add(&mut s, UnitKind::Missionary, Mp::from_whole(2));
    assert!(
        tactics::validate(
            &s.rules,
            &s.game,
            PlayerId(0),
            &Tactical::LinkEscort {
                military: k,
                civilian: c
            }
        )
        .is_err()
    );
}
#[test]
fn upgrade_removes_unique_budget_and_bonus_and_preserves_companion() {
    let mut s = fixture(true);
    let j = add(&mut s, UnitKind::Jong, Mp::from_whole(5));
    let c = add(&mut s, UnitKind::Builder, Mp::from_whole(2));
    linked(&mut s, j, c);
    s.game.board.get_mut(PlotId(0)).unwrap().owner = Some(PlayerId(0));
    let p = s.game.players.get_mut(PlayerId(0)).unwrap();
    p.gold.set_cents(1_000_000);
    p.technologies.insert(TechnologyId::Refining);
    p.resources.insert(ResourceKind::Coal, 100);
    let j = upgrade_replacement::upgrade(&mut s, PlayerId(0), j);
    assert_eq!(s.game.units.get(j).unwrap().kind, UnitKind::Battleship);
    assert_eq!(tactics::escort(&s.game, j), None);
    assert_eq!(tactics::escort(&s.game, c), None);
    assert!(s.game.units.get(c).unwrap().movement <= Mp::from_whole(2));
    assert_eq!(
        c6_sim::civilization::complete::strength(&s.rules, &s.game, j, None, true, PlotId(0)),
        0
    );
}
#[test]
fn civilian_founder_removal_detaches_without_replenishing_provider() {
    let mut s = fixture(false);
    let k = add(&mut s, UnitKind::Keshig, Mp::from_quarters(11));
    let c = add(&mut s, UnitKind::Settler, Mp::from_whole(2));
    linked(&mut s, k, c);
    s.execute(
        PlayerId(0),
        Command::FoundCity {
            settler: c,
            name: "Escort home".into(),
        },
    )
    .unwrap();
    assert!(!s.game.units.contains(c));
    assert_eq!(tactics::escort(&s.game, k), None);
    assert_eq!(s.game.units.get(k).unwrap().movement, Mp::from_quarters(11));
}
#[test]
fn promotion_provides_a_group_allowance_without_refilling_the_exhausted_companion() {
    let mut s = fixture(false);
    let actor = PlayerId(0);
    let h = add(&mut s, UnitKind::Horseman, Mp::ZERO);
    let c = add(&mut s, UnitKind::Builder, Mp::ZERO);
    let player = s.game.players.get_mut(actor).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::GranColombia));
    player.leader = Some(LeaderKind::SimonBolivar);
    let horseman = s.game.units.get_mut(h).unwrap();
    horseman.hp = 63;
    horseman.promotions.insert_id(PromotionId::Pursuit);
    let horseman_allowance = Mp::from_whole(6);
    horseman.movement_start = Some(horseman_allowance);
    tactics::grant_free_promotion(&s.rules, &mut s.game, h, 1).unwrap();
    linked(&mut s, h, c);
    let promote = Tactical::Promote {
        unit: h,
        promotion: PromotionId::EscortMobility,
    };
    let command = Command::System(SystemCommand::Tactics(promote.clone()));
    let exhausted = s.snapshot_json().unwrap();
    assert!(tactics::validate(&s.rules, &s.game, actor, &promote).is_err());
    assert_eq!(
        tactics::apply(&s.rules, &mut s.game, actor, promote),
        ["tactical prerequisites unmet"]
    );
    assert!(s.execute(actor, command.clone()).is_err());
    assert_eq!(s.snapshot_json().unwrap(), exhausted);

    let remaining = Mp::from_quarters(5);
    s.game.units.get_mut(h).unwrap().movement = remaining;
    s.validate(actor, &command).unwrap();
    let report = s.execute(actor, command).unwrap();
    assert_eq!(report.events, ["tactical action completed"]);
    let horseman = s.game.units.get(h).unwrap();
    assert_eq!(horseman.hp, 100);
    assert_eq!(horseman.experience, 0);
    assert_eq!(horseman.activity, UnitActivity::Idle);
    assert!(horseman.promotions.contains_id(PromotionId::EscortMobility));
    assert_eq!(horseman.movement, remaining);
    assert_eq!(horseman.movement_start, Some(horseman_allowance));
    let builder = s.game.units.get(c).unwrap();
    assert_eq!(builder.movement, Mp::ZERO);
    assert_eq!(builder.movement_start, Some(Mp::from_whole(2)));
    let to = s.game.board.neighbors(builder.plot)[0];
    assert!(
        s.validate(actor, &Command::MoveUnit { unit: c, to })
            .is_ok()
    );
    assert_eq!(tactics::free_promotion_count(&s.game, h), 0);
    assert_eq!(tactics::promotion_level(&s.game, h), 2);
}
#[test]
fn jong_bonus_changes_public_ranged_combat_damage() {
    let mut linked_sim = fixture(true);
    let j = add(&mut linked_sim, UnitKind::Jong, Mp::from_whole(5));
    let c = add(&mut linked_sim, UnitKind::Builder, Mp::from_whole(2));
    linked(&mut linked_sim, j, c);
    let e = add(&mut linked_sim, UnitKind::Battleship, Mp::from_whole(3));
    let target = linked_sim.game.board.neighbors(PlotId(0))[0];
    linked_sim.game.units.get_mut(e).unwrap().plot = target;
    linked_sim.game.units.get_mut(e).unwrap().owner = PlayerId(1);
    linked_sim
        .game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .retain(|id| *id != e);
    linked_sim
        .game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .units
        .push(e);
    linked_sim
        .game
        .diplomacy
        .relation_mut(PlayerId(0), PlayerId(1))
        .at_war = true;
    let mut unlinked_sim = Simulator {
        rules: linked_sim.rules.clone(),
        game: linked_sim.game.clone(),
    };
    order(&mut unlinked_sim, Tactical::UnlinkEscort { unit: j });
    let command = Command::Attack {
        mode: c6_sim::engine::AttackMode::Ranged,
        attacker: j,
        target: c6_sim::engine::AttackTarget::Unit(e),
    };
    linked_sim.execute(PlayerId(0), command.clone()).unwrap();
    unlinked_sim.execute(PlayerId(0), command).unwrap();
    assert!(linked_sim.game.units.get(e).unwrap().hp < unlinked_sim.game.units.get(e).unwrap().hp);
    assert_eq!(linked_sim.game.rng, unlinked_sim.game.rng);
}

#[test]
fn third_escort_slot_moves_only_when_all_members_can_enter() {
    let mut s = fixture(false);
    let actor = PlayerId(0);
    let origin = PlotId(0);
    let next = s.game.board.neighbors(origin)[0];
    let military = add(&mut s, UnitKind::Warrior, Mp::from_whole(2));
    let builder = add(&mut s, UnitKind::Builder, Mp::from_whole(2));
    let ram = add(&mut s, UnitKind::BatteringRam, Mp::from_whole(2));
    linked(&mut s, military, builder);

    let add_ram = Command::System(SystemCommand::Tactics(Tactical::LinkEscort {
        military,
        civilian: ram,
    }));
    let view = s.player_view().unwrap();
    assert!(view.tactical_options(military).iter().any(|family| {
        family.availability == c6_sim::action_space::Availability::Known
            && family.choices.contains(&add_ram)
    }));
    s.execute(actor, add_ram).unwrap();
    let formation = vec![military, builder, ram];
    for &member in &formation {
        assert_eq!(tactics::escort_members(&s.game, member), formation);
        assert_eq!(tactics::escort(&s.game, member), None);
    }

    let blocker = add(&mut s, UnitKind::BatteringRam, Mp::from_whole(2));
    s.game.units.get_mut(blocker).unwrap().plot = next;
    let step = Command::MoveUnit {
        unit: builder,
        to: next,
    };
    let before = s.snapshot_json().unwrap();
    assert!(s.validate(actor, &step).is_err());
    assert!(s.execute(actor, step.clone()).is_err());
    assert_eq!(s.snapshot_json().unwrap(), before);
    assert!(!s.player_view().unwrap().allows(&step).unwrap());

    s.execute(actor, Command::DisbandUnit { unit: blocker })
        .unwrap();
    let before = s.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(s.rules.clone(), &before).unwrap();
    s.execute(actor, step.clone()).unwrap();
    replay.execute(actor, step).unwrap();
    assert_eq!(s.snapshot_json().unwrap(), replay.snapshot_json().unwrap());
    for &member in &formation {
        let moved = s.game.units.get(member).unwrap();
        assert_eq!(moved.plot, next);
        assert_eq!(moved.movement, Mp::ONE);
    }

    s.execute(actor, Command::DisbandUnit { unit: ram })
        .unwrap();
    assert_eq!(
        tactics::escort_members(&s.game, builder),
        vec![military, builder]
    );
    s.execute(actor, Command::DisbandUnit { unit: military })
        .unwrap();
    assert!(tactics::escort_members(&s.game, builder).is_empty());
}

#[test]
fn queued_escort_moves_all_three_across_an_embarkation_edge() {
    let mut s = fixture(false);
    let actor = PlayerId(0);
    let coast = s.game.board.neighbors(PlotId(0))[0];
    s.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    let military = add(&mut s, UnitKind::Warrior, Mp::from_whole(2));
    let builder = add(&mut s, UnitKind::Builder, Mp::from_whole(2));
    let ram = add(&mut s, UnitKind::BatteringRam, Mp::from_whole(2));
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert(TechnologyId::Sailing);
    linked(&mut s, military, builder);
    linked(&mut s, military, ram);

    s.execute(
        actor,
        Command::MoveTo {
            unit: ram,
            destination: coast,
        },
    )
    .unwrap();
    for member in [military, builder, ram] {
        let unit = s.game.units.get(member).unwrap();
        assert_eq!(unit.plot, coast);
        assert!(unit.embarked);
        assert!(unit.needs_orders());
        assert_eq!(unit.movement, Mp::ZERO);
    }
    tactics::validate_state(&s.rules, &s.game).unwrap();
}

#[test]
fn naval_escort_can_carry_embarked_combat_and_support_together() {
    let mut s = fixture(true);
    let actor = PlayerId(0);
    let meeting = PlotId(0);
    let [next, shore, ..] = s.game.board.neighbors(meeting)[..] else {
        panic!("fixture requires two neighboring plots");
    };
    s.game.board.get_mut(shore).unwrap().terrain = Terrain::Grassland;
    s.game.systems.geography = Default::default();
    let ship = add(&mut s, UnitKind::Jong, Mp::from_whole(4));
    let warrior = add_at(&mut s, actor, UnitKind::Warrior, shore, Mp::from_whole(2));
    let ram = add_at(
        &mut s,
        actor,
        UnitKind::BatteringRam,
        shore,
        Mp::from_whole(2),
    );
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let embark = Command::MoveUnit {
        unit: warrior,
        to: meeting,
    };
    assert!(s.player_view().unwrap().allows(&embark).unwrap());
    assert_eq!(
        s.player_view().unwrap().plan_move_to(warrior, meeting),
        Some(vec![meeting]),
    );
    s.execute(actor, embark).unwrap();
    assert!(s.game.units.get(warrior).unwrap().embarked);
    s.execute(
        actor,
        Command::MoveUnit {
            unit: ram,
            to: meeting,
        },
    )
    .unwrap();
    linked(&mut s, ship, warrior);
    linked(&mut s, ship, ram);
    let move_group = Command::MoveUnit {
        unit: warrior,
        to: next,
    };
    for kind in [UnitKind::Galley, UnitKind::Warrior] {
        let outsider = add_at(&mut s, actor, kind, next, Mp::ONE);
        assert!(
            s.validate(actor, &move_group).is_err(),
            "{kind} occupies a member's slot"
        );
        assert!(!s.player_view().unwrap().allows(&move_group).unwrap());
        s.execute(actor, Command::DisbandUnit { unit: outsider })
            .unwrap();
    }
    let snapshot = s.snapshot_json().unwrap();
    let mut s = Simulator::from_snapshot_json(s.rules, &snapshot).unwrap();
    s.execute(actor, move_group).unwrap();
    for (member, remaining) in [
        (ship, Mp::from_whole(3)),
        (warrior, Mp::ZERO),
        (ram, Mp::ZERO),
    ] {
        let moved = s.game.units.get(member).unwrap();
        assert_eq!(moved.plot, next);
        assert_eq!(moved.movement, remaining);
    }
}

#[test]
fn city_center_admits_a_ship_and_completes_a_land_unit_beside_friendly_aircraft() {
    let mut s = fixture(true);
    let actor = PlayerId(0);
    let center = PlotId(0);
    let coast = s.game.board.neighbors(center)[0];
    s.game.board.get_mut(center).unwrap().terrain = Terrain::Grassland;
    s.game.systems.geography = Default::default();
    let settler = add(&mut s, UnitKind::Settler, Mp::from_whole(2));
    s.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Fleet base".into(),
        },
    )
    .unwrap();
    let city = s.game.board.get(center).unwrap().city.unwrap();
    let aircraft = add(&mut s, UnitKind::Fighter, Mp::ONE);
    c6_sim::air::reconcile(&s.rules, &mut s.game);
    assert_eq!(
        s.game.systems.air.aircraft[&aircraft].base,
        c6_sim::air::Base::City(city)
    );
    let ship = add_at(&mut s, actor, UnitKind::Galley, coast, Mp::from_whole(3));
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    let dock = Command::MoveUnit {
        unit: ship,
        to: center,
    };
    assert!(s.player_view().unwrap().allows(&dock).unwrap());
    s.execute(actor, dock).unwrap();

    let production = Production::Unit(UnitKind::Warrior.into());
    s.execute(
        actor,
        Command::SetProduction {
            city,
            production: production.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&s.rules, &s.game, city, &production).unwrap();
    c6_sim::production::add(&s.rules, &mut s.game, city, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &s.rules,
        &mut s.game,
        city,
        &mut Vec::new()
    ));
    let (_, warrior) = s
        .game
        .units
        .iter()
        .find(|(_, unit)| unit.kind == UnitKind::Warrior)
        .unwrap();
    assert_eq!(warrior.plot, center);
    assert!(!warrior.embarked);
    assert_eq!(s.game.units.get(ship).unwrap().plot, center);
    c6_sim::air::validate_state(&s.rules, &s.game).unwrap();
}

#[test]
fn naval_melee_cannot_advance_past_a_surviving_hostile_embarked_unit() {
    let mut s = fixture(true);
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let origin = PlotId(0);
    let to = s.game.board.neighbors(origin)[0];
    s.game.systems.geography = Default::default();
    s.game.diplomacy.relation_mut(actor, rival).at_war = true;
    let attacker = add(&mut s, UnitKind::Galley, Mp::from_whole(3));
    let defender = add_at(&mut s, rival, UnitKind::Galley, to, Mp::from_whole(3));
    let transport = add_at(&mut s, rival, UnitKind::Warrior, to, Mp::from_whole(2));
    s.game.units.get_mut(defender).unwrap().hp = 1;
    c6_sim::visibility::refresh_visibility(&s.rules, &mut s.game);
    s.execute(
        actor,
        Command::Attack {
            attacker,
            target: AttackTarget::Unit(defender),
            mode: AttackMode::Melee,
        },
    )
    .unwrap();
    assert!(!s.game.units.contains(defender));
    assert_eq!(s.game.units.get(transport).unwrap().plot, to);
    assert_eq!(s.game.units.get(attacker).unwrap().plot, origin);
    assert!(!query::can_enter(&s.rules, &s.game, attacker, to));
}

#[test]
fn snapshot_rejects_an_escort_roster_with_a_duplicate_companion() {
    let mut s = fixture(false);
    let military = add(&mut s, UnitKind::Warrior, Mp::from_whole(2));
    let builder = add(&mut s, UnitKind::Builder, Mp::from_whole(2));
    let ram = add(&mut s, UnitKind::BatteringRam, Mp::from_whole(2));
    linked(&mut s, military, builder);
    linked(&mut s, military, ram);

    let state = s.game.systems.tactics.units.get_mut(&military).unwrap();
    let Some(tactics::EscortMembership::Anchor { companions }) = state.escort.as_mut() else {
        panic!("military unit should be the formation anchor");
    };
    companions[1] = builder;
    let invalid = s.snapshot_json().unwrap();
    let error = Simulator::from_snapshot_json(s.rules, &invalid)
        .err()
        .unwrap();
    assert!(matches!(error, c6_sim::engine::Error::Snapshot(message)
        if message.contains("invalid reciprocal escort roster")));
}

#[test]
fn escort_commands_preserve_link_direction_and_reject_repeated_orders() {
    let mut s = fixture(false);
    let actor = PlayerId(0);
    let military = add(&mut s, UnitKind::Warrior, Mp::ZERO);
    let civilian = add(&mut s, UnitKind::Builder, Mp::ZERO);
    let legacy = Command::System(SystemCommand::Tactics(Tactical::LinkEscort {
        military: civilian,
        civilian: military,
    }));
    let rejects = |s: &mut Simulator, command: Command| {
        let snapshot = s.snapshot_json().unwrap();
        assert!(matches!(
            s.validate(actor, &command),
            Err(c6_sim::engine::Error::Invalid(message))
                if message == "tactical prerequisites unmet"
        ));
        assert!(matches!(
            s.execute(actor, command),
            Err(c6_sim::engine::Error::Invalid(message))
                if message == "tactical prerequisites unmet"
        ));
        assert_eq!(s.snapshot_json().unwrap(), snapshot);
    };
    rejects(&mut s, legacy);

    let unlink = Command::System(SystemCommand::Tactics(Tactical::UnlinkEscort {
        unit: military,
    }));
    rejects(&mut s, unlink.clone());

    let link = Command::System(SystemCommand::Tactics(Tactical::LinkEscortFrom {
        unit: civilian,
        target: military,
    }));
    assert!(s.player_view().unwrap().allows(&link).unwrap());
    s.validate(actor, &link).unwrap();
    let report = s.execute(actor, link.clone()).unwrap();
    assert_eq!(report.events, ["tactical action completed"]);
    assert!(report.movement.is_none());
    assert_eq!(
        tactics::escort_members(&s.game, military),
        [civilian, military]
    );
    rejects(&mut s, link);
    assert!(s.player_view().unwrap().allows(&unlink).unwrap());
    s.execute(actor, unlink.clone()).unwrap();
    rejects(&mut s, unlink);

    let explicit = Command::System(SystemCommand::Tactics(Tactical::LinkEscortFrom {
        unit: military,
        target: civilian,
    }));
    s.validate(actor, &explicit).unwrap();
    s.execute(actor, explicit).unwrap();
    assert_eq!(
        tactics::escort_members(&s.game, military),
        [military, civilian]
    );
}

#[test]
fn unlink_retains_insertion_order_without_the_military_member() {
    let mut s = fixture(false);
    let builder = add(&mut s, UnitKind::Builder, Mp::from_whole(2));
    let support = add(&mut s, UnitKind::BatteringRam, Mp::from_whole(2));
    let military = add(&mut s, UnitKind::Warrior, Mp::from_whole(2));
    let actor = PlayerId(0);
    let invalid = Command::System(SystemCommand::Tactics(Tactical::LinkEscortFrom {
        unit: support,
        target: builder,
    }));
    assert!(s.validate(actor, &invalid).is_err());
    order(
        &mut s,
        Tactical::LinkEscortFrom {
            unit: support,
            target: military,
        },
    );
    let offered = Command::System(SystemCommand::Tactics(Tactical::LinkEscortFrom {
        unit: builder,
        target: support,
    }));
    let view = s.player_view().unwrap();
    assert!(s.validate(actor, &invalid).is_err());
    assert!(!view.allows(&invalid).unwrap());
    assert!(
        view.tactical_options(builder)
            .iter()
            .any(|family| family.choices.contains(&offered))
    );
    s.execute(actor, offered).unwrap();
    assert_eq!(
        tactics::escort_members(&s.game, military),
        [support, military, builder]
    );
    order(&mut s, Tactical::UnlinkEscort { unit: military });
    assert!(tactics::escort_members(&s.game, military).is_empty());
    assert_eq!(
        tactics::escort_members(&s.game, builder),
        [support, builder]
    );
    let snapshot = s.snapshot_json().unwrap();
    let mut s = Simulator::from_snapshot_json(s.rules, &snapshot).unwrap();
    order(
        &mut s,
        Tactical::LinkEscortFrom {
            unit: military,
            target: builder,
        },
    );
    assert_eq!(
        tactics::escort_members(&s.game, military),
        [support, builder, military]
    );
    order(&mut s, Tactical::UnlinkEscort { unit: support });
    assert_eq!(
        tactics::escort_members(&s.game, builder),
        [builder, military]
    );
}
