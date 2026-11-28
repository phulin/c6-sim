//! Public-description coverage for this independent approximate simulator.
use c6_sim::tactics::PromotionId;
use c6_sim::model::UnitKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    MovementPoints,
    engine::{Command, Simulator, transfer_city},
    ids::{CityId, DistrictId, PlayerId, PlotId, UnitId},
    model::{District, Production, Terrain, Unit},
    production::ConstructionStatus,
    query,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    unit_economy::UnitResourceCost,
};
use std::sync::Arc;

const OWNER: PlayerId = PlayerId(0);
const OTHER: PlayerId = PlayerId(1);

fn fixture() -> (Simulator, CityId, DistrictId, PlotId) {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator { rules, game };
    for owner in [OWNER, OTHER, PlayerId(2)] {
        sim.game.active_player = owner;
        let settler = sim
            .game
            .players
            .get(owner)
            .unwrap()
            .units
            .iter()
            .copied()
            .find(|id| sim.game.units.get(*id).unwrap().kind == UnitKind::Settler)
            .unwrap();
        sim.execute(
            owner,
            Command::FoundCity {
                settler,
                name: format!("City {}", owner.0),
            },
        )
        .unwrap();
        let city = sim.game.players.get(owner).unwrap().cities[0];
        sim.execute(
            owner,
            Command::SetProduction {
                city,
                production: Production::Unit(UnitKind::Scout.into()),
            },
        )
        .unwrap();
        let player = sim.game.players.get_mut(owner).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        player.units.clear();
        player.gold.set_cents(100_000);
    }
    sim.game.units = Default::default();
    sim.game.systems.environment.hazards.clear();
    sim.game.systems.geography = Default::default();
    sim.game.turn = 2;
    sim.game.active_player = OWNER;
    let city = sim.game.players.get(OWNER).unwrap().cities[0];
    let center = sim.game.cities.get(city).unwrap().plot;
    let neighbors = sim.game.board.neighbors(center);
    for plot in &neighbors {
        let tile = sim.game.board.get_mut(*plot).unwrap();
        tile.owner = Some(OWNER);
        tile.terrain = Terrain::Coast;
        vegetation_fixture::clear_feature(tile);
        tile.resource = None;
        tile.hills = false;
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(*plot);
    }
    let district = sim.game.districts.insert(District {
        city,
        kind: DistrictKind::Cothon,
        plot: neighbors[0],
        ..Default::default()
    });
    let city_state = sim.game.cities.get_mut(city).unwrap();
    city_state.districts.push(district);
    city_state.naval_access = Some(true);
    sim.game.board.get_mut(neighbors[0]).unwrap().district = Some(district);
    (sim, city, district, neighbors[1])
}

fn unit(sim: &mut Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId, hp: i32) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp,
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    let movement = query::unit_stats(&sim.rules, &sim.game, id)
        .unwrap()
        .movement;
    sim.game.units.get_mut(id).unwrap().movement = movement;
    id
}

fn activate(sim: &mut Simulator, owner: PlayerId) {
    let round = sim.game.turn;
    loop {
        let actor = sim.game.active_player;
        sim.execute(actor, Command::EndTurn).unwrap();
        if sim.game.turn > round && sim.game.active_player == owner {
            break;
        }
    }
}

#[test]
fn rests_recover_fully_at_activation_and_cap_at_100() {
    for hp in [1, 45, 99, 100] {
        let (mut sim, _, _, plot) = fixture();
        let ship = unit(&mut sim, OWNER, UnitKind::Galley, plot, hp);
        sim.execute(OWNER, Command::EndTurn).unwrap();
        assert_eq!(sim.game.units.get(ship).unwrap().hp, hp);
        activate(&mut sim, OWNER);
        assert_eq!(sim.game.units.get(ship).unwrap().hp, 100);
    }
}

#[test]
fn spent_movement_and_attacks_need_rest_but_explicit_active_healing_survives() {
    for (movement, attacks, fortified, active, expected) in [
        (true, false, false, false, 40),
        (false, true, false, false, 40),
        (true, true, false, false, 40),
        // A stale stance cannot grant recovery after activity.
        (true, false, true, false, 40),
        (true, true, false, true, 100),
    ] {
        let (mut sim, _, _, plot) = fixture();
        let ship = unit(&mut sim, OWNER, UnitKind::Galley, plot, 40);
        let u = sim.game.units.get_mut(ship).unwrap();
        if movement {
            u.movement = MovementPoints::ZERO;
        }
        if attacks {
            u.attacks_remaining = 0;
        }
        u.activity = if attacks {
            c6_sim::model::UnitActivity::Attacked
        } else if movement {
            c6_sim::model::UnitActivity::Active
        } else {
            c6_sim::model::UnitActivity::Idle
        };
        u.fortified = fortified;
        if active {
            u.promotions.insert_id(PromotionId::DeckCrews);
        }
        activate(&mut sim, OWNER);
        assert_eq!(sim.game.units.get(ship).unwrap().hp, expected);
    }
}

#[test]
fn physical_city_borders_and_current_owner_control_recovery() {
    for scenario in 0..5 {
        let (mut sim, city, _, plot) = fixture();
        let ship = unit(&mut sim, OWNER, UnitKind::Galley, plot, 40);
        match scenario {
            0 => {
                sim.game
                    .cities
                    .get_mut(city)
                    .unwrap()
                    .territory
                    .remove(&plot);
            }
            1 => {
                sim.game.board.get_mut(plot).unwrap().owner = None;
            }
            2 => {
                sim.game.board.get_mut(plot).unwrap().owner = Some(OTHER);
                sim.game.diplomacy.relation_mut(OWNER, OTHER).alliance = true;
            }
            3 => {
                let other_city = sim.game.players.get(OTHER).unwrap().cities[0];
                sim.game
                    .cities
                    .get_mut(city)
                    .unwrap()
                    .territory
                    .remove(&plot);
                sim.game
                    .cities
                    .get_mut(other_city)
                    .unwrap()
                    .territory
                    .insert(plot);
            }
            _ => {
                transfer_city(&sim.rules, &mut sim.game, city, OTHER).unwrap();
                c6_sim::production::select(
                    &sim.rules,
                    &mut sim.game,
                    city,
                    Production::Unit(UnitKind::Scout.into()),
                )
                .unwrap();
                sim.game
                    .players
                    .get_mut(OWNER)
                    .unwrap()
                    .units
                    .retain(|id| *id != ship);
                sim.game.players.get_mut(OTHER).unwrap().units.push(ship);
                sim.game.units.get_mut(ship).unwrap().owner = OTHER;
            }
        }
        let actor = sim.game.units.get(ship).unwrap().owner;
        activate(&mut sim, actor);
        assert_eq!(
            sim.game.units.get(ship).unwrap().hp,
            match scenario {
                0 | 3 | 4 => 60,
                _ => 40,
            },
            "scenario {scenario}"
        );
    }
}

#[test]
fn pillage_incomplete_district_missing_definition_and_removed_capability_disable_bonus() {
    for scenario in 0..5 {
        let (mut sim, city, district, plot) = fixture();
        let ship = unit(&mut sim, OWNER, UnitKind::Galley, plot, 40);
        match scenario {
            0 => sim.game.districts.get_mut(district).unwrap().pillaged = true,
            1 => {
                sim.game.districts.get_mut(district).unwrap().construction =
                    ConstructionStatus::Placed
            }
            2 => {
                Arc::make_mut(&mut sim.rules)
                    .districts
                    .remove(DistrictKind::Cothon);
                // An absent still-declared definition is unsupported at the
                // automatic round boundary, rather than a successful turn.
                let last = sim
                    .game
                    .players
                    .iter()
                    .filter(|(_, p)| p.alive)
                    .map(|(id, _)| id)
                    .last()
                    .unwrap();
                sim.game.active_player = last;
                let before = serde_json::to_value(&sim.game).unwrap();
                assert!(sim.execute(last, Command::EndTurn).is_err());
                assert_eq!(serde_json::to_value(&sim.game).unwrap(), before);
                assert_eq!(sim.game.units.get(ship).unwrap().hp, 40);
                continue;
            }
            3 => {
                Arc::make_mut(&mut sim.rules)
                    .districts
                    .get_mut(DistrictKind::Cothon)
                    .unwrap()
                    .naval_full_heal = false
            }
            _ => {
                let removed = sim.game.districts.remove(district).unwrap();
                sim.game
                    .cities
                    .get_mut(city)
                    .unwrap()
                    .districts
                    .retain(|id| *id != district);
                sim.game.board.get_mut(removed.plot).unwrap().district = None;
            }
        }
        activate(&mut sim, OWNER);
        assert_eq!(sim.game.units.get(ship).unwrap().hp, 60);
    }
}

#[test]
fn custom_installed_capability_works_without_identity_and_land_does_not_receive_it() {
    let (mut sim, _, district, plot) = fixture();
    let def = sim.rules.districts[DistrictKind::Cothon].clone();
    Arc::make_mut(&mut sim.rules)
        .districts
        .insert(DistrictKind::Harbor, def);
    sim.game.districts.get_mut(district).unwrap().kind = DistrictKind::Harbor;
    let ship = unit(&mut sim, OWNER, UnitKind::Galley, plot, 40);
    let land = unit(&mut sim, OWNER, UnitKind::Warrior, plot, 40);
    activate(&mut sim, OWNER);
    assert_eq!(sim.game.units.get(ship).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(land).unwrap().hp, 55);
}

#[test]
fn strategic_resource_recovery_uses_stock_before_next_upkeep() {
    for (stock, acquisition, upkeep, expected) in [
        (0, 1, 0, 40),
        (1, 1, 0, 100),
        (1, 1, 1, 100),
        (2, 1, 1, 100),
        (0, 0, 1, 100),
    ] {
        let (mut sim, _, _, plot) = fixture();
        Arc::make_mut(&mut sim.rules)
            .units
            .get_mut(UnitKind::Galley)
            .unwrap()
            .resource_cost = Some(UnitResourceCost {
            resource: ResourceKind::Oil,
            acquisition,
            upkeep,
        });
        sim.game
            .players
            .get_mut(OWNER)
            .unwrap()
            .resources
            .insert(ResourceKind::Oil, stock);
        let ship = unit(&mut sim, OWNER, UnitKind::Galley, plot, 40);
        activate(&mut sim, OWNER);
        assert_eq!(
            sim.game.units.get(ship).unwrap().hp,
            expected,
            "stock {stock}, acquisition {acquisition}, upkeep {upkeep}"
        );
    }
}

#[test]
fn snapshot_roundtrip_preserves_recovery_and_rng_deterministically() {
    let (mut sim, _, _, plot) = fixture();
    let ship = unit(&mut sim, OWNER, UnitKind::Galley, plot, 17);
    let before = sim.snapshot_json().unwrap();
    let rules: Ruleset =
        serde_json::from_str(&serde_json::to_string(&*sim.rules).unwrap()).unwrap();
    let mut replay = Simulator::from_snapshot_json(Arc::new(rules), &before).unwrap();
    assert_eq!(sim.snapshot_json().unwrap(), before);
    activate(&mut sim, OWNER);
    activate(&mut replay, OWNER);
    assert_eq!(sim.game.units.get(ship).unwrap().hp, 100);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        replay.snapshot_json().unwrap()
    );
}

#[test]
fn movement_and_attack_commands_do_not_receive_recovery_on_immediate_activation() {
    let (mut sim, city, _, plot) = fixture();
    let ship = unit(&mut sim, OWNER, UnitKind::Quadrireme, plot, 40);
    let destination = sim
        .game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| {
            *p != plot
                && sim.game.cities.get(city).unwrap().territory.contains(p)
                && sim.game.board.get(*p).unwrap().terrain == Terrain::Coast
                && sim.game.board.get(*p).unwrap().district.is_none()
        })
        .unwrap();
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        OWNER,
        Command::MoveUnit {
            unit: ship,
            to: destination,
        },
    )
    .unwrap();
    activate(&mut sim, OWNER);
    assert_eq!(sim.game.units.get(ship).unwrap().hp, 40);
    let target_plot = sim
        .game
        .board
        .neighbors(destination)
        .into_iter()
        .find(|p| *p != destination && sim.game.board.get(*p).unwrap().terrain == Terrain::Coast)
        .unwrap();
    let target = unit(&mut sim, OTHER, UnitKind::Galley, target_plot, 100);
    sim.game.diplomacy.relation_mut(OWNER, OTHER).at_war = true;
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        OWNER,
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Ranged,
            attacker: ship,
            target: c6_sim::engine::AttackTarget::Unit(target),
        },
    )
    .unwrap();
    activate(&mut sim, OWNER);
    assert_eq!(sim.game.units.get(ship).unwrap().hp, 40);
    activate(&mut sim, OWNER);
    assert_eq!(sim.game.units.get(ship).unwrap().hp, 100);
}
