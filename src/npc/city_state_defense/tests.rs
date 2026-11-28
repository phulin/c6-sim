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
