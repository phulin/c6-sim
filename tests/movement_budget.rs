use c6_sim::research::membership::CivicId;
use c6_sim::research::{ResearchKey, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/owner_activation.rs"]
mod owner_activation;
use c6_sim::model::PolicyKind;
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, MovementPoints as Mp, RouteTier, Simulator,
    content::stock_ruleset,
    engine::{MovementResult, grant_research},
    ids::{PlayerId, PlotId, UnitId},
    model::{Era, Feature, StandingOrder, Terrain, Unit},
    query::{self},
    setup::{GameConfig, new_game},
    tactics::{self},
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
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for plot in &mut game.board.plots {
        *plot = Default::default();
    }
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    Simulator::new(rules.into(), game).unwrap()
}

fn unit(sim: &mut Simulator, kind: UnitKind, at: PlotId, owner: PlayerId, budget: Mp) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind,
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
    let settler = unit(sim, UnitKind::Settler, TO, owner, Mp::from_whole(2));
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
    let id = unit(&mut sim, UnitKind::Warrior, FROM, ACTOR, Mp::from_whole(2));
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
fn stock_move_to_spends_one_point_to_cross_the_river_into_a_city_center() {
    let mut sim = fixture();
    found_city_center(&mut sim, ACTOR);
    sim.game.board.set_river(FROM, TO, true);
    let destination = PlotId(2);
    let id = unit(&mut sim, UnitKind::Horseman, FROM, ACTOR, Mp::from_whole(4));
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
fn full_allowance_and_escort_participants_share_one_admission_rule() {
    let mut sim = fixture();
    let full = Mp::from_whole(2);
    let soldier = unit(&mut sim, UnitKind::Warrior, FROM, ACTOR, full);
    let civilian = unit(&mut sim, UnitKind::Builder, FROM, ACTOR, full);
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
        (
            &ResearchKey::Technology(TechnologyId::IronWorking),
            false,
            Era::Classical,
            RouteTier::Classical,
        ),
        (
            &ResearchKey::Civic(CivicId::Nationalism),
            true,
            Era::Industrial,
            RouteTier::Industrial,
        ),
        (
            &ResearchKey::Technology(TechnologyId::Steel),
            false,
            Era::Modern,
            RouteTier::Modern,
        ),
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
fn spending_and_stat_changes_do_not_restore_an_activation_grant() {
    let mut sim = fixture();
    let id = unit(&mut sim, UnitKind::Warrior, FROM, ACTOR, Mp::from_whole(3));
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
fn private_music_censorship_stops_an_admitted_rock_band() {
    let mut clear = fixture();
    let band = unit(
        &mut clear,
        UnitKind::RockBand,
        FROM,
        ACTOR,
        Mp::from_whole(2),
    );
    clear.game.board.get_mut(TO).unwrap().owner = Some(RIVAL);
    visibility::refresh_visibility(&clear.rules, &mut clear.game);
    clear
        .game
        .players
        .get_mut(RIVAL)
        .unwrap()
        .civics
        .insert(CivicId::SpaceRace);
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
        .insert(PolicyKind::MusicCensorship);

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
fn stock_civilian_zone_of_control_prices_visible_projectors_and_ignores_invisible_units() {
    for (seen_before_move, seen_after_move) in [(true, true), (false, true), (false, false)] {
        let mut sim = fixture();
        let full = Mp::from_whole(2);
        let builder = unit(&mut sim, UnitKind::Builder, FROM, ACTOR, full);
        let enemy_plot = sim
            .game
            .board
            .neighbors(TO)
            .into_iter()
            .find(|&plot| sim.game.board.distance(FROM, plot) == Some(2))
            .unwrap();
        let enemy = unit(&mut sim, UnitKind::Warrior, enemy_plot, RIVAL, full);
        if !seen_after_move {
            std::sync::Arc::make_mut(&mut sim.rules)
                .units
                .get_mut(UnitKind::Builder)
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
fn stock_zone_of_control_requires_entry_and_is_rechecked_when_an_adjacent_projector_dies() {
    let mut sim = fixture();
    let full = Mp::from_whole(2);
    let soldier = unit(&mut sim, UnitKind::Warrior, FROM, ACTOR, full);
    let threatened = sim
        .game
        .board
        .neighbors(TO)
        .into_iter()
        .find(|&plot| sim.game.board.distance(FROM, plot) == Some(1) && plot != FROM)
        .unwrap();
    let enemy = unit(&mut sim, UnitKind::Warrior, threatened, RIVAL, full);
    let overlap = sim
        .game
        .board
        .neighbors(TO)
        .into_iter()
        .find(|&plot| plot != FROM && plot != threatened)
        .unwrap();
    let second_enemy = unit(&mut sim, UnitKind::Warrior, overlap, RIVAL, full);
    let far = PlotId(sim.game.board.width * 3);
    unit(&mut sim, UnitKind::Warrior, far, RIVAL, full);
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
    assert!(sim.validate(ACTOR, &retreat).is_err());

    sim.game.active_player = RIVAL;
    sim.execute(RIVAL, Command::DisbandUnit { unit: second_enemy })
        .unwrap();
    sim.game.active_player = ACTOR;
    assert_eq!(
        sim.game.units.get(soldier).unwrap().movement,
        Mp::from_quarters(7)
    );
    assert!(sim.validate(ACTOR, &retreat).is_ok());
}
