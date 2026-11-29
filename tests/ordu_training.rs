//! Public-rule Ordu scenarios in the approximate simulator; no native parity claim.
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::ResourceKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    civilization::{self},
    engine::{self, Command, Currency, Simulator},
    hex::Board,
    ids::*,
    model::*,
    production::{self, ConstructionStatus},
    query,
    rules::Ruleset,
    setup::{self, GameConfig},
    systems::SystemCommand,
    tactics,
};
use std::sync::Arc;

fn fixture() -> (Simulator, CityId, DistrictId) {
    let rules = Ruleset::stock();
    let mut g = setup::new_game_with_roster(
        &rules,
        GameConfig {
            width: 12,
            height: 12,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
        &[
            civilization::CivilizationSelection {
                civilization: CivilizationKind::Mongolia,
                leader: LeaderKind::GenghisKhan,
            },
            civilization::CivilizationSelection {
                civilization: CivilizationKind::Rome,
                leader: LeaderKind::Trajan,
            },
        ],
    )
    .unwrap();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    g.board = Board::new(
        12,
        12,
        false,
        Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        },
    );
    g.units = Default::default();
    g.systems.geography = Default::default();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
    }
    let actor = PlayerId(0);
    let plot = PlotId(65);
    let city = g.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        population: 6,
        hp: 200,
        loyalty: 100,
        ..Default::default()
    });
    let center = g.districts.insert(District {
        city,
        plot,
        kind: DistrictKind::CityCenter,
        ..Default::default()
    });
    let territory: std::collections::BTreeSet<_> = (0..g.board.plots.len())
        .map(|p| PlotId(p as u32))
        .filter(|p| g.board.distance(plot, *p).is_some_and(|d| d <= 3))
        .collect();
    for id in &territory {
        g.board.get_mut(*id).unwrap().owner = Some(actor);
    }
    g.board.get_mut(plot).unwrap().city = Some(city);
    g.board.get_mut(plot).unwrap().district = Some(center);
    let c = g.cities.get_mut(city).unwrap();
    c.territory = territory;
    c.districts.push(center);
    let p = g.players.get_mut(actor).unwrap();
    p.cities.push(city);
    p.capital = Some(city);
    p.gold.set_cents(10_000_000);
    p.technologies.extend([
        TechnologyId::AnimalHusbandry,
        TechnologyId::BronzeWorking,
        TechnologyId::HorsebackRiding,
    ]);
    p.resources.insert(ResourceKind::Horses, 1000);
    p.visible.extend((0..144).map(PlotId));
    p.discovered.extend((0..144).map(PlotId));
    c6_sim::visibility::refresh_visibility(&rules, &mut g);
    let mut sim = Simulator::new(Arc::new(rules), g).unwrap();
    let visible = &sim.game.players.get(actor).unwrap().visible;
    let site = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|p| {
            visible.contains(p)
                && sim
                    .game
                    .board
                    .neighbors(*p)
                    .iter()
                    .all(|p| visible.contains(p))
                && query::can_place_district(
                    &sim.rules,
                    &sim.game,
                    city,
                    *p,
                    DistrictKind::Encampment,
                )
                .is_ok()
        })
        .unwrap();
    build(
        &mut sim,
        city,
        Production::District {
            kind: DistrictKind::Encampment,
            plot: site,
            layout: Default::default(),
        },
    );
    let district = sim.game.board.get(site).unwrap().district.unwrap();
    build(&mut sim, city, Production::Building(BuildingKind::Ordu));
    (sim, city, district)
}
fn build(sim: &mut Simulator, city: CityId, item: Production) {
    sim.execute(
        PlayerId(0),
        Command::SetProduction {
            city,
            production: item,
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
}
fn train(sim: &mut Simulator, city: CityId, kind: UnitKind, purchase: bool) -> UnitId {
    let old: std::collections::BTreeSet<_> = sim.game.units.ids().collect();
    if purchase {
        sim.execute(
            PlayerId(0),
            Command::Purchase {
                city,
                item: Production::Unit(kind.into()),
                currency: Currency::Gold,
            },
        )
        .unwrap();
    } else {
        build(sim, city, Production::Unit(kind.into()));
    }
    sim.game.units.ids().find(|id| !old.contains(id)).unwrap()
}
fn movement(sim: &Simulator, id: UnitId) -> c6_sim::MovementPoints {
    query::unit_stats(&sim.rules, &sim.game, id)
        .unwrap()
        .movement
}
#[test]
fn constructed_ordu_inherits_stable_and_gates_replacement() {
    let (sim, city, district) = fixture();
    let r = &sim.rules;
    let d = &r.buildings[BuildingKind::Ordu];
    let b = &r.buildings[BuildingKind::Stable];
    assert_eq!(
        (d.cost, d.gold_cost, d.maintenance, d.housing, d.amenities),
        (b.cost, b.gold_cost, b.maintenance, b.housing, b.amenities)
    );
    assert_eq!(d.yields, b.yields);
    assert_eq!(d.great_people_points, b.great_people_points);
    assert_eq!(
        d.great_people_points,
        vec![(c6_sim::culture::Class::General, 100)]
    );
    assert_eq!(
        c6_sim::city_economy::specialist_slots(r, &sim.game, district),
        1
    );
    assert_eq!(
        c6_sim::culture::city_great_people_points(r, &sim.game, city)
            [&c6_sim::culture::Class::General],
        200
    );
    assert_eq!(
        c6_sim::ordinary_content::resource_stockpile_capacity(r, &sim.game, PlayerId(0)),
        60
    );
    let p = sim.game.players.get(PlayerId(0)).unwrap();
    assert!(!civilization::building_available(
        r,
        p,
        BuildingKind::Stable
    ));
    assert!(civilization::building_available(r, p, BuildingKind::Ordu));
    let other = sim.game.players.get(PlayerId(1)).unwrap();
    assert!(!civilization::building_available(
        r,
        other,
        BuildingKind::Ordu
    ));
    assert!(civilization::building_available(
        r,
        other,
        BuildingKind::Stable
    ));
    assert!(
        query::can_produce(
            r,
            &sim.game,
            city,
            &Production::Building(BuildingKind::Barracks)
        )
        .is_err()
    );
    assert!(
        query::can_produce(
            r,
            &sim.game,
            city,
            &Production::Building(BuildingKind::Armory)
        )
        .is_err()
    ); // technology still locked
}
#[test]
fn production_and_purchase_record_permanent_instruction_on_cavalry_only() {
    for purchased in [false, true] {
        for (kind, bonus, xp) in [
            (UnitKind::Horseman, 1, 25),
            (UnitKind::HeavyChariot, 1, 25),
            (UnitKind::Keshig, 1, 25),
            (UnitKind::Catapult, 0, 25),
            (UnitKind::Archer, 0, 0),
        ] {
            let (mut sim, city, _) = fixture();
            sim.game
                .players
                .get_mut(PlayerId(0))
                .unwrap()
                .technologies
                .extend([
                    TechnologyId::Archery,
                    TechnologyId::Wheel,
                    TechnologyId::Engineering,
                    TechnologyId::Stirrups,
                ]);
            let id = train(&mut sim, city, kind, purchased);
            let definition = &sim.rules.units[kind];
            let stats = query::unit_stats(&sim.rules, &sim.game, id).unwrap();
            let mongol_horde_strength = match kind {
                UnitKind::Horseman | UnitKind::HeavyChariot => 3,
                _ => 0,
            };
            assert_eq!(
                stats.melee,
                definition.melee + mongol_horde_strength,
                "{kind}"
            );
            let u = sim.game.units.get(id).unwrap();
            assert_eq!(
                (u.training_movement_bonus(), u.training_experience_bonus()),
                (bonus, xp),
                "{kind} purchase={purchased}"
            );
            assert_eq!(
                movement(&sim, id),
                c6_sim::MovementPoints::from_whole(sim.rules.units[kind].movement + bonus)
            );
            // This fixture deploys onto flat Grassland. Conditional chariot
            // readiness adds to the initial budget, not permanent Ordu stats.
            let start_bonus = i32::from(kind == UnitKind::HeavyChariot);
            let initial = movement(&sim, id).with_whole_bonus(start_bonus);
            let remaining = if purchased {
                c6_sim::MovementPoints::ZERO
            } else {
                initial
            };
            assert_eq!(u.movement, remaining, "{kind} purchase={purchased}");
            assert_eq!(u.movement_start, Some(initial));
        }
    }
}
#[test]
fn ordu_pillage_distinguishes_new_movement_and_experience_instruction() {
    let (mut sim, city, district) = fixture();
    let id = train(&mut sim, city, UnitKind::Horseman, false);
    let allowance = movement(&sim, id);
    for (district_pillaged, building_pillaged, construction, xp) in [
        (true, false, ConstructionStatus::Complete, 25),
        (false, true, ConstructionStatus::Complete, 0),
        (false, false, ConstructionStatus::Placed, 0),
    ] {
        let d = sim.game.districts.get_mut(district).unwrap();
        d.pillaged = district_pillaged;
        d.construction = construction;
        d.buildings
            .set_pillaged(BuildingKind::Ordu, building_pillaged);
        assert_eq!(
            tactics::training_movement_bonus(&sim.rules, &sim.game, city, UnitKind::Horseman),
            0
        );
        assert_eq!(
            tactics::training_experience_percent(&sim.rules, &sim.game, city, UnitKind::Horseman),
            xp
        );
        assert_eq!(movement(&sim, id), allowance);
    }
    let d = sim.game.districts.get_mut(district).unwrap();
    d.construction = ConstructionStatus::Complete;
    d.buildings.set_pillaged(BuildingKind::Ordu, false);
    engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(1)).unwrap();
    assert!(
        sim.game
            .districts
            .get(district)
            .unwrap()
            .buildings
            .is_unpillaged(BuildingKind::Stable)
    );
    assert_eq!(
        tactics::training_movement_bonus(&sim.rules, &sim.game, city, UnitKind::Horseman),
        0
    );
    assert_eq!(movement(&sim, id), allowance);
    engine::transfer_unit(&sim.rules, &mut sim.game, id, PlayerId(1)).unwrap();
    assert_eq!(sim.game.units.get(id).unwrap().training_movement_bonus(), 1);
    assert_eq!(movement(&sim, id), allowance);
}
#[test]
fn free_grants_do_not_receive_city_instruction() {
    let (mut sim, city, _) = fixture();
    let mut rules = (*sim.rules).clone();
    rules.wonders.insert(
        WonderKind::Oracle,
        c6_sim::rules::WonderDef {
            grants: vec![c6_sim::ordinary_content::WonderGrant::Unit(
                UnitKind::Horseman,
                1,
            )],
            ..Default::default()
        },
    );
    let plot = sim.game.cities.get(city).unwrap().plot;
    let before = serde_json::to_string(&sim.game.rng).unwrap();
    c6_sim::ordinary_content::on_event(
        &rules,
        &mut sim.game,
        &engine::GameEvent::ProductionCompleted {
            actor: PlayerId(0),
            city,
            item: Production::Wonder {
                kind: WonderKind::Oracle,
                plot,
                layout: Default::default(),
            },
            source: engine::ProductionSource::Grant,
            plaza_legacy_resolved: false,
        },
    );
    let (_, u) = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.kind == UnitKind::Horseman)
        .unwrap();
    assert_eq!(
        (u.training_movement_bonus(), u.training_experience_bonus()),
        (0, 0)
    );
    assert_eq!(before, serde_json::to_string(&sim.game.rng).unwrap());
}

#[test]
fn instruction_is_not_retroactive_and_formation_inherits_consumed_gift() {
    let (mut sim, city, district) = fixture();
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Ordu, true);
    let first = train(&mut sim, city, UnitKind::Horseman, false);
    assert_eq!(
        sim.game.units.get(first).unwrap().training_movement_bonus(),
        0
    );
    sim.game
        .districts
        .get_mut(district)
        .unwrap()
        .buildings
        .set_pillaged(BuildingKind::Ordu, false);
    assert_eq!(
        sim.game.units.get(first).unwrap().training_movement_bonus(),
        0
    );
    let second = train(&mut sim, city, UnitKind::Horseman, true);
    let plot = sim.game.cities.get(city).unwrap().plot;
    sim.game.units.get_mut(first).unwrap().plot = plot;
    sim.game.units.get_mut(second).unwrap().plot = sim.game.board.neighbors(plot)[0];
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .civics
        .insert(CivicId::Nationalism);
    configuration_fixture::repair(&mut sim, PlayerId(0));
    sim.execute(
        PlayerId(0),
        Command::System(SystemCommand::Tactics(tactics::Command::FormFormation {
            unit: first,
            other: second,
        })),
    )
    .unwrap();
    assert_eq!(
        sim.game.units.get(first).unwrap().training_movement_bonus(),
        1
    );
    assert_eq!(
        sim.game
            .units
            .get(first)
            .unwrap()
            .training_experience_bonus(),
        25
    );
}
