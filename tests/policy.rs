use c6_sim::model::DistrictKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::model::UnitKind;
use c6_sim::{
    MovementPoints, Simulator,
    engine::{AttackMode, AttackTarget, Command, Obligation},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, District, PlayerKind, Plot, Production, Terrain, Unit},
    policy::{NpcPolicy, Policy, RandomPolicy},
    research::ResearchKind,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    visibility::refresh_visibility,
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);

fn fixture(kind: PlayerKind) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.environment.hazards.clear();
    game.board.plots.fill(Plot {
        terrain: Terrain::Grassland,
        ..Default::default()
    });
    game.board.clear_rivers();
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    game.players.get_mut(ACTOR).unwrap().kind = kind;
    game.active_player = ACTOR;
    game.diplomacy.relation_mut(ACTOR, RIVAL).at_war = true;
    Simulator { game, rules }
}

fn add_unit(sim: &mut Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId, hp: i32) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    refresh_visibility(&sim.rules, &mut sim.game);
    id
}

fn add_city(sim: &mut Simulator, owner: PlayerId, plot: PlotId) -> CityId {
    let id = sim.game.cities.insert(City {
        owner,
        founder: owner,
        name: "Capital".into(),
        plot,
        hp: 200,
        population: 1,
        territory: [plot].into(),
        ..Default::default()
    });
    let center = sim.game.districts.insert(District {
        city: id,
        kind: DistrictKind::CityCenter,
        plot,
        ..Default::default()
    });
    sim.game.cities.get_mut(id).unwrap().districts.push(center);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.city = Some(id);
    tile.district = Some(center);
    tile.owner = Some(owner);
    sim.game.players.get_mut(owner).unwrap().cities.push(id);
    refresh_visibility(&sim.rules, &mut sim.game);
    id
}

#[test]
fn random_is_seeded_legal_and_explicitly_ends() {
    let mut sim = fixture(PlayerKind::Major);
    add_unit(&mut sim, ACTOR, UnitKind::Warrior, PlotId(100), 100);
    let view = sim.player_view().unwrap();
    let mut a = RandomPolicy::with_budget(19, 2);
    let mut b = RandomPolicy::with_budget(19, 2);
    for _ in 0..3 {
        let chosen = a.choose_view(&view).unwrap().unwrap();
        assert_eq!(Some(chosen.clone()), b.choose_view(&view).unwrap());
        assert!(view.allows(&chosen).unwrap());
    }
    assert_eq!(a.choose_view(&view).unwrap(), Some(Command::EndTurn));
}

#[test]
fn mandatory_choices_precede_budget_and_end_turn() {
    let mut sim = fixture(PlayerKind::Major);
    let city = add_city(&mut sim, ACTOR, PlotId(100));
    sim.execute(
        ACTOR,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    )
    .unwrap();
    sim.game.players.get_mut(ACTOR).unwrap().research.selected = None;
    let mut policy = RandomPolicy::with_budget(0, 1);
    let view = sim.player_view().unwrap();
    assert_eq!(view.obligations(), [Obligation::Research]);
    let mut last = None;
    for _ in 0..3 {
        let choice = policy.choose_view(&view).unwrap().unwrap();
        assert!(matches!(
            choice,
            Command::ChooseResearch { .. }
                | Command::ChooseResearchDestination {
                    kind: ResearchKind::Technology,
                    ..
                }
                | Command::AppendResearchDestination {
                    kind: ResearchKind::Technology,
                    ..
                }
        ));
        last = Some(choice);
    }
    sim.execute(ACTOR, last.unwrap()).unwrap();
    let view = sim.player_view().unwrap();
    assert_eq!(policy.choose_view(&view).unwrap(), Some(Command::EndTurn));
}

#[test]
fn settling_is_not_diluted_by_movement_count() {
    let mut sim = fixture(PlayerKind::Major);
    let settler = add_unit(&mut sim, ACTOR, UnitKind::Settler, PlotId(100), 100);
    let view = sim.player_view().unwrap();
    assert!(view.move_unit_destinations(settler).len() > 1);
    assert!(matches!(
        RandomPolicy::new(8).choose_view(&view).unwrap(),
        Some(Command::FoundCity { settler: chosen, .. }) if chosen == settler
    ));
}

#[test]
fn npc_attacks_visible_vulnerable_enemy() {
    for (kind, mode) in [
        (UnitKind::Warrior, AttackMode::Melee),
        (UnitKind::Archer, AttackMode::Ranged),
    ] {
        let mut sim = fixture(PlayerKind::Barbarian);
        let origin = PlotId(100);
        let attacker = add_unit(&mut sim, ACTOR, kind, origin, 100);
        let neighbors = sim.game.board.neighbors(origin);
        add_unit(&mut sim, RIVAL, UnitKind::Warrior, neighbors[0], 90);
        add_unit(&mut sim, RIVAL, UnitKind::Scout, neighbors[0], 1);
        add_unit(&mut sim, RIVAL, UnitKind::Warrior, neighbors[1], 15);
        let attack = |plot| Command::Attack {
            mode,
            attacker,
            target: AttackTarget::Plot(plot),
        };
        let view = sim.player_view().unwrap();
        assert!(view.allows(&attack(neighbors[0])).unwrap());
        assert!(view.allows(&attack(neighbors[1])).unwrap());
        assert_eq!(
            NpcPolicy::new(1).choose_view(&view).unwrap(),
            Some(attack(neighbors[1]))
        );
    }
}

#[test]
fn city_state_develops_instead_of_expanding() {
    let mut sim = fixture(PlayerKind::CityState);
    let city = add_city(&mut sim, ACTOR, PlotId(100));
    add_unit(&mut sim, ACTOR, UnitKind::Builder, PlotId(100), 100);
    let view = sim.player_view().unwrap();
    let suggested = NpcPolicy::new(12).choose_view(&view).unwrap().unwrap();
    assert!(view.allows(&suggested).unwrap());
    assert!(matches!(
        suggested,
        Command::SetProduction { city: target, production: Production::Building(_) | Production::District { .. } } if target == city
    ));
}

#[test]
fn policy_selection_preserves_game_state() {
    let sim = fixture(PlayerKind::Major);
    let before = sim.snapshot_json().unwrap();
    let view = sim.player_view().unwrap();
    RandomPolicy::new(1).choose_view(&view).unwrap().unwrap();
    assert_eq!(before, sim.snapshot_json().unwrap());
}

#[test]
fn city_states_and_free_cities_do_not_conquer_other_cities() {
    for kind in [PlayerKind::CityState, PlayerKind::FreeCities] {
        let mut sim = fixture(kind);
        let origin = PlotId(100);
        let attacker = add_unit(&mut sim, ACTOR, UnitKind::Warrior, origin, 100);
        let rival_plot = sim.game.board.neighbors(origin)[0];
        add_city(&mut sim, RIVAL, rival_plot);
        let attack = Command::Attack {
            mode: AttackMode::Melee,
            attacker,
            target: AttackTarget::Plot(rival_plot),
        };
        let view = sim.player_view().unwrap();
        assert!(view.allows(&attack).unwrap());
        for seed in 0..8 {
            assert_ne!(
                NpcPolicy::new(seed).choose_view(&view).unwrap(),
                Some(attack.clone())
            );
        }
    }
}

#[test]
fn barbarian_raider_approaches_observed_enemy() {
    let mut sim = fixture(PlayerKind::Barbarian);
    let origin = PlotId(100);
    let unit = add_unit(&mut sim, ACTOR, UnitKind::Warrior, origin, 100);
    let enemy = PlotId(102);
    add_unit(&mut sim, RIVAL, UnitKind::Warrior, enemy, 100);
    let view = sim.player_view().unwrap();
    let command = NpcPolicy::new(1).choose_view(&view).unwrap().unwrap();
    let Command::MoveUnit { unit: mover, to } = command else {
        panic!("expected a Warrior move, got {command:?}");
    };
    assert_eq!(mover, unit);
    assert!(sim.game.board.distance(to, enemy) < sim.game.board.distance(origin, enemy));
}
