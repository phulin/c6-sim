use c6_sim::tactics::PromotionId;
use c6_sim::model::CivilizationKind;
use c6_sim::model::UnitKind;
use c6_sim::model::ImprovementKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::ResourceKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[path = "support/vegetation.rs"]
mod vegetation_fixture;
use c6_sim::{
    city_economy,
    engine::{AttackTarget, Command, Simulator},
    environment::{Event, HistoricMoment},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Era, Game, Player, PlayerKind, Production, Terrain, Unit},
    npc::{self, CampKind, CampPhase, RaidTarget, Role},
    policy::{NpcPolicy, Policy},
    rng::{Rng, RngStreams},
    rules::{Domain, Ruleset, UnitClass},
    setup::{DifficultySettings, GameConfig, GameDifficulty, new_game},
    systems::SystemCommand,
    tactics::Command as Tactical,
    visibility::refresh_visibility,
};
use std::sync::Arc;

fn blank() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment.hazards.clear();
    game.board.clear_rivers();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
    }
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for tile in &mut game.board.plots {
        tile.terrain = Terrain::Grassland;
        tile.hills = false;
        tile.feature = None;
        tile.original_vegetation = c6_sim::model::OriginalVegetation::Absent;
        tile.resource = None;
    }
    unit(&mut game, PlayerId(1), UnitKind::Warrior, PlotId(359));
    Simulator { rules, game }
}

fn unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(3),
        attacks_remaining: 1,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn barbarian(game: &mut Game) -> PlayerId {
    game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        civilization: Some(PlayerCivilization::Barbarian),
        ..Default::default()
    })
}

fn found(sim: &mut Simulator, plot: PlotId) -> CityId {
    let actor = PlayerId(0);
    let settler = unit(&mut sim.game, actor, UnitKind::Settler, plot);
    sim.game.active_player = actor;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: format!("Test {}", plot.0),
        },
    )
    .unwrap();
    sim.game.board.get(plot).unwrap().city.unwrap()
}

fn village_moments(game: &Game) -> Vec<(PlayerId, PlotId, i32)> {
    game.systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            Event::HistoricMoment {
                player,
                moment: HistoricMoment::TribalVillage { plot },
                points,
            } => Some((*player, *plot, *points)),
            _ => None,
        })
        .collect()
}

fn adjacent_border_plot(game: &Game, city: CityId) -> PlotId {
    game.board
        .ids()
        .find(|&plot| city_economy::eligible_border_tile(game, city, plot, 3))
        .unwrap()
}

#[test]
fn ordinary_setup_keeps_map_objects_separate_from_research_and_diplomacy_rng() {
    let rules = Ruleset::stock();
    let cfg = GameConfig {
        seed: 591_941,
        ..GameConfig::default()
    };
    let game = new_game(&rules, cfg.clone()).unwrap();
    let replay = new_game(&rules, cfg.clone()).unwrap();
    assert!(!game.systems.npc.villages.is_empty());
    assert!(game.world.camps.is_empty());
    assert!(game.systems.npc.camp_history.is_empty());
    assert!(game.systems.npc.spawn_new_camps);
    assert_eq!(game.systems.npc.villages, replay.systems.npc.villages);
    assert_eq!(game.rng, replay.rng);
    let mut expected = Rng::stock_gameplay(1_201_474_121);
    assert_eq!(
        game.research_layout,
        c6_sim::research::layout::generate(&rules, &mut expected).unwrap()
    );
    for _ in 0..(cfg.major_players + cfg.city_states + 2) * 128 {
        expected.below(100).unwrap();
    }
    for ticket in [0, 12, 0, 13] {
        assert_eq!(expected.below(20), Some(ticket));
    }
    for size in [3, 3, 3, 3, 6, 3, 4, 4, 5] {
        expected.below(size).unwrap();
    }
    let named_volcanoes = game
        .systems
        .environment
        .volcano_sites
        .iter()
        .flatten()
        .filter(|site| site.name_ordinal.is_some())
        .count();
    for _ in 0..game.systems.geography.river_names.len() + named_volcanoes {
        expected.next_u64();
    }
    assert_eq!(game.rng.gameplay, expected);
    assert_eq!(game.rng.policy, RngStreams::new(cfg.seed).policy);

    let without = new_game(
        &rules,
        GameConfig {
            tribal_villages: false,
            ..cfg
        },
    )
    .unwrap();
    assert!(without.systems.npc.villages.is_empty());
    assert!(without.world.camps.is_empty());
    assert!(without.systems.npc.spawn_new_camps);
}

#[test]
fn stock_outpost_placement_uses_gameplay_rng_in_the_barbarian_activation() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(&rules, GameConfig::default()).unwrap();
    let opening_turn = game.turn;
    let opening_rng = game.rng.clone();
    let barbarian = game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::Barbarian)
        .unwrap()
        .0;
    let before_barbarian = game
        .players
        .ids()
        .filter(|&id| id < barbarian)
        .last()
        .unwrap();
    for (_, player) in game.players.iter_mut() {
        if player.kind == PlayerKind::Major {
            player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
            player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        }
    }
    let mut sim = Simulator { rules, game };
    while sim.game.active_player != before_barbarian {
        sim.execute(sim.game.active_player, Command::EndTurn)
            .unwrap();
        assert!(sim.game.world.camps.is_empty());
        assert_eq!(sim.game.turn, opening_turn);
        assert_eq!(sim.game.rng, opening_rng);
    }
    let mut expected = sim.game.clone();
    npc::on_round(&sim.rules, &mut expected);
    sim.execute(before_barbarian, Command::EndTurn).unwrap();
    let game = &sim.game;
    assert_eq!(game.active_player, barbarian);
    assert_eq!(game.turn, opening_turn);
    assert!(!game.world.camps.is_empty());
    assert_eq!(game.world.camps, expected.world.camps);
    assert_eq!(game.rng, expected.rng);
    assert_ne!(game.rng.gameplay, opening_rng.gameplay);
    assert_eq!(game.rng.map, opening_rng.map);
    assert_eq!(game.rng.policy, opening_rng.policy);
    assert_eq!(game.systems.npc.camp_history.len(), game.world.camps.len());
    assert_eq!(
        game.systems.npc.camp_tribe_names,
        expected.systems.npc.camp_tribe_names
    );
    for &unit in game.systems.npc.units.keys() {
        let spawned = game.units.get(unit).unwrap();
        assert_eq!(spawned.movement, c6_sim::MovementPoints::ZERO);
        assert_eq!(spawned.movement, expected.units.get(unit).unwrap().movement);
    }
    for (plot, camp) in &game.world.camps {
        let tribe = npc::camp_tribe_name(game, *plot).expect("stock outpost has a tribe name");
        assert_eq!(tribe.kind, camp.kind);
        let reinforcements = camp.stock_reinforcements.as_ref().unwrap();
        assert_eq!(reinforcements.turns_since_attempt, 1);
        assert_eq!(reinforcements.military_count, 0);
        assert!(game.board.get(*plot).unwrap().improvement.is_none());
        assert!(!game.systems.npc.villages.contains(plot));
        assert!(game.players.iter().all(|(_, player)| {
            player.kind == PlayerKind::Barbarian || !player.visible.contains(plot)
        }));
        assert!(
            game.systems
                .npc
                .units
                .values()
                .any(|m| m.home == *plot && m.role == Role::Guardian)
        );
    }
    let history = game.systems.npc.camp_history.clone();
    sim.execute(barbarian, Command::EndTurn).unwrap();
    assert_eq!(sim.game.turn, opening_turn + 1);
    assert_eq!(sim.game.systems.npc.camp_history, history);
}

#[test]
fn survey_increases_the_guaranteed_recon_village_award() {
    for (policy, kind, initial_xp, expected_xp, seed) in [
        (PolicyKind::Discipline, UnitKind::Scout, 0, 5, 2),
        (PolicyKind::Survey, UnitKind::Scout, 0, 10, 2),
        (PolicyKind::Survey, UnitKind::Warrior, 0, 0, 2),
        (PolicyKind::Survey, UnitKind::Scout, 12, 15, 2),
        // The drawn 20 XP leaves only 5 XP of room for the guaranteed award.
        (PolicyKind::Survey, UnitKind::Scout, 20, 45, 0),
    ] {
        let mut sim = blank();
        let actor = PlayerId(0);
        let p = sim.game.players.get_mut(actor).unwrap();
        p.civics.insert(CivicId::CodeOfLaws);
        p.free_configuration = true;
        sim.execute(
            actor,
            Command::SetPolicies {
                policies: [policy, PolicyKind::UrbanPlanning].to_vec(),
            },
        )
        .unwrap();

        let origin = PlotId(100);
        let visitor = unit(&mut sim.game, actor, kind, origin);
        let u = sim.game.units.get_mut(visitor).unwrap();
        u.experience = initial_xp;
        if initial_xp >= 15 {
            u.promotions.insert_id(PromotionId::Ranger);
        }
        let reward = if seed == 0 {
            npc::Reward::Experience {
                unit: visitor,
                amount: 20,
            }
        } else {
            npc::Reward::Envoy
        };
        let plot = sim.game.board.neighbors(origin)[0];
        npc::place_village(&mut sim.game, plot).unwrap();
        refresh_visibility(&sim.rules, &mut sim.game);
        sim.game.rng.gameplay = Rng::new(seed);
        let mut expected_rng = sim.game.rng.clone();
        expected_rng.gameplay.next_u64();
        expected_rng.gameplay.next_u64();

        let report = sim
            .execute(
                actor,
                Command::MoveUnit {
                    unit: visitor,
                    to: plot,
                },
            )
            .unwrap();

        assert_eq!(
            sim.game.units.get(visitor).unwrap().experience,
            expected_xp,
            "{policy}, {kind}, starting XP {initial_xp}"
        );
        assert!(
            report
                .events
                .contains(&format!("Tribal village reward: {reward:?}")),
            "{:?}",
            report.events
        );
        assert_eq!(sim.game.rng, expected_rng);
    }
}

#[test]
fn territorial_village_rewards_have_no_visitor_and_continue_after_ancient() {
    let mut sim = blank();
    let actor = PlayerId(0);
    let city = found(&mut sim, PlotId(130));
    sim.game.world.era = Era::Classical;
    let village = adjacent_border_plot(&sim.game, city);
    // Extra Production makes this plot win even after reseeding the gameplay RNG.
    sim.game.board.get_mut(village).unwrap().hills = true;
    npc::place_village(&mut sim.game, village).unwrap();
    let scout = unit(&mut sim.game, actor, UnitKind::Scout, village);
    sim.game.units.get_mut(scout).unwrap().hp = 50;
    sim.game.rng.gameplay = Rng::new(37);
    let mut by_unit = sim.game.clone();
    assert_eq!(
        npc::grant_reward(&sim.rules, &mut by_unit, scout, village),
        Some(npc::Reward::Experience {
            unit: scout,
            amount: 15
        })
    );
    assert_eq!(by_unit.units.get(scout).unwrap().experience, 15);

    let original_units = sim.game.units.iter().count();
    let original_population = sim.game.cities.get(city).unwrap().population;
    let original_gold = sim.game.players.get(actor).unwrap().gold.cents();
    let score = sim.game.players.get(actor).unwrap().era_score;
    sim.game.rng.gameplay = Rng::stock_gameplay(44);
    city_economy::grant_border_tiles(&sim.rules, &mut sim.game, city, 1);
    assert!(!sim.game.systems.npc.villages.contains(&village));
    assert_eq!(sim.game.units.get(scout).unwrap().hp, 50);
    assert_eq!(sim.game.units.get(scout).unwrap().experience, 0);
    assert_eq!(sim.game.units.iter().count(), original_units);
    assert_eq!(
        sim.game.cities.get(city).unwrap().population,
        original_population
    );
    assert_eq!(
        sim.game.players.get(actor).unwrap().gold.cents(),
        original_gold + 4_000
    );
    assert_eq!(sim.game.players.get(actor).unwrap().era_score, score);
    assert!(village_moments(&sim.game).is_empty());
}

#[test]
fn scout_returns_before_wave_and_naval_raider_keeps_a_reported_target() {
    let mut sim = blank();
    let owner = barbarian(&mut sim.game);
    let home = PlotId(100);
    let water = sim.game.board.neighbors(home)[0];
    let approach = sim
        .game
        .board
        .neighbors(water)
        .into_iter()
        .find(|p| sim.game.board.distance(home, *p) == Some(2))
        .unwrap();
    let other_water = sim
        .game
        .board
        .neighbors(home)
        .into_iter()
        .find(|p| *p != water && sim.game.board.distance(approach, *p).is_some_and(|d| d > 1))
        .unwrap();
    for plot in [water, other_water, approach] {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    // The Scout can report a City Center from two tiles away. Keep the
    // approach outside its Zone of Control so the Scout can return this turn.
    let city_plot = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            sim.game.board.distance(home, plot) == Some(3)
                && sim.game.board.distance(approach, plot) == Some(2)
                && sim.game.board.distance(water, plot).is_some_and(|d| d > 1)
                && sim
                    .game
                    .board
                    .get(plot)
                    .is_some_and(c6_sim::query::is_passable_land)
        })
        .unwrap();
    let city = found(&mut sim, city_plot);
    // Founding claims some shores; keep camp approaches neutral for this fixture.
    for plot in [water, other_water] {
        sim.game.board.get_mut(plot).unwrap().owner = None;
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .remove(&plot);
    }
    npc::place_camp(&mut sim.game, home).unwrap();
    assert_eq!(sim.game.world.camps[&home].kind, CampKind::Naval);
    npc::on_round(&sim.rules, &mut sim.game);
    let scout = sim
        .game
        .systems
        .npc
        .units
        .iter()
        .find_map(|(&id, m)| matches!(m.role, Role::Scout { .. }).then_some(id))
        .unwrap();
    assert_eq!(
        sim.rules.units[sim.game.units.get(scout).unwrap().kind].domain,
        Domain::Sea
    );
    sim.game.active_player = owner;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        owner,
        Command::MoveUnit {
            unit: scout,
            to: approach,
        },
    )
    .unwrap();
    assert!(matches!(
        sim.game.world.camps[&home].phase,
        CampPhase::Scouting
    ));
    assert!(
        matches!(sim.game.systems.npc.units[&scout].role, Role::Scout { report: Some(target) } if target.city == city)
    );

    refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), owner);
    assert!(matches!(
        view.known_npc_mission(scout),
        Some(npc::UnitMission::Scout { return_to: Some(plot) }) if plot == home
    ));
    let mut major_activation = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    major_activation.execute(owner, Command::EndTurn).unwrap();
    let major_view = major_activation.player_view().unwrap();
    assert_eq!(major_view.player(), PlayerId(0));
    assert!(major_view.is_visible(approach));
    assert!(
        major_view
            .entity_knowledge()
            .unwrap()
            .units
            .current(scout)
            .is_some()
    );
    assert!(major_view.known_npc_mission(scout).is_none());
    let mut policy = NpcPolicy::new(3);
    assert!(
        view.allows(&Command::MoveUnit {
            unit: scout,
            to: water
        })
        .unwrap()
    );
    assert_eq!(
        policy.choose_view(&view).unwrap(),
        Some(Command::MoveUnit {
            unit: scout,
            to: water
        })
    );

    let rng = sim.game.rng.clone();
    let report_turn = sim.game.turn;
    sim.execute(
        owner,
        Command::MoveUnit {
            unit: scout,
            to: water,
        },
    )
    .unwrap();
    assert_eq!(sim.game.rng, rng);
    assert!(
        matches!(sim.game.world.camps[&home].phase, CampPhase::Raiding { target, remaining: 3 } if target.city == city)
    );
    assert_eq!(sim.game.world.camps[&home].next_spawn_turn, report_turn + 2);
    assert!(npc::on_round(&sim.rules, &mut sim.game).is_empty());

    sim.game.turn += 2;
    npc::on_round(&sim.rules, &mut sim.game);
    assert!(matches!(
        sim.game.world.camps[&home].phase,
        CampPhase::Raiding { remaining: 2, .. }
    ));
    let raider = sim
        .game
        .systems
        .npc
        .units
        .iter()
        .find_map(|(&id, m)| {
            matches!(m.role, Role::Raider { target: Some(target) } if target.city == city)
                .then_some(id)
        })
        .unwrap();
    assert_eq!(sim.game.units.get(raider).unwrap().plot, other_water);
    assert!(npc::remove_camp(&mut sim.game, home));
    assert!(!sim.game.systems.npc.units.contains_key(&raider));
    assert!(sim.game.units.contains(raider));
}

const RAID_HOME: PlotId = PlotId(100);

fn raid_outpost(
    kind: CampKind,
    level: GameDifficulty,
    coastal_neighbors: usize,
) -> (Simulator, RaidTarget) {
    let mut sim = blank();
    let owner = barbarian(&mut sim.game);
    c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, owner);
    sim.game.world.difficulty = Some(DifficultySettings {
        level,
        human_player: PlayerId(1),
    });
    let plot = PlotId(250);
    let city = found(&mut sim, plot);
    // These fixtures start with the opening research grants already settled before outpost upkeep.
    assert!(npc::on_round(&sim.rules, &mut sim.game).is_empty());
    match kind {
        CampKind::Land => {}
        CampKind::Horse => {
            sim.game.board.get_mut(PlotId(102)).unwrap().resource = Some(ResourceKind::Horses);
        }
        CampKind::Naval => {
            for plot in &sim.game.board.neighbors(RAID_HOME)[..coastal_neighbors] {
                sim.game.board.get_mut(*plot).unwrap().terrain = Terrain::Coast;
            }
        }
    }
    npc::place_camp(&mut sim.game, RAID_HOME).unwrap();
    assert_eq!(sim.game.world.camps[&RAID_HOME].kind, kind);
    (sim, RaidTarget { city, plot })
}

fn stock_outpost(
    kind: CampKind,
    level: GameDifficulty,
    variant: npc::CampTribeNameVariant,
) -> (Simulator, PlayerId, RaidTarget) {
    let (mut sim, target) = raid_outpost(kind, level, 6);
    let owner = sim
        .game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::Barbarian).then_some(id))
        .unwrap();
    sim.game
        .systems
        .npc
        .camp_tribe_names
        .insert(0, npc::CampTribeName { kind, variant });
    sim.game
        .world
        .camps
        .get_mut(&RAID_HOME)
        .unwrap()
        .stock_reinforcements = Some(npc::OutpostReinforcements::default());
    (sim, owner, target)
}

fn stock_outpost_activation(sim: &mut Simulator) {
    sim.game.turn += 1;
    npc::on_round(&sim.rules, &mut sim.game);
}

#[test]
fn stock_outpost_failed_attempt_resets_elapsed_and_the_military_cap_skips_the_draw() {
    let (mut sim, owner, _) = stock_outpost(
        CampKind::Land,
        GameDifficulty::Prince,
        npc::CampTribeNameVariant::One,
    );
    let blocker = unit(&mut sim.game, owner, UnitKind::Warrior, RAID_HOME);
    for plot in sim.game.board.neighbors(RAID_HOME) {
        unit(&mut sim.game, owner, UnitKind::Warrior, plot);
    }
    let state = sim
        .game
        .world
        .camps
        .get_mut(&RAID_HOME)
        .unwrap()
        .stock_reinforcements
        .as_mut()
        .unwrap();
    state.turns_since_attempt = 14;
    state.military_count = 4;
    sim.game.rng.gameplay = Rng::stock_gameplay(0);
    let mut expected = sim.game.rng.clone();
    assert_eq!(expected.gameplay.below(100), Some(0));
    stock_outpost_activation(&mut sim);
    assert_eq!(sim.game.rng, expected);
    let state = sim.game.world.camps[&RAID_HOME]
        .stock_reinforcements
        .as_ref()
        .unwrap();
    assert_eq!((state.turns_since_attempt, state.military_count), (0, 4));
    assert!(sim.game.systems.npc.units.is_empty());

    sim.game.units.get_mut(blocker).unwrap().plot = PlotId(110);
    let saved = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    for _ in 0..14 {
        stock_outpost_activation(&mut resumed);
    }
    assert_eq!(resumed.game.rng, expected);
    assert!(resumed.game.systems.npc.units.is_empty());
    assert_eq!(expected.gameplay.below(100), Some(82));
    stock_outpost_activation(&mut resumed);
    assert_eq!(resumed.game.rng, expected);
    assert_eq!(resumed.game.systems.npc.units.len(), 1);
    for _ in 0..15 {
        stock_outpost_activation(&mut resumed);
    }
    let state = resumed.game.world.camps[&RAID_HOME]
        .stock_reinforcements
        .as_ref()
        .unwrap();
    assert_eq!((state.turns_since_attempt, state.military_count), (0, 5));
    assert_eq!(resumed.game.rng, expected);
}

fn report_raid(sim: &mut Simulator, target: RaidTarget) {
    let (&scout, mission) = sim
        .game
        .systems
        .npc
        .units
        .iter_mut()
        .find(|(_, mission)| matches!(mission.role, Role::Scout { .. }))
        .unwrap();
    mission.role = Role::Scout {
        report: Some(target),
    };
    npc::on_unit_enter(&sim.rules, &mut sim.game, scout);
}

fn reported_raid(
    kind: CampKind,
    level: GameDifficulty,
    coastal_neighbors: usize,
) -> (Simulator, RaidTarget) {
    let (mut sim, target) = raid_outpost(kind, level, coastal_neighbors);
    npc::on_round(&sim.rules, &mut sim.game);
    report_raid(&mut sim, target);
    (sim, target)
}

fn raid_kinds(sim: &Simulator, target: RaidTarget) -> Vec<UnitKind> {
    sim.game
        .systems
        .npc
        .units
        .iter()
        .filter(|(_, mission)| {
            mission.home == RAID_HOME
                && mission.role
                    == Role::Raider {
                        target: Some(target),
                    }
        })
        .map(|(&id, _)| sim.game.units.get(id).unwrap().kind)
        .collect()
}

fn grant_shipbuilding(sim: &mut Simulator) {
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .extend([TechnologyId::Sailing, TechnologyId::Shipbuilding]);
}

#[test]
fn stock_infantry_raid_spawns_warriors_and_advances_to_swordsmen() {
    let (mut sim, target) = reported_raid(CampKind::Land, GameDifficulty::Deity, 0);
    let report_turn = sim.game.turn;
    let mut rng = sim.game.rng.clone();
    sim.game.turn = report_turn + 1;
    npc::on_round(&sim.rules, &mut sim.game);
    assert_eq!(raid_kinds(&sim, target), [UnitKind::Warrior]);

    sim.game.turn = report_turn + 2;
    npc::on_round(&sim.rules, &mut sim.game);
    assert_eq!(raid_kinds(&sim, target), [UnitKind::Warrior, UnitKind::Warrior]);
    assert_eq!(sim.game.rng, rng);

    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .extend([
            TechnologyId::Mining,
            TechnologyId::BronzeWorking,
            TechnologyId::IronWorking,
        ]);
    rng.gameplay.below(6).unwrap(); // Mining removes itself and unlocks Masonry and the Wheel.
    let selected = rng.gameplay.below(5).unwrap() as usize; // Iron Working removes itself.
    for offset in 3..=5 {
        sim.game.turn = report_turn + offset;
        npc::on_round(&sim.rules, &mut sim.game);
    }
    assert_eq!(
        raid_kinds(&sim, target),
        [UnitKind::Warrior, UnitKind::Warrior, UnitKind::Swordsman, UnitKind::Slinger, UnitKind::Slinger]
    );
    assert_eq!(sim.game.rng, rng);
    let barbarian = sim
        .game
        .players
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
        .unwrap()
        .1;
    let candidates = [
        TechnologyId::Pottery,
        TechnologyId::AnimalHusbandry,
        TechnologyId::Astrology,
        TechnologyId::Masonry,
        TechnologyId::Wheel,
    ];
    assert_eq!(
        barbarian.research.selected.as_ref(),
        Some(&candidates[selected].into())
    );
}

#[test]
fn ordinary_raid_rosters_and_spacing_follow_difficulty_and_outpost_kind() {
    use CampKind::{Horse, Land, Naval};
    use GameDifficulty::{Chieftain, Deity, Emperor, Immortal, King, Settler, Warlord};
    use UnitClass::{LightCavalry, Melee, NavalMelee, NavalRanged, Ranged};
    let cases: [(CampKind, GameDifficulty, u32, &[UnitClass]); 9] = [
        (Land, Settler, 2, &[Melee]),
        (Horse, Chieftain, 2, &[LightCavalry]),
        (Naval, Settler, 2, &[NavalMelee]),
        (Land, Warlord, 2, &[Melee, Melee, Ranged]),
        (Horse, King, 2, &[LightCavalry, LightCavalry, Ranged]),
        (Naval, Emperor, 2, &[NavalMelee, NavalMelee, NavalRanged]),
        (Land, Immortal, 1, &[Melee, Melee, Melee, Ranged, Ranged]),
        (
            Horse,
            Deity,
            1,
            &[LightCavalry, LightCavalry, LightCavalry, Ranged, Ranged],
        ),
        (
            Naval,
            Deity,
            1,
            &[NavalMelee, NavalMelee, NavalMelee, NavalRanged, NavalRanged],
        ),
    ];
    for (kind, level, interval, expected) in cases {
        let (mut sim, target) = reported_raid(kind, level, 6);
        if kind == Naval && matches!(level, Emperor | Deity) {
            grant_shipbuilding(&mut sim);
        }
        assert_eq!(
            sim.game.world.camps[&RAID_HOME].phase,
            CampPhase::Raiding {
                target,
                remaining: expected.len() as u8,
            },
        );
        let report_turn = sim.game.turn;
        assert!(raid_kinds(&sim, target).is_empty());
        let last_spawn = interval * expected.len() as u32;
        for offset in 1..=last_spawn {
            sim.game.turn = report_turn + offset;
            npc::on_round(&sim.rules, &mut sim.game);
            let deployed = (offset / interval) as usize;
            let raiders = raid_kinds(&sim, target);
            let classes: Vec<_> = raiders
                .iter()
                .map(|&kind| sim.rules.units[kind].class)
                .collect();
            assert_eq!(
                classes,
                expected[..deployed],
                "{kind:?} outpost on {level:?} after {offset} rounds",
            );
        }
        assert_eq!(
            sim.game.world.camps[&RAID_HOME].phase,
            CampPhase::Recovering {
                until: report_turn + last_spawn + 10,
            },
        );
    }
}

fn next_round_barbarian_activation(sim: &mut Simulator) {
    let turn = sim.game.turn;
    while sim.game.turn == turn
        || sim.game.players.get(sim.game.active_player).unwrap().kind != PlayerKind::Barbarian
    {
        sim.execute(sim.game.active_player, Command::EndTurn)
            .unwrap();
    }
}

#[test]
fn saved_raid_keeps_due_round_and_consumes_a_blocked_slot() {
    let (mut sim, target) = reported_raid(CampKind::Naval, GameDifficulty::Prince, 2);
    grant_shipbuilding(&mut sim);
    for (_, player) in sim.game.players.iter_mut() {
        if player.kind == PlayerKind::Major {
            player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
            player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        }
    }
    sim.execute(
        PlayerId(0),
        Command::SetProduction {
            city: target.city,
            production: Production::Unit(UnitKind::Builder.into()),
        },
    )
    .unwrap();
    let report_turn = sim.game.turn;
    next_round_barbarian_activation(&mut sim);
    assert_eq!(sim.game.turn, report_turn + 1);
    assert!(raid_kinds(&sim, target).is_empty());
    next_round_barbarian_activation(&mut sim);
    assert_eq!(sim.game.turn, report_turn + 2);
    assert_eq!(raid_kinds(&sim, target), [UnitKind::Galley]);
    assert_eq!(
        sim.game.world.camps[&RAID_HOME].next_spawn_turn,
        report_turn + 4
    );

    let snapshot = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let coast = sim.game.board.neighbors(RAID_HOME)[2];
    for run in [&mut sim, &mut resumed] {
        next_round_barbarian_activation(run);
        next_round_barbarian_activation(run); // No free Coast on the next primary attempt.
        assert_eq!(run.game.turn, report_turn + 4);
        assert_eq!(raid_kinds(run, target), [UnitKind::Galley]);
        let camp = &run.game.world.camps[&RAID_HOME];
        assert_eq!(camp.next_spawn_turn, report_turn + 6);
        assert_eq!(
            camp.phase,
            CampPhase::Raiding {
                target,
                remaining: 1
            }
        );

        run.game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
        next_round_barbarian_activation(run);
        next_round_barbarian_activation(run);
        assert_eq!(raid_kinds(run, target), [UnitKind::Galley, UnitKind::Quadrireme]);
        let camp = &run.game.world.camps[&RAID_HOME];
        assert_eq!(
            camp.phase,
            CampPhase::Recovering {
                until: run.game.turn + 10
            }
        );
        assert!(camp.raid_roster.is_none());
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        resumed.snapshot_json().unwrap()
    );
}

#[test]
fn scout_report_recruits_existing_raider_and_keeps_elapsed_spawn_time() {
    let (mut sim, target) = raid_outpost(CampKind::Land, GameDifficulty::Prince, 0);
    let initial_spawn = sim.game.world.camps[&RAID_HOME].next_spawn_turn;
    sim.game.systems.environment.speed_percent = 150;
    sim.game.turn = initial_spawn;
    npc::on_round(&sim.rules, &mut sim.game);
    let roaming = sim
        .game
        .systems
        .npc
        .units
        .iter()
        .find_map(|(&id, mission)| (mission.role == Role::Raider { target: None }).then_some(id))
        .unwrap();

    sim.game.turn += 2;
    report_raid(&mut sim, target);
    let camp = &sim.game.world.camps[&RAID_HOME];
    assert_eq!(
        camp.phase,
        CampPhase::Raiding {
            target,
            remaining: 2
        }
    );
    assert_eq!(camp.next_spawn_turn, initial_spawn + 3);
    assert_eq!(
        sim.game.systems.npc.units[&roaming].role,
        Role::Raider {
            target: Some(target)
        }
    );
    assert_eq!(raid_kinds(&sim, target), [UnitKind::Warrior]);

    sim.game.turn += 1;
    npc::on_round(&sim.rules, &mut sim.game);
    assert_eq!(raid_kinds(&sim, target), [UnitKind::Warrior, UnitKind::Warrior]);
    sim.game.turn += 3;
    npc::on_round(&sim.rules, &mut sim.game);
    assert_eq!(raid_kinds(&sim, target), [UnitKind::Warrior, UnitKind::Warrior, UnitKind::Slinger]);
}

#[test]
fn outpost_type_uses_passable_horse_land_in_range_and_gives_coast_priority() {
    let mut sim = blank();
    barbarian(&mut sim.game);
    sim.game.board.wrap_x = true;
    let home = PlotId(120);
    let near = PlotId(138);
    let far = PlotId(137);
    let shore = sim.game.board.neighbors(home)[0];
    assert_eq!(sim.game.board.distance(home, near), Some(6));
    assert_eq!(sim.game.board.distance(home, far), Some(7));
    sim.game.board.get_mut(far).unwrap().resource = Some(ResourceKind::Horses);
    let tile = sim.game.board.get_mut(near).unwrap();
    tile.resource = Some(ResourceKind::Horses);
    tile.terrain = Terrain::Mountain;

    npc::place_camp(&mut sim.game, home).unwrap();
    assert_eq!(sim.game.world.camps[&home].kind, CampKind::Land);
    npc::remove_camp(&mut sim.game, home);
    sim.game.board.get_mut(near).unwrap().terrain = Terrain::Grassland;
    npc::place_camp(&mut sim.game, home).unwrap();
    assert_eq!(sim.game.world.camps[&home].kind, CampKind::Horse);
    npc::remove_camp(&mut sim.game, home);
    sim.game.board.get_mut(shore).unwrap().terrain = Terrain::Coast;
    npc::place_camp(&mut sim.game, home).unwrap();
    assert_eq!(sim.game.world.camps[&home].kind, CampKind::Naval);
}

#[test]
fn reported_mounted_raid_uses_skirmishers_after_machinery_unlocks() {
    let (mut sim, target) = reported_raid(CampKind::Horse, GameDifficulty::Deity, 0);
    let report_turn = sim.game.turn;
    let mut rng = sim.game.rng.clone();
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert(TechnologyId::Archery);
    rng.gameplay.below(6).unwrap(); // Archery makes Horseback Riding available.
    for offset in 1..=4 {
        sim.game.turn = report_turn + offset;
        npc::on_round(&sim.rules, &mut sim.game);
    }
    assert_eq!(
        raid_kinds(&sim, target),
        [
            UnitKind::BarbarianHorseman,
            UnitKind::BarbarianHorseman,
            UnitKind::BarbarianHorseman,
            UnitKind::BarbarianHorseArcher,
        ]
    );
    assert_eq!(sim.game.rng, rng);

    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert(TechnologyId::Machinery);
    rng.gameplay.below(7).unwrap(); // Machinery makes Printing available.
    sim.game.turn = report_turn + 5;
    npc::on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        raid_kinds(&sim, target),
        [
            UnitKind::BarbarianHorseman,
            UnitKind::BarbarianHorseman,
            UnitKind::BarbarianHorseman,
            UnitKind::BarbarianHorseArcher,
            UnitKind::Skirmisher,
        ]
    );
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn mounted_raid_keeps_mobile_ranged_class_without_a_horse_archer() {
    let (mut sim, target) = reported_raid(CampKind::Horse, GameDifficulty::Prince, 0);
    Arc::make_mut(&mut sim.rules)
        .units
        .remove(UnitKind::BarbarianHorseArcher);
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert(TechnologyId::Machinery);
    for _ in 0..3 {
        sim.game.turn += 2;
        npc::on_round(&sim.rules, &mut sim.game);
    }
    assert_eq!(
        raid_kinds(&sim, target),
        [UnitKind::BarbarianHorseman, UnitKind::BarbarianHorseman, UnitKind::Skirmisher]
    );
}

#[test]
fn mounted_wave_uses_generated_raiders_and_progresses_as_majors_research() {
    let mut sim = blank();
    let actor = PlayerId(0);
    let owner = barbarian(&mut sim.game);
    c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, owner);
    let home = PlotId(100);
    let city_plot = PlotId(250);
    let city = found(&mut sim, city_plot);
    assert!(npc::on_round(&sim.rules, &mut sim.game).is_empty());
    sim.game.board.get_mut(PlotId(102)).unwrap().resource = Some(ResourceKind::Horses);
    npc::place_camp(&mut sim.game, home).unwrap();

    for kind in [UnitKind::BarbarianHorseman, UnitKind::BarbarianHorseArcher] {
        let item = Production::Unit(kind.into());
        assert!(c6_sim::query::can_produce(&sim.rules, &sim.game, city, &item).is_err());
        assert!(c6_sim::query::can_purchase(&sim.rules, &sim.game, city, &item, false).is_err());
    }

    let target = RaidTarget {
        city,
        plot: city_plot,
    };
    let camp = sim.game.world.camps.get_mut(&home).unwrap();
    // A carried-forward Prince raid can still have four units pending.
    camp.phase = CampPhase::Raiding {
        target,
        remaining: 4,
    };
    camp.next_spawn_turn = sim.game.turn;
    let snapshot = sim.snapshot_json().unwrap();
    let mut replay = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let mut rng = sim.game.rng.clone();
    for (index, expected) in [
        UnitKind::BarbarianHorseArcher,
        UnitKind::BarbarianHorseman,
        UnitKind::BarbarianHorseArcher,
        UnitKind::Horseman,
    ]
    .into_iter()
    .enumerate()
    {
        if index == 2 {
            for game in [&mut sim.game, &mut replay.game] {
                let researched = &mut game.players.get_mut(actor).unwrap().technologies;
                researched.extend([
                    TechnologyId::AnimalHusbandry,
                    TechnologyId::Archery,
                    TechnologyId::HorsebackRiding,
                ]);
            }
            rng.gameplay.below(5).unwrap(); // Animal Husbandry opens Archery.
            rng.gameplay.below(5).unwrap(); // Archery opens Horseback Riding.
            rng.gameplay.below(4).unwrap(); // Horseback Riding closes that branch for now.
        }
        let events = npc::on_round(&sim.rules, &mut sim.game);
        assert_eq!(events, npc::on_round(&replay.rules, &mut replay.game));
        let raiders: Vec<_> = sim
            .game
            .systems
            .npc
            .units
            .iter()
            .filter(|(_, mission)| {
                mission.home == home
                    && mission.role
                        == Role::Raider {
                            target: Some(target),
                        }
            })
            .map(|(&id, _)| sim.game.units.get(id).unwrap())
            .collect();
        assert_eq!(raiders.len(), index + 1);
        let latest = raiders.last().unwrap();
        assert_eq!(latest.owner, owner);
        assert_eq!(latest.kind, expected);
        assert_eq!(sim.game.board.distance(home, latest.plot), Some(1));
        assert_eq!(sim.game.rng, rng);
        assert_eq!(
            sim.snapshot_json().unwrap(),
            replay.snapshot_json().unwrap()
        );
        sim.game.turn += 2;
        replay.game.turn += 2;
    }
    assert!(matches!(
        sim.game.world.camps[&home].phase,
        CampPhase::Recovering { .. }
    ));
}

#[test]
fn sumerian_dispersal_uses_the_identical_village_pool_and_clears_once() {
    let mut sim = blank();
    let actor = PlayerId(0);
    let settler_plot = PlotId(130);
    found(&mut sim, settler_plot);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Sumeria));
    player.leader = Some(LeaderKind::Gilgamesh);
    barbarian(&mut sim.game);
    let from = PlotId(100);
    let target = sim.game.board.neighbors(from)[0];
    let unit = unit(&mut sim.game, actor, UnitKind::Scout, from);
    let distant = PlotId(310);
    npc::place_camp(&mut sim.game, target).unwrap();
    npc::place_camp(&mut sim.game, distant).unwrap();
    refresh_visibility(&sim.rules, &mut sim.game);
    let remembered = sim.game.board.get(distant).unwrap().clone();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.discovered.insert(distant);
    player.known_plots.insert(distant, remembered);

    let view = sim.player_view().unwrap();
    assert!(view.visible_barbarian_outpost(target));
    assert!(view.known_plot(distant).is_some());
    assert!(!view.is_visible(distant));
    assert!(!view.visible_barbarian_outpost(distant));

    let mut expected = sim.game.clone();
    expected.units.get_mut(unit).unwrap().plot = target;
    let reward = npc::grant_reward(&sim.rules, &mut expected, unit, target).unwrap();

    let report = sim
        .execute(actor, Command::MoveUnit { unit, to: target })
        .unwrap();
    assert!(!sim.game.world.camps.contains_key(&target));
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(target));
    assert!(!view.visible_barbarian_outpost(target));
    assert_eq!(sim.game.rng, expected.rng);
    assert!(village_moments(&sim.game).is_empty());
    assert!(
        report
            .events
            .iter()
            .any(|line| line.contains(&format!("{reward:?}")))
    );
    assert!(!c6_sim::tactics::clear_outpost(
        &sim.rules,
        &mut sim.game,
        unit,
        target
    ));
    assert_eq!(sim.game.rng, expected.rng);
}

#[test]
fn barbarian_auto_razes_nonoriginal_even_if_it_is_the_current_seat() {
    let mut sim = blank();
    let original = found(&mut sim, PlotId(100));
    let target = found(&mut sim, PlotId(110));
    let actor = PlayerId(0);
    sim.game.players.get_mut(actor).unwrap().capital = Some(target);
    assert!(c6_sim::capital::is_protected(&sim.game, original));
    assert!(!c6_sim::capital::is_protected(&sim.game, target));
    let barb = barbarian(&mut sim.game);
    let from = sim.game.board.neighbors(PlotId(110))[0];
    let attacker = unit(&mut sim.game, barb, UnitKind::Warrior, from);
    sim.game.cities.get_mut(target).unwrap().hp = 1;
    sim.game.active_player = barb;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        barb,
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker,
            target: AttackTarget::City(target),
        },
    )
    .unwrap();
    assert!(!sim.game.cities.contains(target));
    assert!(sim.game.cities.contains(original));
    assert!(!sim.game.systems.pending_captures.contains_key(&target));
    assert_eq!(sim.game.players.get(actor).unwrap().capital, Some(original));
}

#[test]
fn naval_barbarian_auto_raze_leaves_the_ship_on_water() {
    let mut sim = blank();
    found(&mut sim, PlotId(100));
    let target_plot = PlotId(110);
    let target = found(&mut sim, target_plot);
    let barb = barbarian(&mut sim.game);
    let water = sim.game.board.neighbors(target_plot)[0];
    sim.game.board.get_mut(water).unwrap().terrain = Terrain::Coast;
    let attacker = unit(&mut sim.game, barb, UnitKind::Galley, water);
    sim.game.cities.get_mut(target).unwrap().hp = 1;
    sim.game.active_player = barb;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        barb,
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Melee,
            attacker,
            target: AttackTarget::City(target),
        },
    )
    .unwrap();
    assert!(!sim.game.cities.contains(target));
    assert_eq!(sim.game.units.get(attacker).unwrap().plot, water);
    assert!(!sim.game.systems.pending_captures.contains_key(&target));
}

#[test]
fn sites_and_wonder_footprints_exclude_each_other() {
    use c6_sim::geography::{NaturalWonder, place_wonder};

    let mut sim = blank();
    barbarian(&mut sim.game);
    let village = PlotId(100);
    let camp = PlotId(101);
    let wonder = PlotId(102);
    for plot in [village, camp, wonder] {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Desert;
    }
    npc::place_village(&mut sim.game, village).unwrap();
    npc::place_camp(&mut sim.game, camp).unwrap();
    for plot in [village, camp] {
        assert!(place_wonder(&mut sim.game, NaturalWonder::DelicateArch, [plot].into()).is_err());
    }
    place_wonder(&mut sim.game, NaturalWonder::DelicateArch, [wonder].into()).unwrap();
    assert!(npc::place_camp(&mut sim.game, wonder).is_err());
    assert!(npc::place_village(&mut sim.game, wonder).is_err());
}

#[test]
fn sea_rise_removes_sites_and_releases_camp_units_without_a_reward() {
    let mut sim = blank();
    let barbarians = barbarian(&mut sim.game);
    let camp = PlotId(100);
    let village = PlotId(101);
    npc::place_camp(&mut sim.game, camp).unwrap();
    npc::place_village(&mut sim.game, village).unwrap();
    npc::on_round(&sim.rules, &mut sim.game);
    let camp_units: Vec<_> = sim
        .game
        .systems
        .npc
        .units
        .iter()
        .filter_map(|(&unit, memory)| (memory.home == camp).then_some(unit))
        .collect();
    assert!(!camp_units.is_empty());
    let spawned = &sim.game.flow.pending_events;
    assert_eq!(spawned.len(), camp_units.len());
    assert!(spawned.iter().all(|event| matches!(
        event,
        c6_sim::engine::GameEvent::UnitCreated { actor, .. } if *actor == barbarians
    )));
    let major_rewards = |game: &Game| {
        game.players
            .iter()
            .filter(|(_, player)| player.kind == PlayerKind::Major)
            .map(|(id, player)| {
                (
                    id,
                    player.gold.cents(),
                    player.faith.hundredths(),
                    player.era_score,
                    player.units.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    let before = major_rewards(&sim.game);

    vegetation_fixture::neutral_climate(&mut sim.game);
    for plot in [camp, village] {
        sim.game
            .systems
            .environment
            .hazards
            .entry(plot)
            .or_default()
            .lowland = Some(1);
    }
    vegetation_fixture::advance_climate_to(&sim.rules, &mut sim.game, 4);
    for plot in [camp, village] {
        assert!(sim.game.systems.environment.hazards[&plot].submerged);
    }
    assert!(!sim.game.world.camps.contains_key(&camp));
    assert!(!sim.game.systems.npc.villages.contains(&village));
    assert!(!sim.game.systems.npc.units.values().any(|m| m.home == camp));
    assert!(camp_units.iter().all(|&id| sim.game.units.contains(id)));
    assert_eq!(major_rewards(&sim.game), before);
    assert_eq!(sim.game.flow.pending_events.len(), camp_units.len());
    assert!(village_moments(&sim.game).is_empty());
}

#[test]
fn only_unseen_sites_are_eligible_for_round_respawn() {
    let mut sim = blank();
    let barbarians = barbarian(&mut sim.game);
    assert!(npc::on_round(&sim.rules, &mut sim.game).is_empty());
    sim.game.systems.npc.spawn_new_camps = true;
    let actor = PlayerId(0);
    sim.game.players.get_mut(actor).unwrap().visible = sim.game.board.ids().collect();
    let before = sim.game.rng.clone();
    npc::on_round(&sim.rules, &mut sim.game);
    assert!(sim.game.world.camps.is_empty());
    assert_eq!(sim.game.rng, before);

    let site = PlotId(100);
    sim.game.players.get_mut(actor).unwrap().visible.clear();
    sim.game.players.get_mut(barbarians).unwrap().visible =
        sim.game.board.ids().filter(|&plot| plot != site).collect();
    let mut expected = sim.game.rng.clone();
    assert_eq!(expected.gameplay.below(1), Some(0));
    assert_eq!(expected.gameplay.below(1), Some(0));
    let variant = expected.gameplay.below(10).unwrap() + 1;
    npc::on_round(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.game.world.camps.keys().copied().collect::<Vec<_>>(),
        [site]
    );
    assert_eq!(
        u32::from(
            npc::camp_tribe_name(&sim.game, site)
                .unwrap()
                .variant
                .ordinal()
        ),
        variant
    );
    assert_eq!(sim.game.rng, expected);
}

#[test]
fn early_village_pool_filters_unavailable_effects_and_credits_named_boosts() {
    use npc::Reward;
    let mut sim = blank();
    found(&mut sim, PlotId(110));
    sim.game.turn = 39;
    sim.game.systems.environment.speed_percent = 200;
    let actor = PlayerId(0);
    let plot = PlotId(100);
    let warrior = unit(&mut sim.game, actor, UnitKind::Warrior, plot);
    let mut saw_gold = false;
    let mut saw_eureka = false;
    for seed in 0..64 {
        let mut game = sim.game.clone();
        game.rng.gameplay = Rng::new(seed);
        match npc::grant_reward(&sim.rules, &mut game, warrior, plot).unwrap() {
            Reward::Gold(amount) => {
                saw_gold = true;
                assert_eq!(amount, 8000);
            }
            Reward::Eurekas(keys) => {
                saw_eureka = true;
                assert_eq!(keys.len(), 1);
                let player = game.players.get(actor).unwrap();
                assert!(player.boosted_techs.contains(&keys[0]));
                assert!(player.research.invested(&keys[0].into()) > 0);
            }
            Reward::Faith(_)
            | Reward::Technology(_)
            | Reward::Heal { .. }
            | Reward::Resource { .. }
            | Reward::StrategicResources => {
                panic!("reward is unavailable to this visitor");
            }
            Reward::Unit { kind, .. } => assert_ne!(kind, UnitKind::Trader),
            _ => {}
        }
    }
    assert!(saw_gold && saw_eureka);
}

#[path = "support/government.rs"]
mod government_fixture;
#[test]
fn anarchy_sumerian_camp_clear_runs_reward_rng_and_callbacks_with_zero_gold() {
    let mut sim = blank();
    let actor = PlayerId(0);
    found(&mut sim, PlotId(130));
    let p = sim.game.players.get_mut(actor).unwrap();
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Sumeria));
    p.leader = Some(LeaderKind::Gilgamesh);
    barbarian(&mut sim.game);
    let from = PlotId(100);
    let target = sim.game.board.neighbors(from)[0];
    let u = unit(&mut sim.game, actor, UnitKind::Scout, from);
    npc::place_camp(&mut sim.game, target).unwrap();
    refresh_visibility(&sim.rules, &mut sim.game);
    let mut control = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    government_fixture::enter(&sim.rules, &mut sim.game, actor);
    let gold = sim.game.players.get(actor).unwrap().gold.cents();
    let before_rng = sim.game.rng.clone();
    sim.execute(
        actor,
        Command::MoveUnit {
            unit: u,
            to: target,
        },
    )
    .unwrap();
    control
        .execute(
            actor,
            Command::MoveUnit {
                unit: u,
                to: target,
            },
        )
        .unwrap();
    assert_eq!(sim.game.players.get(actor).unwrap().gold.cents(), gold);
    assert_eq!(sim.game.rng, control.game.rng);
    let receipts = &sim.game.systems.npc.village_reward_receipts;
    assert_eq!(receipts, &control.game.systems.npc.village_reward_receipts);
    assert_eq!(receipts[&actor].values().sum::<u32>(), 1);
    assert_ne!(sim.game.rng, before_rng);
    assert!(!sim.game.world.camps.contains_key(&target));
    assert!(sim.game.units.get(u).unwrap().movement.is_empty());
}

#[test]
fn barbarian_captive_keeps_its_tribe_after_outpost_removal_and_can_be_rescued() {
    let mut sim = blank();
    let major = PlayerId(0);
    let barbarian = barbarian(&mut sim.game);
    let home = PlotId(60);
    let capture_plot = PlotId(100);
    let from = sim.game.board.neighbors(capture_plot)[0];
    let raider = unit(&mut sim.game, barbarian, UnitKind::Warrior, from);
    unit(&mut sim.game, major, UnitKind::Builder, capture_plot);
    let rescuer = unit(&mut sim.game, major, UnitKind::Warrior, PlotId(350));
    npc::place_camp(&mut sim.game, home).unwrap();
    sim.game.systems.npc.units.insert(
        raider,
        npc::CampUnit {
            home,
            role: Role::Raider { target: None },
        },
    );
    sim.game.active_player = barbarian;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        barbarian,
        Command::MoveUnit {
            unit: raider,
            to: capture_plot,
        },
    )
    .unwrap();

    let captor = sim.game.units.get(raider).unwrap();
    assert_eq!(captor.movement, c6_sim::MovementPoints::from_whole(2));
    assert_eq!(captor.attacks_remaining, 1);
    let captive = captured_unit_at(&sim, barbarian, UnitKind::Builder, capture_plot);
    let builder = sim.game.units.get(captive).unwrap();
    assert_eq!(builder.owner, barbarian);
    assert_eq!(builder.plot, capture_plot);
    assert!(builder.movement.is_empty());
    assert_eq!(c6_sim::tactics::escort(&sim.game, captive), None);
    assert_eq!(sim.game.systems.npc.captives[&captive], Some(0));
    assert_eq!(sim.game.systems.npc.units[&raider].home, home);
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), barbarian);
    assert!(matches!(
        view.known_npc_mission(captive),
        Some(npc::UnitMission::Captive { outpost: Some(plot) }) if plot == home
    ));

    assert!(npc::remove_camp(&mut sim.game, home));
    assert_eq!(sim.game.units.get(captive).unwrap().plot, capture_plot);
    assert_eq!(sim.game.systems.npc.captives[&captive], Some(0));
    assert!(matches!(
        sim.player_view().unwrap().known_npc_mission(captive),
        Some(npc::UnitMission::Captive { outpost: Some(plot) }) if plot == home
    ));
    assert!(sim.game.units.contains(raider));
    assert!(!sim.game.systems.npc.units.contains_key(&raider));
    next_barbarian_activation(&mut sim, barbarian);
    npc::place_camp(&mut sim.game, home).unwrap();
    assert_eq!(sim.game.systems.npc.camp_history, [home, home]);
    assert_eq!(sim.game.systems.npc.captives[&captive], Some(0));

    let raider_destination = sim.game.board.neighbors(capture_plot)[1];
    sim.execute(
        barbarian,
        Command::MoveUnit {
            unit: raider,
            to: raider_destination,
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(captive).unwrap().plot, capture_plot);
    sim.game.units.get_mut(rescuer).unwrap().plot = from;
    sim.execute(barbarian, Command::EndTurn).unwrap();
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), major);
    assert!(view.is_visible(capture_plot));
    assert!(
        view.entity_knowledge()
            .unwrap()
            .units
            .current(captive)
            .is_some()
    );
    assert!(view.known_npc_mission(captive).is_none());
    assert!(view.known_npc_mission(rescuer).is_none());
    sim.execute(
        major,
        Command::System(SystemCommand::Tactics(Tactical::CaptureCivilian {
            unit: rescuer,
            target: captive,
        })),
    )
    .unwrap();
    let rescued = captured_unit_at(&sim, major, UnitKind::Builder, capture_plot);
    assert!(!sim.game.systems.npc.captives.contains_key(&captive));
    assert!(!sim.game.systems.npc.captives.contains_key(&rescued));
}

fn captured_unit_at(sim: &Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    sim.game
        .units
        .iter()
        .find_map(|(id, unit)| {
            (unit.owner == owner && unit.kind == kind && unit.plot == plot).then_some(id)
        })
        .expect("capture left a civilian of the same kind on the plot")
}

fn next_barbarian_activation(sim: &mut Simulator, barbarian: PlayerId) {
    for id in [PlayerId(0), PlayerId(1), barbarian] {
        let player = sim.game.players.get_mut(id).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    assert_eq!(sim.game.active_player, barbarian);
    next_round_barbarian_activation(sim);
    assert_eq!(sim.game.active_player, barbarian);
}

#[test]
fn barbarian_settler_capture_creates_no_escort_or_outpost_route() {
    let mut sim = blank();
    let city = found(&mut sim, PlotId(130));
    let major = PlayerId(0);
    sim.execute(
        major,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    )
    .unwrap();
    let barbarians = barbarian(&mut sim.game);
    c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, barbarians);
    let capture = PlotId(100);
    let home = PlotId(108);
    let nearer = PlotId(96);
    let raider = unit(&mut sim.game, barbarians, UnitKind::Warrior, PlotId(101));
    let captive = unit(&mut sim.game, major, UnitKind::Settler, capture);
    for camp in [home, nearer] {
        npc::place_camp(&mut sim.game, camp).unwrap();
        let guardian = unit(&mut sim.game, barbarians, UnitKind::Spearman, camp);
        sim.game.systems.npc.units.insert(
            guardian,
            npc::CampUnit {
                home: camp,
                role: Role::Guardian,
            },
        );
    }
    sim.game.systems.npc.units.insert(
        raider,
        npc::CampUnit {
            home,
            role: Role::Raider { target: None },
        },
    );
    sim.game.active_player = barbarians;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        barbarians,
        Command::System(SystemCommand::Tactics(Tactical::CaptureCivilian {
            unit: raider,
            target: captive,
        })),
    )
    .unwrap();
    let captive = captured_unit_at(&sim, barbarians, UnitKind::Settler, capture);
    let settler = sim.game.units.get(captive).unwrap();
    assert_eq!(settler.kind, UnitKind::Settler);
    assert_eq!(settler.owner, barbarians);
    assert_eq!(settler.plot, capture);
    assert!(settler.movement.is_empty());
    assert_eq!(
        sim.game.units.get(raider).unwrap().movement,
        c6_sim::MovementPoints::from_whole(2)
    );
    assert_eq!(c6_sim::tactics::escort(&sim.game, captive), None);

    for _ in 0..2 {
        next_barbarian_activation(&mut sim, barbarians);
        assert_eq!(c6_sim::tactics::escort(&sim.game, captive), None);
        assert_eq!(sim.game.units.get(captive).unwrap().plot, capture);
        assert_eq!(sim.game.units.get(raider).unwrap().plot, capture);
        assert_eq!(
            sim.game.units.get(raider).unwrap().standing_order,
            c6_sim::model::StandingOrder::None
        );
    }
    assert_eq!(sim.game.systems.npc.captives[&captive], Some(0));
    assert_eq!(sim.game.systems.npc.units[&raider].home, home);
    let snapshot = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);
}

#[test]
fn barbarian_captive_safety_uses_the_saved_activation_influence_and_checked_steps() {
    let mut sim = blank();
    let major = PlayerId(0);
    let barbarians = barbarian(&mut sim.game);
    c6_sim::district_pricing::refresh(&sim.rules, &mut sim.game, barbarians);
    let capture = PlotId(100);
    let archer = unit(&mut sim.game, major, UnitKind::Archer, PlotId(99));
    let raider = unit(&mut sim.game, barbarians, UnitKind::Warrior, PlotId(101));
    let captive = unit(&mut sim.game, major, UnitKind::Builder, capture);
    sim.game.units.get_mut(archer).unwrap().movement = c6_sim::MovementPoints::ZERO;
    sim.game.active_player = barbarians;
    refresh_visibility(&sim.rules, &mut sim.game);
    sim.execute(
        barbarians,
        Command::System(SystemCommand::Tactics(Tactical::CaptureCivilian {
            unit: raider,
            target: captive,
        })),
    )
    .unwrap();
    let captive = captured_unit_at(&sim, barbarians, UnitKind::Builder, capture);
    next_barbarian_activation(&mut sim, barbarians);
    assert_eq!(sim.game.units.get(captive).unwrap().plot, capture);
    assert!(sim.game.systems.npc.captive_influence[&capture] > 0);

    let view = sim.player_view().unwrap();
    assert!(!matches!(
        NpcPolicy::new(3).choose_view(&view).unwrap(),
        Some(Command::MoveUnit { unit, .. } | Command::MoveTo { unit, .. }) if unit == captive
    ));

    // Moving a threat out of sight after activation does not rebuild the map.
    sim.game.units.get_mut(archer).unwrap().plot = PlotId(361);
    refresh_visibility(&sim.rules, &mut sim.game);
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(Arc::clone(&sim.rules), &snapshot).unwrap();
    assert_eq!(
        restored.game.systems.npc.captive_influence,
        sim.game.systems.npc.captive_influence
    );
    let before = restored.game.units.get(captive).unwrap().movement;
    sim.execute(barbarians, Command::EndTurn).unwrap();
    restored.execute(barbarians, Command::EndTurn).unwrap();
    assert_eq!(
        restored.snapshot_json().unwrap(),
        sim.snapshot_json().unwrap()
    );
    let escaped = restored.game.units.get(captive).unwrap();
    assert_ne!(escaped.plot, capture);
    assert!(escaped.movement < before);
    assert_eq!(restored.game.units.get(raider).unwrap().plot, capture);
    assert_eq!(escaped.owner, barbarians);
    assert!(restored.game.systems.npc.captive_influence.is_empty());
}

#[test]
fn barbarian_captive_safety_prefers_spending_movement_and_avoids_fallout() {
    let mut sim = blank();
    let barbarians = barbarian(&mut sim.game);
    let player = sim.game.players.get_mut(barbarians).unwrap();
    player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    let origin = PlotId(100);
    let flat = PlotId(124);
    let hill = PlotId(101);
    let captive = unit(&mut sim.game, barbarians, UnitKind::Settler, origin);
    let movement = c6_sim::MovementPoints::from_whole(2);
    let state = sim.game.units.get_mut(captive).unwrap();
    state.movement = movement;
    state.movement_start = Some(movement);
    sim.game.systems.npc.captives.insert(captive, None);
    sim.game
        .systems
        .tactics
        .civilian_origins
        .insert(captive, PlayerId(0));
    sim.game.systems.npc.captive_influence.insert(origin, 1);
    for plot in [origin, flat, hill] {
        for next in sim.game.board.neighbors(plot) {
            if ![origin, flat, hill].contains(&next) {
                sim.game.board.get_mut(next).unwrap().terrain = Terrain::Mountain;
            }
        }
    }
    sim.game.board.get_mut(hill).unwrap().hills = true;
    sim.game.board.set_river(origin, flat, false);
    sim.game.board.set_river(origin, hill, false);
    sim.game.active_player = barbarians;
    refresh_visibility(&sim.rules, &mut sim.game);

    let mut fallout = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    fallout
        .game
        .systems
        .air
        .fallout
        .insert(hill, fallout.game.turn + 2);
    sim.execute(barbarians, Command::EndTurn).unwrap();
    fallout.execute(barbarians, Command::EndTurn).unwrap();
    let clear = sim.game.units.get(captive).unwrap();
    assert_eq!(clear.plot, hill);
    assert!(clear.movement.is_empty());
    let detour = fallout.game.units.get(captive).unwrap();
    assert_eq!(detour.plot, flat);
    assert_eq!(detour.movement, c6_sim::MovementPoints::ONE);
}
