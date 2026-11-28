use crate::model::UnitKind;
use super::*;
use crate::model::DistrictKind;
use crate::{
    Command, Simulator,
    geography::map_regions::{Area, AreaId, MapRegion, MapRegionId, Partition},
    hex::Board,
    ids::{CityId, PlotId},
    model::{City, District, Plot, StandingOrder, UnitStore},
    npc::{
        city_state_assault::{self, AssaultStage},
        city_state_assault_evaluation::{AssaultCandidate, AssaultDefinition},
    },
    policy::{Policy, RandomPolicy},
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

const ENEMY: PlayerId = PlayerId(0);
const OTHER_MAJOR: PlayerId = PlayerId(1);
const OWNER: PlayerId = PlayerId(2);
const RALLY: PlotId = PlotId(111);
const TARGET: PlotId = PlotId(120);

struct Fixture {
    sim: Simulator,
    target: CityId,
}

impl Fixture {
    fn new() -> Self {
        let rules = Arc::new(Ruleset::stock());
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 1,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(21, 11, false, Plot::default());
        let area = AreaId(0);
        let region = MapRegionId(0);
        let count = game.board.plots.len();
        game.systems = Default::default();
        game.systems.geography.map_regions = Some(Partition {
            plot_areas: Some(vec![area; count]),
            plot_regions: game.board.ids().map(|plot| (plot, region)).collect(),
            regions: vec![MapRegion {
                id: region,
                area: Some(area),
            }],
            areas: [(area, Area { size: count })].into(),
        });
        game.units = UnitStore::new_stock();
        game.cities = Default::default();
        game.districts = Default::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.cities.clear();
            player.capital = None;
            player.visible.clear();
            player.discovered.clear();
            player.known_plots.clear();
            player.known_cliff_edges = Default::default();
        }
        let rally = add_city(&mut game, OWNER, RALLY);
        let target = add_city(&mut game, ENEMY, TARGET);
        add_city(&mut game, OTHER_MAJOR, PlotId(191));
        game.players.get_mut(OWNER).unwrap().met.insert(ENEMY);
        game.players.get_mut(ENEMY).unwrap().met.insert(OWNER);
        game.diplomacy.relation_mut(OWNER, ENEMY).at_war = true;
        for plot in game.board.ids() {
            for actor in [OWNER, ENEMY] {
                let player = game.players.get_mut(actor).unwrap();
                player.discovered.insert(plot);
                player
                    .known_plots
                    .insert(plot, game.board.get(plot).unwrap().clone());
            }
        }
        assert!(city_state_assault::register(
            &mut game,
            OWNER,
            AssaultCandidate {
                definition: AssaultDefinition::WartimeAttackEnemyCity,
                enemy: ENEMY,
                target_city: target,
                target_plot: TARGET,
                rally_city: rally,
                rally_plot: RALLY,
                odds: 1.0,
                score_q8: 32_768,
                capture_value_q8: 32_768,
            },
        ));
        let mut sim = Simulator::new(rules, game).unwrap();
        crate::engine::initialize_first_activation(&sim.rules, &mut sim.game);
        Self { sim, target }
    }

    fn add(&mut self, kind: UnitKind, plot: PlotId) -> UnitId {
        crate::lifecycle::insert_unit(
            &mut self.sim.game,
            Unit {
                owner: OWNER,
                kind,
                plot,
                hp: 100,
                ..Unit::default()
            },
        )
    }

    fn assign(&mut self, units: &[UnitId]) {
        assert!(city_state_assault::replace_members(
            &mut self.sim.game,
            OWNER,
            units.to_vec(),
            None,
        ));
    }

    fn active(&self) -> Option<&CityAssault> {
        self.sim.game.systems.npc.city_state_assaults.active(OWNER)
    }

    fn activate_owner(&mut self) {
        let mut policy = RandomPolicy::new(1);
        loop {
            let actor = self.sim.game.active_player;
            loop {
                let view = self.sim.player_view().unwrap();
                if view.obligations().is_empty() {
                    break;
                }
                let decision = policy.choose_view(&view).unwrap().unwrap();
                self.sim.execute(actor, decision).unwrap();
            }
            self.sim.execute(actor, Command::EndTurn).unwrap();
            if self.sim.game.active_player == OWNER {
                break;
            }
        }
    }

    fn reload(&mut self) {
        let saved = self.sim.snapshot_json().unwrap();
        self.sim = Simulator::from_snapshot_json(Arc::clone(&self.sim.rules), &saved).unwrap();
    }
}

fn add_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 3,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..City::default()
    });
    let district = game.insert_district(District {
        city,
        kind: DistrictKind::CityCenter,
        plot,
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(city);
    player.capital = Some(city);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.city = Some(city);
    tile.district = Some(district);
    city
}

#[test]
fn activation_advances_free_routes_while_the_assault_team_owns_its_route() {
    let mut fixture = Fixture::new();
    let member = fixture.add(UnitKind::Warrior, RALLY);
    let scout_plot = PlotId(147);
    let scout = fixture.add(UnitKind::Scout, scout_plot);
    fixture.assign(&[member]);
    assert!(city_state_assault::set_stage(
        &mut fixture.sim.game,
        OWNER,
        AssaultStage::Assault
    ));
    add_city(&mut fixture.sim.game, OTHER_MAJOR, PlotId(122));
    fixture
        .sim
        .game
        .diplomacy
        .relation_mut(OWNER, OTHER_MAJOR)
        .at_war = true;
    let member_destination = PlotId(113);
    for (id, destination) in [(member, member_destination), (scout, PlotId(149))] {
        fixture.sim.game.units.get_mut(id).unwrap().standing_order = StandingOrder::MoveTo {
            destination,
            allow_attack: false,
        };
    }

    fixture.reload();
    fixture.activate_owner();

    assert_eq!(fixture.active().unwrap().stage, AssaultStage::Assault);
    assert_eq!(fixture.sim.game.units.get(member).unwrap().plot, RALLY);
    assert_eq!(
        fixture.sim.game.units.get(member).unwrap().standing_order,
        StandingOrder::MoveTo {
            destination: member_destination,
            allow_attack: false,
        }
    );
    assert_ne!(fixture.sim.game.units.get(scout).unwrap().plot, scout_plot);
}

#[test]
fn a_ready_land_team_approaches_and_resumes_checked_combat_after_reload() {
    let mut fixture = Fixture::new();
    let [a, b, c, d, ..] = fixture.sim.game.board.neighbors(RALLY)[..] else {
        panic!("rally is on the map edge");
    };
    let positions = [RALLY, a, b, c, d];
    let units = positions.map(|plot| fixture.add(UnitKind::Swordsman, plot));
    fixture.activate_owner();

    let approach = fixture.active().unwrap().clone();
    assert_eq!(approach.stage, AssaultStage::Approach);
    assert_eq!(approach.land_members.len(), units.len());
    assert!(units.iter().zip(positions).any(|(&unit, old)| {
        let game = &fixture.sim.game;
        game.board
            .distance(game.units.get(unit).unwrap().plot, TARGET)
            < game.board.distance(old, TARGET)
    }));
    fixture.sim.game.cities.get_mut(fixture.target).unwrap().hp = 20;

    fixture.reload();
    assert_eq!(fixture.active(), Some(&approach));
    for _ in 0..8 {
        fixture.activate_owner();
        let city = fixture.sim.game.cities.get(fixture.target);
        if city.is_none_or(|city| city.owner != ENEMY) {
            break;
        }
    }

    assert!(
        fixture
            .sim
            .game
            .cities
            .get(fixture.target)
            .is_none_or(|city| city.owner == OWNER)
    );
    assert!(
        fixture
            .sim
            .game
            .units
            .iter()
            .any(|(_, unit)| { unit.owner == OWNER && unit.plot == TARGET })
    );
}

#[test]
fn a_ready_team_still_moves_to_its_rally_and_saves_the_waiting_roster() {
    let mut fixture = Fixture::new();
    let plots = [
        PlotId(85),
        PlotId(86),
        PlotId(106),
        PlotId(107),
        PlotId(127),
    ];
    let members = plots.map(|plot| fixture.add(UnitKind::Swordsman, plot));

    fixture.activate_owner();

    let waiting = fixture.active().unwrap().clone();
    assert_eq!(waiting.stage, AssaultStage::Preparing);
    assert_eq!(waiting.land_members.len(), members.len());
    let held = waiting.rally_hold.as_ref().unwrap();
    assert_eq!(held.target, RALLY);
    assert!(!held.units.is_empty());
    assert!(members.iter().zip(plots).any(|(&id, start)| {
        let game = &fixture.sim.game;
        game.board.distance(game.units.get(id).unwrap().plot, RALLY)
            < game.board.distance(start, RALLY)
    }));

    fixture.reload();
    assert_eq!(fixture.active(), Some(&waiting));
}

#[test]
fn the_final_move_node_clears_the_exhausted_archers_queued_order() {
    let mut fixture = Fixture::new();
    let origin = PlotId(118);
    let archer = fixture.add(UnitKind::Archer, origin);
    fixture.assign(&[archer]);
    assert!(city_state_assault::set_stage(
        &mut fixture.sim.game,
        OWNER,
        AssaultStage::Assault
    ));

    fixture.activate_owner();

    let game = &fixture.sim.game;
    assert!(game.cities.get(fixture.target).unwrap().hp < 200);
    let unit = game.units.get(archer).unwrap();
    assert_eq!(unit.plot, origin);
    assert!(unit.movement.is_empty());
    assert_eq!(unit.standing_order, StandingOrder::None);
    fixture.reload();
    assert_eq!(
        fixture.sim.game.units.get(archer).unwrap().standing_order,
        StandingOrder::None
    );
}

#[test]
fn a_positive_target_strength_allows_an_empty_team_to_start_recruiting() {
    let mut fixture = Fixture::new();
    let recruit = fixture.add(UnitKind::Swordsman, PlotId(118));
    crate::lifecycle::insert_unit(
        &mut fixture.sim.game,
        Unit {
            owner: ENEMY,
            kind: UnitKind::Warrior,
            plot: PlotId(119),
            hp: 100,
            ..Unit::default()
        },
    );
    assert!(fixture.active().unwrap().land_members.is_empty());

    fixture.activate_owner();

    let activation = read_activation(&fixture.sim.rules, &fixture.sim.game, OWNER, false).unwrap();
    assert!(activation.strength.target > 0);
    let active = fixture.active().unwrap();
    assert_eq!(active.stage, AssaultStage::Preparing);
    assert_eq!(active.land_members, [recruit]);
}

#[test]
fn a_mixed_assault_uses_exact_reachability_from_before_its_staging_move() {
    let mut fixture = Fixture::new();
    let origin = PlotId(117);
    let immortal = fixture.add(UnitKind::Immortal, origin);
    fixture.assign(&[immortal]);
    assert!(city_state_assault::set_stage(
        &mut fixture.sim.game,
        OWNER,
        AssaultStage::Assault,
    ));
    let reachability = |fixture: &Fixture| {
        city_state_assault_attack_orders::cache_melee_reachability(
            &fixture.sim.rules,
            facts(&fixture.sim.game, OWNER),
            immortal,
            TARGET,
        )
    };
    assert_eq!(
        reachability(&fixture),
        Some(MeleeReachability::NotWithinOneTurn)
    );
    fixture.reload();

    fixture.activate_owner();

    let game = &fixture.sim.game;
    assert!(game.cities.get(fixture.target).unwrap().hp < 200);
    let unit = game.units.get(immortal).unwrap();
    assert_eq!(game.board.distance(unit.plot, TARGET), Some(2));
    assert_eq!(unit.hp, 100);
    assert!(unit.movement.is_empty());
    assert_eq!(unit.standing_order, StandingOrder::None);
    assert_eq!(
        reachability(&fixture),
        Some(MeleeReachability::WithinOneTurn)
    );
}
