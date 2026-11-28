use super::*;
use crate::{
    Simulator,
    hex::Hex,
    model::{Feature, MapSize, Plot, StandingOrder, Terrain},
    setup::{GameConfig, GameDifficulty, MapProfile, new_game},
};
use std::sync::Arc;

const MAJOR: PlayerId = PlayerId(0);
const CITY_STATE: PlayerId = PlayerId(2);
const WATER: [(i32, i32); 10] = [
    (0, 1),
    (1, 1),
    (2, 1),
    (-2, 2),
    (-1, 2),
    (0, 2),
    (1, 2),
    (-2, 3),
    (0, 3),
    (-1, 3),
];

struct Fixture {
    sim: Simulator,
    city: CityId,
    center: PlotId,
    warrior: UnitId,
    slinger: UnitId,
    builder: UnitId,
    enemy: UnitId,
}

impl Fixture {
    fn new() -> Self {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                map_size: MapSize::Duel,
                map_profile: MapProfile::Pangaea,
                seed: 591_945,
                map_seed: Some(917_431),
                width: 44,
                height: 26,
                major_players: 2,
                city_states: 1,
                barbarians: false,
                tribal_villages: false,
                difficulty: Some(GameDifficulty::Prince),
                ..GameConfig::default()
            },
        )
        .unwrap();
        let mut sim = Simulator::new(rules, game).unwrap();
        let geometry = sim.game.board.geometry();
        let plot_count = sim.game.board.plots.len() as u32;
        let (center, plots) = (0..plot_count)
            .map(PlotId)
            .filter_map(|center| {
                let hex = geometry.hex(center)?;
                let offsets = [(0, 0), (-1, 0), (0, -1), (2, 0), (3, 0)];
                let plots = offsets
                    .map(|(q, r)| {
                        geometry.id_at(Hex {
                            q: hex.q + q,
                            r: hex.r + r,
                        })
                    })
                    .into_iter()
                    .collect::<Option<Vec<_>>>()?;
                let [_, sling, _, _, _] = plots.as_slice() else {
                    unreachable!();
                };
                if hex.r < 5 || hex.r > 20 || sim.game.board.is_river_crossing(center, *sling) {
                    return None;
                }
                let local: Vec<_> = (0..plot_count)
                    .map(PlotId)
                    .filter(|&plot| geometry.distance(center, plot).unwrap() <= 4)
                    .collect();
                if sim
                    .game
                    .board
                    .cliff_edges
                    .iter()
                    .any(|(a, b)| local.contains(a) || local.contains(b))
                {
                    return None;
                }
                local
                    .iter()
                    .all(|&plot| {
                        let tile = sim.game.board.get(plot).unwrap();
                        crate::geography::natural_wonder_at(&sim.game, plot).is_none()
                            && tile.feature != Some(Feature::Ice)
                            && !tile.river
                            && sim.game.units.ids_at_plot_in_entry_order(plot).is_empty()
                    })
                    .then_some((center, (plots, local)))
            })
            .next()
            .unwrap();
        let (positions, local) = plots;
        for plot in local {
            *sim.game.board.get_mut(plot).unwrap() = Plot {
                terrain: Terrain::Grassland,
                ..Plot::default()
            };
        }
        reach_actor(&mut sim, CITY_STATE);
        let units = &sim.game.players.get(CITY_STATE).unwrap().units;
        let starting_unit = |kind| {
            units
                .iter()
                .copied()
                .find(|&id| sim.game.units.get(id).unwrap().kind == kind)
                .unwrap()
        };
        let settler = starting_unit("settler");
        let warrior = starting_unit("warrior");
        let surplus: Vec<_> = units
            .iter()
            .copied()
            .filter(|&id| id != settler && id != warrior)
            .collect();
        for id in surplus {
            crate::lifecycle::remove_unit(&sim.rules, &mut sim.game, id);
        }
        sim.game.units.get_mut(settler).unwrap().plot = center;
        sim.game.units.get_mut(warrior).unwrap().plot = positions[2];
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        sim.execute(
            CITY_STATE,
            Command::FoundCity {
                settler,
                name: "Defense Test".into(),
            },
        )
        .unwrap();
        let city = sim.game.players.get(CITY_STATE).unwrap().cities[0];
        sim.game.cities.get_mut(city).unwrap().hp = 160;
        sim.game
            .systems
            .tactics
            .strongest_melee
            .insert(CITY_STATE, 20);
        let slinger = add_unit(&mut sim.game, CITY_STATE, "slinger", positions[1]);
        let builder = add_unit(&mut sim.game, CITY_STATE, "builder", positions[3]);
        let enemy = add_unit(&mut sim.game, MAJOR, "swordsman", positions[4]);
        sim.game.diplomacy.relation_mut(CITY_STATE, MAJOR).at_war = true;
        sim.execute(CITY_STATE, Command::EndTurn).unwrap();
        Self {
            sim,
            city,
            center,
            warrior,
            slinger,
            builder,
            enemy,
        }
    }

    fn activate(&mut self) -> Vec<String> {
        reach_actor(&mut self.sim, PlayerId(1));
        let report = self.sim.execute(PlayerId(1), Command::EndTurn).unwrap();
        assert_eq!(self.sim.game.active_player, CITY_STATE);
        report.events
    }

    fn plot(&self, q: i32, r: i32) -> PlotId {
        let hex = self.sim.game.board.hex(self.center).unwrap();
        self.sim
            .game
            .board
            .geometry()
            .id_at(Hex {
                q: hex.q + q,
                r: hex.r + r,
            })
            .unwrap()
    }

    fn add_water(&mut self, count: usize) {
        for &(q, r) in &WATER[..count] {
            let plot = self.plot(q, r);
            self.sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
    }

    fn add_west_coast(&mut self) {
        self.add_water(10);
        let slinger_plot = self.plot(1, -1);
        self.sim.game.units.relocate(self.slinger, slinger_plot);
        for (q, r, terrain) in [
            (0, 1, Terrain::Grassland),
            (-1, 0, Terrain::Coast),
            (-1, 1, Terrain::Coast),
        ] {
            let plot = self.plot(q, r);
            self.sim.game.board.get_mut(plot).unwrap().terrain = terrain;
        }
    }

    fn submerge_lowland(&mut self, plot: PlotId) {
        assert!(!query::is_water(self.sim.game.board.get(plot).unwrap()));
        self.sim
            .game
            .systems
            .environment
            .hazards
            .entry(plot)
            .or_default()
            .lowland = Some(1);
        let phase = crate::environment::submerge_phase(1);
        crate::environment::settle_round_random_events(
            &self.sim.rules,
            &mut self.sim.game,
            Some(phase),
        );
        assert!(self.sim.game.systems.environment.hazards[&plot].submerged);
        assert!(query::is_water(self.sim.game.board.get(plot).unwrap()));
    }

    fn add_ship(&mut self, kind: &str, q: i32, r: i32) -> UnitId {
        let plot = self.plot(q, r);
        add_unit(&mut self.sim.game, CITY_STATE, kind, plot)
    }

    fn operation(&self) -> &CityDefense {
        &self.sim.game.systems.npc.city_state_defenses.0[&self.city]
    }

    fn naval(&self) -> &NavalDefense {
        self.operation().naval.as_ref().unwrap()
    }

    fn capture_defense_move(&mut self, unit: UnitId) -> Option<PlotId> {
        self.sim.game.active_player = CITY_STATE;
        self.sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::from_whole(2);
        crate::visibility::refresh_visibility(&self.sim.rules, &mut self.sim.game);
        let mut destination = None;
        move_toward_center(
            &self.sim.rules,
            &mut self.sim.game,
            DefenseSite {
                city: self.city,
                owner: CITY_STATE,
                center: self.center,
            },
            &[unit],
            &mut |_, command| {
                let Command::MoveTo {
                    unit: ordered_unit,
                    destination: ordered_plot,
                } = command
                else {
                    panic!("unexpected action {command:?}");
                };
                assert_eq!(ordered_unit, unit);
                assert!(destination.replace(ordered_plot).is_none());
                true
            },
        );
        destination
    }
}

fn reach_actor(sim: &mut Simulator, actor: PlayerId) {
    while sim.game.active_player != actor {
        sim.execute(sim.game.active_player, Command::EndTurn)
            .unwrap();
    }
}

fn add_unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let unit = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        charges: if kind == "builder" { 3 } else { 0 },
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(unit);
    unit
}

#[test]
fn defense_recruits_only_units_without_an_assault_assignment() {
    use crate::{
        model::City,
        npc::{
            city_state_assault::{register, replace_members, retire},
            city_state_assault_evaluation::{AssaultCandidate, AssaultDefinition},
        },
    };

    let mut fixture = Fixture::new();
    let rules = &fixture.sim.rules;
    let game = &mut fixture.sim.game;
    let target_plot = game.units.get(fixture.enemy).unwrap().plot;
    let target_city = game.cities.insert(City {
        owner: MAJOR,
        plot: target_plot,
        ..City::default()
    });
    game.board.get_mut(target_plot).unwrap().city = Some(target_city);
    let candidate = AssaultCandidate {
        definition: AssaultDefinition::WartimeAttackEnemyCity,
        enemy: MAJOR,
        target_city,
        target_plot,
        rally_city: fixture.city,
        rally_plot: fixture.center,
        odds: 0.5,
        score_q8: 256,
        capture_value_q8: 256,
    };
    assert!(register(game, CITY_STATE, candidate));
    let naval = game
        .systems
        .npc
        .city_state_assaults
        .active(CITY_STATE)
        .unwrap()
        .naval_members
        .clone();
    assert!(replace_members(
        game,
        CITY_STATE,
        vec![fixture.slinger],
        naval.clone()
    ));
    game.systems.npc.city_state_defenses.0.insert(
        fixture.city,
        CityDefense {
            owner: CITY_STATE,
            members: BTreeSet::new(),
            naval: None,
        },
    );
    let site = DefenseSite {
        city: fixture.city,
        owner: CITY_STATE,
        center: fixture.center,
    };
    for id in [fixture.warrior, fixture.slinger] {
        let unit = game.units.get_mut(id).unwrap();
        unit.activity = UnitActivity::Idle;
        unit.standing_order = StandingOrder::None;
        unit.movement = MovementPoints::from_whole(2);
    }
    let recruited = recruit(rules, game, site, DefenseTeam::Land, fixture.center, 100);
    assert!(recruited.contains(&fixture.warrior));
    assert!(!recruited.contains(&fixture.slinger));
    assert!(!replace_members(
        game,
        CITY_STATE,
        vec![fixture.warrior],
        naval
    ));
    assert!(retire(game, CITY_STATE));
    let recruited = recruit(rules, game, site, DefenseTeam::Land, fixture.center, 100);
    assert!(recruited.contains(&fixture.slinger));
}

#[test]
fn city_build_starts_defense_and_new_ranged_member_garrisons_in_that_activation() {
    let mut fixture = Fixture::new();
    assert!(fixture.sim.game.systems.npc.city_state_defenses.is_empty());
    let defense = crate::tactics::city_defense_for_threat(
        &fixture.sim.rules,
        &fixture.sim.game,
        fixture.city,
    )
    .unwrap();
    assert!(defense.without_garrison <= 30);
    assert_eq!(
        crate::fortifications::city_remaining(&fixture.sim.rules, &fixture.sim.game, fixture.city),
        0
    );
    assert!(fixture.sim.game.cities.get(fixture.city).unwrap().hp < 200);
    let enemy_plot = fixture.sim.game.units.get(fixture.enemy).unwrap().plot;
    assert_eq!(
        fixture.sim.game.board.distance(fixture.center, enemy_plot),
        Some(3)
    );
    reach_actor(&mut fixture.sim, PlayerId(1));
    let mut no_available_units = Simulator {
        rules: fixture.sim.rules.clone(),
        game: fixture.sim.game.clone(),
    };
    for id in [fixture.slinger, fixture.warrior] {
        no_available_units
            .game
            .units
            .get_mut(id)
            .unwrap()
            .standing_order = StandingOrder::Fortify;
    }
    no_available_units
        .execute(PlayerId(1), Command::EndTurn)
        .unwrap();
    assert!(
        no_available_units.game.systems.npc.city_state_defenses.0[&fixture.city]
            .members
            .is_empty()
    );
    let events = fixture.activate();
    let game = &fixture.sim.game;
    assert_eq!(game.rng.gameplay, no_available_units.game.rng.gameplay);
    assert_eq!(
        game.systems.npc.city_state_threats.published(fixture.city),
        Some(true)
    );
    assert_eq!(
        known_wartime_strength(&fixture.sim.rules, game, CITY_STATE, fixture.center),
        35
    );
    assert_eq!(game.systems.tactics.strongest_melee[&CITY_STATE], 20);
    let members = &game.systems.npc.city_state_defenses.0[&fixture.city].members;
    assert_eq!(*members, BTreeSet::from([fixture.warrior, fixture.slinger]));
    assert!(!members.contains(&fixture.builder));
    let first_move = events
        .iter()
        .find(|event| event.contains("reached its Move To destination"));
    assert_eq!(
        first_move.map(String::as_str),
        Some(format!("Unit {} reached its Move To destination", fixture.slinger.0).as_str())
    );
    let garrison = game.units.get(fixture.slinger).unwrap();
    assert_eq!(garrison.plot, fixture.center);
    assert_eq!(garrison.movement, MovementPoints::ONE);
    assert_eq!(game.units.get(fixture.enemy).unwrap().hp, 100);
    let view = fixture.sim.player_view().unwrap();
    assert!(view.npc_assigned_city_defender(fixture.slinger));
    assert!(!view.npc_assigned_city_defender(fixture.builder));
}

#[test]
fn defense_survives_snapshot_and_stops_only_after_city_build_clears_threat() {
    let mut fixture = Fixture::new();
    fixture.activate();
    let saved = fixture.sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(fixture.sim.rules.clone(), &saved).unwrap();
    resumed
        .game
        .diplomacy
        .relation_mut(CITY_STATE, MAJOR)
        .at_war = false;
    assert!(has_active_operation(&resumed.game, CITY_STATE));
    assert_eq!(
        resumed
            .game
            .systems
            .npc
            .city_state_threats
            .published(fixture.city),
        Some(true)
    );
    // A nearby Swordsman can still threaten this city at peace.
    resumed
        .game
        .systems
        .tactics
        .strongest_melee
        .insert(CITY_STATE, 25);
    resumed.execute(CITY_STATE, Command::EndTurn).unwrap();
    reach_actor(&mut resumed, CITY_STATE);
    assert_eq!(
        resumed
            .game
            .systems
            .npc
            .city_state_threats
            .published(fixture.city),
        Some(false)
    );
    assert!(!has_active_operation(&resumed.game, CITY_STATE));
    assert!(
        !resumed
            .player_view()
            .unwrap()
            .npc_assigned_city_defender(fixture.slinger)
    );
}

#[test]
fn new_ranged_garrison_can_take_a_legal_wartime_shot() {
    let mut fixture = Fixture::new();
    let enemy_plot = fixture.plot(1, 0);
    fixture.sim.game.units.get_mut(fixture.enemy).unwrap().plot = enemy_plot;
    reach_actor(&mut fixture.sim, CITY_STATE);
    let garrison = fixture.sim.game.units.get(fixture.slinger).unwrap();
    assert_eq!(garrison.plot, fixture.center);
    assert!(fixture.sim.game.units.get(fixture.enemy).unwrap().hp < 100);
}

#[test]
fn pending_move_to_survives_snapshot_and_outlives_the_operation() {
    let mut fixture = Fixture::new();
    let distant = fixture.plot(-4, 0);
    fixture
        .sim
        .game
        .units
        .get_mut(fixture.warrior)
        .unwrap()
        .plot = distant;
    fixture.activate();
    let StandingOrder::MoveTo {
        destination: retained,
        allow_attack: false,
    } = fixture
        .sim
        .game
        .units
        .get(fixture.warrior)
        .unwrap()
        .standing_order
    else {
        panic!("the Warrior still has further to go");
    };
    let saved = fixture.sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(fixture.sim.rules.clone(), &saved).unwrap();
    assert!(
        resumed
            .game
            .systems
            .npc
            .city_state_defenses
            .contains_member(fixture.warrior)
    );

    resumed
        .game
        .diplomacy
        .relation_mut(CITY_STATE, MAJOR)
        .at_war = false;
    resumed
        .game
        .systems
        .tactics
        .strongest_melee
        .insert(CITY_STATE, 25);
    resumed.execute(CITY_STATE, Command::EndTurn).unwrap();
    reach_actor(&mut resumed, CITY_STATE);
    assert!(!has_active_operation(&resumed.game, CITY_STATE));
    assert_eq!(
        resumed.game.units.get(fixture.warrior).unwrap().plot,
        retained
    );
}

#[test]
fn radius_zero_orders_the_city_center_even_when_the_route_fails() {
    let mut fixture = Fixture::new();
    let distant = fixture.plot(-3, 0);
    fixture.sim.game.units.relocate(fixture.warrior, distant);
    for plot in fixture.sim.game.board.neighbors(fixture.center) {
        fixture.sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    }

    assert_eq!(
        fixture.capture_defense_move(fixture.warrior),
        Some(fixture.center)
    );
    assert!(
        route(
            &fixture.sim.rules,
            &fixture.sim.game,
            fixture.warrior,
            fixture.center,
        )
        .is_none()
    );
}

#[test]
fn blocked_city_center_can_keep_a_defender_on_its_legal_adjacent_tile() {
    let mut fixture = Fixture::new();
    fixture
        .sim
        .game
        .units
        .relocate(fixture.slinger, fixture.center);
    let current = fixture.sim.game.units.get(fixture.warrior).unwrap().plot;
    for plot in fixture.sim.game.board.neighbors(fixture.center) {
        if plot != current {
            fixture.sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
        }
    }

    assert_eq!(fixture.capture_defense_move(fixture.warrior), None);
    let warrior = fixture.sim.game.units.get(fixture.warrior).unwrap();
    assert_eq!(warrior.plot, current);
    assert_eq!(warrior.movement, MovementPoints::from_whole(2));
}

#[test]
fn fallback_prefers_the_center_region_even_without_a_route() {
    use crate::geography::map_regions::{MapRegionId, Partition};

    let mut fixture = Fixture::new();
    let origin = fixture.plot(-3, 0);
    let nearer = fixture.plot(-1, 0);
    let farther = fixture.plot(1, 0);
    fixture.sim.game.units.relocate(fixture.warrior, origin);
    fixture
        .sim
        .game
        .units
        .relocate(fixture.slinger, fixture.center);
    let game = &mut fixture.sim.game;
    for plot in game.board.neighbors(origin) {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    }
    for plot in game.board.neighbors(fixture.center) {
        if plot != nearer && plot != farther {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
        }
    }
    game.systems.geography.map_regions = Some(Partition {
        plot_regions: [
            (fixture.center, MapRegionId(1)),
            (nearer, MapRegionId(2)),
            (farther, MapRegionId(1)),
        ]
        .into(),
        ..Partition::default()
    });

    assert_eq!(fixture.capture_defense_move(fixture.warrior), Some(farther));
    assert!(
        route(
            &fixture.sim.rules,
            &fixture.sim.game,
            fixture.warrior,
            farther,
        )
        .is_none()
    );
}

#[test]
fn reachable_tile_in_a_different_region_recenters_the_fallback_scan() {
    use crate::geography::map_regions::{MapRegionId, Partition};

    let mut fixture = Fixture::new();
    let origin = fixture.plot(-2, 0);
    let reachable = fixture.plot(-1, 0);
    fixture.sim.game.units.relocate(fixture.warrior, origin);
    fixture
        .sim
        .game
        .units
        .relocate(fixture.slinger, fixture.center);
    fixture.sim.game.systems.geography.map_regions = Some(Partition {
        plot_regions: [
            (fixture.center, MapRegionId(1)),
            (origin, MapRegionId(2)),
            (reachable, MapRegionId(2)),
        ]
        .into(),
        ..Partition::default()
    });

    assert_eq!(fixture.capture_defense_move(fixture.warrior), None);
    assert_eq!(
        fixture.sim.game.units.get(fixture.warrior).unwrap().plot,
        origin
    );
}

#[test]
fn lake_city_starts_land_defense_even_with_latched_naval_access() {
    let mut fixture = Fixture::new();
    fixture.add_water(9);
    let ship = fixture.add_ship("galley", 0, 2);
    crate::canals::rebuild_city_access(&mut fixture.sim.game, fixture.city);
    assert!(crate::canals::naval_access(
        &fixture.sim.rules,
        &fixture.sim.game,
        fixture.center
    ));
    assert!(crate::geography::is_lake(
        &fixture.sim.game,
        fixture.plot(0, 1)
    ));

    fixture.activate();
    assert_eq!(
        fixture.operation().members,
        BTreeSet::from([fixture.slinger, fixture.warrior])
    );
    assert!(fixture.operation().naval.is_none());
    assert!(
        !fixture
            .sim
            .player_view()
            .unwrap()
            .npc_assigned_city_defender(ship)
    );

    // The old inland save shape omits the optional naval team. Loading it
    // should retain the land roster even after the coast changes.
    let old_operation = serde_json::to_value(fixture.operation()).unwrap();
    assert!(old_operation.get("naval").is_none());
    let saved = fixture.sim.snapshot_json().unwrap();
    fixture.sim = Simulator::from_snapshot_json(fixture.sim.rules.clone(), &saved).unwrap();
    fixture.add_water(10);
    assert!(crate::geography::stock_coastal_land(
        &fixture.sim.game,
        fixture.center
    ));
    start_from_city_build(&fixture.sim.rules, &mut fixture.sim.game, CITY_STATE);
    assert!(fixture.operation().naval.is_none());
    assert!(fixture.operation().members.contains(&fixture.slinger));
}

#[test]
fn coastal_defense_keeps_independent_rosters_and_checks_city_center_access_for_move_to() {
    let mut fixture = Fixture::new();
    fixture.add_water(10);
    let adjacent_water = fixture.plot(0, 1);
    let galley = fixture.add_ship("galley", 0, 2);
    let quadrireme = fixture.add_ship("quadrireme", 1, 2);
    let spare = fixture.add_ship("galley", 2, 1);
    assert!(!crate::canals::naval_access(
        &fixture.sim.rules,
        &fixture.sim.game,
        fixture.center
    ));

    fixture.activate();
    assert_eq!(
        fixture.operation().members,
        BTreeSet::from([fixture.slinger, fixture.warrior])
    );
    assert_eq!(
        fixture.naval().members,
        BTreeSet::from([galley, quadrireme])
    );
    assert!(
        !fixture
            .sim
            .player_view()
            .unwrap()
            .npc_assigned_city_defender(spare)
    );
    let galley_before = fixture.sim.game.units.get(galley).unwrap();
    assert_eq!(galley_before.plot, adjacent_water);
    assert_eq!(galley_before.standing_order, StandingOrder::None);

    let saved = fixture.sim.snapshot_json().unwrap();
    fixture.sim = Simulator::from_snapshot_json(fixture.sim.rules.clone(), &saved).unwrap();
    assert_eq!(
        fixture.naval().members,
        BTreeSet::from([galley, quadrireme])
    );
    assert_eq!(fixture.naval().rally, Some(adjacent_water));
    assert!(
        fixture
            .sim
            .player_view()
            .unwrap()
            .npc_assigned_city_defender(galley)
    );

    crate::canals::rebuild_city_access(&mut fixture.sim.game, fixture.city);
    fixture.activate();
    assert_eq!(
        fixture.sim.game.units.get(galley).unwrap().plot,
        fixture.center
    );
    assert_eq!(
        fixture.sim.game.units.get(galley).unwrap().standing_order,
        StandingOrder::None
    );
}

#[test]
fn naval_team_advantage_prevents_a_land_garrison_from_fortifying() {
    let mut fixture = Fixture::new();
    fixture.add_water(10);
    fixture
        .sim
        .game
        .units
        .relocate(fixture.warrior, fixture.center);
    let first_ship = fixture.add_ship("galley", 0, 2);
    let second_ship = fixture.add_ship("galley", 1, 2);

    fixture.activate();
    assert_eq!(
        fixture.naval().members,
        BTreeSet::from([first_ship, second_ship])
    );
    let warrior = fixture.sim.game.units.get(fixture.warrior).unwrap();
    assert_eq!(warrior.plot, fixture.center);
    assert_eq!(warrior.standing_order, StandingOrder::None);
    assert!(!warrior.movement.is_empty());
}

#[test]
fn naval_defender_attacks_a_nearby_wartime_ship() {
    let mut fixture = Fixture::new();
    fixture.add_water(10);
    let quadrireme = fixture.add_ship("quadrireme", 0, 2);
    let enemy_plot = fixture.plot(1, 2);
    let hostile_ship = add_unit(&mut fixture.sim.game, MAJOR, "galley", enemy_plot);

    fixture.activate();
    assert_eq!(fixture.naval().members, BTreeSet::from([quadrireme]));
    assert!(fixture.sim.game.units.get(hostile_ship).unwrap().hp < 100);
}

#[test]
fn subsequent_naval_recruits_rank_by_the_saved_water_rally() {
    let mut fixture = Fixture::new();
    fixture.add_water(10);
    let galley = fixture.add_ship("galley", 0, 2);
    let rally = fixture.plot(0, 1);
    // Pick the first physical water even if it is ice. Another adjacent
    // navigable tile still qualifies the city for a naval team.
    fixture.sim.game.board.get_mut(rally).unwrap().feature = Some(Feature::Ice);
    let open_coast = fixture.plot(-1, 1);
    fixture.sim.game.board.get_mut(open_coast).unwrap().terrain = Terrain::Coast;

    fixture.activate();
    assert_eq!(fixture.naval().rally, Some(rally));
    assert_eq!(fixture.naval().members, BTreeSet::from([galley]));
    let saved = fixture.sim.snapshot_json().unwrap();
    fixture.sim = Simulator::from_snapshot_json(fixture.sim.rules.clone(), &saved).unwrap();
    assert_eq!(fixture.naval().rally, Some(rally));

    let nearer_city = fixture.plot(0, -2);
    fixture.sim.game.board.get_mut(nearer_city).unwrap().terrain = Terrain::Coast;
    let northern = fixture.add_ship("galley", 0, -2);
    let southern = fixture.add_ship("galley", 0, 3);

    fixture.activate();
    assert_eq!(fixture.naval().members, BTreeSet::from([galley, southern]));
    assert!(
        !fixture
            .sim
            .player_view()
            .unwrap()
            .npc_assigned_city_defender(northern)
    );
}

#[test]
fn first_naval_recruits_rank_by_the_city_center_before_the_rally_moves() {
    let mut fixture = Fixture::new();
    fixture.add_water(10);
    let north_plot = fixture.plot(1, -1);
    fixture.sim.game.board.get_mut(north_plot).unwrap().terrain = Terrain::Coast;
    let southern = fixture.add_ship("battleship", 0, 2);
    let northern = fixture.add_ship("battleship", 1, -1);

    fixture.activate();
    assert_eq!(fixture.naval().members, BTreeSet::from([northern]));
    assert!(
        !fixture
            .sim
            .game
            .systems
            .npc
            .city_state_defenses
            .contains_member(southern)
    );
    assert_eq!(fixture.naval().rally, Some(fixture.plot(0, 1)));
}

#[test]
fn owner_activation_refreshes_naval_rally_after_the_earlier_lowland_submerges() {
    let mut fixture = Fixture::new();
    fixture.add_west_coast();
    let patrol = fixture.plot(-1, 2);
    let ship = fixture.add_ship("galley", -1, 2);
    let west = fixture.plot(-1, 0);
    let lowland = fixture.plot(0, 1);

    fixture.activate();
    assert_eq!(fixture.naval().rally, Some(west));
    fixture.activate();
    assert_eq!(fixture.naval().rally, Some(west));

    fixture.sim.game.units.relocate(ship, patrol);
    fixture.submerge_lowland(lowland);
    fixture.activate();
    assert_eq!(fixture.naval().members, BTreeSet::from([ship]));
    assert_eq!(fixture.naval().rally, Some(lowland));
}

#[test]
fn roster_growth_refreshes_naval_rally_after_the_new_ship_projects_to_the_center() {
    let mut fixture = Fixture::new();
    fixture.add_west_coast();
    let first = fixture.add_ship("galley", -2, 2);
    let west = fixture.plot(-1, 0);
    let lowland = fixture.plot(0, 1);

    fixture.activate();
    assert_eq!(fixture.naval().rally, Some(west));
    fixture.submerge_lowland(lowland);
    fixture.activate();
    assert_eq!(fixture.naval().members, BTreeSet::from([first]));
    assert_eq!(fixture.naval().rally, Some(west));

    let second = fixture.add_ship("galley", -1, 2);
    fixture.activate();
    assert_eq!(fixture.naval().members, BTreeSet::from([first, second]));
    assert_eq!(fixture.naval().rally, Some(lowland));
}

#[test]
fn rally_projection_delta_wraps_offset_and_axial_columns_with_strict_half_width_ties() {
    let board = Board::new(12, 4, true, Plot::default());
    let plot = |column, row| PlotId(row * board.width + column);
    assert_eq!(
        plot_delta(&board, plot(5, 1), plot(5, 2)),
        Hex { q: 1, r: -1 }
    );
    assert_eq!(
        plot_delta(&board, plot(5, 2), plot(5, 3)),
        Hex { q: 0, r: -1 }
    );
    assert_eq!(
        plot_delta(&board, plot(11, 1), plot(0, 2)),
        Hex { q: 0, r: -1 }
    );
    assert_eq!(
        plot_delta(&board, plot(0, 2), plot(6, 1)),
        Hex { q: 5, r: 1 }
    );
    assert_eq!(
        plot_delta(&board, plot(0, 1), plot(6, 1)),
        Hex { q: -6, r: 0 }
    );
    assert_eq!(
        plot_delta(&board, plot(6, 1), plot(0, 1)),
        Hex { q: 6, r: 0 }
    );
    let unwrapped = Board::new(12, 4, false, Plot::default());
    assert_eq!(
        plot_delta(&unwrapped, plot(0, 2), plot(6, 1)),
        Hex { q: -7, r: 1 }
    );
}
