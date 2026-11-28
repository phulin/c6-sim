#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/owner_activation.rs"]
mod owner_activation;
use c6_sim::{
    Command, MovementPoints as Mp, RouteTier, Simulator,
    content::stock_ruleset,
    engine::{MovementResult, grant_research},
    ids::{PlayerId, PlotId, UnitId},
    model::{City, Era, Feature, StandingOrder, Terrain, Unit},
    query::{self, movement::Affordability},
    research::{self, ResearchKind},
    setup::{GameConfig, StartEra, new_game},
    tactics::{self, PillageTarget},
    visibility,
};

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const FROM: PlotId = PlotId(0);
const TO: PlotId = PlotId(1);

fn fixture() -> Simulator {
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
    game.systems.geography = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible.extend(game.board.ids());
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() { player.known_cliff_edges.clear(); }
    for plot in &mut game.board.plots {
        *plot = Default::default();
    }
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    Simulator::new(rules.into(), game).unwrap()
}

fn unit(sim: &mut Simulator, kind: &str, at: PlotId, owner: PlayerId, budget: Mp) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot: at,
        hp: 100,
        movement: budget,
        movement_start: Some(budget),
        charges: 2,
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn route(sim: &mut Simulator, from: RouteTier, to: RouteTier) {
    sim.game.board.get_mut(FROM).unwrap().road = from;
    sim.game.board.get_mut(TO).unwrap().road = to;
}

fn cost(sim: &Simulator, id: UnitId, to: PlotId) -> Mp {
    query::movement_cost(&sim.rules, &sim.game, id, to).unwrap()
}

fn found_city_center(sim: &mut Simulator, owner: PlayerId) {
    let settler = unit(sim, "settler", TO, owner, Mp::from_whole(2));
    sim.game.active_player = owner;
    sim.game.board.get_mut(TO).unwrap().hills = true;
    sim.execute(
        owner,
        Command::FoundCity {
            settler,
            name: "Hill City".into(),
        },
    )
    .unwrap();
    sim.game.active_player = ACTOR;
}

#[test]
fn route_edges_use_exact_quarters_and_ancient_roads_do_not_bridge() {
    let mut sim = fixture();
    let id = unit(&mut sim, "warrior", FROM, ACTOR, Mp::from_whole(2));
    let tile = sim.game.board.get_mut(TO).unwrap();
    tile.hills = true;
    tile.feature = Some(Feature::Woods);
    for (tier, quarters) in [
        (RouteTier::Ancient, 4),
        (RouteTier::Classical, 4),
        (RouteTier::Industrial, 3),
        (RouteTier::Modern, 2),
        (RouteTier::Railroad, 1),
    ] {
        route(&mut sim, tier, tier);
        assert_eq!(cost(&sim, id, TO), Mp::from_quarters(quarters));
        sim.game.board.set_river(FROM, TO, true);
        assert_eq!(
            cost(&sim, id, TO),
            Mp::from_quarters(if tier == RouteTier::Ancient {
                20
            } else {
                quarters
            })
        );
        sim.game.board.set_river(FROM, TO, false);
    }
    route(&mut sim, RouteTier::Railroad, RouteTier::Industrial);
    assert_eq!(cost(&sim, id, TO), Mp::from_quarters(3));
    sim.game.board.get_mut(FROM).unwrap().route_pillaged = true;
    assert_eq!(cost(&sim, id, TO), Mp::from_whole(3));
    sim.game.board.get_mut(FROM).unwrap().route_pillaged = false;
    route(&mut sim, RouteTier::None, RouteTier::Railroad);
    assert_eq!(cost(&sim, id, TO), Mp::from_whole(3));
}

#[test]
fn a_mixed_road_without_two_bridge_ends_uses_the_full_river_and_terrain_cost() {
    for (from, to) in [
        (RouteTier::Ancient, RouteTier::Railroad),
        (RouteTier::Industrial, RouteTier::Ancient),
    ] {
        let mut sim = fixture();
        let unit = unit(&mut sim, "warrior", FROM, ACTOR, Mp::from_whole(6));
        let destination = sim.game.board.get_mut(TO).unwrap();
        destination.hills = true;
        destination.feature = Some(Feature::Woods);
        route(&mut sim, from, to);
        sim.game.board.set_river(FROM, TO, true);
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        assert_eq!(cost(&sim, unit, TO), Mp::from_whole(5));
        sim.game.units.get_mut(unit).unwrap().movement = Mp::from_whole(4);
        let command = Command::MoveUnit { unit, to: TO };
        let view = sim.player_view().unwrap();
        assert_eq!(
            view.move_unit_affordability(unit, TO),
            Affordability::Unaffordable
        );
        assert!(!view.allows(&command).unwrap());
        assert!(sim.validate(ACTOR, &command).is_err());
        sim.game.units.get_mut(unit).unwrap().movement = Mp::from_whole(6);
        let movement = sim.execute(ACTOR, command).unwrap().movement.unwrap();
        assert_eq!(movement.remaining, Some(Mp::ONE));
    }
}

#[test]
fn individual_terrain_promotions_apply_only_on_their_matching_land() {
    for stock in [false, true] {
        let mut sim = fixture();
        if !stock {
            std::sync::Arc::make_mut(&mut sim.rules).id = "authored".into();
            sim.game.ruleset_id = sim.rules.id.clone();
        }
        let hills = TO;
        let woods = sim
            .game
            .board
            .neighbors(FROM)
            .into_iter()
            .find(|&plot| plot != hills)
            .unwrap();
        sim.game.board.get_mut(hills).unwrap().hills = true;
        sim.game.board.get_mut(woods).unwrap().feature = Some(Feature::Woods);
        let scout = unit(&mut sim, "scout", FROM, ACTOR, Mp::from_whole(3));
        sim.game.units.get_mut(scout).unwrap().movement = Mp::ONE;
        visibility::refresh_visibility(&sim.rules, &mut sim.game);

        for (promotion, hills_cost, woods_cost) in [("alpine", 1, 2), ("ranger", 2, 1)] {
            let promotions = &mut sim.game.units.get_mut(scout).unwrap().promotions;
            promotions.clear();
            promotions.insert(promotion.into());
            let view = sim.player_view().unwrap();
            let destinations = view.move_unit_destinations(scout);
            for (plot, expected) in [(hills, hills_cost), (woods, woods_cost)] {
                let expected = Mp::from_whole(expected);
                assert_eq!(cost(&sim, scout, plot), expected, "{stock} {promotion}");
                let affordable = expected == Mp::ONE;
                assert_eq!(
                    destinations.contains(&plot),
                    affordable,
                    "{stock} {promotion}"
                );
                assert_eq!(
                    view.move_unit_remaining(scout, plot),
                    affordable.then_some(Mp::ZERO),
                    "{stock} {promotion}"
                );
            }
        }
    }
}

#[test]
fn stock_city_center_caps_entry_and_waives_the_river_surcharge_in_both_directions() {
    let mut sim = fixture();
    found_city_center(&mut sim, ACTOR);
    sim.game.board.set_river(FROM, TO, true);
    let tile = sim.game.board.get_mut(FROM).unwrap();
    tile.hills = true;
    tile.feature = Some(Feature::Woods);
    let full = Mp::from_whole(6);
    let id = unit(&mut sim, "warrior", FROM, ACTOR, full);
    assert_eq!(cost(&sim, id, TO), Mp::ONE);
    route(&mut sim, RouteTier::Railroad, RouteTier::Modern);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let remaining = full.spend(Mp::from_quarters(2));
    assert_eq!(cost(&sim, id, TO), Mp::from_quarters(2));
    assert_eq!(
        sim.player_view().unwrap().move_unit_remaining(id, TO),
        Some(remaining)
    );
    let report = sim
        .execute(ACTOR, Command::MoveUnit { unit: id, to: TO })
        .unwrap();
    assert_eq!(report.movement.unwrap().remaining, Some(remaining));

    route(&mut sim, RouteTier::Railroad, RouteTier::Ancient);
    assert_eq!(cost(&sim, id, FROM), Mp::ONE);
    sim.game.board.get_mut(TO).unwrap().route_pillaged = true;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let fallback = Mp::from_whole(3);
    assert_eq!(cost(&sim, id, FROM), fallback);
    let remaining = remaining.spend(fallback);
    assert_eq!(
        sim.player_view().unwrap().move_unit_remaining(id, FROM),
        Some(remaining)
    );
    let report = sim
        .execute(ACTOR, Command::MoveUnit { unit: id, to: FROM })
        .unwrap();
    assert_eq!(report.movement.unwrap().remaining, Some(remaining));
}

#[test]
fn stock_move_to_spends_one_point_to_cross_the_river_into_a_city_center() {
    let mut sim = fixture();
    found_city_center(&mut sim, ACTOR);
    sim.game.board.set_river(FROM, TO, true);
    let destination = PlotId(2);
    let id = unit(&mut sim, "horseman", FROM, ACTOR, Mp::from_whole(4));
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    assert_eq!(view.move_unit_remaining(id, TO), Some(Mp::from_whole(3)));
    assert_eq!(
        view.plan_move_to(id, destination),
        Some(vec![TO, destination])
    );
    sim.execute(
        ACTOR,
        Command::MoveTo {
            unit: id,
            destination,
        },
    )
    .unwrap();
    let mover = sim.game.units.get(id).unwrap();
    assert_eq!(mover.plot, destination);
    assert_eq!(mover.movement, Mp::from_whole(2));
    assert_eq!(mover.standing_order, StandingOrder::None);
}

#[test]
fn stock_move_to_uses_city_center_pricing_for_a_melee_attack() {
    let mut sim = fixture();
    found_city_center(&mut sim, RIVAL);
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    sim.game.board.set_river(FROM, TO, true);
    let city = sim.game.board.get(TO).unwrap().city.unwrap();
    let id = unit(&mut sim, "heavy_chariot", FROM, ACTOR, Mp::from_whole(2));
    sim.game
        .units
        .get_mut(id)
        .unwrap()
        .promotions
        .insert("breakthrough".into());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    assert_eq!(view.plan_move_to(id, TO), Some(vec![TO]));
    sim.execute(
        ACTOR,
        Command::MoveTo {
            unit: id,
            destination: TO,
        },
    )
    .unwrap();
    assert!(sim.game.cities.get(city).unwrap().hp < 200);
    let mover = sim.game.units.get(id).unwrap();
    assert_eq!(mover.plot, FROM);
    assert_eq!(mover.movement, Mp::ONE);
}

#[test]
fn stock_escort_disembarks_into_a_hill_city_center_for_one_point() {
    let mut sim = fixture();
    found_city_center(&mut sim, ACTOR);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    sim.game.board.get_mut(FROM).unwrap().terrain = Terrain::Coast;
    let soldier = unit(&mut sim, "warrior", FROM, ACTOR, Mp::from_whole(2));
    let builder = unit(&mut sim, "builder", FROM, ACTOR, Mp::from_whole(2));
    for id in [soldier, builder] {
        sim.game.units.get_mut(id).unwrap().embarked = true;
    }
    tactics::apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        tactics::Command::LinkEscort {
            military: soldier,
            civilian: builder,
        },
    );
    assert!(tactics::escort_members(&sim.game, soldier).contains(&builder));
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(cost(&sim, soldier, TO), Mp::ONE);
    assert_eq!(
        sim.player_view().unwrap().move_unit_remaining(soldier, TO),
        Some(Mp::ONE)
    );
    sim.execute(
        ACTOR,
        Command::MoveTo {
            unit: soldier,
            destination: TO,
        },
    )
    .unwrap();
    for id in [soldier, builder] {
        let mover = sim.game.units.get(id).unwrap();
        assert_eq!(mover.plot, TO);
        assert!(!mover.embarked);
        assert_eq!(mover.movement, Mp::ONE);
    }
}

#[test]
fn exact_spending_matches_movement_quotes_and_survives_snapshot() {
    let mut sim = fixture();
    let id = unit(&mut sim, "warrior", FROM, ACTOR, Mp::from_whole(2));
    route(&mut sim, RouteTier::Industrial, RouteTier::Industrial);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let mut command = Command::MoveUnit { unit: id, to: TO };
    for (to, quarters) in [(TO, 5), (FROM, 2)] {
        let view = sim.player_view().unwrap();
        assert!(view.allows(&command).unwrap());
        assert_eq!(
            view.move_unit_remaining(id, to),
            Some(Mp::from_quarters(quarters))
        );
        let outcome = sim.execute(ACTOR, command).unwrap().movement.unwrap();
        assert_eq!(outcome.result, MovementResult::Moved { to });
        assert_eq!(outcome.remaining, Some(Mp::from_quarters(quarters)));
        command = Command::MoveUnit {
            unit: id,
            to: if to == TO { FROM } else { TO },
        };
    }
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(
        sim.game.units.get(id).unwrap().movement,
        Mp::from_quarters(2)
    );
    assert_eq!(
        sim.game.units.get(id).unwrap().movement_start,
        Some(Mp::from_whole(2))
    );
    assert!(sim.validate(ACTOR, &command).is_err());
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
}

#[test]
fn full_allowance_and_escort_participants_share_one_admission_rule() {
    let mut sim = fixture();
    let full = Mp::from_whole(2);
    let soldier = unit(&mut sim, "warrior", FROM, ACTOR, full);
    let civilian = unit(&mut sim, "builder", FROM, ACTOR, full);
    let plot = sim.game.board.get_mut(TO).unwrap();
    plot.hills = true;
    plot.feature = Some(Feature::Woods);
    tactics::apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        tactics::Command::LinkEscort {
            military: soldier,
            civilian,
        },
    );
    sim.game.units.get_mut(civilian).unwrap().movement = Mp::from_quarters(7);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    for id in [soldier, civilian] {
        let step = Command::MoveUnit { unit: id, to: TO };
        assert!(sim.validate(ACTOR, &step).is_err());
        assert!(!sim.player_view().unwrap().allows(&step).unwrap());
    }
    sim.game.units.get_mut(civilian).unwrap().movement = full;
    let outcome = sim
        .execute(
            ACTOR,
            Command::MoveUnit {
                unit: civilian,
                to: TO,
            },
        )
        .unwrap()
        .movement
        .unwrap();
    assert_eq!(outcome.remaining, Some(Mp::ZERO));
    assert_eq!(sim.game.units.get(soldier).unwrap().plot, TO);
    assert_eq!(sim.game.units.get(soldier).unwrap().movement, Mp::ZERO);
}

#[test]
fn sea_and_shore_costs_do_not_use_roads_or_refill_budget() {
    let mut sim = fixture();
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    sim.game.board.get_mut(TO).unwrap().terrain = Terrain::Coast;
    route(&mut sim, RouteTier::Railroad, RouteTier::Railroad);
    let id = unit(&mut sim, "horseman", FROM, ACTOR, Mp::from_whole(4));
    assert_eq!(cost(&sim, id, TO), Mp::from_whole(3));
    sim.execute(ACTOR, Command::MoveUnit { unit: id, to: TO })
        .unwrap();
    assert!(sim.game.units.get(id).unwrap().embarked);
    assert_eq!(sim.game.units.get(id).unwrap().movement, Mp::ZERO);
    let return_to_shore = Command::MoveUnit { unit: id, to: FROM };
    assert!(sim.validate(ACTOR, &return_to_shore).is_err());
    assert!(!sim.player_view().unwrap().allows(&return_to_shore).unwrap());
    owner_activation::next_activation(&mut sim, ACTOR);
    sim.execute(ACTOR, return_to_shore).unwrap();
    assert!(!sim.game.units.get(id).unwrap().embarked);
    assert_eq!(sim.game.units.get(id).unwrap().movement, Mp::ZERO);
}

#[test]
fn great_lighthouse_adds_one_to_its_owners_embarked_movement_and_shore_projection() {
    let mut sim = fixture();
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .extend(["shipbuilding".into(), "square_rigging".into()]);
    for plot in [TO, PlotId(2), PlotId(3)] {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    let horseman = unit(&mut sim, "horseman", FROM, ACTOR, Mp::from_whole(4));
    let builder = unit(&mut sim, "builder", FROM, ACTOR, Mp::from_whole(4));
    let galley = unit(&mut sim, "galley", PlotId(2), ACTOR, Mp::from_whole(3));
    let robot = unit(
        &mut sim,
        "giant_death_robot",
        PlotId(3),
        ACTOR,
        Mp::from_whole(5),
    );
    sim.game.units.get_mut(robot).unwrap().embarked = true;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let city = sim.game.cities.insert(City {
        owner: ACTOR,
        founder: ACTOR,
        plot: PlotId(4),
        ..Default::default()
    });
    let movement = |sim: &Simulator, id| {
        query::unit_stats(&sim.rules, &sim.game, id)
            .unwrap()
            .movement
    };
    let quote = |sim: &Simulator| sim.player_view().unwrap().move_unit_remaining(horseman, TO);
    assert_eq!(movement(&sim, galley), Mp::from_whole(3));
    let robot_movement = movement(&sim, robot);

    let wonder = "great_lighthouse";
    sim.game.world.wonders.insert(wonder.into(), city);
    assert_eq!(movement(&sim, horseman), Mp::from_whole(4));
    assert_eq!(movement(&sim, galley), Mp::from_whole(4));
    assert_eq!(movement(&sim, robot), robot_movement);
    tactics::apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        tactics::Command::LinkEscort {
            military: horseman,
            civilian: builder,
        },
    );
    sim.game.world.pillaged_wonders.insert(wonder.into());
    assert_eq!(quote(&sim), Some(Mp::ZERO));
    sim.game.world.pillaged_wonders.remove(wonder);
    assert_eq!(quote(&sim), Some(Mp::ONE));
    let outcome = sim
        .execute(
            ACTOR,
            Command::MoveUnit {
                unit: horseman,
                to: TO,
            },
        )
        .unwrap()
        .movement
        .unwrap();
    assert_eq!(outcome.remaining, Some(Mp::ONE));
    assert!(sim.game.units.get(horseman).unwrap().embarked);
    tactics::apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        tactics::Command::UnlinkEscort { unit: horseman },
    );
    assert_eq!(movement(&sim, horseman), Mp::from_whole(4));

    sim.game.world.pillaged_wonders.insert(wonder.into());
    assert_eq!(movement(&sim, horseman), Mp::from_whole(3));
    sim.game.world.pillaged_wonders.remove(wonder);
    sim.game.cities.get_mut(city).unwrap().owner = RIVAL;
    assert_eq!(movement(&sim, horseman), Mp::from_whole(3));

    sim.game.cities.get_mut(city).unwrap().owner = ACTOR;
    let rules = std::sync::Arc::make_mut(&mut sim.rules);
    rules.id = "authored".into();
    rules.units.get_mut("horseman").unwrap().movement = 6;
    assert_eq!(movement(&sim, horseman), Mp::from_whole(6));
}

#[test]
fn hidden_obstruction_leaves_the_fractional_budget_after_pillage() {
    let mut sim = fixture();
    let id = unit(&mut sim, "warrior", FROM, ACTOR, Mp::from_quarters(13));
    let tile = sim.game.board.get_mut(FROM).unwrap();
    tile.road = RouteTier::Classical;
    tile.owner = Some(RIVAL);
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    tactics::apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        tactics::Command::Pillage {
            unit: id,
            target: PillageTarget::Route,
        },
    );
    assert_eq!(
        sim.game.units.get(id).unwrap().movement,
        Mp::from_quarters(1)
    );
    sim.game.players.get_mut(ACTOR).unwrap().visible.remove(&TO);
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .known_plots
        .remove(&TO);
    sim.game.board.get_mut(TO).unwrap().terrain = Terrain::Mountain;
    let result = sim
        .execute(ACTOR, Command::MoveUnit { unit: id, to: TO })
        .unwrap()
        .movement
        .unwrap();
    assert_eq!(result.result, MovementResult::Stopped);
    assert_eq!(result.remaining, Some(Mp::from_quarters(1)));
    assert!(sim.game.players.get(ACTOR).unwrap().visible.contains(&TO));
}

#[test]
fn matching_personal_eras_upgrade_existing_owned_routes_on_activation() {
    let mut sim = fixture();
    for (plot, owner, road, pillaged) in [
        (FROM, Some(ACTOR), RouteTier::Ancient, false),
        (TO, None, RouteTier::Ancient, false),
        (PlotId(2), Some(ACTOR), RouteTier::Railroad, false),
        (PlotId(3), Some(ACTOR), RouteTier::Ancient, true),
        (PlotId(4), Some(RIVAL), RouteTier::Ancient, false),
        (PlotId(5), Some(ACTOR), RouteTier::None, false),
        (PlotId(6), Some(ACTOR), RouteTier::Modern, false),
    ] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.owner = owner;
        tile.road = road;
        tile.route_pillaged = pillaged;
    }
    let coast = sim.game.board.get_mut(PlotId(7)).unwrap();
    coast.owner = Some(ACTOR);
    coast.terrain = Terrain::Coast;
    coast.road = RouteTier::Ancient;
    let mut previous = (Era::Ancient, RouteTier::Ancient);
    for (key, civic, era, road) in [
        ("iron_working", false, Era::Classical, RouteTier::Classical),
        ("nationalism", true, Era::Industrial, RouteTier::Industrial),
        ("steel", false, Era::Modern, RouteTier::Modern),
    ] {
        assert!(grant_research(&sim.rules, &mut sim.game, ACTOR, key, civic).unwrap());
        assert_eq!(sim.game.players.get(ACTOR).unwrap().era, previous.0);
        assert_eq!(sim.game.board.get(FROM).unwrap().road, previous.1);

        let snapshot = sim.snapshot_json().unwrap();
        let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        assert_eq!(restored.game.players.get(ACTOR).unwrap().era, previous.0);
        assert_eq!(restored.game.board.get(FROM).unwrap().road, previous.1);
        for resumed in [&mut sim, &mut restored] {
            owner_activation::next_activation(resumed, ACTOR);
            assert_eq!(resumed.game.players.get(ACTOR).unwrap().era, era);
            for (plot, expected, pillaged) in [
                (FROM, road, false),
                (TO, RouteTier::Ancient, false),
                (PlotId(2), RouteTier::Railroad, false),
                (PlotId(3), road, true),
                (PlotId(4), RouteTier::Ancient, false),
                (PlotId(5), RouteTier::None, false),
                (PlotId(6), RouteTier::Modern, false),
                (PlotId(7), RouteTier::Ancient, false),
            ] {
                let tile = resumed.game.board.get(plot).unwrap();
                assert_eq!((tile.road, tile.route_pillaged), (expected, pillaged));
            }
        }
        assert_eq!(
            sim.snapshot_json().unwrap(),
            restored.snapshot_json().unwrap()
        );
        previous = (era, road);
    }
    assert_eq!(serde_json::to_string(&RouteTier::Railroad).unwrap(), "4");
    assert_eq!(serde_json::from_str::<Mp>("2").unwrap(), Mp::from_whole(2));
    assert!(serde_json::from_str::<Mp>("0.1").is_err());
}

#[test]
fn stock_satrapies_era_sweeps_promote_roads_up_to_modern() {
    let mut sim = fixture();
    let player = sim.game.players.get_mut(ACTOR).unwrap();
    player.civilization = "persia".into();
    player.leader = "cyrus".into();
    player.resources.insert("iron".into(), 10);
    player.resources.insert("coal".into(), 10);
    let tile = sim.game.board.get_mut(FROM).unwrap();
    tile.owner = Some(ACTOR);
    tile.route_pillaged = true;

    for (tech, era, expected) in [
        ("iron_working", Era::Classical, RouteTier::Industrial),
        ("castles", Era::Medieval, RouteTier::Ancient),
        ("steam_power", Era::Industrial, RouteTier::Modern),
        ("steel", Era::Modern, RouteTier::Modern),
    ] {
        sim.game.board.get_mut(FROM).unwrap().road = RouteTier::Ancient;
        assert!(grant_research(&sim.rules, &mut sim.game, ACTOR, tech, false).unwrap());
        owner_activation::next_activation(&mut sim, ACTOR);

        let player = sim.game.players.get(ACTOR).unwrap();
        assert_eq!(player.era, era);
        assert_eq!(player.available_resource("iron"), 10);
        assert_eq!(player.available_resource("coal"), 10);
        let tile = sim.game.board.get(FROM).unwrap();
        assert_eq!(tile.road, expected);
        assert!(tile.route_pillaged);
    }
}

#[test]
fn activation_compares_both_research_tracks_before_triggering_a_road_sweep() {
    for (technology, civic) in [
        ("iron_working", "cold_war"),
        ("advanced_ballistics", "political_philosophy"),
    ] {
        let mut sim = fixture();
        let tile = sim.game.board.get_mut(FROM).unwrap();
        tile.owner = Some(ACTOR);
        tile.road = RouteTier::Ancient;
        // Isolate the two completions from the rest of their prerequisite trees.
        let rules = std::sync::Arc::make_mut(&mut sim.rules);
        rules
            .technologies
            .get_mut(technology)
            .unwrap()
            .prerequisites
            .clear();
        rules.civics.get_mut(civic).unwrap().prerequisites.clear();
        for (kind, key) in [
            (ResearchKind::Technology, technology),
            (ResearchKind::Civic, civic),
        ] {
            research::select(&sim.rules, &mut sim.game, ACTOR, kind, key.into()).unwrap();
            let cost = research::full_cost(&sim.rules, &sim.game, kind, key).unwrap();
            let player = sim.game.players.get_mut(ACTOR).unwrap();
            match kind {
                ResearchKind::Technology => player.research.overflow = cost.into(),
                ResearchKind::Civic => player.civic_research.overflow = cost.into(),
            }
            assert!(!kind.completed(player, key));
        }

        owner_activation::next_activation(&mut sim, ACTOR);
        let player = sim.game.players.get(ACTOR).unwrap();
        assert!(player.technologies.contains(technology));
        assert!(player.civics.contains(civic));
        assert_eq!(player.era, Era::Atomic);
        assert_eq!(sim.game.board.get(FROM).unwrap().road, RouteTier::Ancient);
    }
}

#[test]
fn late_start_personal_era_drives_the_stock_road_sweep() {
    for (authored, personal_era, road) in [
        (false, Era::Classical, RouteTier::Classical),
        (true, Era::Medieval, RouteTier::Ancient),
    ] {
        let mut rules = stock_ruleset();
        if authored {
            rules.id = "authored".into();
        }
        let game = new_game(
            &rules,
            GameConfig {
                start_era: StartEra::Medieval,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                natural_wonder_pool: Some(Vec::new()),
                ..Default::default()
            },
        )
        .unwrap();
        let mut sim = Simulator::new(rules.into(), game).unwrap();
        assert_eq!(sim.game.world.era, Era::Medieval);
        assert_eq!(sim.game.players.get(ACTOR).unwrap().era, personal_era);
        assert_eq!(sim.game.players.get(RIVAL).unwrap().era, Era::Medieval);
        let plot = sim
            .game
            .board
            .ids()
            .find(|&plot| query::is_passable_land(sim.game.board.get(plot).unwrap()))
            .unwrap();
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.owner = Some(RIVAL);
        tile.road = RouteTier::Ancient;
        let snapshot = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        assert_eq!(sim.game.players.get(RIVAL).unwrap().era, Era::Medieval);

        owner_activation::next_activation(&mut sim, ACTOR);
        assert_eq!(
            sim.game.players.get(RIVAL).unwrap().era,
            personal_era,
            "authored rules {authored}"
        );
        assert_eq!(
            sim.game.board.get(plot).unwrap().road,
            road,
            "authored rules {authored}"
        );
    }
}

#[test]
fn spending_and_stat_changes_do_not_restore_an_activation_grant() {
    let mut sim = fixture();
    let id = unit(&mut sim, "warrior", FROM, ACTOR, Mp::from_whole(3));
    let to = sim.game.board.get_mut(TO).unwrap();
    to.hills = true;
    to.feature = Some(Feature::Woods);
    sim.game.units.get_mut(id).unwrap().movement = Mp::from_whole(2);
    assert_eq!(
        query::unit_stats(&sim.rules, &sim.game, id)
            .unwrap()
            .movement,
        Mp::from_whole(2)
    );
    let step = Command::MoveUnit { unit: id, to: TO };
    assert!(sim.validate(ACTOR, &step).is_err());
    let before = sim.snapshot_json().unwrap();
    assert!(sim.execute(ACTOR, step).is_err());
    assert_eq!(sim.snapshot_json().unwrap(), before);
}

#[test]
fn zone_of_control_stops_combat_movement_and_rivers_block_projection() {
    let mut sim = fixture();
    let id = unit(&mut sim, "warrior", FROM, ACTOR, Mp::from_whole(2));
    let enemy = sim
        .game
        .board
        .neighbors(TO)
        .into_iter()
        .find(|&plot| plot != FROM)
        .unwrap();
    unit(&mut sim, "warrior", enemy, RIVAL, Mp::from_whole(2));
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    route(&mut sim, RouteTier::Railroad, RouteTier::Railroad);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let step = Command::MoveUnit { unit: id, to: TO };
    let retreat = Command::MoveUnit { unit: id, to: FROM };
    let mut blocked = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
    for (game, stopped) in [(&mut blocked, true), (&mut sim, false)] {
        if !stopped {
            game.game.board.set_river(enemy, TO, true);
            visibility::refresh_visibility(&game.rules, &mut game.game);
        }
        assert_eq!(
            game.player_view().unwrap().move_unit_remaining(id, TO),
            Some(Mp::from_quarters(7))
        );
        assert_eq!(
            game.execute(ACTOR, step.clone())
                .unwrap()
                .movement
                .unwrap()
                .remaining,
            Some(Mp::from_quarters(7))
        );
        assert_eq!(game.validate(ACTOR, &retreat).is_err(), stopped);
        assert_eq!(
            !game.player_view().unwrap().allows(&retreat).unwrap(),
            stopped
        );
    }
}

#[test]
fn whole_point_snapshot_continues_without_a_recorded_grant() {
    let mut sim = fixture();
    let id = unit(&mut sim, "warrior", FROM, ACTOR, Mp::from_whole(2));
    let to = sim.game.board.get_mut(TO).unwrap();
    to.hills = true;
    to.feature = Some(Feature::Woods);
    route(&mut sim, RouteTier::Railroad, RouteTier::None);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let mut snapshot: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(snapshot["version"], c6_sim::engine::SNAPSHOT_VERSION);
    assert_eq!(snapshot["game"]["board"]["plots"][0]["road"], 4);
    let saved_unit = &mut snapshot["game"]["units"]["slots"][id.0 as usize];
    assert_eq!(saved_unit["movement"], 2);
    saved_unit.as_object_mut().unwrap().remove("movement_start");

    let step = Command::MoveUnit { unit: id, to: TO };
    let mut ready =
        Simulator::from_snapshot_json(sim.rules.clone(), &snapshot.to_string()).unwrap();
    assert_eq!(ready.game.units.get(id).unwrap().movement_start, None);
    assert_eq!(
        ready
            .execute(ACTOR, step.clone())
            .unwrap()
            .movement
            .unwrap()
            .remaining,
        Some(Mp::ZERO)
    );

    snapshot["game"]["units"]["slots"][id.0 as usize]["movement"] = 1.into();
    let mut partial =
        Simulator::from_snapshot_json(sim.rules.clone(), &snapshot.to_string()).unwrap();
    assert_eq!(partial.game.units.get(id).unwrap().movement, Mp::ONE);
    assert!(partial.execute(ACTOR, step).is_err());
    assert_eq!(partial.game.units.get(id).unwrap().movement, Mp::ONE);
}

#[test]
fn identical_navigation_admission_can_resolve_to_a_move_or_an_unspent_attempt() {
    let mut clear = fixture();
    let full = Mp::from_whole(2);
    let soldier = unit(&mut clear, "warrior", FROM, ACTOR, full);
    let civilian = unit(&mut clear, "builder", FROM, ACTOR, full);
    tactics::apply(
        &clear.rules,
        &mut clear.game,
        ACTOR,
        tactics::Command::LinkEscort {
            military: soldier,
            civilian,
        },
    );
    visibility::refresh_visibility(&clear.rules, &mut clear.game);
    let player = clear.game.players.get_mut(ACTOR).unwrap();
    player.visible.remove(&TO);
    let mut obstructed = Simulator::new(clear.rules.clone(), clear.game.clone()).unwrap();
    obstructed.game.board.get_mut(TO).unwrap().terrain = Terrain::Mountain;

    let command = Command::MoveUnit {
        unit: soldier,
        to: TO,
    };
    assert_eq!(
        clear.player_view().unwrap().known_plot(TO),
        obstructed.player_view().unwrap().known_plot(TO)
    );
    for (sim, result, plot, movement) in [
        (&mut clear, MovementResult::Moved { to: TO }, TO, Mp::ONE),
        (&mut obstructed, MovementResult::Stopped, FROM, full),
    ] {
        let view = sim.player_view().unwrap();
        assert!(!view.is_visible(TO));
        assert_eq!(
            view.move_unit_affordability(soldier, TO),
            Affordability::Unresolved
        );
        assert!(view.allows(&command).unwrap());
        let before = sim.snapshot_json().unwrap();
        let rng = sim.game.rng.clone();
        sim.validate(ACTOR, &command).unwrap();
        assert_eq!(sim.snapshot_json().unwrap(), before);

        let outcome = sim
            .execute(ACTOR, command.clone())
            .unwrap()
            .movement
            .unwrap();
        assert_eq!(outcome.result, result);
        assert_eq!(outcome.remaining, Some(movement));
        assert_eq!(sim.game.rng, rng);
        assert!(sim.game.players.get(ACTOR).unwrap().visible.contains(&TO));
        for unit in [soldier, civilian] {
            let unit = sim.game.units.get(unit).unwrap();
            assert_eq!((unit.plot, unit.movement), (plot, movement));
        }
    }

    let rejected = obstructed.snapshot_json().unwrap();
    assert!(obstructed.validate(ACTOR, &command).is_err());
    assert!(obstructed.execute(ACTOR, command).is_err());
    assert_eq!(obstructed.snapshot_json().unwrap(), rejected);
}

#[test]
fn private_music_censorship_stops_an_admitted_rock_band() {
    let mut clear = fixture();
    let band = unit(&mut clear, "rock_band", FROM, ACTOR, Mp::from_whole(2));
    clear.game.board.get_mut(TO).unwrap().owner = Some(RIVAL);
    visibility::refresh_visibility(&clear.rules, &mut clear.game);
    clear
        .game
        .players
        .get_mut(RIVAL)
        .unwrap()
        .civics
        .insert("space_race".into());
    configuration_fixture::neutral_government(
        std::sync::Arc::make_mut(&mut clear.rules),
        &mut clear.game,
        RIVAL,
        [0, 0, 1, 0],
    );
    let mut censored = Simulator::new(clear.rules.clone(), clear.game.clone()).unwrap();
    censored
        .game
        .players
        .get_mut(RIVAL)
        .unwrap()
        .policies
        .insert("music_censorship".into());

    let command = Command::MoveUnit { unit: band, to: TO };
    let clear_view = clear.player_view().unwrap();
    let censored_view = censored.player_view().unwrap();
    assert_eq!(clear_view.known_plot(TO), censored_view.known_plot(TO));
    assert_eq!(
        clear_view.move_unit_affordability(band, TO),
        censored_view.move_unit_affordability(band, TO)
    );
    let rng = clear.game.rng.clone();
    for (sim, result) in [
        (&mut clear, MovementResult::Moved { to: TO }),
        (&mut censored, MovementResult::Stopped),
    ] {
        let view = sim.player_view().unwrap();
        assert!(view.is_visible(TO));
        assert!(view.allows(&command).unwrap());
        sim.validate(ACTOR, &command).unwrap();
        assert_eq!(
            sim.execute(ACTOR, command.clone())
                .unwrap()
                .movement
                .unwrap()
                .result,
            result
        );
        assert_eq!(sim.game.rng, rng);
    }
    assert_eq!(
        censored.game.units.get(band).unwrap().movement,
        Mp::from_whole(2)
    );
}

#[test]
fn stock_escort_pays_one_debit_and_only_the_retained_formation_stays_stopped() {
    for leave_soldier in [false, true] {
        let mut sim = fixture();
        let soldier = unit(&mut sim, "warrior", FROM, ACTOR, Mp::from_quarters(14));
        let civilian = unit(&mut sim, "builder", FROM, ACTOR, Mp::from_quarters(10));
        let enemy = sim
            .game
            .board
            .neighbors(TO)
            .into_iter()
            .find(|&plot| plot != FROM)
            .unwrap();
        unit(&mut sim, "warrior", enemy, RIVAL, Mp::from_whole(2));
        sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
        route(&mut sim, RouteTier::Railroad, RouteTier::Railroad);
        tactics::apply(
            &sim.rules,
            &mut sim.game,
            ACTOR,
            tactics::Command::LinkEscort {
                military: soldier,
                civilian,
            },
        );
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let unit = sim.game.units.get_mut(soldier).unwrap();
        unit.attacks_remaining = 0;
        unit.promotions.insert("elite_guard".into());
        let mover = if leave_soldier { soldier } else { civilian };
        let remaining = Mp::from_quarters(9);
        assert_eq!(
            sim.player_view().unwrap().move_unit_remaining(mover, TO),
            Some(remaining)
        );
        let report = sim
            .execute(
                ACTOR,
                Command::MoveUnit {
                    unit: mover,
                    to: TO,
                },
            )
            .unwrap();
        assert_eq!(report.movement.unwrap().remaining, Some(remaining));
        assert_eq!(
            sim.game.units.get(soldier).unwrap().movement,
            Mp::from_quarters(13)
        );
        assert_eq!(sim.game.units.get(civilian).unwrap().movement, remaining);
        for unit in [soldier, civilian] {
            assert!(
                sim.validate(ACTOR, &Command::MoveUnit { unit, to: FROM })
                    .is_err()
            );
        }
        tactics::apply(
            &sim.rules,
            &mut sim.game,
            ACTOR,
            tactics::Command::UnlinkEscort { unit: mover },
        );
        let retained = if leave_soldier { civilian } else { soldier };
        let new_step = Command::MoveUnit {
            unit: mover,
            to: FROM,
        };
        assert!(sim.player_view().unwrap().allows(&new_step).unwrap());
        assert!(sim.validate(ACTOR, &new_step).is_ok());
        assert!(
            sim.validate(
                ACTOR,
                &Command::MoveUnit {
                    unit: retained,
                    to: FROM
                }
            )
            .is_err()
        );
    }
}

#[test]
fn stock_zone_of_control_starts_on_entry_and_preserves_a_queued_move_until_activation() {
    let mut sim = fixture();
    let full = Mp::from_whole(2);
    let soldier = unit(&mut sim, "warrior", FROM, ACTOR, full);
    let enemy_plot = sim
        .game
        .board
        .neighbors(TO)
        .into_iter()
        .find(|&plot| sim.game.board.distance(FROM, plot) == Some(2))
        .unwrap();
    let enemy = unit(&mut sim, "warrior", enemy_plot, RIVAL, full);
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    route(&mut sim, RouteTier::Railroad, RouteTier::Railroad);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    // Hide a projector on the far side of the destination until placement updates sight.
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .remove(&enemy_plot);
    assert!(!visibility::unit_visible(
        &sim.rules, &sim.game, ACTOR, enemy
    ));
    let step = Command::MoveUnit {
        unit: soldier,
        to: TO,
    };
    assert_eq!(
        sim.player_view().unwrap().move_unit_remaining(soldier, TO),
        Some(Mp::from_quarters(7))
    );
    sim.execute(ACTOR, step).unwrap();
    assert!(visibility::unit_visible(
        &sim.rules, &sim.game, ACTOR, enemy
    ));
    let back = Command::MoveUnit {
        unit: soldier,
        to: FROM,
    };
    assert!(sim.validate(ACTOR, &back).is_err());
    let queued = Command::MoveTo {
        unit: soldier,
        destination: FROM,
    };
    let report = sim.execute(ACTOR, queued).unwrap();
    assert!(
        report
            .events
            .iter()
            .any(|event| event.contains("Zone of Control"))
    );
    assert_eq!(sim.game.units.get(soldier).unwrap().plot, TO);
    assert_eq!(
        sim.game.units.get(soldier).unwrap().standing_order,
        StandingOrder::MoveTo {
            destination: FROM,
            allow_attack: true
        }
    );

    let saved = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    assert!(restored.validate(ACTOR, &back).is_err());
    let mut legacy: serde_json::Value = serde_json::from_str(&saved).unwrap();
    legacy["game"]["systems"]["tactics"]["units"][soldier.0.to_string()]
        .as_object_mut()
        .unwrap()
        .remove("moved_into_zone_of_control");
    let legacy = Simulator::from_snapshot_json(sim.rules.clone(), &legacy.to_string()).unwrap();
    assert!(legacy.validate(ACTOR, &back).is_ok());
    for game in [&mut sim, &mut restored] {
        owner_activation::next_activation(game, ACTOR);
        let soldier = game.game.units.get(soldier).unwrap();
        assert_eq!(soldier.plot, FROM);
        assert_eq!(soldier.standing_order, StandingOrder::None);
        assert_eq!(soldier.movement, Mp::from_quarters(7));
    }
}

#[test]
fn stock_religious_strength_avoids_the_zone_of_control_surcharge_without_charges() {
    for can_attack in [false, true] {
        let mut sim = fixture();
        let full = Mp::from_whole(4);
        let kind = if can_attack { "apostle" } else { "missionary" };
        let mover = unit(&mut sim, kind, FROM, ACTOR, full);
        let enemy_plot = sim
            .game
            .board
            .neighbors(TO)
            .into_iter()
            .find(|&plot| plot != FROM)
            .unwrap();
        let enemy = unit(&mut sim, "apostle", enemy_plot, RIVAL, full);
        let religious = sim.game.units.get_mut(mover).unwrap();
        religious.religion = Some(c6_sim::ids::ReligionId(0));
        religious.religious_strength = 100;
        religious.charges = 0;
        religious.attacks_remaining = 0;
        let apostle = sim.game.units.get_mut(enemy).unwrap();
        apostle.religion = Some(c6_sim::ids::ReligionId(1));
        apostle.religious_strength = 110;
        route(&mut sim, RouteTier::Railroad, RouteTier::Railroad);
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let remaining = if can_attack {
            Mp::from_quarters(15)
        } else {
            Mp::ZERO
        };
        assert_eq!(
            sim.player_view().unwrap().move_unit_remaining(mover, TO),
            Some(remaining)
        );
        let result = sim
            .execute(
                ACTOR,
                Command::MoveUnit {
                    unit: mover,
                    to: TO,
                },
            )
            .unwrap()
            .movement
            .unwrap();
        assert_eq!(result.remaining, Some(remaining));
        assert!(
            sim.validate(
                ACTOR,
                &Command::MoveUnit {
                    unit: mover,
                    to: FROM
                }
            )
            .is_err()
        );
    }
}

#[test]
fn stock_civilian_zone_of_control_prices_visible_projectors_and_ignores_invisible_units() {
    for (seen_before_move, seen_after_move) in [(true, true), (false, true), (false, false)] {
        let mut sim = fixture();
        let full = Mp::from_whole(2);
        let builder = unit(&mut sim, "builder", FROM, ACTOR, full);
        let enemy_plot = sim
            .game
            .board
            .neighbors(TO)
            .into_iter()
            .find(|&plot| sim.game.board.distance(FROM, plot) == Some(2))
            .unwrap();
        let enemy = unit(&mut sim, "warrior", enemy_plot, RIVAL, full);
        if !seen_after_move {
            std::sync::Arc::make_mut(&mut sim.rules)
                .units
                .get_mut("builder")
                .unwrap()
                .sight = 0;
        }
        route(&mut sim, RouteTier::Railroad, RouteTier::Railroad);
        sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let destination = sim.game.board.get(TO).unwrap().clone();
        let source = sim.game.board.get(enemy_plot).unwrap().clone();
        let player = sim.game.players.get_mut(ACTOR).unwrap();
        player.visible.insert(TO);
        player.known_plots.insert(TO, destination);
        if seen_before_move {
            player.visible.insert(enemy_plot);
            player.known_plots.insert(enemy_plot, source);
        } else {
            player.visible.remove(&enemy_plot);
        }
        assert_eq!(
            visibility::unit_visible(&sim.rules, &sim.game, ACTOR, enemy),
            seen_before_move
        );
        let remaining = if seen_before_move {
            Mp::ZERO
        } else {
            Mp::from_quarters(7)
        };
        assert_eq!(
            sim.player_view().unwrap().move_unit_remaining(builder, TO),
            Some(remaining)
        );
        let step = Command::MoveUnit {
            unit: builder,
            to: TO,
        };
        assert_eq!(
            sim.execute(ACTOR, step)
                .unwrap()
                .movement
                .unwrap()
                .remaining,
            Some(remaining)
        );
        assert_eq!(
            visibility::unit_visible(&sim.rules, &sim.game, ACTOR, enemy),
            seen_after_move
        );
        let retreat = Command::MoveUnit {
            unit: builder,
            to: FROM,
        };
        assert_eq!(sim.validate(ACTOR, &retreat).is_err(), seen_after_move);
    }
}

#[test]
fn stock_cavalry_passes_its_zone_of_control_immunity_to_the_formation() {
    let mut sim = fixture();
    let full = Mp::from_whole(2);
    let soldier = unit(&mut sim, "horseman", FROM, ACTOR, full);
    let civilian = unit(&mut sim, "builder", FROM, ACTOR, full);
    let enemy_plot = sim
        .game
        .board
        .neighbors(TO)
        .into_iter()
        .find(|&plot| plot != FROM)
        .unwrap();
    unit(&mut sim, "warrior", enemy_plot, RIVAL, full);
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    route(&mut sim, RouteTier::Railroad, RouteTier::Railroad);
    tactics::apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        tactics::Command::LinkEscortFrom {
            unit: civilian,
            target: soldier,
        },
    );
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let step = |to| Command::MoveUnit { unit: civilian, to };
    sim.execute(ACTOR, step(TO)).unwrap();
    assert_eq!(
        sim.game.units.get(soldier).unwrap().movement,
        Mp::from_quarters(7)
    );
    assert_eq!(
        sim.game.units.get(civilian).unwrap().movement,
        Mp::from_quarters(7)
    );
    assert!(sim.player_view().unwrap().allows(&step(FROM)).unwrap());
    sim.execute(ACTOR, step(FROM)).unwrap();
}

#[test]
fn stock_city_center_projects_zone_of_control_across_a_river() {
    let mut sim = fixture();
    let city_plot = sim
        .game
        .board
        .neighbors(TO)
        .into_iter()
        .find(|&plot| plot != FROM)
        .unwrap();
    let settler = unit(&mut sim, "settler", city_plot, RIVAL, Mp::from_whole(2));
    sim.game.active_player = RIVAL;
    sim.execute(
        RIVAL,
        Command::FoundCity {
            settler,
            name: "River City".into(),
        },
    )
    .unwrap();
    sim.game.active_player = ACTOR;
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    sim.game.board.set_river(city_plot, TO, true);
    let builder = unit(&mut sim, "builder", FROM, ACTOR, Mp::from_whole(2));
    route(&mut sim, RouteTier::Railroad, RouteTier::Railroad);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.player_view().unwrap().move_unit_remaining(builder, TO),
        Some(Mp::ZERO)
    );
    let report = sim
        .execute(
            ACTOR,
            Command::MoveUnit {
                unit: builder,
                to: TO,
            },
        )
        .unwrap();
    assert_eq!(report.movement.unwrap().remaining, Some(Mp::ZERO));
}

#[test]
fn stock_noncombat_escort_spends_the_formation_allowance_from_each_balance() {
    let mut sim = fixture();
    let full = Mp::from_whole(2);
    let soldier = unit(&mut sim, "warrior", FROM, ACTOR, full);
    let builder = unit(&mut sim, "builder", FROM, ACTOR, full);
    let ram = unit(&mut sim, "battering_ram", FROM, ACTOR, Mp::from_whole(3));
    for command in [
        tactics::Command::LinkEscort {
            military: soldier,
            civilian: builder,
        },
        tactics::Command::LinkEscortFrom {
            unit: soldier,
            target: ram,
        },
        tactics::Command::UnlinkEscort { unit: soldier },
    ] {
        tactics::apply(&sim.rules, &mut sim.game, ACTOR, command);
    }
    assert!(tactics::escort_members(&sim.game, ram).contains(&builder));
    let enemy_plot = sim
        .game
        .board
        .neighbors(TO)
        .into_iter()
        .find(|&plot| plot != FROM)
        .unwrap();
    unit(&mut sim, "warrior", enemy_plot, RIVAL, full);
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    route(&mut sim, RouteTier::Railroad, RouteTier::Railroad);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(cost(&sim, ram, TO), full);
    let result = sim
        .execute(ACTOR, Command::MoveUnit { unit: ram, to: TO })
        .unwrap()
        .movement
        .unwrap();
    assert_eq!(result.remaining, Some(Mp::ZERO));
    assert_eq!(sim.game.units.get(builder).unwrap().movement, Mp::ZERO);
    assert_eq!(sim.game.units.get(ram).unwrap().movement, Mp::ONE);
}

#[test]
fn stock_zone_of_control_requires_entry_and_is_rechecked_when_an_adjacent_projector_dies() {
    let mut sim = fixture();
    let full = Mp::from_whole(2);
    let soldier = unit(&mut sim, "warrior", FROM, ACTOR, full);
    let threatened = sim
        .game
        .board
        .neighbors(TO)
        .into_iter()
        .find(|&plot| sim.game.board.distance(FROM, plot) == Some(1) && plot != FROM)
        .unwrap();
    let enemy = unit(&mut sim, "warrior", threatened, RIVAL, full);
    let far = PlotId(sim.game.board.width * 3);
    unit(&mut sim, "warrior", far, RIVAL, full);
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    route(&mut sim, RouteTier::Railroad, RouteTier::Railroad);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(query::zone_of_control(&sim.rules, &sim.game, ACTOR, FROM));
    sim.execute(
        ACTOR,
        Command::MoveUnit {
            unit: soldier,
            to: TO,
        },
    )
    .unwrap();
    let retreat = Command::MoveUnit {
        unit: soldier,
        to: FROM,
    };
    assert!(sim.validate(ACTOR, &retreat).is_err());
    sim.game.active_player = RIVAL;
    sim.execute(RIVAL, Command::DisbandUnit { unit: enemy })
        .unwrap();
    sim.game.active_player = ACTOR;
    assert_eq!(
        sim.game.units.get(soldier).unwrap().movement,
        Mp::from_quarters(7)
    );
    assert!(sim.validate(ACTOR, &retreat).is_ok());
}

#[test]
fn stock_projectors_distinguish_recon_and_naval_raider_units() {
    for (mover_kind, projector_kind, projects) in [
        ("warrior", "scout", true),
        ("warrior", "skirmisher", false),
        ("galley", "privateer", true),
        ("galley", "submarine", false),
        ("galley", "quadrireme", true),
    ] {
        let mut sim = fixture();
        let projector_plot = sim
            .game
            .board
            .neighbors(TO)
            .into_iter()
            .find(|&plot| sim.game.board.distance(FROM, plot) == Some(1) && plot != FROM)
            .unwrap();
        if mover_kind == "galley" {
            for plot in [FROM, TO, projector_plot] {
                sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
            }
        }
        let full = Mp::from_whole(2);
        let mover = unit(&mut sim, mover_kind, FROM, ACTOR, full);
        let projector = unit(&mut sim, projector_kind, projector_plot, RIVAL, full);
        sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        assert!(visibility::unit_visible(
            &sim.rules, &sim.game, ACTOR, projector
        ));
        let command = |to| Command::MoveUnit { unit: mover, to };
        assert_eq!(
            sim.execute(ACTOR, command(TO))
                .unwrap()
                .movement
                .unwrap()
                .remaining,
            Some(Mp::ONE)
        );
        assert_eq!(
            sim.validate(ACTOR, &command(FROM)).is_err(),
            projects,
            "{projector_kind}"
        );
    }
}
