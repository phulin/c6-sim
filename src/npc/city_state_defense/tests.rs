use super::*;
use crate::model::UnitKind;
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
        let settler = starting_unit(UnitKind::Settler);
        let warrior = starting_unit(UnitKind::Warrior);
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
        let slinger = add_unit(&mut sim.game, CITY_STATE, UnitKind::Slinger, positions[1]);
        add_unit(&mut sim.game, CITY_STATE, UnitKind::Builder, positions[3]);
        let enemy = add_unit(&mut sim.game, MAJOR, UnitKind::Swordsman, positions[4]);
        sim.game.diplomacy.relation_mut(CITY_STATE, MAJOR).at_war = true;
        sim.execute(CITY_STATE, Command::EndTurn).unwrap();
        Self {
            sim,
            city,
            center,
            warrior,
            slinger,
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

    fn add_ship(&mut self, kind: UnitKind, q: i32, r: i32) -> UnitId {
        let plot = self.plot(q, r);
        add_unit(&mut self.sim.game, CITY_STATE, kind, plot)
    }

    fn operation(&self) -> &CityDefense {
        &self.sim.game.systems.npc.city_state_defenses.0[&self.city]
    }

    fn naval(&self) -> &NavalDefense {
        self.operation().naval.as_ref().unwrap()
    }
}

fn reach_actor(sim: &mut Simulator, actor: PlayerId) {
    while sim.game.active_player != actor {
        sim.execute(sim.game.active_player, Command::EndTurn)
            .unwrap();
    }
}

fn add_unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let unit = game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        charges: if kind == UnitKind::Builder { 3 } else { 0 },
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
fn naval_defender_attacks_a_nearby_wartime_ship() {
    let mut fixture = Fixture::new();
    fixture.add_water(10);
    let quadrireme = fixture.add_ship(UnitKind::Quadrireme, 0, 2);
    let enemy_plot = fixture.plot(1, 2);
    let hostile_ship = add_unit(&mut fixture.sim.game, MAJOR, UnitKind::Galley, enemy_plot);

    fixture.activate();
    assert_eq!(fixture.naval().members, BTreeSet::from([quadrireme]));
    assert!(fixture.sim.game.units.get(hostile_ship).unwrap().hp < 100);
}
