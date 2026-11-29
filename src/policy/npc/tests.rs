use super::*;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use crate::{
    MovementPoints, Simulator,
    engine::Obligation,
    ids::{CityId, PlayerId, PlotId},
    model::{City, StandingOrder, Unit},
    npc::{CampUnit, Role},
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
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
            [crate::model::BuildingKind::AncientWalls].into(),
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
            kind: UnitKind::Warrior,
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
    player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
    player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    (sim, actor)
}

#[test]
fn residual_city_state_economy_keeps_tile_swaps() {
    use crate::city_economy::Command as CityOrder;

    let (mut sim, actor) = flat_npc_fixture(PlayerKind::CityState);
    let row = 3 * sim.game.board.width;
    let receiver = authored_city(&mut sim, actor, PlotId(row + 1));
    let receiver_tile = PlotId(row + 2);
    let swap_tile = PlotId(row + 3);
    sim.game
        .cities
        .get_mut(receiver)
        .unwrap()
        .territory
        .insert(receiver_tile);
    sim.game.board.get_mut(receiver_tile).unwrap().owner = Some(actor);
    {
        let view = sim.player_view().unwrap();
        assert!(view.npc_city_economy_orders(false).is_empty());
        assert!(view.npc_city_economy_orders(true).is_empty());
    }

    let donor = authored_city(&mut sim, actor, PlotId(row + 5));
    sim.game
        .cities
        .get_mut(donor)
        .unwrap()
        .territory
        .insert(swap_tile);
    sim.game.board.get_mut(swap_tile).unwrap().owner = Some(actor);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let view = sim.player_view().unwrap();
    let swap = Command::System(SystemCommand::CityEconomy(CityOrder::SwapTile {
        from_city: donor,
        city: receiver,
        plot: swap_tile,
    }));
    assert!(view.city_economy_options(receiver).contains(&swap));
    assert_eq!(view.npc_city_economy_orders(true), [swap]);
}

#[test]
fn residual_civilization_orders_keep_known_choices_before_conditional_ties() {
    use crate::civilization::actions::Command as CivilizationOrder;
    use crate::model::{Plot, Terrain};

    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Barbarian);
    let remembered = PlotId(3 * sim.game.board.width + 3);
    let visible = PlotId(3 * sim.game.board.width + 5);
    let conditional_unit = place_npc_unit(&mut sim, actor, remembered, UnitKind::Legion, 100);
    let known_unit = place_npc_unit(&mut sim, actor, visible, UnitKind::Legion, 100);
    for unit in [conditional_unit, known_unit] {
        let state = sim.game.units.get_mut(unit).unwrap();
        state.charges = 1;
        state.standing_order = StandingOrder::Sleep;
    }
    let player = sim.game.players.get_mut(actor).unwrap();
    player.visible.insert(visible);
    for plot in [remembered, visible] {
        player.known_plots.insert(
            plot,
            Plot {
                terrain: Terrain::Grassland,
                ..Default::default()
            },
        );
    }
    let fort = |unit, plot| {
        Command::System(SystemCommand::Civilization(
            CivilizationOrder::CreateInfrastructure {
                unit,
                kind: ImprovementKind::RomanFort,
                plot,
            },
        ))
    };
    assert_ranked_choices(
        &sim,
        &[
            fort(known_unit, visible),
            fort(conditional_unit, remembered),
        ],
    );
}

fn place_npc_unit(
    sim: &mut Simulator,
    owner: PlayerId,
    plot: PlotId,
    kind: UnitKind,
    hp: i32,
) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        plot,
        kind,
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
    if choices.ranked {
        assert_eq!(choices.commands, expected);
    } else {
        let facts = view.npc_policy_facts();
        let routes = ScoutRoutes::default();
        let movement_plots = MovementScorePlots::default();
        let score = |command: &Command| NpcPolicy::score(&facts, command, &routes, &movement_plots);
        let highest = choices.commands.iter().map(score).max();
        let winners: Vec<_> = choices
            .commands
            .into_iter()
            .filter(|command| Some(score(command)) == highest)
            .collect();
        assert_eq!(winners, expected);
    }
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
    let scout = place_npc_unit(&mut sim, barbarian, origin, UnitKind::Scout, 100);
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
    let first = place_npc_unit(&mut sim, actor, origin, UnitKind::Warrior, 100);
    let second = place_npc_unit(&mut sim, actor, neighbors[0], UnitKind::Warrior, 100);
    let shared = sim
        .game
        .board
        .neighbors(neighbors[0])
        .into_iter()
        .find(|plot| neighbors.contains(plot) && *plot != neighbors[0])
        .unwrap();
    place_npc_unit(&mut sim, PlayerId(0), shared, UnitKind::Warrior, 25);
    place_npc_unit(&mut sim, PlayerId(0), neighbors[3], UnitKind::Warrior, 25);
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
    place_npc_unit(&mut sim, actor, city_plot, UnitKind::Warrior, 100);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);

    assert!(sim.player_view().unwrap().obligations().is_empty());
    let builder = |city| Command::SetProduction {
        city,
        production: Production::Unit(UnitKind::Builder.into()),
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
        production: Production::Unit(UnitKind::Builder.into()),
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
            production: Production::Unit(UnitKind::Builder.into()),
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
        kind: ImprovementKind::Mine,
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
    let builder = place_npc_unit(&mut sim, actor, work, UnitKind::Builder, 100);
    sim.game.units.get_mut(builder).unwrap().charges = 2;
    let warrior = place_npc_unit(&mut sim, actor, spoil, UnitKind::Warrior, 100);
    let tile = sim.game.board.get_mut(work).unwrap();
    tile.owner = Some(actor);
    tile.improvement = Some(Improvement {
        kind: ImprovementKind::Farm,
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
fn city_state_quests_do_not_appear_as_explicit_npc_orders() {
    use crate::diplomacy::Command::IssueQuest;

    let (mut sim, actor) = flat_npc_fixture(PlayerKind::CityState);
    let plot = PlotId(4 * sim.game.board.width + 5);
    let city = authored_city(&mut sim, actor, plot);
    sim.game.cities.get_mut(city).unwrap().production =
        Some(Production::Unit(UnitKind::Warrior.into()));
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
    let quests = sim.player_view().unwrap().npc_quest_orders();
    assert!(quests.iter().all(|command| matches!(
        command,
        Command::System(SystemCommand::Diplomacy(IssueQuest { .. }))
    )));
    assert!(quests.is_empty());

    let fresh = sim.decision_session();
    let view = fresh.player_view().unwrap();
    assert!(!view.has_published_sightings());
    assert!(view.npc_quest_orders().is_empty());
}

#[test]
fn first_npc_session_uses_redacted_sight_after_authored_unit_changes() {
    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Barbarian);
    let rival = actor_of(&sim, PlayerKind::Major);
    let center = PlotId(4 * sim.game.board.width + 5);
    let neighbors = sim.game.board.geometry().neighbors(center);
    let attacker = place_npc_unit(&mut sim, actor, center, UnitKind::Warrior, 100);
    let old = place_npc_unit(&mut sim, rival, neighbors[0], UnitKind::Warrior, 10);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let moved = sim.game.units.get_mut(old).unwrap();
    moved.hp = 100;
    moved.plot = neighbors[1];
    let new = place_npc_unit(&mut sim, rival, neighbors[2], UnitKind::Warrior, 30);
    let concealed = place_npc_unit(&mut sim, rival, neighbors[3], UnitKind::Spy, 1);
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
fn first_npc_session_navigation_uses_current_redacted_occupants() {
    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Barbarian);
    let rival = actor_of(&sim, PlayerKind::Major);
    let center = PlotId(4 * sim.game.board.width + 5);
    let neighbors = sim.game.board.geometry().neighbors(center);
    let mover = place_npc_unit(&mut sim, actor, center, UnitKind::Warrior, 100);
    crate::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let new = place_npc_unit(&mut sim, rival, neighbors[0], UnitKind::Warrior, 100);
    place_npc_unit(&mut sim, rival, neighbors[1], UnitKind::Spy, 100);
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

#[test]
fn used_move_is_excluded_without_reordering_remaining_tied_destinations() {
    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Barbarian);
    let from = PlotId(4 * sim.game.board.width + 5);
    let unit = place_npc_unit(&mut sim, actor, from, UnitKind::Warrior, 100);
    let all_plots: Vec<_> = sim.game.board.ids().collect();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .discovered
        .extend(all_plots);
    let view = sim.player_view().unwrap();
    let mut moves: Vec<_> = view
        .move_unit_destinations(unit)
        .into_iter()
        .map(|to| Command::MoveUnit { unit, to })
        .collect();
    assert!(moves.len() > 2);
    let used = moves.remove(1);

    for seed in 0..16 {
        let mut policy = NpcPolicy::new(seed);
        policy.activation.begin(view.turn(), view.player());
        policy.activation.record(&used);
        assert_eq!(policy.borrowed_choices(&view).unwrap().commands, moves);
        assert_choice(&mut policy, &view, &moves);
    }
}

#[test]
fn prepared_enemy_separations_preserve_checked_plot_distances() {
    let contact_sets: &[&[PlotId]] = &[
        &[],
        &[PlotId(40), PlotId(u32::MAX)],
        &[PlotId(0), PlotId(13), PlotId(31), PlotId(13)],
        &[PlotId(7), PlotId(8), PlotId(27), PlotId(40)],
    ];
    for geometry in [
        None,
        HexGeometry::new(8, 5, false),
        HexGeometry::new(8, 5, true),
    ] {
        for &plots in contact_sets {
            let prepared = ObservedEnemyPlots::new(geometry, plots.iter().copied());
            assert_eq!(prepared.is_none(), plots.is_empty());
            let Some(prepared) = prepared else {
                continue;
            };
            let nearest = |plot| {
                plots
                    .iter()
                    .map(|&enemy| {
                        geometry
                            .and_then(|geometry| geometry.distance(plot, enemy))
                            .map_or(UNREACHABLE_PLOT, i64::from)
                    })
                    .min()
                    .unwrap()
            };
            for origin in [PlotId(0), PlotId(7), PlotId(24), PlotId(40)] {
                for destination in [PlotId(1), PlotId(8), PlotId(38), PlotId(40)] {
                    assert_eq!(
                        prepared.separations(origin, destination),
                        (nearest(origin), nearest(destination)),
                        "{geometry:?}, {plots:?}, {origin:?}, {destination:?}",
                    );
                }
            }
        }
    }
}

#[test]
fn local_move_invalidates_neighboring_navigation_and_distant_scout_routes() {
    use super::{
        borrowed::{Best, Candidate},
        tournament::{Family, Tournament},
    };
    use crate::{engine::NpcDecisionChanges, visibility::NpcSightChanges};

    let mut sim = fixture();
    let actor = actor_of(&sim, PlayerKind::Barbarian);
    sim.game.active_player = actor;
    let geometry = sim.game.board.geometry();
    let from = PlotId(3 * sim.game.board.width + 3);
    let to = geometry.neighbors(from)[0];
    let neighbor = geometry
        .neighbors(to)
        .into_iter()
        .find(|&plot| plot != from)
        .unwrap();
    let distant = PlotId(15 * sim.game.board.width + 10);
    let scout_plot = PlotId(distant.0 + 1);
    assert!(geometry.distance(to, distant).unwrap() > 2);
    let movers = [
        place_npc_unit(&mut sim, actor, from, UnitKind::Warrior, 100),
        place_npc_unit(&mut sim, actor, neighbor, UnitKind::Warrior, 100),
        place_npc_unit(&mut sim, actor, distant, UnitKind::Warrior, 100),
        place_npc_unit(&mut sim, actor, scout_plot, UnitKind::Scout, 100),
    ];
    sim.game.systems.npc.units.insert(
        movers[3],
        CampUnit {
            home: scout_plot,
            role: Role::Scout { report: None },
        },
    );
    let mut tree = Tournament::for_view(&sim.player_view().unwrap());
    for (index, &id) in movers.iter().enumerate() {
        let mut best = Best::default();
        best.offer(100, Candidate::Move(id, distant));
        tree.refresh(Family::Move, index, best);
    }
    sim.game.units.relocate(movers[0], to).unwrap();
    let view = sim.player_view().unwrap();
    assert!(tree.apply_writes(
        &view,
        NpcDecisionChanges {
            units: vec![movers[0]],
            sight: NpcSightChanges::new(actor),
        },
        None,
    ));
    assert!(tree.needs(Family::Move, 0));
    assert!(tree.needs(Family::Move, 1));
    assert!(!tree.needs(Family::Move, 2));
    assert!(tree.needs(Family::Move, 3));
}

#[test]
fn residual_skip_ties_use_ready_units_in_id_order() {
    let (mut sim, actor) = flat_npc_fixture(PlayerKind::Barbarian);
    let first = place_npc_unit(&mut sim, actor, PlotId(27), UnitKind::Builder, 100);
    let waiting = place_npc_unit(&mut sim, actor, PlotId(28), UnitKind::Builder, 100);
    let last = place_npc_unit(&mut sim, actor, PlotId(29), UnitKind::Builder, 100);
    for id in [first, waiting, last] {
        sim.game.units.get_mut(id).unwrap().movement = MovementPoints::ZERO;
    }
    sim.game.units.get_mut(waiting).unwrap().standing_order = StandingOrder::Sleep;
    sim.game.players.get_mut(actor).unwrap().units.reverse();

    let skips = [
        Command::SkipUnit { unit: first },
        Command::SkipUnit { unit: last },
    ];
    assert_ranked_choices(&sim, &skips);

    let view = sim.player_view().unwrap();
    let mut policy = NpcPolicy::new(0);
    policy.activation.begin(view.turn(), view.player());
    policy.activation.record(&skips[0]);
    assert_eq!(policy.borrowed_choices(&view).unwrap().commands, skips[1..]);
    assert_choice(&mut policy, &view, &skips[1..]);
}

#[test]
fn observed_orders_update_the_ready_roster_and_unit_lifecycle_rebuilds_it() {
    use super::{
        borrowed::{Best, Candidate},
        tournament::{Family, Tournament},
    };
    use crate::{engine::NpcDecisionChanges, model::StandingOrder, visibility::NpcSightChanges};

    let mut sim = fixture();
    let actor = actor_of(&sim, PlayerKind::Barbarian);
    sim.game.active_player = actor;
    let make_changes = |unit| NpcDecisionChanges {
        units: vec![unit],
        sight: NpcSightChanges::new(actor),
    };
    let first = place_npc_unit(&mut sim, actor, PlotId(0), UnitKind::Warrior, 100);
    let second = place_npc_unit(&mut sim, actor, PlotId(1), UnitKind::Warrior, 100);
    let mut tree = Tournament::for_view(&sim.player_view().unwrap());
    let ready_ids = |tree: &Tournament| {
        (0..tree.ready_len())
            .map(|position| tree.ready_unit(position).1)
            .collect::<Vec<_>>()
    };
    assert_eq!(ready_ids(&tree), [first, second]);
    let mut best = Best::default();
    best.offer(100, Candidate::Move(first, PlotId(1)));
    tree.refresh(Family::Move, 0, best);

    sim.game.units.get_mut(first).unwrap().standing_order = StandingOrder::Hold;
    assert!(tree.apply_writes(&sim.player_view().unwrap(), make_changes(first), None));
    assert_eq!(ready_ids(&tree), [second]);
    assert_eq!(tree.rank().count, 0);

    sim.game.units.get_mut(first).unwrap().standing_order = StandingOrder::None;
    assert!(tree.apply_writes(&sim.player_view().unwrap(), make_changes(first), None));
    assert_eq!(ready_ids(&tree), [first, second]);
    assert!(tree.needs(Family::Move, 0));

    let enlisted = place_npc_unit(&mut sim, actor, PlotId(2), UnitKind::Warrior, 100);
    assert!(!tree.apply_writes(&sim.player_view().unwrap(), make_changes(enlisted), None));
    let mut tree = Tournament::for_view(&sim.player_view().unwrap());
    assert_eq!(ready_ids(&tree), [first, second, enlisted]);

    sim.game.units.remove(second).unwrap();
    assert!(!tree.apply_writes(&sim.player_view().unwrap(), make_changes(second), None));
    let tree = Tournament::for_view(&sim.player_view().unwrap());
    assert_eq!(ready_ids(&tree), [first, enlisted]);
}
