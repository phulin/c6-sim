use super::*;
use crate::model::{BuildingKind, ProjectKind};
use crate::model::DistrictKind;
use crate::{
    Command, Simulator,
    city_economy::HappinessLevel,
    ids::{CityId, PlayerId, PlotId, UnitId},
    lifecycle::{self, UnitTransfer},
    model::{District, Terrain, Unit, UnitFormation, UnitOrder},
    production,
    production_rules::adapter::{unit_production_breakdown, unit_production_rate},
    query,
    setup::{GameConfig, GameDifficulty, new_game},
    tactics::RepairTarget,
    yields::Yields,
};
use std::sync::Arc;

fn fixture(mut rules: Ruleset) -> (Simulator, PlayerId, CityId) {
    rules
        .districts
        .get_mut(DistrictKind::CityCenter)
        .unwrap()
        .base_yields
        .production = 2;
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 1,
            city_state_pool: Some(vec!["preslav".into()]),
            barbarians: false,
            difficulty: Some(GameDifficulty::Deity),
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let major = sim.game.active_player;
    let (owner, _) = sim
        .game
        .players
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::CityState)
        .unwrap();
    sim.game.active_player = owner;
    let (settler, name) = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| (option.settler, option.suggested_name))
        .unwrap();
    sim.execute(owner, Command::FoundCity { settler, name })
        .unwrap();
    let city = sim.game.players.get(owner).unwrap().capital.unwrap();
    sim.game.active_player = major;
    let state = sim.game.cities.get_mut(city).unwrap();
    state.amenities_bonus = -1;
    for &plot in &state.territory {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Desert;
        tile.hills = false;
        tile.feature = None;
        tile.resource = None;
        tile.improvement = None;
    }
    (sim, owner, city)
}

fn next_activation(sim: &mut Simulator, owner: PlayerId) {
    for _ in 0..sim.game.players.len() {
        let actor = sim.game.active_player;
        sim.execute(actor, Command::EndTurn).unwrap();
        if sim.game.active_player == owner {
            return;
        }
    }
    panic!("City-State did not reach its next activation");
}

fn credit_in_one_activation(
    sim: &mut Simulator,
    owner: PlayerId,
    city: CityId,
    item: Production,
) -> i64 {
    production::select(&sim.rules, &mut sim.game, city, item.clone()).unwrap();
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .production_bank
        .overflow = Default::default();
    next_activation(sim, owner);
    sim.game
        .cities
        .get(city)
        .unwrap()
        .production_bank
        .investment(&item)
        .unwrap()
        .invested
        .raw_q8()
}

#[test]
fn city_state_production_credits_signed_q8_city_work_before_the_item_factor() {
    let (mut sim, owner, city) = fixture(Ruleset::stock());
    let city_rate = |sim: &Simulator| {
        query::city_yield_facts(&sim.rules, &sim.game, city)
            .unwrap()
            .build_production
            .generic
            .raw_q8()
    };
    let rate_modifier = |production| Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::YieldPercent(Yields {
            production,
            ..Yields::ZERO
        }),
    };
    // The city has 3.02 Production (773 Q8). Truncating its signed -50%
    // adjustment produces 387 Q8. Deity's major AI rate does not apply here.
    assert_eq!(city_rate(&sim), 387);

    sim.game.cities.get_mut(city).unwrap().amenities_bonus = -2;
    assert_eq!(
        query::happiness(&sim.rules, &sim.game, city),
        HappinessLevel::Displeased
    );
    // Displeased adds -10 percentage points. The city subtracts 463 Q8
    // before applying the item rate to its remaining 310 Q8.
    assert_eq!(city_rate(&sim), 310);
    assert_eq!(
        credit_in_one_activation(
            &mut sim,
            owner,
            city,
            Production::Unit(UnitKind::Slinger.into())
        ),
        930
    );
    assert_eq!(
        credit_in_one_activation(
            &mut sim,
            owner,
            city,
            Production::Building(BuildingKind::Monument)
        ),
        310
    );
    let plot = sim.game.cities.get(city).unwrap().plot;
    let combat_units = sim.game.players.get(owner).unwrap().units.len();
    for _ in combat_units..10 {
        add_unit(&mut sim, owner, plot, UnitKind::Warrior);
    }
    assert_eq!(
        credit_in_one_activation(
            &mut sim,
            owner,
            city,
            Production::Unit(UnitKind::Warrior.into())
        ),
        310
    );

    let add_modifier = |sim: &mut Simulator, modifier| {
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .modifiers
            .push(modifier);
    };
    add_modifier(&mut sim, rate_modifier(20));
    // The general +20% joins the -50% and -10% adjustments in the same sum.
    assert_eq!(city_rate(&sim), 464);
    add_modifier(
        &mut sim,
        Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::FlatYields(Yields {
                production: -604,
                ..Yields::ZERO
            }),
        },
    );
    assert_eq!(city_rate(&sim), -464);
    sim.game.cities.get_mut(city).unwrap().modifiers.pop();
    add_modifier(&mut sim, rate_modifier(-65));
    assert_eq!(city_rate(&sim), 0);
}

fn add_unit(sim: &mut Simulator, owner: PlayerId, plot: PlotId, kind: UnitKind) -> UnitId {
    lifecycle::insert_unit(
        &mut sim.game,
        Unit {
            owner,
            plot,
            kind,
            hp: 100,
            ..Unit::default()
        },
    )
}

#[test]
fn city_state_military_production_counts_effective_combat_units_once_under_current_ownership() {
    let mut rules = Ruleset::stock();
    for kind in [UnitKind::Slinger, UnitKind::Catapult, UnitKind::Scout] {
        rules.units.get_mut(kind).unwrap().melee = 0;
    }
    let (mut sim, owner, city) = fixture(rules);
    let plot = sim.game.cities.get(city).unwrap().plot;
    for unit in sim.game.players.get(owner).unwrap().units.clone() {
        lifecycle::remove_unit(&sim.rules, &mut sim.game, unit);
    }
    let corps = add_unit(&mut sim, owner, plot, UnitKind::Warrior);
    sim.game
        .systems
        .tactics
        .units
        .entry(corps)
        .or_default()
        .formation = 2;
    let army = add_unit(&mut sim, owner, plot, UnitKind::Warrior);
    sim.game
        .systems
        .tactics
        .units
        .entry(army)
        .or_default()
        .formation = 3;
    for kind in [
        UnitKind::Warrior,
        UnitKind::Warrior,
        UnitKind::Warrior,
        UnitKind::Warrior,
        UnitKind::Slinger,
        UnitKind::Catapult,
    ] {
        add_unit(&mut sim, owner, plot, kind);
    }
    lifecycle::insert_unplaced_unit(
        &mut sim.game,
        owner,
        &UnitOrder::new(UnitKind::Warrior, UnitFormation::ArmyOrArmada),
    );
    let scout = add_unit(&mut sim, owner, plot, UnitKind::Scout);
    let ram = add_unit(&mut sim, owner, plot, UnitKind::BatteringRam);
    sim.game.units.get_mut(ram).unwrap().embarked = true;
    add_unit(&mut sim, owner, plot, UnitKind::Apostle);
    add_unit(&mut sim, owner, plot, UnitKind::Settler);

    let quote =
        |sim: &Simulator, unit| unit_production_rate(&sim.rules, &sim.game, city, unit, 150);
    assert_eq!(quote(&sim, UnitKind::Warrior), 450);
    assert_eq!(quote(&sim, UnitKind::BatteringRam), 450);
    assert_eq!(quote(&sim, UnitKind::Builder), 450);
    assert_eq!(quote(&sim, UnitKind::Settler), 150);
    assert_eq!(quote(&sim, UnitKind::Apostle), 150);
    let rate =
        unit_production_breakdown(&sim.rules, &sim.game, city, UnitKind::Warrior, 150).unwrap();
    assert_eq!(
        rate.contributions[0].source,
        ProductionRuleSource::CityStateLeader
    );

    // A zero-strength land unit can count when it uses Ancient era embarked defense.
    sim.game.units.get_mut(scout).unwrap().embarked = true;
    assert_eq!(quote(&sim, UnitKind::Warrior), 150);
    assert_eq!(quote(&sim, UnitKind::BatteringRam), 150);
    assert_eq!(quote(&sim, UnitKind::Builder), 450);

    // Delayed-death records retain the old unit and its strengths.
    lifecycle::remove_unit_with_delayed_owner_slot(&sim.rules, &mut sim.game, scout);
    assert!(
        sim.game
            .units
            .owner_roster(owner)
            .any(|(unit, record)| unit == scout && record.held().is_some())
    );
    assert_eq!(quote(&sim, UnitKind::Warrior), 450);

    let levied = add_unit(&mut sim, owner, plot, UnitKind::Warrior);
    assert_eq!(quote(&sim, UnitKind::Warrior), 150);
    let major = sim.game.active_player;
    lifecycle::transfer_unit(&sim.rules, &mut sim.game, levied, major, UnitTransfer::Levy).unwrap();
    assert_eq!(quote(&sim, UnitKind::Warrior), 450);
}

#[test]
fn city_state_production_selects_exact_buildings_districts_and_repairs() {
    let (mut sim, owner, city) = fixture(Ruleset::stock());
    let plot = sim.game.cities.get(city).unwrap().plot;
    let district_item = |kind: DistrictKind| Production::District {
        kind,
        plot,
        layout: Default::default(),
    };
    let quote = |sim: &mut Simulator, item: Production| {
        sim.game.cities.get_mut(city).unwrap().production = Some(item);
        query::production_yield(&sim.rules, &sim.game, city, 150)
    };
    let categories = [
        (CityStateCategory::Cultural, DistrictKind::TheaterSquare),
        (CityStateCategory::Industrial, DistrictKind::IndustrialZone),
        (CityStateCategory::Militaristic, DistrictKind::Encampment),
        (CityStateCategory::Religious, DistrictKind::HolySite),
        (CityStateCategory::Scientific, DistrictKind::Campus),
        (CityStateCategory::Trade, DistrictKind::CommercialHub),
    ];
    for (category, favored) in categories {
        sim.game
            .systems
            .diplomacy
            .city_states
            .get_mut(&owner)
            .unwrap()
            .category = category;
        for (_, district) in categories {
            assert_eq!(
                quote(&mut sim, district_item(district)),
                if favored == district { 900 } else { 150 }
            );
        }
        assert_eq!(quote(&mut sim, district_item(DistrictKind::Harbor)), 900);
        assert_eq!(quote(&mut sim, district_item(DistrictKind::Cothon)), 150);
    }
    for wall in [
        BuildingKind::AncientWalls,
        BuildingKind::MedievalWalls,
        BuildingKind::RenaissanceWalls,
    ] {
        assert_eq!(quote(&mut sim, Production::Building(wall)), 450);
    }
    assert_eq!(
        quote(&mut sim, Production::Building(BuildingKind::Lighthouse)),
        150
    );
    let center = sim.game.cities.get(city).unwrap().districts[0];
    assert_eq!(
        quote(
            &mut sim,
            Production::Repair(RepairTarget::Building {
                district: center,
                building: BuildingKind::AncientWalls
            })
        ),
        450
    );
    assert_eq!(
        quote(
            &mut sim,
            Production::Project(ProjectKind::RepairOuterDefenses)
        ),
        150
    );

    sim.game.cities.get_mut(city).unwrap().production = None;
    let coast = sim.game.board.neighbors(plot)[0];
    sim.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    let harbor = sim.game.insert_district(District {
        city,
        kind: DistrictKind::Harbor,
        plot: coast,
        pillaged: true,
        ..District::default()
    });
    sim.game.board.get_mut(coast).unwrap().district = Some(harbor);
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(harbor);
    let repair = Production::Repair(RepairTarget::District(harbor));
    assert_eq!(quote(&mut sim, repair.clone()), 900);
    sim.game.cities.get_mut(city).unwrap().production = None;
    let base = query::city_yield_facts(&sim.rules, &sim.game, city)
        .unwrap()
        .build_production
        .generic
        .raw_q8();
    assert_eq!(
        credit_in_one_activation(&mut sim, owner, city, repair),
        base * 6
    );
}

#[test]
fn default_city_state_production_is_scoped_to_city_states() {
    let (mut sim, owner, city) = fixture(Ruleset::stock());
    assert_eq!(
        unit_production_rate(&sim.rules, &sim.game, city, UnitKind::Builder, 150),
        450
    );
    sim.game.cities.get_mut(city).unwrap().production =
        Some(Production::Building(BuildingKind::AncientWalls));
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, 150),
        450
    );
    for kind in [
        PlayerKind::Major,
        PlayerKind::FreeCities,
        PlayerKind::Barbarian,
    ] {
        sim.game.players.get_mut(owner).unwrap().kind = kind;
        assert_eq!(
            unit_production_rate(&sim.rules, &sim.game, city, UnitKind::Builder, 150),
            150
        );
        assert_eq!(
            query::production_yield(&sim.rules, &sim.game, city, 150),
            150
        );
    }
}
