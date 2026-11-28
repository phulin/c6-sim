use c6_sim::model::LeaderKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::tactics::PromotionId;
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, MovementPoints, Simulator,
    content::stock_ruleset,
    culture::EmpireBonusKind,
    diplomacy::{self, Alliance, AllianceKind, Terms},
    hex::Board,
    ids::{PlayerId, PlotId, UnitId},
    model::{Diplomacy, Game, PlayerKind, Plot, Terrain, Unit},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
};

const PLAYER: PlayerId = PlayerId(0);
const ALLY: PlayerId = PlayerId(1);
const THIRD: PlayerId = PlayerId(2);
const PLAYER_PLOT: PlotId = PlotId(2);
const ALLY_PLOT: PlotId = PlotId(10);
const THIRD_PLOT: PlotId = PlotId(18);

fn fixture() -> Simulator {
    sight_fixture(GameConfig::default())
}

fn sight_fixture(config: GameConfig) -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..config
        },
    )
    .unwrap();
    game.board = Board::new(24, 8, false, Plot::default());
    game.units = Default::default();
    game.systems.geography = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
        player.known_cliff_edges.clear();
        player.discovered.clear();
        player.known_plots.clear();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    add_unit(&mut game, PLAYER, UnitKind::Warrior, PLAYER_PLOT);
    add_unit(&mut game, ALLY, UnitKind::Warrior, ALLY_PLOT);
    add_unit(&mut game, THIRD, UnitKind::Warrior, THIRD_PLOT);
    for (actor, partner) in [(PLAYER, ALLY), (ALLY, PLAYER)] {
        let p = game.players.get_mut(actor).unwrap();
        p.met.insert(partner);
        p.civics.insert(CivicId::CivilService);
        p.policies = [PolicyKind::CivilPrestige, PolicyKind::Retainers].into();
    }
    Simulator {
        game,
        rules: rules.into(),
    }
}

#[test]
fn stock_setup_requires_one_team_assignment_per_major_and_defaults_to_singletons() {
    let rules = stock_ruleset();
    let config = GameConfig {
        major_players: 2,
        ..Default::default()
    };
    for assignments in [vec![], vec![Some(0)], vec![Some(0), None, None]] {
        let error = new_game(
            &rules,
            GameConfig {
                major_teams: Some(assignments),
                ..config.clone()
            },
        )
        .unwrap_err();
        assert_eq!(
            error,
            "team assignments must have one entry per major player"
        );
    }
    let game = new_game(&rules, config.clone()).unwrap();
    let explicitly_unassigned = new_game(
        &rules,
        GameConfig {
            major_teams: Some(vec![None, None]),
            ..config
        },
    )
    .unwrap();
    for (id, player) in game
        .players
        .iter()
        .filter(|(_, p)| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
    {
        assert_eq!(player.team, Some(id.0));
    }
    let default_game = serde_json::to_vec(&game).unwrap();
    assert_eq!(
        default_game,
        serde_json::to_vec(&explicitly_unassigned).unwrap()
    );
}

#[test]
fn stock_setup_reserves_configured_team_ids_before_filling_unset_seats() {
    let rules = stock_ruleset();
    let config = GameConfig {
        major_players: 5,
        major_teams: Some(vec![None, Some(0), None, Some(2), Some(0)]),
        city_states: 2,
        ..Default::default()
    };

    let game = new_game(&rules, config.clone()).unwrap();
    let teams = |game: &Game| {
        game.players
            .iter()
            .map(|(_, p)| (p.kind, p.team))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        teams(&game),
        [
            (PlayerKind::Major, Some(1)),
            (PlayerKind::Major, Some(0)),
            (PlayerKind::Major, Some(3)),
            (PlayerKind::Major, Some(2)),
            (PlayerKind::Major, Some(0)),
            (PlayerKind::CityState, Some(4)),
            (PlayerKind::CityState, Some(5)),
            (PlayerKind::FreeCities, Some(6)),
            (PlayerKind::Barbarian, Some(7)),
        ]
    );
}

#[test]
fn empty_free_cities_activate_before_the_barbarians_in_stock_games() {
    let rules = std::sync::Arc::new(stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 1,
            city_states: 0,
            ..Default::default()
        },
    )
    .unwrap();
    let free_cities = PlayerId(1);
    let barbarians = PlayerId(2);
    let faction = game.players.get(free_cities).unwrap();
    assert_eq!(faction.kind, PlayerKind::FreeCities);
    assert_eq!(faction.team, Some(1));
    assert!(faction.alive && faction.cities.is_empty() && faction.units.is_empty());
    assert!(faction.discovered.is_empty() && faction.met.is_empty());
    assert_eq!(
        game.players.get(barbarians).unwrap().kind,
        PlayerKind::Barbarian
    );

    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    sim.execute(
        PLAYER,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
    let report = sim.execute(PLAYER, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (1, Some(free_cities)));

    let snapshot = sim.snapshot_json().unwrap();
    let mut loaded = Simulator::from_snapshot_json(rules, &snapshot).unwrap();
    let report = loaded.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (1, Some(barbarians)));
}

#[test]
fn stock_forced_landings_share_map_knowledge_when_team_visibility_is_enabled() {
    for enabled in [true, false] {
        let mut sim = sight_fixture(GameConfig {
            major_teams: Some(vec![Some(7), Some(7), None]),
            teams_share_visibility: enabled,
            ..Default::default()
        });
        let landing = PlotId(11);
        let revealed = PlotId(13);
        let game = &mut sim.game;
        game.board.get_mut(ALLY_PLOT).unwrap().owner = Some(THIRD);
        game.players.get_mut(THIRD).unwrap().met.insert(ALLY);
        let ally = game.players.get_mut(ALLY).unwrap();
        let mover = ally.units[0];
        ally.met.insert(THIRD);
        ally.discovered.insert(landing);
        let discovered = |game: &Game, player| {
            game.players
                .get(player)
                .unwrap()
                .discovered
                .contains(&revealed)
        };
        assert!(!discovered(game, PLAYER));

        diplomacy::apply_checked(
            &sim.rules,
            game,
            ALLY,
            diplomacy::Command::DeclareWar {
                target: THIRD,
                casus_belli: diplomacy::CasusBelli::Surprise,
            },
        )
        .unwrap();

        assert_eq!(game.units.get(mover).unwrap().plot, landing);
        assert!(discovered(game, ALLY));
        assert_eq!(discovered(game, PLAYER), enabled);
    }
}

fn add_unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        kind,
        plot,
        owner,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn military_alliance(game: &mut Game, experience: u32, until: u32) {
    game.systems.diplomacy.alliances.insert(
        Diplomacy::key(PLAYER, ALLY),
        Alliance {
            a: PLAYER,
            b: ALLY,
            kind: AllianceKind::Military,
            experience,
            until,
            boost_elapsed: 0,
        },
    );
}

fn sees(game: &Game, player: PlayerId, plot: PlotId) -> bool {
    game.players.get(player).unwrap().visible.contains(&plot)
}

fn assign_team(game: &mut Game) {
    for id in [PLAYER, ALLY] {
        game.players.get_mut(id).unwrap().team = Some(0);
    }
}

#[test]
fn stock_team_sight_is_reciprocal_and_meets_players_through_sight() {
    let mut sim = fixture();
    for (_, player) in sim.game.players.iter_mut() {
        player.met.clear();
    }
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!sees(&sim.game, PLAYER, ALLY_PLOT));
    assert!(!sees(&sim.game, ALLY, PLAYER_PLOT));
    assert!(!sim.game.players.get(PLAYER).unwrap().met.contains(&ALLY));

    assign_team(&mut sim.game);
    let empty_teammate = sim.game.players.insert(c6_sim::model::Player {
        alive: true,
        team: Some(0),
        ..Default::default()
    });
    let rival = add_unit(&mut sim.game, THIRD, UnitKind::Warrior, PlotId(12));
    visibility::refresh_visibility(&sim.rules, &mut sim.game);

    assert!(sees(&sim.game, PLAYER, ALLY_PLOT));
    assert!(sees(&sim.game, ALLY, PLAYER_PLOT));
    assert!(!sees(&sim.game, PLAYER, THIRD_PLOT));
    assert!(!sees(&sim.game, THIRD, PLAYER_PLOT));
    assert!(visibility::unit_visible(
        &sim.rules, &sim.game, PLAYER, rival
    ));
    let contacts = &sim.game.players.get(PLAYER).unwrap().met;
    assert!(contacts.contains(&ALLY));
    assert!(contacts.contains(&THIRD));
    assert!(!contacts.contains(&empty_teammate));
}

#[test]
fn teams_can_disable_shared_sight() {
    let mut sim = fixture();
    assign_team(&mut sim.game);
    sim.game.teams_share_visibility = false;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);

    assert!(!sees(&sim.game, PLAYER, ALLY_PLOT));
    assert!(!sees(&sim.game, ALLY, PLAYER_PLOT));
}

#[test]
fn team_detection_retracts_when_a_detector_moves_even_on_visible_terrain() {
    let mut sim = fixture();
    assign_team(&mut sim.game);
    let spotter = sim.game.players.get(ALLY).unwrap().units[0];
    let distant = PlotId(8);
    let adjacent = PlotId(9);
    let distant_unit = add_unit(&mut sim.game, THIRD, UnitKind::Submarine, distant);
    let adjacent_unit = add_unit(&mut sim.game, THIRD, UnitKind::Submarine, adjacent);
    add_unit(&mut sim.game, ALLY, UnitKind::Warrior, PlotId(6));
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    let seen =
        |sim: &Simulator, unit| visibility::unit_visible(&sim.rules, &sim.game, PLAYER, unit);
    assert!(sees(&sim.game, PLAYER, distant));
    assert!(!seen(&sim, distant_unit));
    assert!(seen(&sim, adjacent_unit));
    sim.game.units.get_mut(spotter).unwrap().kind = UnitKind::Scout;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(seen(&sim, distant_unit));
    assert!(
        sim.game
            .systems
            .entity_knowledge
            .for_player(PLAYER)
            .unwrap()
            .units
            .current(distant_unit)
            .is_some()
    );

    sim.game.active_player = ALLY;
    let mut full = Simulator {
        game: sim.game.clone(),
        rules: sim.rules.clone(),
    };
    let move_to = |to| Command::MoveUnit {
        unit: spotter,
        to: PlotId(to),
    };
    {
        let mut session = sim.decision_session();
        for to in [11, 12] {
            let command = move_to(to);
            full.execute(ALLY, command.clone()).unwrap();
            session.execute(ALLY, command).unwrap();
            assert!(
                serde_json::to_vec(session.game()).unwrap()
                    == serde_json::to_vec(&full.game).unwrap(),
                "managed and standalone publication diverged after moving to plot {to}"
            );
        }
    }
    assert!(sees(&sim.game, PLAYER, distant));
    assert!(!seen(&sim, distant_unit));
    assert!(!seen(&sim, adjacent_unit));
    let known = &sim
        .game
        .systems
        .entity_knowledge
        .for_player(PLAYER)
        .unwrap()
        .units;
    assert!(known.current(distant_unit).is_none());
    assert_eq!(known.last_seen(distant_unit).unwrap().plot, distant);
}

#[test]
fn leader_promotion_and_naval_sight_extend_both_concealment_checks() {
    let mut sim = fixture();
    sim.game.players.get_mut(PLAYER).unwrap().leader = Some(LeaderKind::JoaoIii);
    let destroyer = sim.game.players.get(PLAYER).unwrap().units[0];
    let unit = sim.game.units.get_mut(destroyer).unwrap();
    unit.kind = UnitKind::Destroyer;
    unit.promotions.insert_id(PromotionId::Spyglass);
    let set_naval_sight = |game: &mut Game, bonus| {
        game.systems
            .culture
            .people_effects
            .empire
            .entry(PLAYER)
            .or_default()
            .insert(EmpireBonusKind::NavalSight, bonus);
    };
    let sight = sim.rules.units[UnitKind::Destroyer].sight + 3;
    let target_plot = PlotId(PLAYER_PLOT.0 + sight);
    let target = add_unit(&mut sim.game, THIRD, UnitKind::Submarine, target_plot);
    set_naval_sight(&mut sim.game, 1);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        c6_sim::query::unit_stats(&sim.rules, &sim.game, destroyer)
            .unwrap()
            .sight,
        sight
    );
    assert!(sees(&sim.game, PLAYER, target_plot));
    assert!(visibility::unit_visible(
        &sim.rules, &sim.game, PLAYER, target
    ));
    assert!(visibility::unit_spots(
        &sim.rules, &sim.game, destroyer, target
    ));

    set_naval_sight(&mut sim.game, -1);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert_eq!(
        c6_sim::query::unit_stats(&sim.rules, &sim.game, destroyer)
            .unwrap()
            .sight,
        sight - 1
    );
    assert!(!sees(&sim.game, PLAYER, target_plot));
    assert!(!visibility::unit_visible(
        &sim.rules, &sim.game, PLAYER, target
    ));
    assert!(!visibility::unit_spots(
        &sim.rules, &sim.game, destroyer, target
    ));

    add_unit(
        &mut sim.game,
        PLAYER,
        UnitKind::Warrior,
        PlotId(target_plot.0 + 2),
    );
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(sees(&sim.game, PLAYER, target_plot));
    assert!(!visibility::unit_visible(
        &sim.rules, &sim.game, PLAYER, target
    ));
}

#[test]
fn round_publication_grants_level_two_sight_and_expires_it_into_fog() {
    let mut sim = fixture();
    let turn = sim.game.turn;
    let free_cities = sim
        .game
        .players
        .iter()
        .find_map(|(id, p)| (p.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap();
    military_alliance(&mut sim.game, 7900, turn + 2);
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!sees(&sim.game, PLAYER, ALLY_PLOT));
    assert!(!sees(&sim.game, ALLY, PLAYER_PLOT));

    sim.game.active_player = THIRD;
    sim.execute(THIRD, Command::EndTurn).unwrap();
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert!(diplomacy::alliance_shared_visibility(
        &sim.game, PLAYER, ALLY
    ));
    assert!(sees(&sim.game, PLAYER, ALLY_PLOT));
    assert!(sees(&sim.game, ALLY, PLAYER_PLOT));

    sim.game.active_player = THIRD;
    sim.execute(THIRD, Command::EndTurn).unwrap();
    sim.game.board.get_mut(ALLY_PLOT).unwrap().terrain = Terrain::Plains;
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.turn, turn + 2);
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), PLAYER);
    assert!(view.is_visible(PLAYER_PLOT));
    assert!(!view.is_visible(ALLY_PLOT));
    assert_eq!(
        view.known_plot(ALLY_PLOT).unwrap().terrain,
        Terrain::Grassland
    );
    let units = &view.entity_knowledge().unwrap().units;
    let ally_unit = sim.game.players.get(ALLY).unwrap().units[0];
    assert!(units.current(ally_unit).is_none());
    assert_eq!(units.last_seen(ally_unit).unwrap().plot, ALLY_PLOT);
}

#[test]
fn renewing_and_moving_share_current_tiles_with_viewer_redaction() {
    let mut sim = fixture();
    let turn = sim.game.turn;
    military_alliance(&mut sim.game, 8000, turn);
    sim.game.diplomacy.relation_mut(PLAYER, ALLY).friendship = true;
    let ally_unit = sim.game.players.get(ALLY).unwrap().units[0];
    let public_unit = add_unit(&mut sim.game, THIRD, UnitKind::Warrior, PlotId(9));
    let concealed = add_unit(&mut sim.game, THIRD, UnitKind::Scout, PlotId(34));
    sim.game
        .units
        .get_mut(concealed)
        .unwrap()
        .promotions
        .insert_id(PromotionId::Camouflage);
    let spy = add_unit(&mut sim.game, THIRD, UnitKind::Spy, ALLY_PLOT);
    let old_plot = PlotId(8);
    let new_plot = PlotId(13);
    sim.game.board.get_mut(ALLY_PLOT).unwrap().resource = Some(ResourceKind::Uranium);
    let ally = sim.game.players.get_mut(ALLY).unwrap();
    ally.technologies.insert(TechnologyId::CombinedArms);
    let explored = PlotId(23);
    ally.discovered.insert(explored);
    ally.known_plots.insert(explored, Plot::default());
    visibility::refresh_visibility(&sim.rules, &mut sim.game);

    let terms = Terms {
        alliance: Some(AllianceKind::Military),
        ..Default::default()
    };
    sim.execute(
        PLAYER,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::Propose {
            target: ALLY,
            give: terms.clone(),
            receive: terms,
            duration: 30,
        })),
    )
    .unwrap();
    assert!(!sees(&sim.game, PLAYER, ALLY_PLOT));
    sim.execute(PLAYER, Command::EndTurn).unwrap();
    let rng = sim.game.rng.clone();
    sim.execute(
        ALLY,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::Respond {
            offer: 0,
            accept: true,
        })),
    )
    .unwrap();
    sim.game.active_player = PLAYER;
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(old_plot));
    assert!(!view.is_visible(new_plot));
    assert_eq!(view.known_plot(ALLY_PLOT).unwrap().resource, None);
    assert!(view.known_plot(explored).is_none());
    let units = &view.entity_knowledge().unwrap().units;
    assert_eq!(units.current(public_unit).unwrap().owner, THIRD);
    assert!(view.owned_unit(public_unit).is_none());
    assert!(units.current(concealed).is_none());
    assert!(units.current(spy).is_none());

    sim.game.active_player = ALLY;
    assert_eq!(
        sim.player_view()
            .unwrap()
            .known_plot(ALLY_PLOT)
            .unwrap()
            .resource,
        Some(ResourceKind::Uranium)
    );
    assert!(visibility::unit_visible(
        &sim.rules, &sim.game, ALLY, concealed
    ));
    assert!(!visibility::unit_visible(
        &sim.rules, &sim.game, PLAYER, concealed
    ));
    assert_eq!(sim.game.rng, rng);

    sim.execute(
        ALLY,
        Command::MoveUnit {
            unit: ally_unit,
            to: PlotId(11),
        },
    )
    .unwrap();
    sim.game.active_player = PLAYER;
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(new_plot));
    assert!(!view.is_visible(old_plot));
    assert!(view.known_plot(old_plot).is_some());
}

#[test]
fn terrain_publication_updates_visible_memory_with_dense_and_sparse_history() {
    for wide_history in [false, true] {
        let mut sim = fixture();
        let turn = sim.game.turn;
        military_alliance(&mut sim.game, 8000, turn + 2);
        visibility::refresh_visibility(&sim.rules, &mut sim.game);
        let player = sim.game.players.get_mut(PLAYER).unwrap();
        if wide_history {
            for index in 0..sim.game.board.plots.len() {
                let plot = PlotId(index as u32);
                player.discovered.insert(plot);
                player.known_plots.entry(plot).or_default();
            }
        }
        player.discovered.insert(THIRD_PLOT);
        player.known_plots.insert(THIRD_PLOT, Plot::default());
        player.discovered.remove(&PLAYER_PLOT);
        player.known_plots.remove(&ALLY_PLOT);
        assert_eq!(
            player.known_plots.len() > player.visible.len() * 2,
            wide_history
        );
        let before = sim.game.clone();
        sim.game.board.get_mut(PLAYER_PLOT).unwrap().terrain = Terrain::Plains;
        sim.game.board.get_mut(ALLY_PLOT).unwrap().resource = Some(ResourceKind::Uranium);
        sim.game.board.get_mut(THIRD_PLOT).unwrap().terrain = Terrain::Desert;
        visibility::refresh_visibility(&sim.rules, &mut sim.game);

        let player = sim.game.players.get(PLAYER).unwrap();
        assert!(player.visible.contains(&PLAYER_PLOT));
        assert!(player.discovered.contains(&PLAYER_PLOT));
        assert_eq!(player.known_plots[&PLAYER_PLOT].terrain, Terrain::Plains);
        assert!(player.visible.contains(&ALLY_PLOT));
        assert_eq!(player.known_plots[&ALLY_PLOT].resource, None);
        assert!(!player.visible.contains(&THIRD_PLOT));
        assert_eq!(player.known_plots[&THIRD_PLOT].terrain, Terrain::Grassland);
        let previous = before.players.get(PLAYER).unwrap();
        assert!(!previous.discovered.contains(&PLAYER_PLOT));
        assert!(!previous.known_plots.contains_key(&ALLY_PLOT));
        assert_eq!(
            previous.known_plots[&PLAYER_PLOT].terrain,
            Terrain::Grassland
        );
    }
}
