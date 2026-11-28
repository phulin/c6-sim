use c6_sim::tactics::PromotionId;
use c6_sim::diplomacy::GovernorKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::UnitKind;
use c6_sim::model::GovernmentKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::PolicyKind;
use c6_sim::model::ResourceKind;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use c6_sim::{
    Command, MovementPoints, Simulator,
    content::stock_ruleset,
    diplomacy::{self, Alliance, AllianceKind},
    hex::Board,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{City, Diplomacy, Feature, Game, Governor, Plot, Religion, Terrain, Unit},
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
};

const PLAYER: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);
const CITY_STATE: PlayerId = PlayerId(2);
const SECOND_STATE: PlayerId = PlayerId(3);
const WIDTH: u32 = 30;

fn plot(col: u32, row: u32) -> PlotId {
    PlotId(row * WIDTH + col)
}

fn fixture() -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 2,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.board = Board::new(WIDTH, 11, true, Plot::default());
    game.cities = Default::default();
    game.districts = Default::default();
    game.units = Default::default();
    game.systems.geography = Default::default();
    game.systems.diplomacy.first_meet_envoys.clear();
    for (_, p) in game.players.iter_mut() {
        p.cities.clear();
        p.capital = None;
        p.capital_identity = None;
        p.units.clear();
        p.met.clear();
        p.envoys.clear();
        p.visible.clear();
        p.discovered.clear();
        p.known_plots.clear();
        p.known_cliff_edges.clear();
        p.civics.insert(CivicId::CodeOfLaws);
        p.policies = [PolicyKind::Discipline, PolicyKind::UrbanPlanning].into();
    }
    Simulator {
        game,
        rules: rules.into(),
    }
}

fn city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let id = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 1,
        hp: 100,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(id);
    player.capital.get_or_insert(id);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.city = Some(id);
    id
}

fn unit(game: &mut Game, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn sees(game: &Game, player: PlayerId, plot: PlotId) -> bool {
    game.players.get(player).unwrap().visible.contains(&plot)
}

#[test]
fn suzerain_sight_uses_city_geometry_and_stays_with_its_recipient() {
    let mut sim = fixture();
    let game = &mut sim.game;
    let center = plot(0, 6);
    let city_id = city(game, CITY_STATE, center);
    let shared = plot(27, 6);
    let outside = plot(26, 6);
    let blocked = plot(2, 6);
    let remote_unit = plot(17, 6);
    game.cities
        .get_mut(city_id)
        .unwrap()
        .territory
        .insert(outside);
    game.board.get_mut(outside).unwrap().owner = Some(CITY_STATE);
    game.board.get_mut(plot(1, 6)).unwrap().feature = Some(Feature::Woods);
    game.board.get_mut(shared).unwrap().resource = Some(ResourceKind::Uranium);
    game.players
        .get_mut(CITY_STATE)
        .unwrap()
        .technologies
        .insert(TechnologyId::CombinedArms);
    let exposed = unit(game, SECOND_STATE, UnitKind::Warrior, shared);
    let concealed_plot = plot(29, 6);
    let concealed = unit(game, SECOND_STATE, UnitKind::Scout, concealed_plot);
    game.units
        .get_mut(concealed)
        .unwrap()
        .promotions
        .insert_id(PromotionId::Camouflage);
    unit(game, CITY_STATE, UnitKind::Warrior, remote_unit);
    let ally_plot = plot(10, 2);
    unit(game, RIVAL, UnitKind::Warrior, ally_plot);
    let p = game.players.get_mut(PLAYER).unwrap();
    p.envoys.insert(CITY_STATE, 3);
    p.met.insert(CITY_STATE);
    game.systems
        .diplomacy
        .first_meet_envoys
        .insert(CITY_STATE, PLAYER);

    let key = Diplomacy::key(PLAYER, RIVAL);
    for kind in [AllianceKind::Military, AllianceKind::Economic] {
        let game = &mut sim.game;
        game.systems.diplomacy.alliances.insert(
            key,
            Alliance {
                a: PLAYER,
                b: RIVAL,
                kind,
                experience: 24_000,
                until: game.turn + 30,
                boost_elapsed: 0,
            },
        );
        visibility::refresh_visibility(&sim.rules, game);
        assert_eq!(game.board.distance(center, shared), Some(3));
        assert!(!sees(game, RIVAL, plot(2, 8)));
        let view = sim.player_view().unwrap();
        assert_eq!(view.player(), PLAYER);
        let units = &view.entity_knowledge().unwrap().units;
        assert!(view.is_visible(shared));
        assert_eq!(view.known_plot(shared).unwrap().resource, None);
        assert!(units.current(exposed).is_some());
        assert!(view.is_visible(concealed_plot));
        assert!(units.current(concealed).is_none());
        assert_eq!(view.is_visible(ally_plot), kind == AllianceKind::Military);
        for hidden in [outside, blocked, remote_unit] {
            assert!(!view.is_visible(hidden));
        }
    }
    let game = &mut sim.game;
    assert!(diplomacy::alliance_shared_suzerain(game, RIVAL, CITY_STATE));
    game.players
        .get_mut(PLAYER)
        .unwrap()
        .technologies
        .insert(TechnologyId::CombinedArms);
    visibility::refresh_visibility(&sim.rules, game);
    assert_eq!(
        game.players.get(PLAYER).unwrap().known_plots[&shared].resource,
        Some(ResourceKind::Uranium)
    );
}

#[test]
fn effective_envoys_grant_sight_and_ties_war_and_capture_retract_it() {
    let mut sim = fixture();
    let center = plot(4, 6);
    let other_center = plot(18, 6);
    let first_city = city(&mut sim.game, CITY_STATE, center);
    let second_city = city(&mut sim.game, CITY_STATE, other_center);
    sim.game
        .systems
        .diplomacy
        .first_meet_envoys
        .insert(CITY_STATE, PLAYER);
    let p = sim.game.players.get_mut(PLAYER).unwrap();
    p.met.insert(CITY_STATE);
    p.unassigned_envoys = 1;
    p.governors.push(Governor {
        city: Some(second_city),
        established_turn: sim.game.turn,
        ..Governor::new(GovernorKind::Amani)
    });
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(!sees(&sim.game, PLAYER, center));
    assert!(!sees(&sim.game, PLAYER, other_center));

    sim.execute(
        PLAYER,
        Command::System(SystemCommand::Diplomacy(diplomacy::Command::SendEnvoy {
            city_state: CITY_STATE,
        })),
    )
    .unwrap();
    let game = &mut sim.game;
    assert_eq!(diplomacy::effective_envoys(game, PLAYER, CITY_STATE), 3);
    assert!(sees(game, PLAYER, center));
    assert!(sees(game, PLAYER, other_center));

    game.players
        .get_mut(RIVAL)
        .unwrap()
        .envoys
        .insert(CITY_STATE, 3);
    game.board.get_mut(center).unwrap().terrain = Terrain::Plains;
    visibility::refresh_visibility(&sim.rules, game);
    assert!(!sees(game, RIVAL, center));
    let view = sim.player_view().unwrap();
    assert!(!view.is_visible(center));
    assert_eq!(view.known_plot(center).unwrap().terrain, Terrain::Grassland);

    let game = &mut sim.game;
    game.players
        .get_mut(RIVAL)
        .unwrap()
        .envoys
        .remove(&CITY_STATE);
    game.diplomacy.relation_mut(PLAYER, CITY_STATE).at_war = true;
    visibility::refresh_visibility(&sim.rules, game);
    assert_eq!(diplomacy::suzerain(game, CITY_STATE), Some(PLAYER));
    assert!(!sees(game, PLAYER, center));
    game.diplomacy.relation_mut(PLAYER, CITY_STATE).at_war = false;
    visibility::refresh_visibility(&sim.rules, game);
    assert!(sees(game, PLAYER, center));

    c6_sim::engine::transfer_city(&sim.rules, game, first_city, RIVAL).unwrap();
    visibility::refresh_visibility(&sim.rules, game);
    assert!(!sees(game, PLAYER, center));
    assert!(sees(game, PLAYER, other_center));
    game.players.get_mut(CITY_STATE).unwrap().alive = false;
    visibility::refresh_visibility(&sim.rules, game);
    assert!(!sees(game, PLAYER, other_center));
}

#[test]
fn first_contact_cascade_settles_before_the_moving_player_observes() {
    let mut sim = fixture();
    let home = city(&mut sim.game, PLAYER, plot(0, 6));
    let first = city(&mut sim.game, CITY_STATE, plot(7, 6));
    let second = city(&mut sim.game, SECOND_STATE, plot(10, 6));
    let scout = unit(&mut sim.game, PLAYER, UnitKind::Warrior, plot(3, 6));
    let religion = sim.game.world.religions.insert(Religion {
        founder: PLAYER,
        holy_city: Some(home),
        ..Default::default()
    });
    for id in [home, first, second] {
        sim.game
            .cities
            .get_mut(id)
            .unwrap()
            .religion_followers
            .insert(religion, 1);
    }
    let p = sim.game.players.get_mut(PLAYER).unwrap();
    p.leader = Some(LeaderKind::Tamar);
    p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Georgia));
    p.government = Some(GovernmentKind::ClassicalRepublic);
    p.civics.insert(CivicId::PoliticalPhilosophy);
    p.policies = [
        PolicyKind::DiplomaticLeague,
        PolicyKind::CharismaticLeader,
        PolicyKind::GodKing,
        PolicyKind::UrbanPlanning,
    ]
    .into();
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(sim.game.systems.diplomacy.first_meet_envoys.is_empty());

    sim.execute(
        PLAYER,
        Command::MoveUnit {
            unit: scout,
            to: plot(4, 6),
        },
    )
    .unwrap();
    let view = sim.player_view().unwrap();
    for state in [CITY_STATE, SECOND_STATE] {
        assert!(view.known_player(state).is_some());
        let contact = view.city_state(state).unwrap();
        assert_eq!(contact.envoys, 4);
        assert_eq!(contact.known_suzerain, Some(PLAYER));
    }
    assert!(view.is_visible(plot(13, 6)));
    assert!(view.known_plot(plot(13, 6)).is_some());
}
