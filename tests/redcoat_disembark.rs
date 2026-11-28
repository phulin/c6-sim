use c6_sim::tactics::PromotionId;
use c6_sim::model::DistrictKind;
use c6_sim::model::{CivilizationKind, LeaderKind, PlayerCivilization};
use c6_sim::research::membership::TechnologyId;
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, MovementPoints as Mp, RouteTier, Simulator,
    content::stock_ruleset,
    engine::MovementResult,
    ids::{PlayerId, PlotId, UnitId},
    model::{Feature, Terrain, Unit},
    query::{self, movement::Affordability},
    setup::{GameConfig, new_game},
    tactics, visibility,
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
    game.systems.npc.villages.clear();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible.extend(game.board.ids());
        player.technologies.insert(TechnologyId::Shipbuilding);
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
        movement_start: Some(Mp::from_whole(sim.rules.units[kind].movement)),
        embarked: sim.game.board.get(at).unwrap().terrain == Terrain::Coast,
        charges: 2,
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn landing(kind: UnitKind, budget: Mp) -> (Simulator, UnitId) {
    let mut sim = fixture();
    sim.game.board.get_mut(FROM).unwrap().terrain = Terrain::Coast;
    let id = unit(&mut sim, kind, FROM, ACTOR, budget);
    (sim, id)
}

fn check_step(sim: &mut Simulator, id: UnitId, price: Mp, remainder: Mp) {
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let command = Command::MoveUnit { unit: id, to: TO };
    let before = sim.snapshot_json().unwrap();
    let rng = sim.game.rng.clone();
    let unit = sim.game.units.get(id).unwrap();
    let embarked = unit.embarked;
    let allowance = unit.movement_start;
    assert_eq!(
        query::movement_cost(&sim.rules, &sim.game, id, TO).unwrap(),
        price
    );
    sim.validate(ACTOR, &command).unwrap();
    let view = sim.player_view().unwrap();
    assert!(view.allows(&command).unwrap());
    assert_eq!(view.move_unit_remaining(id, TO), Some(remainder));
    assert_eq!(sim.snapshot_json().unwrap(), before);
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &before).unwrap();
    assert!(restored.player_view().unwrap().allows(&command).unwrap());
    let restored_outcome = restored
        .execute(ACTOR, command.clone())
        .unwrap()
        .movement
        .unwrap();
    let outcome = sim.execute(ACTOR, command).unwrap().movement.unwrap();
    assert_eq!(
        serde_json::to_value(restored_outcome).unwrap(),
        serde_json::to_value(&outcome).unwrap()
    );
    assert_eq!(outcome.result, MovementResult::Moved { to: TO });
    assert_eq!(outcome.remaining, Some(remainder));
    let unit = sim.game.units.get(id).unwrap();
    assert_ne!(unit.embarked, embarked);
    assert_eq!(unit.movement, remainder);
    assert_eq!(unit.movement_start, allowance);
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn redcoat_landing_waives_the_shore_surcharge_but_pays_for_the_step() {
    for terrain in [None, Some(Feature::Woods), Some(Feature::Marsh)] {
        for road in [RouteTier::None, RouteTier::Railroad] {
            let budget = Mp::from_quarters(13);
            let (mut sim, id) = landing(UnitKind::Redcoat, budget);
            let unit = sim.game.units.get_mut(id).unwrap();
            unit.training_movement_bonus = 2;
            unit.movement_start = Some(Mp::from_whole(4));
            let tile = sim.game.board.get_mut(TO).unwrap();
            tile.hills = true;
            tile.feature = terrain;
            tile.road = road;
            sim.game.board.get_mut(FROM).unwrap().road = road;
            sim.game.board.set_river(FROM, TO, true);
            let price = Mp::from_whole(2 + i32::from(terrain.is_some()));
            check_step(&mut sim, id, price, budget.spend(price));
        }
    }
}

#[test]
fn independent_embarkation_caps_movement_before_charging_the_shore_price() {
    let mut sim = fixture();
    sim.game.board.get_mut(TO).unwrap().terrain = Terrain::Coast;
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert(TechnologyId::SquareRigging);
    let id = unit(&mut sim, UnitKind::Horseman, FROM, ACTOR, Mp::from_whole(4));
    check_step(&mut sim, id, Mp::from_whole(3), Mp::ZERO);
}

#[test]
fn independent_disembarkation_caps_movement_at_the_land_allowance() {
    for (amphibious, price, remaining) in [(false, 3, 0), (true, 1, 1)] {
        let budget = Mp::from_whole(5);
        let (mut sim, id) = landing(UnitKind::Warrior, budget);
        sim.game
            .players
            .get_mut(ACTOR)
            .unwrap()
            .technologies
            .extend([TechnologyId::SquareRigging, TechnologyId::SteamPower]);
        let unit = sim.game.units.get_mut(id).unwrap();
        unit.movement_start = Some(budget);
        if amphibious {
            unit.promotions.insert_id(PromotionId::Amphibious);
        }
        check_step(
            &mut sim,
            id,
            Mp::from_whole(price),
            Mp::from_whole(remaining),
        );
    }
}

#[test]
fn independent_move_to_settles_disembarkation_after_passing_an_occupied_tile() {
    let budget = Mp::from_whole(5);
    let (mut sim, id) = landing(UnitKind::Warrior, budget);
    let destination = PlotId(2);
    let line = [FROM, TO, destination];
    for plot in line {
        for neighbor in sim.game.board.neighbors(plot) {
            if !line.contains(&neighbor) {
                sim.game.board.get_mut(neighbor).unwrap().terrain = Terrain::Mountain;
            }
        }
    }
    sim.game.board.get_mut(TO).unwrap().terrain = Terrain::Coast;
    sim.game
        .players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .extend([TechnologyId::SquareRigging, TechnologyId::SteamPower]);
    let mover = sim.game.units.get_mut(id).unwrap();
    mover.movement_start = Some(budget);
    mover.promotions.insert_id(PromotionId::Amphibious);
    let blocker = unit(&mut sim, UnitKind::Archer, TO, ACTOR, budget);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.player_view().unwrap().plan_move_to(id, destination),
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
    assert!(!mover.embarked);
    assert_eq!(mover.movement, Mp::ONE);
    assert_eq!(mover.movement_start, Some(budget));
    assert_eq!(sim.game.units.get(blocker).unwrap().plot, TO);
}

#[test]
fn definition_owns_directional_capability_and_embarkation_still_spends() {
    let (mut sim, id) = landing(UnitKind::Warrior, Mp::ONE);
    std::sync::Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(UnitKind::Warrior)
        .unwrap()
        .free_disembark = true;
    check_step(&mut sim, id, Mp::ZERO, Mp::ONE);
    let command = Command::MoveUnit { unit: id, to: FROM };
    assert_eq!(
        query::movement_cost(&sim.rules, &sim.game, id, FROM).unwrap(),
        Mp::from_whole(3)
    );
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
    assert!(sim.execute(ACTOR, command).is_err());
    let (mut sim, id) = landing(UnitKind::Redcoat, Mp::from_whole(2));
    std::sync::Arc::make_mut(&mut sim.rules)
        .units
        .get_mut(UnitKind::Redcoat)
        .unwrap()
        .free_disembark = false;
    check_step(&mut sim, id, Mp::from_whole(3), Mp::ZERO);
}

#[test]
fn ordinary_and_amphibious_transitions_keep_their_prices() {
    for (kind, amphibious, price) in [
        (UnitKind::Warrior, false, 3),
        (UnitKind::Warrior, true, 1),
        (UnitKind::Redcoat, true, 1),
    ] {
        let (mut sim, id) = landing(kind, Mp::from_whole(2));
        if amphibious {
            sim.game
                .units
                .get_mut(id)
                .unwrap()
                .promotions
                .insert_id(PromotionId::Amphibious);
        }
        check_step(
            &mut sim,
            id,
            Mp::from_whole(price),
            Mp::from_whole((2 - price).max(0)),
        );
    }
}

#[test]
fn escort_shore_overspend_is_available_only_before_the_formation_moves() {
    let (mut sim, id) = landing(UnitKind::Redcoat, Mp::from_whole(2));
    let peer = unit(&mut sim, UnitKind::Builder, FROM, ACTOR, Mp::from_whole(2));
    tactics::apply(
        &sim.rules,
        &mut sim.game,
        ACTOR,
        tactics::Command::LinkEscort {
            military: id,
            civilian: peer,
        },
    );
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let command = Command::MoveUnit { unit: id, to: TO };
    for member in [id, peer] {
        sim.game.units.get_mut(member).unwrap().movement = Mp::ONE;
    }
    assert_eq!(
        query::movement_cost(&sim.rules, &sim.game, id, TO).unwrap(),
        Mp::from_whole(3)
    );
    assert!(sim.validate(ACTOR, &command).is_err());
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
    for member in [id, peer] {
        sim.game.units.get_mut(member).unwrap().movement = Mp::from_whole(2);
    }
    check_step(&mut sim, id, Mp::from_whole(3), Mp::ZERO);
    assert_eq!(sim.game.units.get(peer).unwrap().movement, Mp::ZERO);
    for escort in [false, true] {
        let (mut sim, id) = landing(UnitKind::Redcoat, Mp::ZERO);
        if escort {
            let peer = unit(&mut sim, UnitKind::Builder, FROM, ACTOR, Mp::ONE);
            std::sync::Arc::make_mut(&mut sim.rules)
                .units
                .get_mut(UnitKind::Builder)
                .unwrap()
                .free_disembark = true;
            tactics::apply(
                &sim.rules,
                &mut sim.game,
                ACTOR,
                tactics::Command::LinkEscort {
                    military: id,
                    civilian: peer,
                },
            );
            sim.game.units.get_mut(id).unwrap().movement = Mp::ZERO;
        }
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let command = Command::MoveUnit { unit: id, to: TO };
        let before = sim.snapshot_json().unwrap();
        assert!(sim.validate(ACTOR, &command).is_err());
        assert!(!sim.player_view().unwrap().allows(&command).unwrap());
        assert!(sim.execute(ACTOR, command).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);
    }
}

#[test]
fn escort_mobility_shares_the_redcoats_shore_discount_with_the_formation() {
    for mobility in [false, true] {
        let full = Mp::from_whole(2);
        let (mut sim, redcoat) = landing(UnitKind::Redcoat, full);
        let builder = unit(&mut sim, UnitKind::Builder, FROM, ACTOR, full);
        std::sync::Arc::make_mut(&mut sim.rules)
            .units
            .get_mut(UnitKind::Redcoat)
            .unwrap()
            .escort_mobility = mobility;
        tactics::apply(
            &sim.rules,
            &mut sim.game,
            ACTOR,
            tactics::Command::LinkEscort {
                military: redcoat,
                civilian: builder,
            },
        );
        let price = Mp::from_whole(if mobility { 1 } else { 3 });
        check_step(&mut sim, builder, price, full.spend(price));
    }
}

#[test]
fn redcoat_landing_respects_zoc_and_visible_occupancy() {
    let (mut sim, id) = landing(UnitKind::Redcoat, Mp::from_whole(2));
    let enemy = sim
        .game
        .board
        .neighbors(TO)
        .into_iter()
        .find(|&p| p != FROM)
        .unwrap();
    unit(&mut sim, UnitKind::Warrior, enemy, RIVAL, Mp::from_whole(2));
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    check_step(&mut sim, id, Mp::ONE, Mp::ONE);
    let (mut sim, id) = landing(UnitKind::Redcoat, Mp::ONE);
    unit(&mut sim, UnitKind::Warrior, TO, RIVAL, Mp::from_whole(2));
    sim.game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let command = Command::MoveUnit { unit: id, to: TO };
    assert!(sim.validate(ACTOR, &command).is_err());
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
}

#[test]
fn concealed_impassable_landing_stops_the_redcoat() {
    let (mut sim, id) = landing(UnitKind::Redcoat, Mp::ONE);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.game.players.get_mut(ACTOR).unwrap().visible.remove(&TO);
    let mut blocked = Simulator::new(sim.rules.clone(), sim.game.clone()).unwrap();
    blocked.game.board.get_mut(TO).unwrap().terrain = Terrain::Mountain;
    let clear_view = sim.player_view().unwrap();
    let blocked_view = blocked.player_view().unwrap();
    assert_eq!(clear_view.known_plot(TO), blocked_view.known_plot(TO));
    let command = Command::MoveUnit { unit: id, to: TO };
    for view in [clear_view, blocked_view] {
        assert!(!view.is_visible(TO));
        assert_eq!(
            view.move_unit_affordability(id, TO),
            Affordability::Unresolved
        );
        assert_eq!(view.move_unit_remaining(id, TO), None);
        assert!(view.allows(&command).unwrap());
    }
    blocked.validate(ACTOR, &command).unwrap();
    let rng = blocked.game.rng.clone();
    let outcome = blocked.execute(ACTOR, command).unwrap().movement.unwrap();
    assert_eq!(outcome.result, MovementResult::Stopped);
    assert_eq!(outcome.remaining, Some(Mp::ONE));
    assert_eq!(blocked.game.units.get(id).unwrap().plot, FROM);
    assert_eq!(blocked.game.rng, rng);
}

#[test]
fn facility_landing_waives_the_shore_surcharge_for_ordinary_units() {
    for (kind, price, remainder) in [
        (UnitKind::Redcoat, Mp::ONE, Mp::ZERO),
        (UnitKind::Warrior, Mp::ONE, Mp::ZERO),
    ] {
        let (mut sim, id) = landing(kind, Mp::ONE);
        let settler = unit(
            &mut sim,
            UnitKind::Settler,
            PlotId(2),
            ACTOR,
            Mp::from_whole(2),
        );
        sim.execute(
            ACTOR,
            Command::FoundCity {
                settler,
                name: "Port".into(),
            },
        )
        .unwrap();
        let city = sim.game.players.get(ACTOR).unwrap().cities[0];
        let district = sim.game.districts.insert(c6_sim::model::District {
            city,
            kind: DistrictKind::Harbor,
            plot: TO,
            construction: c6_sim::production::ConstructionStatus::Complete,
            ..Default::default()
        });
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .push(district);
        sim.game.board.get_mut(TO).unwrap().district = Some(district);
        check_step(&mut sim, id, price, remainder);
    }
}

#[test]
fn stock_redcoat_embarkation_and_escort_disembarkation_pay_their_directional_prices() {
    let (mut sim, id) = landing(UnitKind::Redcoat, Mp::from_quarters(3));
    sim.game.board.get_mut(FROM).unwrap().terrain = Terrain::Grassland;
    sim.game.board.get_mut(TO).unwrap().terrain = Terrain::Coast;
    sim.game.units.get_mut(id).unwrap().embarked = false;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let command = Command::MoveUnit { unit: id, to: TO };
    assert_eq!(
        query::movement_cost(&sim.rules, &sim.game, id, TO).unwrap(),
        Mp::from_whole(3)
    );
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
    assert!(sim.execute(ACTOR, command.clone()).is_err());
    assert_eq!(
        sim.game.units.get(id).unwrap().movement,
        Mp::from_quarters(3)
    );
    assert!(!sim.game.units.get(id).unwrap().embarked);
    sim.game.units.get_mut(id).unwrap().movement = Mp::from_whole(2);
    sim.execute(ACTOR, command).unwrap();
    assert!(sim.game.units.get(id).unwrap().embarked);
    assert_eq!(sim.game.units.get(id).unwrap().movement, Mp::ZERO);

    for initiator_is_peer in [false, true] {
        let (mut sim, id) = landing(UnitKind::Redcoat, Mp::from_quarters(7));
        std::sync::Arc::make_mut(&mut sim.rules)
            .units
            .get_mut(UnitKind::Builder)
            .unwrap()
            .free_disembark = true;
        let peer = unit(
            &mut sim,
            UnitKind::Builder,
            FROM,
            ACTOR,
            Mp::from_quarters(7),
        );
        tactics::apply(
            &sim.rules,
            &mut sim.game,
            ACTOR,
            tactics::Command::LinkEscort {
                military: id,
                civilian: peer,
            },
        );
        check_step(
            &mut sim,
            if initiator_is_peer { peer } else { id },
            Mp::ONE,
            Mp::from_quarters(3),
        );
        for member in [id, peer] {
            let unit = sim.game.units.get(member).unwrap();
            assert_eq!((unit.plot, unit.movement), (TO, Mp::from_quarters(3)));
        }
    }
}

#[test]
fn civilization_discounts_remain_symmetric() {
    for (civilization, leader, kind, price) in [
        (
            CivilizationKind::Norway,
            LeaderKind::HaraldHardrada,
            UnitKind::Warrior,
            Mp::ONE,
        ),
        (
            CivilizationKind::Phoenicia,
            LeaderKind::Dido,
            UnitKind::Settler,
            Mp::ONE,
        ),
        (
            CivilizationKind::Indonesia,
            LeaderKind::Gitarja,
            UnitKind::Missionary,
            Mp::ZERO,
        ),
    ] {
        let (mut sim, id) = landing(kind, Mp::from_whole(2));
        let player = sim.game.players.get_mut(ACTOR).unwrap();
        player.civilization = Some(PlayerCivilization::Major(civilization));
        player.leader = Some(leader);
        assert_eq!(
            query::movement_cost(&sim.rules, &sim.game, id, TO).unwrap(),
            price
        );
        sim.game.board.get_mut(FROM).unwrap().terrain = Terrain::Grassland;
        sim.game.board.get_mut(TO).unwrap().terrain = Terrain::Coast;
        assert_eq!(
            query::movement_cost(&sim.rules, &sim.game, id, TO).unwrap(),
            price
        );
    }
}
