use crate::model::UnitKind;
use super::*;
use crate::model::CivilizationKind;
use crate::model::DistrictKind;
use crate::model::LeaderKind;
use crate::model::PlayerCivilization;
use crate::{
    MovementPoints, Simulator,
    capital::CapitalIdentity,
    engine::{Command, city_attack_forecast},
    hex::Board,
    ids::{PlayerId, PlotId},
    model::{City, District, PlayerKind, Plot, Terrain, Unit},
    production::ConstructionStatus,
    setup::{GameConfig, new_game},
    tactics::PromotionId,
};
use std::sync::Arc;

const ATTACKER: PlayerId = PlayerId(0);
const DEFENDER: PlayerId = PlayerId(1);
const HOME: PlotId = PlotId(0);
const TARGET: PlotId = PlotId(22);
const FIXED_ROLL_SEED: u64 = 189;

struct Fixture {
    sim: Simulator,
    city: CityId,
    home: CityId,
}

impl Fixture {
    fn new() -> Self {
        let rules = Arc::new(Ruleset::stock());
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.active_player = ATTACKER;
        game.turn = 20;
        game.units = Default::default();
        game.board = Board::new(
            9,
            5,
            false,
            Plot {
                terrain: Terrain::Grassland,
                ..Plot::default()
            },
        );
        game.systems.tactics = Default::default();
        game.systems.geography = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.cities.clear();
            player.capital = None;
            player.capital_identity = None;
            player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
            player.leader = Some(LeaderKind::Trajan);
        }
        let home = add_city(&mut game, ATTACKER, HOME);
        let city = add_city(&mut game, DEFENDER, TARGET);
        game.systems.tactics.strongest_melee.insert(DEFENDER, 50);
        let actor = game.players.get_mut(ATTACKER).unwrap();
        actor.visible = (0..game.board.plots.len() as u32).map(PlotId).collect();
        actor.discovered = (0..game.board.plots.len() as u32).map(PlotId).collect();
        actor.known_plots = game
            .board
            .plots
            .iter()
            .enumerate()
            .map(|(index, plot)| (PlotId(index as u32), plot.clone()))
            .collect();
        game.diplomacy.relation_mut(ATTACKER, DEFENDER).at_war = true;
        game.rng.gameplay = crate::rng::Rng::stock_gameplay(FIXED_ROLL_SEED);
        Self {
            sim: Simulator { rules, game },
            city,
            home,
        }
    }

    fn add_attacker(&mut self, kind: UnitKind, hp: i32) -> UnitId {
        let origin = self.sim.game.board.neighbors(TARGET)[0];
        self.add_unit(ATTACKER, kind, origin, hp)
    }

    fn add_unit(&mut self, owner: PlayerId, kind: UnitKind, plot: PlotId, hp: i32) -> UnitId {
        let movement = MovementPoints::from_whole(self.sim.rules.units[kind].movement);
        crate::lifecycle::insert_unit(
            &mut self.sim.game,
            Unit {
                owner,
                kind,
                plot,
                hp,
                movement,
                movement_start: Some(movement),
                attacks_remaining: 1,
                ..Unit::default()
            },
        )
    }

    fn forecast(&self, unit: UnitId) -> CityAttackForecast {
        city_attack_forecast(&self.sim.rules, &self.sim.game, unit, self.city).unwrap()
    }

    fn execute_at_fixed_roll(&mut self, attacker: UnitId, mode: AttackMode) {
        let mut rng = self.sim.game.rng.clone();
        let draws = if mode == AttackMode::Melee { 3 } else { 1 };
        for _ in 0..draws {
            assert_eq!(tactics::roll_damage_base(&mut rng.gameplay), 30);
        }
        self.sim
            .execute(
                ATTACKER,
                Command::Attack {
                    attacker,
                    mode,
                    target: AttackTarget::City(self.city),
                },
            )
            .unwrap();
        assert_eq!(self.sim.game.rng, rng);
    }

    fn city_hp(&self) -> i32 {
        self.sim.game.cities.get(self.city).unwrap().hp
    }
}

fn add_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        hp: 200,
        population: 3,
        loyalty: 100,
        territory: [plot].into(),
        ..City::default()
    });
    let center = game.insert_district(District {
        city,
        plot,
        kind: DistrictKind::CityCenter,
        construction: ConstructionStatus::Complete,
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    game.players.get_mut(owner).unwrap().cities.push(city);
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.district = Some(center);
    tile.owner = Some(owner);
    city
}

#[test]
fn forecast_matches_fixed_roll_attacks_and_preserves_game() {
    for (kind, mode, expected_damage) in [
        (UnitKind::Warrior, AttackMode::Melee, 14),
        (UnitKind::Archer, AttackMode::Ranged, 9),
        (UnitKind::Catapult, AttackMode::Bombard, 25),
    ] {
        let mut fixture = Fixture::new();
        let unit = fixture.add_attacker(kind, 100);
        let before = serde_json::to_vec(&fixture.sim.game).unwrap();
        let forecast = fixture.forecast(unit);
        assert_eq!(serde_json::to_vec(&fixture.sim.game).unwrap(), before);
        assert_eq!(forecast.mode, mode);
        assert_eq!(forecast.target_damage, expected_damage, "{kind}");
        assert_eq!(forecast.reverse_strike_damage, 0);
        fixture.execute_at_fixed_roll(unit, mode);
        assert_eq!(forecast.target_damage, 200 - fixture.city_hp());
        let hp = fixture.sim.game.units.get(unit).unwrap().hp;
        assert_eq!(forecast.self_damage, 100 - hp);
    }
}

#[test]
fn forecast_uses_current_position_terrain_and_river_without_attack_admission() {
    let mut fixture = Fixture::new();
    let attacker = fixture.add_attacker(UnitKind::Warrior, 100);
    let origin = fixture.sim.game.units.get(attacker).unwrap().plot;
    Arc::make_mut(&mut fixture.sim.rules)
        .units
        .get_mut(UnitKind::Warrior)
        .unwrap()
        .melee = 40;
    fixture.sim.game.board.get_mut(TARGET).unwrap().hills = true;
    let hills = fixture.forecast(attacker);
    assert_eq!((hills.target_damage, hills.self_damage), (27, 34));

    fixture.sim.game.board.set_river(origin, TARGET, true);
    let across_river = fixture.forecast(attacker);
    assert_eq!(
        (across_river.target_damage, across_river.self_damage),
        (22, 41)
    );
    let mut moved = Simulator {
        rules: fixture.sim.rules.clone(),
        game: fixture.sim.game.clone(),
    };
    let unit = moved.game.units.relocate(attacker, HOME).unwrap();
    unit.movement = MovementPoints::ZERO;
    unit.attacks_remaining = 0;
    assert!(
        moved
            .validate(
                ATTACKER,
                &Command::Attack {
                    attacker,
                    mode: AttackMode::Melee,
                    target: AttackTarget::City(fixture.city),
                },
            )
            .is_err()
    );
    assert_eq!(
        city_attack_forecast(&moved.rules, &moved.game, attacker, fixture.city),
        Ok(hills)
    );

    fixture
        .sim
        .game
        .units
        .get_mut(attacker)
        .unwrap()
        .promotions
        .insert_id(PromotionId::UrbanWarfare);
    let promoted = fixture.forecast(attacker);
    assert_eq!((promoted.target_damage, promoted.self_damage), (32, 28));
    fixture.execute_at_fixed_roll(attacker, AttackMode::Melee);
    assert_eq!(200 - fixture.city_hp(), promoted.target_damage);
    assert_eq!(
        100 - fixture.sim.game.units.get(attacker).unwrap().hp,
        promoted.self_damage
    );
}

#[test]
fn mutual_lethal_tie_counts_raw_damage_before_the_protected_city_floor() {
    let mut fixture = Fixture::new();
    let attacker = fixture.add_attacker(UnitKind::Warrior, 20);
    Arc::make_mut(&mut fixture.sim.rules)
        .units
        .get_mut(UnitKind::Warrior)
        .unwrap()
        .melee = 26;
    fixture.add_unit(DEFENDER, UnitKind::Swordsman, TARGET, 20);
    let game = &mut fixture.sim.game;
    game.systems.tactics.strongest_melee.insert(DEFENDER, 31);
    game.players.get_mut(ATTACKER).unwrap().kind = PlayerKind::CityState;
    game.players.get_mut(DEFENDER).unwrap().capital_identity = Some(CapitalIdentity {
        first_founded_plot: TARGET,
        domination_city: fixture.city,
    });
    game.cities.get_mut(fixture.city).unwrap().hp = 20;

    let forecast = fixture.forecast(attacker);
    assert_eq!((forecast.target_damage, forecast.self_damage), (30, 19));
    fixture.execute_at_fixed_roll(attacker, AttackMode::Melee);
    assert_eq!(fixture.city_hp(), 1);
    assert_eq!(fixture.sim.game.units.get(attacker).unwrap().hp, 1);
}

#[test]
fn exhausted_garrison_negative_delta_is_compared_with_zero_outer_damage() {
    let mut fixture = Fixture::new();
    let attacker = fixture.add_attacker(UnitKind::Warrior, 1);
    fixture.add_unit(DEFENDER, UnitKind::Swordsman, TARGET, 100);
    fixture.sim.game.cities.get_mut(fixture.city).unwrap().hp = 0;
    let forecast = fixture.forecast(attacker);
    assert_eq!(forecast.target_damage, 0);
    assert!(forecast.self_damage > 1);
    fixture.execute_at_fixed_roll(attacker, AttackMode::Melee);
    assert_eq!(fixture.city_hp(), 1);
    assert!(!fixture.sim.game.units.contains(attacker));
}

#[test]
fn forecast_caps_each_hit_at_garrison_maximum_before_current_hp() {
    let mut fixture = Fixture::new();
    let unit = fixture.add_attacker(UnitKind::Catapult, 100);
    Arc::make_mut(&mut fixture.sim.rules)
        .units
        .get_mut(UnitKind::Catapult)
        .unwrap()
        .bombard = 200;
    fixture.sim.game.cities.get_mut(fixture.city).unwrap().hp = 17;

    let forecast = fixture.forecast(unit);
    assert_eq!(forecast.target_damage, 200);
    fixture.execute_at_fixed_roll(unit, AttackMode::Bombard);
    assert_eq!(fixture.city_hp(), 0);
}

#[test]
fn mode_ranking_is_strict_in_both_distance_channels() {
    for (melee, ranged, bombard, expected) in [
        (20, 25, 24, AttackMode::Ranged),
        (20, 24, 25, AttackMode::Bombard),
        (20, 20, 10, AttackMode::Melee),
        (20, 10, 20, AttackMode::Melee),
        (20, 25, 25, AttackMode::Melee),
        (25, 20, 20, AttackMode::Melee),
    ] {
        assert_eq!(
            forecast_mode(StockRawCombatStrengths {
                melee,
                ranged,
                bombard
            }),
            expected
        );
    }
}

#[test]
fn mode_ranking_includes_live_persistent_strength() {
    let mut fixture = Fixture::new();
    let unit = fixture.add_attacker(UnitKind::Nihang, 100);
    let definition = Arc::make_mut(&mut fixture.sim.rules)
        .units
        .get_mut(UnitKind::Nihang)
        .unwrap();
    definition.ranged = definition.melee + 15;
    definition.attack_modes.push(AttackMode::Ranged);
    assert_eq!(fixture.forecast(unit).mode, AttackMode::Ranged);
    let game = &mut fixture.sim.game;
    let plot = game.board.neighbors(HOME)[0];
    let training = game.insert_district(District {
        city: fixture.home,
        plot,
        kind: DistrictKind::Encampment,
        construction: ConstructionStatus::Complete,
        ..District::default()
    });
    let home = game.cities.get_mut(fixture.home).unwrap();
    home.districts.push(training);
    home.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(ATTACKER);
    tile.district = Some(training);
    game.districts
        .get_mut(training)
        .unwrap()
        .buildings
        .install(crate::model::BuildingKind::Barracks);
    assert_eq!(fixture.forecast(unit).mode, AttackMode::Melee);
}

#[test]
fn rejects_noncombat_attackers_and_walled_or_non_enemy_cities() {
    let mut fixture = Fixture::new();
    let noncombat = fixture.add_attacker(UnitKind::Builder, 100);
    let attacker = fixture.add_attacker(UnitKind::Warrior, 100);
    let sim = &mut fixture.sim;
    assert!(city_attack_forecast(&sim.rules, &sim.game, noncombat, fixture.city).is_err());
    assert!(city_attack_forecast(&sim.rules, &sim.game, attacker, fixture.home).is_err());

    let center = sim.game.cities.get(fixture.city).unwrap().districts[0];
    sim.game
        .districts
        .get_mut(center)
        .unwrap()
        .buildings
        .install(crate::model::BuildingKind::AncientWalls);
    sim.game
        .cities
        .get_mut(fixture.city)
        .unwrap()
        .outer_defense
        .damage = 100;
    assert_eq!(
        city_attack_forecast(&sim.rules, &sim.game, attacker, fixture.city),
        Err("City Assault attack forecast requires an unwalled City Center")
    );
}
