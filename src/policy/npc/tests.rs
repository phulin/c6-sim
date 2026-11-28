use super::*;
use crate::model::DistrictKind;
use crate::{
    MovementPoints, Simulator,
    engine::Obligation,
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{City, StandingOrder, Unit},
    npc::{CampUnit, Role},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::{PendingCapture, SystemCommand},
    tactics::{EscortMembership, UnitTactics},
};
use std::sync::Arc;

fn fixture() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            seed: 49,
            major_players: 2,
            city_states: 1,
            barbarians: true,
            ..Default::default()
        },
    )
    .unwrap();
    Simulator { rules, game }
}

fn actor_of(sim: &Simulator, kind: PlayerKind) -> PlayerId {
    sim.game
        .players
        .iter()
        .find(|(_, player)| player.kind == kind)
        .unwrap()
        .0
}

fn authored_city(sim: &mut Simulator, owner: PlayerId, plot: PlotId) -> CityId {
    let id = sim.game.cities.insert(City {
        owner,
        founder: owner,
        name: "Test City".into(),
        hp: 200,
        population: 1,
        plot,
        territory: [plot].into_iter().collect(),
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().cities.push(id);
    let tile = sim.game.board.get_mut(plot).unwrap();
    tile.city = Some(id);
    tile.owner = Some(owner);
    id
}

fn budgeted(seed: u64, view: &PlayerView<'_>) -> NpcPolicy {
    let mut policy = NpcPolicy::new(seed);
    policy.activation.begin(view.turn(), view.player());
    for _ in 0..policy.activation.budget {
        policy.activation.record(&Command::EndTurn);
    }
    policy
}

fn assert_choice(
    policy: &mut NpcPolicy,
    view: &PlayerView<'_>,
    choices: &[Command],
) -> Option<Command> {
    let mut rng = policy.rng.clone();
    let expected = rng
        .below(choices.len() as u32)
        .map(|i| choices[i as usize].clone());
    let already_active = policy.activation.current == Some((view.turn(), view.player()));
    let mut used = if already_active {
        policy.activation.used.clone()
    } else {
        Vec::new()
    };
    used.extend(expected.iter().cloned());
    let selected = policy.choose_view(view).unwrap();
    assert_eq!(selected, expected);
    assert_eq!(policy.rng, rng);
    assert_eq!(
        policy.activation.current,
        Some((view.turn(), view.player()))
    );
    assert_eq!(policy.activation.count, used.len());
    assert_eq!(policy.activation.used, used);
    selected
}

#[test]
fn budgeted_stock_npcs_draw_once_for_end_turn() {
    let mut sim = fixture();
    let barbarian = actor_of(&sim, PlayerKind::Barbarian);
    let city_state = actor_of(&sim, PlayerKind::CityState);
    for (actor, kind) in [
        (barbarian, PlayerKind::Barbarian),
        (city_state, PlayerKind::CityState),
        (city_state, PlayerKind::FreeCities),
    ] {
        sim.game.active_player = actor;
        sim.game.players.get_mut(actor).unwrap().kind = kind;
        let view = sim.player_view().unwrap();
        assert!(view.obligations().is_empty());
        let mut borrowed = budgeted(7, &view);
        assert_choice(&mut borrowed, &view, &[Command::EndTurn]);
        assert_eq!(borrowed.activation.count, borrowed.activation.budget + 1);
    }
}

#[test]
fn budgeted_end_turn_respects_authored_transfer_preflight() {
    let mut sim = fixture();
    sim.game.active_player = actor_of(&sim, PlayerKind::Barbarian);
    let city = authored_city(&mut sim, PlayerId(0), PlotId(0));
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .districts
        .push(DistrictId(u32::MAX));
    let view = sim.player_view().unwrap();
    assert!(view.obligations().is_empty());
    assert!(!view.can_end_turn());
    let mut borrowed = budgeted(3, &view);
    assert_choice(&mut borrowed, &view, &[]);
}

#[test]
fn captured_city_ties_keep_order_even_after_budget_is_used() {
    let mut sim = fixture();
    let actor = actor_of(&sim, PlayerKind::CityState);
    sim.game.active_player = actor;
    for plot in [PlotId(5), PlotId(8)] {
        let city = authored_city(&mut sim, actor, plot);
        sim.game.systems.pending_captures.insert(
            city,
            PendingCapture {
                captor: actor,
                previous_owner: PlayerId(0),
            },
        );
    }
    let view = sim.player_view().unwrap();
    let expected: Vec<_> = view
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .filter(|command| view.obligations().iter().any(|need| need.resolves(command)))
        .collect();
    assert!(expected.len() > 1);
    assert_eq!(
        view.captured_city_options().as_deref(),
        Some(expected.as_slice())
    );
    for seed in 0..16 {
        assert_choice(&mut budgeted(seed, &view), &view, &expected);
    }

    // A stale marker still blocks End Turn when the required choice is unavailable.
    sim.game.cities = Default::default();
    sim.game.players.get_mut(actor).unwrap().cities.clear();
    let view = sim.player_view().unwrap();
    assert_choice(&mut budgeted(9, &view), &view, &[]);
}

#[test]
fn research_and_civic_ties_keep_order_and_activation() {
    let mut sim = fixture();
    let actor = sim.game.active_player;
    let founding = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .unwrap();
    sim.execute(
        actor,
        Command::FoundCity {
            settler: founding.settler,
            name: founding.suggested_name,
        },
    )
    .unwrap();
    let city = sim.game.players.get(actor).unwrap().cities[0];
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
    )
    .unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .civic_research
        .selected = None;
    let view = sim.player_view().unwrap();
    let actions = view.action_space().unwrap();
    assert_eq!(
        view.obligations(),
        [Obligation::Research, Obligation::Civic]
    );
    let choices: Vec<_> = actions
        .representative_commands()
        .into_iter()
        .filter(|c| view.obligations().iter().any(|o| o.resolves(c)))
        .collect();
    let sample = NpcPolicy::new(0);
    assert_eq!(sample.borrowed_choices(&view).unwrap().commands, choices);
    for seed in 0..16 {
        assert_choice(&mut NpcPolicy::new(seed), &view, &choices);
    }
}

#[test]
fn shared_scoring_and_readiness_use_own_missions_and_current_sightings() {
    let mut sim = fixture();
    let actor = actor_of(&sim, PlayerKind::Barbarian);
    let rival = PlayerId(0);
    sim.game.active_player = actor;
    sim.game.units = Default::default();
    sim.game.systems.tactics.units.clear();
    sim.game.systems.npc.units.clear();
    sim.game.systems.npc.captives.clear();
    for (_, player) in sim.game.players.iter_mut() {
        player.units.clear();
    }
    let add = |sim: &mut Simulator, owner, plot, kind: &str, hp| {
        let unit = sim.game.units.insert(Unit {
            owner,
            kind: kind.into(),
            plot,
            hp,
            movement: MovementPoints::ONE,
            ..Default::default()
        });
        sim.game.players.get_mut(owner).unwrap().units.push(unit);
        unit
    };
    let source = PlotId(sim.game.board.width + 1);
    let to = sim.game.board.neighbors(source)[0];
    let raider = add(&mut sim, actor, source, "warrior", 100);
    let captive = add(&mut sim, actor, source, "builder", 100);
    let rival_unit = add(&mut sim, rival, to, "warrior", 13);
    let hidden_spy = add(&mut sim, rival, to, "spy", 25);
    sim.game.systems.tactics.units.insert(
        raider,
        UnitTactics {
            escort: Some(EscortMembership::Anchor {
                companions: vec![captive],
            }),
            ..Default::default()
        },
    );
    sim.game.systems.tactics.units.insert(
        captive,
        UnitTactics {
            escort: Some(EscortMembership::Companion { anchor: raider }),
            ..Default::default()
        },
    );
    sim.game.systems.npc.units.insert(
        raider,
        CampUnit {
            home: source,
            role: Role::Raider {
                target: Some(crate::npc::RaidTarget {
                    city: CityId(0),
                    plot: to,
                }),
            },
        },
    );
    sim.game.systems.npc.units.insert(
        rival_unit,
        CampUnit {
            home: source,
            role: Role::Guardian,
        },
    );
    sim.game
        .systems
        .tactics
        .civilian_origins
        .insert(captive, rival);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    let borrowed = view.npc_policy_facts();
    assert!(borrowed.mission(rival_unit).is_none());
    assert!(matches!(
        borrowed.mission(captive),
        Some(UnitMission::Captive { outpost: None })
    ));
    assert_eq!(
        borrowed.attack_target_hp(AttackTarget::Unit(rival_unit)),
        Some(13)
    );
    assert_eq!(
        borrowed.attack_target_hp(AttackTarget::Unit(hidden_spy)),
        None
    );
    let commands = [
        Command::MoveUnit { unit: raider, to },
        Command::MoveUnit { unit: captive, to },
        Command::Attack {
            attacker: raider,
            target: AttackTarget::Unit(rival_unit),
            mode: crate::engine::AttackMode::Melee,
        },
    ];
    for (command, score) in commands.iter().zip([4600, -9000, 8987]) {
        let routes = ScoutRoutes::default();
        assert_eq!(NpcPolicy::score(&borrowed, command, &routes), score);
        assert!(!npc_unit_ready(&borrowed, command));
    }

    sim.game.systems.tactics.civilian_origins.clear();
    let view = sim.player_view().unwrap();
    assert!(npc_unit_ready(&view.npc_policy_facts(), &commands[0]));
    sim.game.units.get_mut(captive).unwrap().standing_order = StandingOrder::Sleep;
    let view = sim.player_view().unwrap();
    assert!(!npc_unit_ready(&view.npc_policy_facts(), &commands[0]));
}

#[test]
fn published_stationary_defense_preserves_selectable_strike_ties() {
    use crate::{model::District, tactics::Command as Tactical};

    let mut sim = fixture();
    let actor = actor_of(&sim, PlayerKind::CityState);
    let rival = PlayerId(0);
    sim.game.active_player = actor;
    sim.game.board.plots.fill(Default::default());
    sim.game.board.cliff_edges.clear();
    sim.game.board.clear_rivers();
    sim.game.world.wonder_sites.clear();
    sim.game.world.camps.clear();
    sim.game.systems.geography = Default::default();
    sim.game.units = Default::default();
    sim.game.cities = Default::default();
    sim.game.districts = Default::default();
    sim.game.systems.npc.units.clear();
    sim.game.systems.tactics.units.clear();
    for (_, player) in sim.game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.known_plots.clear();
        player.visible.clear();
        player.discovered.clear();
    }
    sim.game.diplomacy.relation_mut(actor, rival).at_war = true;
    let center = PlotId(3 * sim.game.board.width + 3);
    let neighbors = sim.game.board.neighbors(center);
    let city = authored_city(&mut sim, actor, center);
    for (plot, kind, buildings, fortification) in [
        (
            center,
            DistrictKind::CityCenter,
            ["ancient_walls".to_string()].into_iter().collect(),
            None,
        ),
        (
            neighbors[0],
            DistrictKind::Encampment,
            Default::default(),
            Some(Default::default()),
        ),
    ] {
        let district = sim.game.districts.insert(District {
            city,
            plot,
            kind: kind.into(),
            buildings,
            fortification,
            ..Default::default()
        });
        let state = sim.game.cities.get_mut(city).unwrap();
        state.districts.push(district);
        state.territory.insert(plot);
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.district = Some(district);
        tile.owner = Some(actor);
    }
    fn add_warrior(sim: &mut Simulator, owner: PlayerId, plot: PlotId) -> UnitId {
        let id = sim.game.units.insert(Unit {
            owner,
            plot,
            kind: "warrior".into(),
            hp: 100,
            movement: MovementPoints::ONE,
            ..Default::default()
        });
        sim.game.players.get_mut(owner).unwrap().units.push(id);
        id
    }
    let garrison = add_warrior(&mut sim, actor, center);
    add_warrior(&mut sim, rival, neighbors[1]);
    add_warrior(&mut sim, rival, neighbors[2]);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let is_defensive = |c: &Command| {
        matches!(
            c,
            Command::System(SystemCommand::Tactics(
                Tactical::CityRangedAttack { .. } | Tactical::DistrictRangedAttack { .. }
            ))
        )
    };
    let before: Vec<_> = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .filter(is_defensive)
        .collect();
    let board = &sim.game.board;
    let distant: Vec<_> = (0..board.width * board.height)
        .map(PlotId)
        .filter(|&plot| {
            board
                .distance(center, plot)
                .is_some_and(|distance| distance > 8)
        })
        .take(96)
        .collect();
    assert_eq!(distant.len(), 96);
    for plot in distant {
        add_warrior(&mut sim, rival, plot);
    }

    sim.game.units.get_mut(garrison).unwrap().standing_order = StandingOrder::Fortify;
    {
        let view = sim.player_view().unwrap();
        assert!(selectable_defensive_strikes(&view).next().is_some());
        for seed in 0..16 {
            assert_choice(&mut NpcPolicy::new(seed), &view, &before);
        }
    }
    let allowance = crate::readiness::movement_allowance(&sim.rules, &sim.game, garrison);
    let fortified = sim.game.units.get_mut(garrison).unwrap();
    fortified.resume_attention();
    fortified.reset_movement(allowance);
    fortified.fortified_turns = 1;

    let mut session = sim.decision_session();
    assert!(!session.player_view().unwrap().has_published_sightings());
    session
        .execute(actor, Command::FortifyUnit { unit: garrison })
        .unwrap();
    let expected: Vec<_> = session
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .filter(is_defensive)
        .collect();
    assert_eq!(expected, before);
    assert!(matches!(
        expected.first(),
        Some(Command::System(SystemCommand::Tactics(
            Tactical::DistrictRangedAttack { .. }
        )))
    ));
    assert!(matches!(
        expected.last(),
        Some(Command::System(SystemCommand::Tactics(
            Tactical::CityRangedAttack { .. }
        )))
    ));
    {
        let view = session.player_view().unwrap();
        assert!(view.has_published_sightings());
        for seed in 0..16 {
            let mut policy = NpcPolicy::new(seed);
            assert_eq!(policy.borrowed_choices(&view).unwrap().commands, expected);
            assert_choice(&mut policy, &view, &expected);
        }
        let mut used = NpcPolicy::new(1);
        used.activation.begin(view.turn(), view.player());
        for command in &expected {
            used.activation.record(command);
        }
        assert!(
            used.borrowed_choices(&view)
                .unwrap()
                .commands
                .iter()
                .all(|command| !is_defensive(command))
        );
        used.activation.current = Some((view.turn().saturating_sub(1), view.player()));
        assert_eq!(used.borrowed_choices(&view).unwrap().commands, expected);
    }

    session
        .execute(actor, Command::WakeUnit { unit: garrison })
        .unwrap();
    let view = session.player_view().unwrap();
    assert!(selectable_defensive_strikes(&view).next().is_some());
    assert_choice(&mut NpcPolicy::new(0), &view, &expected);
    drop(session);
    let view = sim.player_view().unwrap();
    assert!(!view.has_published_sightings());
}

fn flat_npc_fixture(kind: PlayerKind) -> (Simulator, PlayerId) {
    let mut sim = fixture();
    let roster_kind = if kind == PlayerKind::FreeCities {
        PlayerKind::CityState
    } else {
        kind
    };
    let actor = actor_of(&sim, roster_kind);
    sim.game.active_player = actor;
    sim.game.players.get_mut(actor).unwrap().kind = kind;
    sim.game.board.plots.fill(Default::default());
    sim.game.board.cliff_edges.clear();
    sim.game.board.clear_rivers();
    sim.game.world.wonder_sites.clear();
    sim.game.world.camps.clear();
    sim.game.systems.geography = Default::default();
    sim.game.systems.npc = Default::default();
    sim.game.systems.tactics = Default::default();
    sim.game.systems.environment.hazards.clear();
    sim.game.units = Default::default();
    sim.game.cities = Default::default();
    sim.game.districts = Default::default();
    for (_, player) in sim.game.players.iter_mut() {
        player.units.clear();
        player.cities.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
        player.visible.clear();
        player.discovered.clear();
    }
    let player = sim.game.players.get_mut(actor).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    (sim, actor)
}

fn place_npc_unit(
    sim: &mut Simulator,
    owner: PlayerId,
    plot: PlotId,
    kind: &str,
    hp: i32,
) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        plot,
        kind: kind.into(),
        hp,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn assert_ranked_choices(sim: &Simulator, expected: &[Command]) {
    let view = sim.player_view().unwrap().with_published_sightings(true);
    let choices = NpcPolicy::new(0).borrowed_choices(&view).unwrap();
    let facts = view.npc_policy_facts();
    let score = |command| NpcPolicy::score(&facts, command, &choices.routes);
    let highest = choices.commands.iter().map(score).max();
    let winners: Vec<_> = choices
        .commands
        .iter()
        .filter(|command| Some(score(command)) == highest)
        .cloned()
        .collect();
    assert_eq!(winners, expected);
    for seed in 0..16 {
        assert_choice(&mut NpcPolicy::new(seed), &view, expected);
    }
}

#[test]
fn borrowed_returning_scout_uses_the_longer_charted_outpost_route() {
    use crate::{hex::Hex, model::Terrain, npc::RaidTarget};

    let (mut sim, barbarian) = flat_npc_fixture(PlayerKind::Barbarian);
    let geometry = sim.game.board.geometry();
    let at = |dq, dr| {
        geometry
            .id_at(Hex {
                q: 5 + dq,
                r: 6 + dr,
            })
            .unwrap()
    };
    let origin = at(0, 0);
    let home = at(4, 0);
    let dead_end = at(1, 0);
    let path = [(0, -1), (1, -2), (2, -2), (3, -2), (4, -2), (4, -1)].map(|(q, r)| at(q, r));
    for tile in &mut sim.game.board.plots {
        tile.terrain = Terrain::Mountain;
    }
    for plot in [origin, home, dead_end].into_iter().chain(path) {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    }
    let target = authored_city(&mut sim, PlayerId(0), at(0, 4));
    crate::npc::place_camp(&mut sim.game, home).unwrap();
    let scout = place_npc_unit(&mut sim, barbarian, origin, "scout", 100);
    sim.game.systems.npc.units.insert(
        scout,
        CampUnit {
            home,
            role: Role::Scout {
                report: Some(RaidTarget {
                    city: target,
                    plot: at(0, 4),
                }),
            },
        },
    );
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let player = sim.game.players.get_mut(barbarian).unwrap();
    for plot in path.into_iter().chain([home]) {
        player.discovered.insert(plot);
        player
            .known_plots
            .insert(plot, sim.game.board.get(plot).unwrap().clone());
    }
    // Hidden terrain can change without affecting the charted continuation.
    assert!(!player.visible.contains(&path[3]));
    let nearer = Command::MoveUnit {
        unit: scout,
        to: dead_end,
    };
    let farther = Command::MoveUnit {
        unit: scout,
        to: path[0],
    };
    assert!(sim.player_view().unwrap().allows(&nearer).unwrap());
    assert!(geometry.distance(origin, home) < geometry.distance(path[0], home));

    sim.game.board.get_mut(path[3]).unwrap().terrain = Terrain::Ocean;
    assert_ranked_choices(&sim, std::slice::from_ref(&farther));

    // A charted but undisclosed change removes the detour once learned.
    let player = sim.game.players.get_mut(barbarian).unwrap();
    player.known_plots.remove(&path[3]);
    player.discovered.remove(&path[3]);
    assert_ranked_choices(&sim, &[nearer]);
}

#[test]
fn borrowed_raider_attacks_tie_in_attacker_and_target_order() {
    use crate::engine::AttackMode;

    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Barbarian);
    let origin = PlotId(4 * sim.game.board.width + 5);
    let neighbors = sim.game.board.neighbors(origin);
    let first = place_npc_unit(&mut sim, actor, origin, "warrior", 100);
    let second = place_npc_unit(&mut sim, actor, neighbors[0], "warrior", 100);
    let shared = sim
        .game
        .board
        .neighbors(neighbors[0])
        .into_iter()
        .find(|plot| neighbors.contains(plot) && *plot != neighbors[0])
        .unwrap();
    place_npc_unit(&mut sim, PlayerId(0), shared, "warrior", 25);
    place_npc_unit(&mut sim, PlayerId(0), neighbors[3], "warrior", 25);
    sim.game.players.get_mut(actor).unwrap().units.reverse();
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let attack = |attacker, target| Command::Attack {
        attacker,
        mode: AttackMode::Melee,
        target: AttackTarget::Plot(target),
    };
    let mut targets = [shared, neighbors[3]];
    targets.sort_unstable();
    let tied = [
        attack(first, targets[0]),
        attack(first, targets[1]),
        attack(second, shared),
    ];
    assert_ranked_choices(&sim, &tied);
    let view = sim.player_view().unwrap();
    let mut policy = NpcPolicy::new(5);
    policy.activation.begin(view.turn(), view.player());
    policy.activation.record(&tied[1]);
    let remaining = [tied[0].clone(), tied[2].clone()];
    assert_eq!(policy.borrowed_choices(&view).unwrap().commands, remaining);
    assert_choice(&mut policy, &view, &remaining);
}

#[test]
fn city_state_production_joins_the_optional_npc_ranking() {
    let (mut sim, actor) = flat_npc_fixture(PlayerKind::CityState);
    let city_plot = PlotId(4 * sim.game.board.width + 5);
    let first = authored_city(&mut sim, actor, city_plot);
    let second = authored_city(&mut sim, actor, PlotId(city_plot.0 + 8));
    sim.game.players.get_mut(actor).unwrap().cities.reverse();
    place_npc_unit(&mut sim, actor, city_plot, "warrior", 100);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    assert!(sim.player_view().unwrap().obligations().is_empty());
    let builder = |city| Command::SetProduction {
        city,
        production: Production::Unit("builder".into()),
    };
    assert_ranked_choices(&sim, &[builder(first), builder(second)]);
}

#[test]
fn stock_city_state_selects_opening_production_on_the_founding_turn() {
    use crate::{model::MapSize, setup::MapProfile};

    for config in [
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
            ..GameConfig::default()
        },
        GameConfig {
            map_size: MapSize::Standard,
            map_profile: MapProfile::Continents,
            seed: 591_941,
            map_seed: Some(917_431),
            width: 84,
            height: 54,
            major_players: 8,
            city_states: 12,
            barbarians: false,
            ..GameConfig::default()
        },
    ] {
        check_city_state_opening_production(config);
    }
}

fn check_city_state_opening_production(config: GameConfig) {
    use crate::{production, query};

    let rules = Arc::new(Ruleset::stock());
    let game = new_game(&rules, config).unwrap();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let actor = actor_of(&sim, PlayerKind::CityState);
    let mut session = sim.decision_session();
    while session.game().active_player != actor {
        let active = session.game().active_player;
        session.execute(active, Command::EndTurn).unwrap();
    }
    let mut policy = NpcPolicy::new(session.next_policy_seed());
    let view = session.player_view().unwrap();
    assert_eq!((view.turn(), view.player()), (1, actor));
    let founding = policy.choose_view(&view).unwrap().unwrap();
    assert!(matches!(founding, Command::FoundCity { .. }));
    session.execute(actor, founding).unwrap();

    let view = session.player_view().unwrap();
    let (city, capital) = view.owned_cities().next().unwrap();
    assert_eq!(capital.production, None);
    let builder = Command::SetProduction {
        city,
        production: Production::Unit("builder".into()),
    };
    assert!(view.allows(&builder).unwrap());
    assert!(
        !view
            .npc_production_orders(vec![city], false)
            .contains(&builder)
    );

    for _ in 0..policy.activation.budget {
        let view = session.player_view().unwrap();
        let rng = session.game().rng.clone();
        let command = policy.choose_view(&view).unwrap().unwrap();
        assert_ne!(command, Command::EndTurn);
        if matches!(command, Command::SetProduction { .. }) {
            assert_ne!(command, builder);
            session.execute(actor, command).unwrap();
            assert_eq!(session.game().rng, rng);
            break;
        }
        session.execute(actor, command).unwrap();
    }
    let capital = session.game().cities.get(city).unwrap();
    assert!(capital.production.is_some());
    assert_eq!(production::progress(session.game(), city), 0);
    let base = query::city_yields(&rules, session.game(), city).production;
    let first_credit = query::production_yield(&rules, session.game(), city, base);
    assert!(first_credit > 0);

    while session.game().turn == 1 || session.game().active_player != actor {
        let active = session.game().active_player;
        session.execute(active, Command::EndTurn).unwrap();
    }
    let view = session.player_view().unwrap();
    assert_eq!((view.turn(), view.player()), (2, actor));
    assert!(
        view.npc_production_orders(vec![city], false)
            .contains(&builder)
    );
    assert_eq!(production::progress(session.game(), city), first_credit);
}

#[test]
fn npc_policy_can_resolve_normal_required_production_on_an_authored_major() {
    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Major);
    let plot = PlotId(4 * sim.game.board.width + 5);
    let city = authored_city(&mut sim, actor, plot);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        sim.player_view().unwrap().obligations(),
        [Obligation::Production(city)]
    );
    assert_ranked_choices(
        &sim,
        &[Command::SetProduction {
            city,
            production: Production::Unit("builder".into()),
        }],
    );
    sim.game.players.get_mut(actor).unwrap().research.selected = None;
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.obligations(),
        [Obligation::Research, Obligation::Production(city)]
    );
    let research = view.research_options(crate::research::ResearchKind::Technology);
    assert!(!research.is_empty());
    assert_ranked_choices(&sim, &research);
}

#[test]
fn stock_city_state_lets_its_workforce_assign_citizens() {
    use crate::{
        city_economy::Command as CityOrder,
        model::{CitizenFocus, MapSize},
        setup::MapProfile,
    };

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
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = actor_of(&sim, PlayerKind::CityState);
    let mut session = sim.decision_session();
    for major in [PlayerId(0), PlayerId(1)] {
        session.execute(major, Command::EndTurn).unwrap();
    }
    let mut policy = NpcPolicy::new(session.next_policy_seed());
    let view = session.player_view().unwrap();
    assert_eq!(view.player(), actor);
    let founding = policy.choose_view(&view).unwrap().unwrap();
    assert!(matches!(founding, Command::FoundCity { .. }));
    session.execute(actor, founding).unwrap();

    let view = session.player_view().unwrap();
    let (city, founded) = view.owned_cities().next().unwrap();
    assert_eq!(founded.focus, CitizenFocus::Balanced);
    assert_eq!(founded.worked_plots.len(), 1);
    assert!(founded.workforce.is_some());
    assert!(
        view.allows(&Command::SetCitizenFocus {
            city,
            focus: CitizenFocus::Production,
        })
        .unwrap()
    );

    let mut management = Vec::new();
    loop {
        let view = session.player_view().unwrap();
        let command = policy.choose_view(&view).unwrap().unwrap();
        if matches!(
            command,
            Command::SetCitizenFocus { .. }
                | Command::AssignCitizen { .. }
                | Command::System(SystemCommand::CityEconomy(
                    CityOrder::LockTile { .. }
                        | CityOrder::AssignSpecialists { .. }
                        | CityOrder::ClearSpecialistAssignment { .. }
                ))
        ) {
            management.push(command.clone());
        }
        let ends_turn = command == Command::EndTurn;
        session.execute(actor, command).unwrap();
        if ends_turn {
            break;
        }
    }
    assert!(
        management.is_empty(),
        "manual citizen orders: {management:?}"
    );
    let settled = session.game().cities.get(city).unwrap();
    assert_eq!(settled.focus, CitizenFocus::Balanced);
    assert_eq!(settled.worked_plots.len(), settled.population as usize);
    assert!(
        session
            .game()
            .systems
            .city_economy
            .cities
            .get(&city)
            .is_none_or(|state| state.locked_tiles.is_empty() && state.specialists.is_empty())
    );
}

#[test]
fn stock_city_state_checks_food_focus_once_after_workforce_settlement() {
    use crate::{
        city_economy,
        model::{CitizenFocus, CitizenYieldPreferences, Improvement, Terrain, YieldPreference},
        query,
    };

    let (mut sim, actor) = flat_npc_fixture(PlayerKind::CityState);
    let center = PlotId(4 * sim.game.board.width + 5);
    let city = authored_city(&mut sim, actor, center);
    let state = sim.game.cities.get_mut(city).unwrap();
    state.founded_turn = sim.game.turn;
    state.set_loyalty(100);
    let [mine, food, ..] = sim.game.board.neighbors(center)[..] else {
        panic!("city needs two neighboring plots");
    };
    for plot in [mine, food] {
        sim.game.board.get_mut(plot).unwrap().owner = Some(actor);
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(plot);
    }
    let tile = sim.game.board.get_mut(mine).unwrap();
    tile.terrain = Terrain::Desert;
    tile.hills = true;
    tile.improvement = Some(Improvement {
        kind: "mine".into(),
        pillaged: false,
    });
    sim.game.board.get_mut(food).unwrap().terrain = Terrain::Tundra;
    let other_preferences = CitizenYieldPreferences {
        science: YieldPreference::Favored,
        faith: YieldPreference::Ignored,
        ..Default::default()
    };
    sim.game.cities.get_mut(city).unwrap().focus = other_preferences.into();
    city_economy::assign_citizens(&sim.rules, &mut sim.game, city);
    assert_eq!(
        city_economy::citizen_tiles(&sim.rules, &sim.game, city),
        [mine]
    );
    assert_eq!(query::city_yields(&sim.rules, &sim.game, city).food, 200);
    assert!(query::housing(&sim.rules, &sim.game, city) > 1);

    let advance_to_city_state = |sim: &mut Simulator| {
        for _ in 0..sim.game.players.len() {
            let active = sim.game.active_player;
            sim.execute(active, Command::EndTurn).unwrap();
            if sim.game.active_player == actor {
                return;
            }
        }
        panic!("City-State activation did not start");
    };
    sim.game.active_player = PlayerId(0);
    advance_to_city_state(&mut sim);
    let state = sim.game.cities.get(city).unwrap();
    assert_eq!(state.focus, other_preferences.into());
    assert_eq!(state.worked_plots, [mine].into());

    advance_to_city_state(&mut sim);
    let state = sim.game.cities.get(city).unwrap();
    let expected = CitizenFocus::from(CitizenYieldPreferences {
        food: YieldPreference::Favored,
        ..other_preferences
    });
    assert_eq!(state.focus, expected);
    assert_eq!(state.worked_plots, [food].into());
    assert_eq!(query::city_yields(&sim.rules, &sim.game, city).food, 300);

    advance_to_city_state(&mut sim);
    let state = sim.game.cities.get(city).unwrap();
    assert_eq!(state.focus, other_preferences.into());
    assert_eq!(state.worked_plots, [mine].into());

    let housing = query::housing(&sim.rules, &sim.game, city);
    sim.game.cities.get_mut(city).unwrap().housing_bonus -= housing - 1;
    assert_eq!(query::housing(&sim.rules, &sim.game, city), 1);
    advance_to_city_state(&mut sim);
    let state = sim.game.cities.get(city).unwrap();
    assert_eq!(state.population, 1);
    assert_eq!(state.focus, other_preferences.into());
    assert_eq!(state.worked_plots, [mine].into());
}

#[test]
fn free_city_zero_score_orders_keep_citizen_choices_and_activation_order() {
    let (mut sim, actor) = flat_npc_fixture(PlayerKind::FreeCities);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.met.clear();
    player.research.destination = Some("writing".into());
    let plot = PlotId(4 * sim.game.board.width + 5);
    let city = authored_city(&mut sim, actor, plot);
    sim.game.cities.get_mut(city).unwrap().production = Some(Production::Unit("warrior".into()));
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let view = sim.player_view().unwrap().with_published_sightings(true);
    assert!(view.can_end_turn());
    let research = view.research_options(ResearchKind::Technology);
    assert!(
        research
            .iter()
            .any(|command| matches!(command, Command::ChooseResearch { .. }))
    );
    assert!(
        research
            .iter()
            .any(|command| matches!(command, Command::ChooseResearchDestination { .. }))
    );
    assert!(research.contains(&Command::CancelResearchDestination {
        kind: ResearchKind::Technology,
    }));

    let choices = NpcPolicy::new(0).borrowed_choices(&view).unwrap().commands;
    assert!(choices.iter().all(|command| !research.contains(command)));
    assert!(choices.iter().any(
        |command| matches!(command, Command::SetCitizenFocus { city: id, .. } if *id == city)
    ));
    let mut selected_citizens = false;
    for seed in 0..24 {
        let selected = assert_choice(&mut NpcPolicy::new(seed), &view, &choices);
        selected_citizens |=
            matches!(selected, Some(Command::SetCitizenFocus { city: id, .. }) if id == city);
    }
    assert!(selected_citizens);
}

fn free_city_wander_fixture(home_distance: i32) -> (Simulator, PlayerId, CityId, UnitId, PlotId) {
    let (mut sim, actor) = flat_npc_fixture(PlayerKind::FreeCities);
    let geometry = sim.game.board.geometry();
    let origin = PlotId(4 * sim.game.board.width + 5);
    let point = geometry.hex(origin).unwrap();
    let home_plot = geometry
        .id_at(crate::hex::Hex {
            q: point.q + home_distance,
            r: point.r,
        })
        .unwrap();
    let home = authored_city(&mut sim, actor, home_plot);
    let center = sim.game.insert_district(crate::model::District {
        city: home,
        kind: DistrictKind::CityCenter,
        plot: home_plot,
        ..Default::default()
    });
    sim.game.board.get_mut(home_plot).unwrap().district = Some(center);
    sim.game
        .cities
        .get_mut(home)
        .unwrap()
        .districts
        .push(center);
    sim.execute(
        actor,
        Command::SetProduction {
            city: home,
            production: Production::Unit("warrior".into()),
        },
    )
    .unwrap();
    let unit = place_npc_unit(&mut sim, actor, origin, "warrior", 100);
    sim.game.systems.npc.free_city_defenders.insert(unit, home);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    (sim, actor, home, unit, origin)
}

#[test]
fn free_city_wander_uses_native_plot_order_and_one_gameplay_draw() {
    let (mut sim, actor, home, unit, origin) = free_city_wander_fixture(0);
    let geometry = sim.game.board.geometry();
    let center = geometry.hex(origin).unwrap();
    let ordered =
        [4, 3, 2, 1, 0, 5].map(|direction| geometry.id_at(center.neighbor(direction)).unwrap());
    sim.game
        .cities
        .get_mut(home)
        .unwrap()
        .territory
        .extend(ordered);
    for plot in ordered {
        sim.game.board.get_mut(plot).unwrap().owner = Some(actor);
    }
    // A wounded defender without enemy contact still wanders.
    sim.game.units.get_mut(unit).unwrap().hp = 75;
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let mut expected = sim.game.rng.gameplay.clone();
    let chosen = ordered[expected.native_below(6) as usize];
    let mut policy = NpcPolicy::new(19);
    let policy_rng = policy.rng.clone();
    let mut session = sim.decision_session();
    session
        .execute(
            actor,
            Command::SetCitizenFocus {
                city: home,
                focus: crate::model::CitizenFocus::Food,
            },
        )
        .unwrap();
    let (scoped_before, full_before) = session.publication_counts();
    let view = session.player_view().unwrap();
    let command = policy.choose_view(&view).unwrap().unwrap();
    assert_eq!(command, Command::WanderNearCamp { unit });
    assert_eq!(policy.rng, policy_rng);
    assert!(view.allows(&command).unwrap());

    session.execute(actor, command.clone()).unwrap();
    assert_eq!(session.game().rng.gameplay, expected);
    if std::env::var_os("C6_FULL_PUBLICATION").is_none_or(|value| value != "1") {
        let (scoped, full) = session.publication_counts();
        assert!(scoped > scoped_before);
        assert_eq!(full, full_before);
    }
    let state = session.game().units.get(unit).unwrap();
    assert_eq!(state.plot, chosen);
    assert!(state.movement.is_empty());
    let view = session.player_view().unwrap();
    assert!(!view.allows(&command).unwrap());
    assert!(!matches!(
        NpcPolicy::new(19).choose_view(&view).unwrap(),
        Some(
            Command::WanderNearCamp { .. }
                | Command::FortifyUnit { .. }
                | Command::AlertUnit { .. }
        )
    ));
}

#[test]
fn free_city_wander_visits_reused_owner_slots_before_later_units() {
    let (mut sim, actor, home, original, origin) = free_city_wander_fixture(0);
    let geometry = sim.game.board.geometry();
    let east = geometry
        .id_at(geometry.hex(origin).unwrap().neighbor(0))
        .unwrap();
    let other = place_npc_unit(&mut sim, actor, east, "warrior", 100);
    crate::lifecycle::remove_unit(&sim.rules, &mut sim.game, original);
    let replacement = place_npc_unit(&mut sim, actor, origin, "warrior", 100);
    sim.game.systems.npc.free_city_defenders.insert(other, home);
    sim.game
        .systems
        .npc
        .free_city_defenders
        .insert(replacement, home);
    assert!(replacement > other);
    assert_eq!(
        sim.game
            .units
            .ids_for_owner_in_slot_order(actor)
            .collect::<Vec<_>>(),
        [replacement, other]
    );
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        NpcPolicy::new(19)
            .choose_view(&sim.player_view().unwrap())
            .unwrap(),
        Some(Command::WanderNearCamp { unit: replacement })
    );
}

#[test]
fn free_city_wander_draws_for_a_singleton_and_moves_with_its_live_budget() {
    let (mut sim, actor, home, unit, origin) = free_city_wander_fixture(2);
    let destination = sim.game.cities.get(home).unwrap().plot;
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ONE;
    assert_eq!(
        crate::unit_orders::stock_free_city_wander_destinations(
            &sim.rules, &sim.game, actor, unit, home
        ),
        [destination]
    );
    let mut expected = sim.game.rng.gameplay.clone();
    expected.native_below(1);
    sim.execute(actor, Command::WanderNearCamp { unit })
        .unwrap();
    assert_eq!(sim.game.rng.gameplay, expected);
    let state = sim.game.units.get(unit).unwrap();
    assert_eq!(sim.game.board.distance(origin, state.plot), Some(1));
    assert_eq!(sim.game.board.distance(state.plot, destination), Some(1));
    assert!(state.movement.is_empty());
}

#[test]
fn free_city_wander_returns_home_without_drawing_and_preserves_move_to() {
    let (mut sim, actor, home, unit, origin) = free_city_wander_fixture(4);
    let destination = sim.game.cities.get(home).unwrap().plot;
    assert!(
        crate::unit_orders::stock_free_city_wander_destinations(
            &sim.rules, &sim.game, actor, unit, home
        )
        .is_empty()
    );
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ONE;
    let expected = sim.game.rng.gameplay.clone();
    sim.execute(actor, Command::WanderNearCamp { unit })
        .unwrap();
    assert_eq!(sim.game.rng.gameplay, expected);
    let state = sim.game.units.get(unit).unwrap();
    assert_eq!(sim.game.board.distance(origin, state.plot), Some(1));
    assert!(state.movement.is_empty());
    assert!(matches!(state.standing_order, StandingOrder::MoveTo {
        destination: target, ..
    } if target == destination));

    let saved = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    let restored_state = restored.game.units.get(unit).unwrap();
    assert_eq!(restored_state.standing_order, state.standing_order);
    assert!(restored_state.movement.is_empty());
    assert_eq!(restored.game.rng.gameplay, expected);
    assert!(
        !restored
            .player_view()
            .unwrap()
            .allows(&Command::WanderNearCamp { unit })
            .unwrap()
    );
}

#[test]
fn borrowed_tactical_pillage_preserves_base_worker_ties() {
    use crate::{
        RouteTier,
        model::Improvement,
        systems::SystemCommand,
        tactics::{Command as Tactical, PillageTarget},
    };

    let (mut sim, actor) = flat_npc_fixture(PlayerKind::CityState);
    let rival = actor_of(&sim, PlayerKind::Major);
    sim.game.diplomacy.relation_mut(actor, rival).at_war = true;
    let work = PlotId(27);
    let spoil = PlotId(28);
    let builder = place_npc_unit(&mut sim, actor, work, "builder", 100);
    sim.game.units.get_mut(builder).unwrap().charges = 2;
    let warrior = place_npc_unit(&mut sim, actor, spoil, "warrior", 100);
    let tile = sim.game.board.get_mut(work).unwrap();
    tile.owner = Some(actor);
    tile.improvement = Some(Improvement {
        kind: "farm".into(),
        pillaged: true,
    });
    let tile = sim.game.board.get_mut(spoil).unwrap();
    tile.owner = Some(rival);
    tile.road = RouteTier::Ancient;
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let tactical = |order| Command::System(SystemCommand::Tactics(order));
    assert_ranked_choices(
        &sim,
        &[
            Command::RepairTile { builder },
            tactical(Tactical::Repair {
                unit: builder,
                target: PillageTarget::Improvement,
            }),
            tactical(Tactical::Pillage {
                unit: warrior,
                target: PillageTarget::Route,
            }),
        ],
    );
}

#[test]
fn npc_issues_authored_city_state_quests_in_recipient_order() {
    use crate::diplomacy::Command::IssueQuest;

    let (mut sim, actor) = flat_npc_fixture(PlayerKind::CityState);
    let plot = PlotId(4 * sim.game.board.width + 5);
    let city = authored_city(&mut sim, actor, plot);
    sim.game.cities.get_mut(city).unwrap().production = Some(Production::Unit("warrior".into()));
    let major_ids: Vec<_> = sim
        .game
        .players
        .iter()
        .filter_map(|(id, player)| (player.kind == PlayerKind::Major).then_some(id))
        .collect();
    for id in major_ids {
        sim.game.players.get_mut(actor).unwrap().met.insert(id);
        sim.game.players.get_mut(id).unwrap().met.insert(actor);
    }
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    {
        let view = sim.player_view().unwrap();
        assert!(view.npc_quest_orders().is_empty());
        assert!(
            view.diplomatic_scopes()
                .any(|scope| matches!(scope, crate::diplomacy::DecisionScope::QuestRecipient(_)))
        );
        assert!(
            view.npc_diplomatic_scopes()
                .all(|scope| !matches!(scope, crate::diplomacy::DecisionScope::QuestRecipient(_)))
        );
    }
    Arc::make_mut(&mut sim.rules).id = "authored".into();
    let quests = sim.player_view().unwrap().npc_quest_orders();
    assert!(quests.iter().all(|command| matches!(
        command,
        Command::System(SystemCommand::Diplomacy(IssueQuest { .. }))
    )));
    assert!(quests.len() > 2);
    assert_ranked_choices(&sim, &quests);

    let fresh = sim.decision_session();
    let view = fresh.player_view().unwrap();
    assert!(!view.has_published_sightings());
    for seed in 0..24 {
        assert_choice(&mut NpcPolicy::new(seed), &view, &quests);
    }
}

#[test]
fn authored_city_state_free_city_and_barbarian_keep_zero_score_choices() {
    for kind in [
        PlayerKind::CityState,
        PlayerKind::FreeCities,
        PlayerKind::Barbarian,
    ] {
        let (mut sim, actor) = flat_npc_fixture(kind);
        if kind == PlayerKind::CityState {
            Arc::make_mut(&mut sim.rules).id = "authored".into();
        }
        let center = PlotId(4 * sim.game.board.width + 5);
        let city = authored_city(&mut sim, actor, center);
        sim.game.players.get_mut(actor).unwrap().met.clear();
        sim.game.cities.get_mut(city).unwrap().production =
            Some(Production::Unit("warrior".into()));
        let unit = place_npc_unit(&mut sim, actor, center, "warrior", 100);
        sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ZERO;
        crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        let facts = view.npc_policy_facts();
        let routes = ScoutRoutes::default();
        assert!(!view.has_published_sightings());
        let mut seen = Vec::new();
        for seed in 0..16 {
            let mut npc = NpcPolicy::new(seed);
            let mut previous_score = i64::MAX;
            for _ in 0..18 {
                let choices = npc.borrowed_choices(&view).unwrap();
                let Some(command) = assert_choice(&mut npc, &view, &choices.commands) else {
                    break;
                };
                assert!(view.allows(&command).unwrap(), "{kind:?}: {command:?}");
                let score = NpcPolicy::score(&facts, &command, &routes);
                assert!(score <= previous_score);
                previous_score = score;
                if !seen.contains(&command) {
                    seen.push(command);
                }
            }
        }
        let has_zero = |command: &Command| NpcPolicy::score(&facts, command, &routes) == 0;
        assert!(seen.iter().filter(|command| has_zero(command)).count() > 1);
        assert!(seen.contains(&Command::EndTurn));
    }
}

#[test]
fn first_npc_session_uses_redacted_sight_after_authored_unit_changes() {
    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Barbarian);
    let rival = actor_of(&sim, PlayerKind::Major);
    let center = PlotId(4 * sim.game.board.width + 5);
    let neighbors = sim.game.board.geometry().neighbors(center);
    let attacker = place_npc_unit(&mut sim, actor, center, "warrior", 100);
    let old = place_npc_unit(&mut sim, rival, neighbors[0], "warrior", 10);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let moved = sim.game.units.get_mut(old).unwrap();
    moved.hp = 100;
    moved.plot = neighbors[1];
    let new = place_npc_unit(&mut sim, rival, neighbors[2], "warrior", 30);
    let concealed = place_npc_unit(&mut sim, rival, neighbors[3], "spy", 1);
    let fresh = sim.decision_session();
    let view = fresh.player_view().unwrap();
    assert!(!view.has_published_sightings());
    assert!(
        view.entity_knowledge()
            .unwrap()
            .units
            .current(new)
            .is_none()
    );
    let facts = view.npc_policy_facts();
    assert_eq!(facts.attack_target_hp(AttackTarget::Unit(concealed)), None);
    assert_choice(
        &mut NpcPolicy::new(1),
        &view,
        &[Command::Attack {
            attacker,
            mode: crate::engine::AttackMode::Melee,
            target: AttackTarget::Plot(neighbors[2]),
        }],
    );
}

#[test]
fn npc_optional_founding_uses_the_draws_after_move_to_representatives() {
    use crate::{action_space::ActionFamily, model::District, religion::Command as Religion};

    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Major);
    let center = PlotId(4 * sim.game.board.width + 5);
    let city = authored_city(&mut sim, actor, center);
    let holy_site = sim.game.districts.insert(District {
        city,
        plot: center,
        kind: DistrictKind::HolySite,
        ..Default::default()
    });
    let state = sim.game.cities.get_mut(city).unwrap();
    state.districts.push(holy_site);
    state.production = Some(Production::Unit("warrior".into()));
    sim.game.players.get_mut(actor).unwrap().pantheon = Some("god_of_the_sea".into());
    let mut add_sleeping_unit = |kind| {
        let id = place_npc_unit(&mut sim, actor, center, kind, 100);
        let unit = sim.game.units.get_mut(id).unwrap();
        unit.standing_order = StandingOrder::Sleep;
        unit.movement = Default::default();
        id
    };
    let warrior = add_sleeping_unit("warrior");
    let plane = add_sleeping_unit("fighter");
    add_sleeping_unit("great_prophet");
    add_sleeping_unit("great_prophet");
    sim.game.players.get_mut(actor).unwrap().units.reverse();
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    assert!(view.obligations().is_empty());
    assert!(!view.move_to_suggestions(warrior).is_empty());
    assert!(view.move_to_suggestions(plane).is_empty());

    let is_founding = |command: &Command| {
        matches!(
            command,
            Command::System(SystemCommand::Religion(Religion::FoundWithSymbol { .. }))
        )
    };
    let actions = view.action_space().unwrap();
    let expected: Vec<_> = actions
        .representative_commands()
        .into_iter()
        .filter(is_founding)
        .collect();
    assert_eq!(expected.len(), 2);
    let mut unadvanced = Rng::new(0);
    let without_navigation: Vec<_> = actions
        .families
        .iter()
        .filter(|family| matches!(family.choices, ActionFamily::FoundReligion(_)))
        .filter_map(|family| family.choices.sample(&mut unadvanced))
        .collect();
    assert_ne!(expected, without_navigation);

    let mut policy = NpcPolicy::new(7);
    let choices = policy.borrowed_choices(&view).unwrap().commands;
    assert_choice(&mut policy, &view, &choices);
    assert_eq!(
        choices.into_iter().filter(is_founding).collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn npc_mandatory_congress_uses_compound_representatives() {
    use crate::congress::{Agenda, Resolution, Session};

    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Major);
    let rival = PlayerId(1);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.diplomatic_favor = 70;
    let center = PlotId(4 * sim.game.board.width + 5);
    let _unit = place_npc_unit(&mut sim, actor, center, "warrior", 100);
    sim.game.phase = crate::model::Phase::WorldCongress(crate::congress::VotingSession::Regular);
    sim.game.systems.congress.session = Some(Session {
        opened: sim.game.turn,
        participants: vec![actor, rival],
        agenda: vec![
            Agenda {
                resolution: Resolution::MilitaryAdvisory,
                ballots: Default::default(),
            },
            Agenda {
                resolution: Resolution::UrbanDevelopment,
                ballots: Default::default(),
            },
        ],
    });
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    assert_eq!(view.obligations(), &[Obligation::Congress]);
    let expected: Vec<_> = view
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .filter(|command| Obligation::Congress.resolves(command))
        .collect();
    assert_eq!(expected.len(), 2);
    assert_ranked_choices(&sim, &expected);
}

#[test]
fn npc_mandatory_policy_loadout_keeps_government_and_compound_ties() {
    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Major);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civics.insert("code_of_laws".into());
    player.civics.insert("political_philosophy".into());
    player.free_configuration = true;
    let view = sim.player_view().unwrap();
    assert!(view.obligations().contains(&Obligation::PolicyLoadout));
    let commands = view.action_space().unwrap().representative_commands();
    assert!(commands.contains(&Command::ChooseCivic {
        civic: "craftsmanship".into(),
    }));
    let expected: Vec<_> = commands
        .into_iter()
        .filter(|command| Obligation::PolicyLoadout.resolves(command))
        .collect();
    assert!(matches!(
        expected.first(),
        Some(Command::SetGovernment { .. })
    ));
    assert!(matches!(expected.last(), Some(Command::SetPolicies { .. })));
    assert_ranked_choices(&sim, &expected);

    let view = sim.player_view().unwrap();
    for seed in 0..24 {
        let mut policy = budgeted(seed, &view);
        for _ in 0..2 {
            assert_choice(&mut policy, &view, &expected);
        }
    }
}

#[test]
fn npc_preserves_the_unknown_authored_government_error() {
    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Major);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.government = "unknown".into();
    player.free_configuration = true;

    let view = sim.player_view().unwrap();
    let mut policy = NpcPolicy::new(42);
    assert!(
        matches!(policy.choose_view(&view), Err(Error::Invalid(reason)) if reason == "unknown government")
    );
    assert_eq!(policy.rng, Rng::new(42));
    assert!(policy.activation.used.is_empty());
    assert_eq!(policy.activation.current, None);
}

#[test]
fn first_npc_session_navigation_uses_current_redacted_occupants() {
    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Barbarian);
    let rival = actor_of(&sim, PlayerKind::Major);
    let center = PlotId(4 * sim.game.board.width + 5);
    let neighbors = sim.game.board.geometry().neighbors(center);
    let mover = place_npc_unit(&mut sim, actor, center, "warrior", 100);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let new = place_npc_unit(&mut sim, rival, neighbors[0], "warrior", 100);
    place_npc_unit(&mut sim, rival, neighbors[1], "spy", 100);
    let session = sim.decision_session();
    let view = session.player_view().unwrap();
    assert!(!view.has_published_sightings());
    assert!(
        view.entity_knowledge()
            .unwrap()
            .units
            .current(new)
            .is_none()
    );
    let destinations = view.move_unit_destinations(mover);
    assert!(!destinations.contains(&neighbors[0]));
    assert!(destinations.contains(&neighbors[1]));
    let expected: Vec<_> = view
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .filter_map(|command| match command {
            Command::MoveUnit { unit, to } if unit == mover => Some(to),
            _ => None,
        })
        .collect();
    assert_eq!(destinations, expected);
}
