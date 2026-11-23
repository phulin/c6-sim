use c6_sim::{
    MovementPoints, Simulator, air,
    engine::Command,
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Player, PlayerKind, Unit},
    query::is_passable_land,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

const FIRST: PlayerId = PlayerId(0);
const SECOND: PlayerId = PlayerId(1);

fn fixture(city_states: u32, barbarians: bool) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states,
            barbarians,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    for (_, player) in game
        .players
        .iter_mut()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
    {
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    Simulator::new(rules, game).unwrap()
}

fn reactor_fallout(game: &mut Game, plot: PlotId, until: u32) {
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .fallout_until = until;
}

fn unit(game: &Game, owner: PlayerId, kind: &str) -> UnitId {
    *game
        .players
        .get(owner)
        .unwrap()
        .units
        .iter()
        .find(|&&id| game.units.get(id).unwrap().kind == kind)
        .unwrap()
}

#[test]
fn fallout_damages_units_that_stay_when_the_round_closes() {
    let mut sim = fixture(0, false);
    let escaping = unit(&sim.game, FIRST, "settler");
    let staying = unit(&sim.game, FIRST, "warrior");
    let vulnerable = unit(&sim.game, SECOND, "warrior");
    let other = unit(&sim.game, SECOND, "settler");
    let overlap = sim.game.units.get(escaping).unwrap().plot;
    let reactor_only = sim.game.units.get(vulnerable).unwrap().plot;
    let until = sim.game.turn + 1;
    sim.game.systems.air.fallout.insert(overlap, until);
    reactor_fallout(&mut sim.game, overlap, until);
    reactor_fallout(&mut sim.game, reactor_only, until);
    sim.game.units.get_mut(vulnerable).unwrap().hp = 50;

    let order = sim
        .game
        .board
        .neighbors(overlap)
        .into_iter()
        .map(|destination| Command::MoveTo {
            unit: escaping,
            destination,
        })
        .find(|command| sim.validate(FIRST, command).is_ok())
        .unwrap();
    let name_draw_count = |game: &Game| {
        game.systems.geography.river_names.len()
            + game
                .systems
                .environment
                .volcano_sites
                .iter()
                .flatten()
                .filter(|site| site.name_ordinal.is_some())
                .count()
    };
    let initial_names = name_draw_count(&sim.game);
    let mut rng = sim.game.rng.clone();
    sim.execute(FIRST, order).unwrap();
    assert_ne!(sim.game.units.get(escaping).unwrap().plot, overlap);
    sim.execute(FIRST, Command::EndTurn).unwrap();

    assert_eq!(sim.game.units.get(escaping).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(staying).unwrap().hp, 100);
    assert_eq!(sim.game.units.get(vulnerable).unwrap().hp, 50);
    assert_eq!(sim.game.units.get(other).unwrap().hp, 100);
    for _ in initial_names..name_draw_count(&sim.game) {
        rng.gameplay.next_u64();
    }
    assert_eq!(sim.game.rng, rng);

    let turn = sim.game.turn;
    sim.execute(SECOND, Command::EndTurn).unwrap();
    assert_eq!(sim.game.turn, turn + 1);
    assert!(!air::fallout_at(&sim.game, overlap));
    assert!(!air::fallout_at(&sim.game, reactor_only));
    assert_eq!(sim.game.units.get(staying).unwrap().hp, 50);
    assert_eq!(sim.game.units.get(other).unwrap().hp, 50);
    assert!(!sim.game.units.contains(vulnerable));
    assert!(
        !sim.game
            .players
            .get(SECOND)
            .unwrap()
            .units
            .contains(&vulnerable)
    );
}

#[test]
fn fallout_damages_city_states_and_free_cities_and_spares_barbarians() {
    let mut sim = fixture(1, true);
    let city_state = PlayerId(2);
    let barbarians = PlayerId(3);
    assert_eq!(
        sim.game.players.get(city_state).unwrap().kind,
        PlayerKind::CityState
    );
    assert_eq!(
        sim.game.players.get(barbarians).unwrap().kind,
        PlayerKind::Barbarian
    );
    let free_cities = sim.game.players.insert(Player {
        kind: PlayerKind::FreeCities,
        alive: true,
        ..Player::default()
    });
    let city_guard = unit(&sim.game, city_state, "warrior");
    let city_plot = sim.game.units.get(city_guard).unwrap().plot;
    let until = sim.game.turn + 3;
    reactor_fallout(&mut sim.game, city_plot, until);

    let mut watched = vec![(city_state, city_guard)];
    for owner in [barbarians, free_cities] {
        let plot = sim
            .game
            .board
            .ids()
            .find(|&id| {
                let plot = sim.game.board.get(id).unwrap();
                plot.owner.is_none()
                    && is_passable_land(plot)
                    && !sim.game.units.iter().any(|(_, unit)| unit.plot == id)
            })
            .unwrap();
        let id = sim.game.units.insert(Unit {
            owner,
            kind: "warrior".into(),
            plot,
            hp: 100,
            movement: MovementPoints::from_whole(2),
            ..Unit::default()
        });
        sim.game.players.get_mut(owner).unwrap().units.push(id);
        sim.game.systems.air.fallout.insert(plot, until);
        reactor_fallout(&mut sim.game, plot, until);
        watched.push((owner, id));
    }

    for actor in [FIRST, SECOND, city_state, barbarians, free_cities] {
        assert_eq!(sim.game.active_player, actor);
        for &(_, id) in &watched {
            assert_eq!(sim.game.units.get(id).unwrap().hp, 100);
        }
        sim.execute(actor, Command::EndTurn).unwrap();
    }
    for (owner, id) in watched {
        let expected = if owner == barbarians { 100 } else { 50 };
        assert_eq!(sim.game.units.get(id).unwrap().hp, expected);
    }
}

#[test]
fn either_source_can_outlast_the_other() {
    let mut sim = fixture(0, false);
    let guard = unit(&sim.game, FIRST, "warrior");
    let plot = sim.game.units.get(guard).unwrap().plot;
    let turn = sim.game.turn;
    for (weapon, reactor, expected_hp) in [
        (turn, turn + 1, 50),
        (turn + 1, turn, 50),
        (turn, turn, 100),
    ] {
        sim.game.units.get_mut(guard).unwrap().hp = 100;
        sim.game.systems.air.fallout.insert(plot, weapon);
        reactor_fallout(&mut sim.game, plot, reactor);
        air::on_player_turn(&sim.rules, &mut sim.game, FIRST);
        assert_eq!(sim.game.units.get(guard).unwrap().hp, expected_hp);
    }
}
