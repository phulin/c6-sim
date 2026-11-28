use c6_sim::model::UnitKind;
use c6_sim::model::WonderKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::tactics::PromotionId;
use c6_sim::{
    Command, MovementPoints as Mp, RouteTier, Simulator,
    ids::{PlayerId, PlotId, UnitId},
    model::{Production, Religion, StandingOrder, Terrain, Unit, WonderLayout, WonderSite},
    production::ConstructionStatus,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    tactics, visibility,
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);

fn fixture() -> (Simulator, [PlotId; 6]) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator { rules, game };
    for actor in [ACTOR, RIVAL] {
        sim.game.active_player = actor;
        let settler = sim
            .game
            .players
            .get(actor)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|&unit| sim.game.units.get(unit).unwrap().kind == UnitKind::Settler)
            .unwrap();
        sim.execute(
            actor,
            Command::FoundCity {
                settler,
                name: format!("City {}", actor.0),
            },
        )
        .unwrap();
        let player = sim.game.players.get_mut(actor).unwrap();
        let city = player.cities[0];
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        player.units.clear();
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: Production::Unit(UnitKind::Scout.into()),
            },
        )
        .unwrap();
    }
    sim.game.active_player = ACTOR;
    sim.game.units = Default::default();
    sim.game.systems.geography = Default::default();
    sim.game.board.cliff_edges.clear();
    sim.game.board.clear_rivers();
    for tile in &mut sim.game.board.plots {
        tile.river = false;
    }
    for (_, player) in sim.game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    let width = sim.game.board.width;
    let line: [PlotId; 6] = (2..sim.game.board.height - 2)
        .map(|row| std::array::from_fn(|col| PlotId(row * width + 7 + col as u32)))
        .find(|line: &[PlotId; 6]| {
            line.iter().all(|&p| {
                sim.game
                    .board
                    .neighbors(p)
                    .into_iter()
                    .chain([p])
                    .all(|p| sim.game.board.get(p).unwrap().owner.is_none())
            })
        })
        .unwrap();
    for p in line {
        for next in sim.game.board.neighbors(p) {
            if !line.contains(&next) {
                *sim.game.board.get_mut(next).unwrap() = c6_sim::model::Plot {
                    terrain: Terrain::Mountain,
                    ..Default::default()
                };
            }
        }
        *sim.game.board.get_mut(p).unwrap() = c6_sim::model::Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    (sim, line)
}

fn add(sim: &mut Simulator, player: PlayerId, kind: UnitKind, at: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner: player,
        kind,
        plot: at,
        hp: 100,
        attacks_remaining: 1,
        charges: 2,
        ..Default::default()
    });
    sim.game.players.get_mut(player).unwrap().units.push(id);
    let movement = query::unit_stats(&sim.rules, &sim.game, id)
        .unwrap()
        .movement;
    let unit = sim.game.units.get_mut(id).unwrap();
    unit.movement = movement;
    unit.movement_start = Some(movement);
    id
}

fn reveal(sim: &mut Simulator, line: &[PlotId]) {
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let actor = sim.game.players.get_mut(ACTOR).unwrap();
    actor.met.insert(RIVAL);
    for &plot in line {
        actor
            .known_plots
            .insert(plot, sim.game.board.get(plot).unwrap().clone());
    }
}

fn move_to(sim: &mut Simulator, unit: UnitId, destination: PlotId) {
    sim.execute(ACTOR, Command::MoveTo { unit, destination })
        .unwrap();
}

#[test]
fn route_passes_an_occupied_slot_and_keeps_ordinary_moves_endpoint_only() {
    for owner in [ACTOR, RIVAL] {
        let (mut sim, line) = fixture();
        let unit = add(&mut sim, ACTOR, UnitKind::Warrior, line[0]);
        let other = add(&mut sim, owner, UnitKind::Warrior, line[1]);
        reveal(&mut sim, &line);
        let actor = sim.player_view().unwrap();
        let blocked_step = Command::MoveUnit { unit, to: line[1] };
        assert!(!actor.allows(&blocked_step).unwrap());
        assert!(sim.execute(ACTOR, blocked_step).is_err());
        assert_eq!(
            sim.player_view().unwrap().plan_move_to(unit, line[2]),
            Some(line[1..=2].to_vec())
        );
        assert_eq!(sim.player_view().unwrap().plan_move_to(unit, line[1]), None);
        move_to(&mut sim, unit, line[2]);
        let mover = sim.game.units.get(unit).unwrap();
        assert_eq!(mover.plot, line[2]);
        assert!(mover.movement.is_empty());
        assert!(mover.needs_orders());
        assert_eq!(sim.game.units.get(other).unwrap().plot, line[1]);
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    }
}

#[test]
fn queued_passage_waits_at_a_legal_stop_until_its_budget_refreshes() {
    let (mut sim, line) = fixture();
    let unit = add(&mut sim, ACTOR, UnitKind::Warrior, line[0]);
    add(&mut sim, ACTOR, UnitKind::Archer, line[1]);
    sim.game.units.get_mut(unit).unwrap().movement = Mp::ONE;
    reveal(&mut sim, &line);
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(unit, line[2]),
        Some(line[1..=2].to_vec())
    );
    move_to(&mut sim, unit, line[2]);
    let mover = sim.game.units.get(unit).unwrap();
    assert_eq!(mover.plot, line[0]);
    assert_eq!(mover.movement, Mp::ONE);
    assert_eq!(
        mover.standing_order,
        StandingOrder::MoveTo {
            destination: line[2],
            allow_attack: true
        }
    );
    while {
        sim.execute(sim.game.active_player, Command::EndTurn)
            .unwrap();
        sim.game.active_player != ACTOR
    } {}
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[2]);
}

#[test]
fn occupied_bridge_retains_live_placement_when_the_exit_cost_no_longer_fits() {
    let (mut sim, line) = fixture();
    let [water, bridge, bank, ..] = line;
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player
        .technologies
        .extend([TechnologyId::Shipbuilding, TechnologyId::SquareRigging]);
    let city = player.cities[0];
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(bridge);
    sim.game.board.get_mut(water).unwrap().terrain = Terrain::Coast;
    let tile = sim.game.board.get_mut(bridge).unwrap();
    tile.terrain = Terrain::Coast;
    tile.owner = Some(ACTOR);
    tile.wonder = Some(WonderKind::GoldenGateBridge);
    sim.game
        .world
        .wonders
        .insert(WonderKind::GoldenGateBridge, city);
    sim.game.world.wonder_sites.insert(
        bridge,
        WonderSite {
            city,
            kind: WonderKind::GoldenGateBridge,
            layout: WonderLayout::Bridge { axis: 0 },
            status: ConstructionStatus::Complete,
            admitted_feature: None,
        },
    );
    sim.game.board.get_mut(bank).unwrap().hills = true;
    let unit = add(&mut sim, ACTOR, UnitKind::Warrior, water);
    sim.game.units.get_mut(unit).unwrap().embarked = true;
    let embarked_movement = query::unit_stats(&sim.rules, &sim.game, unit)
        .unwrap()
        .movement;
    let mover = sim.game.units.get_mut(unit).unwrap();
    mover.movement = embarked_movement;
    mover.movement_start = Some(embarked_movement);
    let blocker = add(&mut sim, ACTOR, UnitKind::Archer, bridge);
    reveal(&mut sim, &line);

    for (land_base, remaining) in [(1, Mp::ZERO), (2, Mp::ONE)] {
        let mut sim = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut(UnitKind::Warrior)
            .unwrap()
            .movement = land_base;
        assert_eq!(
            sim.player_view().unwrap().plan_move_to(unit, bank),
            Some(vec![bridge, bank])
        );
        move_to(&mut sim, unit, bank);
        let mover = sim.game.units.get(unit).unwrap();
        assert_eq!(mover.plot, bridge);
        assert_eq!(mover.movement, remaining);
        assert!(!mover.embarked);
        assert_eq!(
            mover.standing_order,
            StandingOrder::MoveTo {
                destination: bank,
                allow_attack: true
            }
        );
        assert_eq!(
            sim.game.units.ids_at_plot_in_entry_order(bridge),
            [blocker, unit]
        );

        let mut loaded =
            Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap())
                .unwrap();
        for sim in [&mut sim, &mut loaded] {
            while {
                sim.execute(sim.game.active_player, Command::EndTurn)
                    .unwrap();
                sim.game.active_player != ACTOR
            } {}
            assert_eq!(sim.game.units.get(unit).unwrap().plot, bank);
            assert_eq!(sim.game.units.get(blocker).unwrap().plot, bridge);
        }
        assert_eq!(
            sim.snapshot_json().unwrap(),
            loaded.snapshot_json().unwrap()
        );
    }
}

#[test]
fn railroad_passage_spends_per_edge_for_every_escort_member() {
    let (mut sim, line) = fixture();
    let unit = add(&mut sim, ACTOR, UnitKind::Warrior, line[0]);
    let builder = add(&mut sim, ACTOR, UnitKind::Builder, line[0]);
    let support = add(&mut sim, ACTOR, UnitKind::BatteringRam, line[0]);
    add(&mut sim, ACTOR, UnitKind::Warrior, line[1]);
    add(&mut sim, ACTOR, UnitKind::Builder, line[2]);
    for plot in &line[..=3] {
        sim.game.board.get_mut(*plot).unwrap().road = RouteTier::Railroad;
    }
    reveal(&mut sim, &line);
    for civilian in [builder, support] {
        sim.execute(
            ACTOR,
            Command::System(SystemCommand::Tactics(tactics::Command::LinkEscort {
                military: unit,
                civilian,
            })),
        )
        .unwrap();
    }
    for id in [unit, builder, support] {
        sim.game.units.get_mut(id).unwrap().movement = Mp::ONE;
    }
    move_to(&mut sim, builder, line[3]);
    for id in [unit, builder, support] {
        let member = sim.game.units.get(id).unwrap();
        assert_eq!(member.plot, line[3]);
        assert_eq!(member.movement, Mp::from_quarters(1));
        assert!(member.needs_orders());
    }
}

#[test]
fn railroad_passage_uses_group_allowance_when_the_selected_member_is_exhausted() {
    let (mut sim, line) = fixture();
    let provider = add(&mut sim, ACTOR, UnitKind::Keshig, line[0]);
    let builder = add(&mut sim, ACTOR, UnitKind::Builder, line[0]);
    let support = add(&mut sim, ACTOR, UnitKind::BatteringRam, line[0]);
    add(&mut sim, ACTOR, UnitKind::Warrior, line[1]);
    add(&mut sim, ACTOR, UnitKind::Builder, line[2]);
    for plot in &line[..=3] {
        sim.game.board.get_mut(*plot).unwrap().road = RouteTier::Railroad;
    }
    reveal(&mut sim, &line);
    for civilian in [builder, support] {
        sim.execute(
            ACTOR,
            Command::System(SystemCommand::Tactics(tactics::Command::LinkEscort {
                military: provider,
                civilian,
            })),
        )
        .unwrap();
    }
    for (id, movement) in [(provider, Mp::ONE), (builder, Mp::ZERO)] {
        sim.game.units.get_mut(id).unwrap().movement = movement;
    }
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(builder, line[3]),
        Some(line[1..=3].to_vec())
    );
    move_to(&mut sim, builder, line[3]);
    for (id, remaining) in [
        (provider, Mp::from_quarters(1)),
        (builder, Mp::ZERO),
        (support, Mp::from_quarters(5)),
    ] {
        let member = sim.game.units.get(id).unwrap();
        assert_eq!(member.plot, line[3]);
        assert_eq!(member.movement, remaining);
    }
}

#[test]
fn zone_of_control_and_exhausting_embarkation_make_a_stack_impassable() {
    for embarked in [false, true] {
        let (mut sim, line) = fixture();
        let unit = add(&mut sim, ACTOR, UnitKind::Warrior, line[0]);
        let blocker = add(&mut sim, ACTOR, UnitKind::Warrior, line[1]);
        if embarked {
            for &plot in &line[1..] {
                sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
            }
            sim.game.units.get_mut(blocker).unwrap().embarked = true;
            sim.game
                .players
                .get_mut(ACTOR)
                .unwrap()
                .technologies
                .insert(TechnologyId::Shipbuilding);
        } else {
            let projection = sim
                .game
                .board
                .neighbors(line[1])
                .into_iter()
                .find(|p| !line.contains(p))
                .unwrap();
            add(&mut sim, RIVAL, UnitKind::Warrior, projection);
            sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
        }
        reveal(&mut sim, &line);
        assert_eq!(sim.player_view().unwrap().plan_move_to(unit, line[2]), None);
        move_to(&mut sim, unit, line[2]);
        let mover = sim.game.units.get(unit).unwrap();
        assert_eq!(mover.plot, line[0]);
        assert_eq!(mover.movement, Mp::from_whole(2));
        assert!(mover.needs_orders());
    }
}

#[test]
fn religious_zone_of_control_at_peace_uses_unit_religion_and_visible_projection() {
    let (mut sim, line) = fixture();
    let unit = add(&mut sim, ACTOR, UnitKind::Missionary, line[0]);
    let projection = sim
        .game
        .board
        .neighbors(line[1])
        .into_iter()
        .find(|p| !line.contains(p))
        .unwrap();
    let enemy = add(&mut sim, RIVAL, UnitKind::Guru, projection);
    let faith = sim.game.world.religions.insert(Religion {
        founder: ACTOR,
        ..Default::default()
    });
    let other = sim.game.world.religions.insert(Religion {
        founder: RIVAL,
        ..Default::default()
    });
    sim.game.units.get_mut(unit).unwrap().religion = Some(faith);
    let step = Command::MoveUnit { unit, to: line[1] };

    for (religion, river, remaining) in [
        (Some(other), false, Mp::ZERO),
        (Some(faith), false, Mp::from_whole(3)),
        (None, false, Mp::from_whole(3)),
        (Some(other), true, Mp::from_whole(3)),
    ] {
        sim.game.units.get_mut(enemy).unwrap().religion = religion;
        sim.game.board.set_river(projection, line[1], river);
        let mut trial = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
        reveal(&mut trial, &line);
        let movement = trial
            .execute(ACTOR, step.clone())
            .unwrap()
            .movement
            .unwrap();
        assert_eq!(movement.remaining, Some(remaining));
    }

    sim.game.board.set_river(projection, line[1], false);
    let blocker = add(&mut sim, ACTOR, UnitKind::Apostle, line[1]);
    sim.game.units.get_mut(blocker).unwrap().religion = Some(faith);
    for visible in [false, true] {
        reveal(&mut sim, &line);
        sim.game
            .players
            .get_mut(ACTOR)
            .unwrap()
            .visible
            .insert(projection);
        if !visible {
            sim.game
                .players
                .get_mut(ACTOR)
                .unwrap()
                .visible
                .remove(&projection);
        }
        assert_eq!(
            visibility::unit_visible(&sim.rules, &sim.game, ACTOR, enemy),
            visible
        );
        assert_eq!(
            sim.player_view().unwrap().plan_move_to(unit, line[2]),
            (!visible).then_some(line[1..=2].to_vec())
        );
    }
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .remove(&projection);
    move_to(&mut sim, unit, line[2]);
    let mover = sim.game.units.get(unit).unwrap();
    assert_eq!(mover.plot, line[1]);
    assert_eq!(mover.movement, Mp::from_whole(3));
    assert!(matches!(mover.standing_order, StandingOrder::MoveTo { .. }));

    sim.game.units.get_mut(enemy).unwrap().religion = Some(faith);
    while {
        sim.execute(sim.game.active_player, Command::EndTurn)
            .unwrap();
        sim.game.active_player != ACTOR
    } {}
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[2]);
}

#[test]
fn suppression_blocks_a_route_through_an_occupied_hex_at_war() {
    let (mut sim, line) = fixture();
    let unit = add(&mut sim, ACTOR, UnitKind::Warrior, line[0]);
    add(&mut sim, ACTOR, UnitKind::Warrior, line[1]);
    let projection = sim
        .game
        .board
        .neighbors(line[1])
        .into_iter()
        .find(|p| !line.contains(p))
        .unwrap();
    let enemy = add(&mut sim, RIVAL, UnitKind::Archer, projection);
    for (at_war, suppression, river, blocked) in [
        (true, false, false, false),
        (false, true, false, false),
        (true, true, true, false),
        (true, true, false, true),
    ] {
        sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = at_war;
        if suppression {
            sim.game
                .units
                .get_mut(enemy)
                .unwrap()
                .promotions
                .insert_id(PromotionId::Suppression);
        }
        sim.game.board.set_river(projection, line[1], river);
        reveal(&mut sim, &line);
        assert_eq!(
            query::zone_of_control(&sim.rules, &sim.game, ACTOR, line[1]),
            blocked
        );
        assert_eq!(
            sim.player_view().unwrap().plan_move_to(unit, line[2]),
            (!blocked).then_some(line[1..=2].to_vec())
        );
    }
    move_to(&mut sim, unit, line[2]);
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[0]);
}

#[test]
fn hidden_exit_blocker_returns_to_the_last_legal_plot_without_refunding_entry() {
    let (mut sim, line) = fixture();
    let rules = Arc::make_mut(&mut sim.rules);
    rules.units.get_mut(UnitKind::Warrior).unwrap().sight = 1;
    rules.units.get_mut(UnitKind::Archer).unwrap().sight = 0;
    let unit = add(&mut sim, ACTOR, UnitKind::Warrior, line[0]);
    add(&mut sim, ACTOR, UnitKind::Warrior, line[1]);
    add(&mut sim, ACTOR, UnitKind::Archer, line[2]);
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    let hostile = add(&mut sim, RIVAL, UnitKind::Warrior, line[3]);
    // The hidden land defender's ZOC does not cross this river, leaving
    // exactly the observer-selected exit obstructed.
    sim.game.board.set_river(line[2], line[3], true);
    for &plot in &line[..=3] {
        sim.game.board.get_mut(plot).unwrap().road = RouteTier::Railroad;
    }
    reveal(&mut sim, &line);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .remove(&line[3]);
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(unit, line[3]),
        Some(line[1..=3].to_vec())
    );
    let rng = sim.game.rng.clone();
    let report = sim
        .decision_session()
        .execute(
            ACTOR,
            Command::MoveTo {
                unit,
                destination: line[3],
            },
        )
        .unwrap();
    let moves: Vec<_> = report
        .events
        .iter()
        .filter(|event| event.contains(" moved to "))
        .cloned()
        .collect();
    assert_eq!(
        moves,
        [line[1], line[2]].map(|plot| format!("Unit {} moved to {}", unit.0, plot.0))
    );
    assert!(
        report
            .events
            .iter()
            .any(|event| { event == &format!("Unit {} returned to plot {}", unit.0, line[0].0) })
    );
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[0]);
    assert_eq!(
        sim.game.units.get(unit).unwrap().movement,
        Mp::from_quarters(6)
    );
    assert!(sim.game.units.get(unit).unwrap().needs_orders());
    assert_eq!(sim.game.units.get(hostile).unwrap().plot, line[3]);
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn passing_matterhorn_applies_its_gift_before_quoting_the_hill_exit() {
    let (mut sim, line) = fixture();
    let unit = add(&mut sim, ACTOR, UnitKind::Warrior, line[0]);
    let blocker = add(&mut sim, RIVAL, UnitKind::Warrior, line[1]);
    let wonder = sim
        .game
        .board
        .neighbors(line[1])
        .into_iter()
        .find(|&p| !line.contains(&p) && sim.game.board.distance(line[0], p) == Some(2))
        .unwrap();
    c6_sim::geography::place_wonder(
        &mut sim.game,
        c6_sim::geography::NaturalWonder::Matterhorn,
        [wonder].into(),
    )
    .unwrap();
    sim.game.board.get_mut(line[2]).unwrap().hills = true;
    reveal(&mut sim, &line);
    assert!(!c6_sim::geography::ignores_hills(&sim.game, unit));
    move_to(&mut sim, unit, line[2]);
    assert_eq!(sim.game.units.get(unit).unwrap().plot, line[2]);
    assert!(sim.game.units.get(unit).unwrap().movement.is_empty());
    assert!(c6_sim::geography::ignores_hills(&sim.game, unit));
    assert_eq!(sim.game.units.get(blocker).unwrap().plot, line[1]);
}

#[test]
fn exploration_uses_occupied_tiles_and_does_not_claim_a_village_at_its_exit() {
    let (mut sim, line) = fixture();
    let scout = add(&mut sim, ACTOR, UnitKind::Scout, line[0]);
    add(&mut sim, RIVAL, UnitKind::Warrior, line[1]);
    // The third hex borders the still undiscovered end of the corridor.
    reveal(&mut sim, &line[..=2]);
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.known_plots.remove(&line[3]);
    sim.game.systems.npc.villages.insert(line[3]);
    sim.execute(ACTOR, Command::AutomateExploration { unit: scout })
        .unwrap();
    assert_eq!(sim.game.units.get(scout).unwrap().plot, line[2]);
    assert!(sim.game.units.get(scout).unwrap().needs_orders());
    assert!(sim.game.systems.npc.villages.contains(&line[3]));
}

#[test]
fn passing_a_city_garrison_keeps_it_on_the_city_center() {
    let (mut sim, _) = fixture();
    let owner = sim.game.players.get(ACTOR).unwrap();
    let center = sim.game.cities.get(owner.cities[0]).unwrap().plot;
    let neighbors = sim.game.board.neighbors(center);
    let origin = neighbors[0];
    let exit = neighbors
        .iter()
        .copied()
        .find(|&plot| {
            sim.game.board.distance(origin, plot) == Some(2)
                && sim.game.board.get(plot).unwrap().owner == Some(ACTOR)
        })
        .unwrap();
    for plot in [origin, center, exit] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.road = RouteTier::Railroad;
    }
    let mover = add(&mut sim, ACTOR, UnitKind::Warrior, origin);
    let garrison = add(&mut sim, ACTOR, UnitKind::Archer, center);
    reveal(&mut sim, &[origin, center, exit]);
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(mover, exit),
        Some(vec![center, exit]),
    );
    move_to(&mut sim, mover, exit);
    assert_eq!(sim.game.units.get(mover).unwrap().plot, exit);
    assert_eq!(sim.game.units.get(garrison).unwrap().plot, center);
    assert_eq!(
        sim.game.units.get(mover).unwrap().movement,
        Mp::from_quarters(6)
    );
}

#[test]
fn waypoint_sight_charts_a_plot_without_leaving_it_visible() {
    let (mut sim, line) = fixture();
    let (origin, waypoint) = (line[0], line[1]);
    let exit = sim
        .game
        .board
        .neighbors(origin)
        .into_iter()
        .find(|&plot| sim.game.board.distance(waypoint, plot) == Some(1))
        .unwrap();
    sim.game.board.get_mut(exit).unwrap().terrain = Terrain::Grassland;
    // Railroad makes the passage cheaper than exhausting movement at the river.
    sim.game.board.set_river(origin, exit, true);
    for plot in [origin, waypoint] {
        sim.game.board.get_mut(plot).unwrap().road = RouteTier::Railroad;
    }
    Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(UnitKind::Warrior)
        .unwrap()
        .sight = 1;
    let mover = add(&mut sim, ACTOR, UnitKind::Warrior, origin);
    add(&mut sim, RIVAL, UnitKind::Warrior, waypoint);
    reveal(&mut sim, &[origin, waypoint, exit]);
    let actor = sim.game.players.get(ACTOR).unwrap();
    let discovered = sim
        .game
        .board
        .neighbors(waypoint)
        .into_iter()
        .find(|&plot| {
            sim.game.board.distance(origin, plot) == Some(2)
                && sim.game.board.distance(exit, plot) == Some(2)
                && !actor.visible.contains(&plot)
        })
        .unwrap();
    let actor = sim.game.players.get_mut(ACTOR).unwrap();
    actor.discovered.remove(&discovered);
    actor.known_plots.remove(&discovered);
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(mover, exit),
        Some(vec![waypoint, exit]),
    );
    move_to(&mut sim, mover, exit);

    let actor = sim.game.players.get(ACTOR).unwrap();
    assert_eq!(sim.game.units.get(mover).unwrap().plot, exit);
    assert!(actor.discovered.contains(&discovered));
    assert!(actor.known_plots.contains_key(&discovered));
    assert!(!actor.visible.contains(&discovered));
}

#[test]
fn a_hostile_trader_shares_the_waypoint_without_intercepting_passage() {
    let (mut sim, line) = fixture();
    let mover = add(&mut sim, ACTOR, UnitKind::Warrior, line[0]);
    let blocker = add(&mut sim, ACTOR, UnitKind::Archer, line[1]);
    let trader = add(&mut sim, RIVAL, UnitKind::Trader, line[1]);
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    reveal(&mut sim, &line);

    move_to(&mut sim, mover, line[2]);
    assert_eq!(sim.game.units.get(mover).unwrap().plot, line[2]);
    assert_eq!(sim.game.units.get(blocker).unwrap().plot, line[1]);
    let trader = sim.game.units.get(trader).unwrap();
    assert_eq!(
        (trader.owner, trader.plot, trader.hp),
        (RIVAL, line[1], 100)
    );
}
