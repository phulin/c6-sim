use c6_sim::{
    content::stock_ruleset,
    ids::*,
    model::*,
    setup::{GameConfig, new_game},
    systems::{self, SystemCommand},
};
fn fixture() -> (c6_sim::rules::Ruleset, Game) {
    let rules = stock_ruleset();
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    (rules, game)
}
#[test]
fn diplomacy_requires_acceptance_and_honors_peace_lock() {
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    game.players.get_mut(a).unwrap().met.insert(b);
    game.players.get_mut(b).unwrap().met.insert(a);
    let war = SystemCommand::DeclareWar { target: b };
    assert!(systems::validate(&rules, &game, a, &war).is_ok());
    systems::apply(&rules, &mut game, a, war);
    assert!(systems::is_at_war(&game, a, b));
    let peace = SystemCommand::ProposeDeal {
        target: b,
        gold: 0,
        open_borders: false,
        peace: true,
    };
    assert!(systems::validate(&rules, &game, a, &peace).is_ok());
    systems::apply(&rules, &mut game, a, peace);
    assert!(systems::is_at_war(&game, a, b));
    systems::apply(
        &rules,
        &mut game,
        b,
        SystemCommand::RespondDeal {
            deal: 0,
            accept: true,
        },
    );
    assert!(!systems::is_at_war(&game, a, b));
    assert!(systems::validate(&rules, &game, a, &SystemCommand::DeclareWar { target: b }).is_err());
}
#[test]
fn suzerainty_requires_unique_three_envoys() {
    let (_, mut game) = fixture();
    let state = game
        .players
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::CityState)
        .unwrap()
        .0;
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .envoys
        .insert(state, 3);
    assert_eq!(systems::suzerain(&game, state), Some(PlayerId(0)));
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .envoys
        .insert(state, 3);
    assert_eq!(systems::suzerain(&game, state), None);
}
#[test]
fn science_projects_ordered_and_expedition_requires_travel() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let city = CityId(0);
    assert!(!systems::can_start_project(
        &game,
        actor,
        "launch_mars_colony"
    ));
    for key in [
        "launch_earth_satellite",
        "launch_moon_landing",
        "launch_mars_colony",
        "launch_exoplanet_expedition",
    ] {
        assert!(systems::can_start_project(&game, actor, key));
        systems::project_completed(&rules, &mut game, actor, city, key);
    }
    assert!(
        !systems::victories(&game)
            .iter()
            .any(|v| v.kind == VictoryKind::Science)
    );
    for _ in 0..50 {
        systems::on_player_turn(&rules, &mut game, actor);
    }
    assert!(
        systems::victories(&game)
            .iter()
            .any(|v| v.kind == VictoryKind::Science)
    );
}
#[test]
fn persisted_advanced_state_is_json_safe() {
    let (rules, mut game) = fixture();
    game.systems
        .border_expiry
        .insert(Diplomacy::key(PlayerId(0), PlayerId(1)), 30);
    systems::on_player_turn(&rules, &mut game, PlayerId(0));
    let encoded = serde_json::to_string(&game).unwrap();
    let restored: Game = serde_json::from_str(&encoded).unwrap();
    assert_eq!(restored.systems.border_expiry, game.systems.border_expiry);
}

#[test]
fn legal_targets_do_not_reveal_hidden_foreign_cities() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let other = PlayerId(1);
    let a = game.cities.insert(City {
        owner: actor,
        plot: PlotId(0),
        population: 1,
        ..City::default()
    });
    let b = game.cities.insert(City {
        owner: other,
        plot: PlotId(1),
        population: 1,
        ..City::default()
    });
    game.board.get_mut(PlotId(0)).unwrap().city = Some(a);
    game.board.get_mut(PlotId(1)).unwrap().city = Some(b);
    game.players.get_mut(actor).unwrap().cities.push(a);
    game.players.get_mut(other).unwrap().cities.push(b);
    game.players.get_mut(actor).unwrap().met.insert(other);
    let trader = game.units.insert(Unit {
        owner: actor,
        kind: "trader".into(),
        plot: PlotId(0),
        ..Unit::default()
    });
    game.players.get_mut(actor).unwrap().units.push(trader);
    let missionary = game.units.insert(Unit {
        owner: actor,
        kind: "missionary".into(),
        plot: PlotId(0),
        movement: 200,
        charges: 3,
        religion: Some(ReligionId(0)),
        ..Unit::default()
    });
    game.players.get_mut(actor).unwrap().units.push(missionary);
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .remove(&PlotId(1));
    game.players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&PlotId(1));
    let trade = SystemCommand::EstablishTradeRoute { from: a, to: b };
    let spread = SystemCommand::SpreadReligion {
        unit: missionary,
        city: b,
    };
    assert!(systems::validate(&rules, &game, actor, &trade).is_err());
    assert!(systems::validate(&rules, &game, actor, &spread).is_err());
    let legal = systems::legal_commands(&rules, &game, actor);
    assert!(!legal.contains(&trade));
    assert!(!legal.contains(&spread));
    let remembered = game.board.get(PlotId(1)).unwrap().clone();
    game.players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(PlotId(1), remembered);
    assert!(systems::validate(&rules, &game, actor, &trade).is_ok());
    assert!(systems::validate(&rules, &game, actor, &spread).is_err());
    game.players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(PlotId(1));
    assert!(systems::validate(&rules, &game, actor, &spread).is_ok());
}

#[test]
fn religion_converts_a_one_population_city_and_passive_pressure_is_simultaneous() {
    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let holy = game.cities.insert(City {
        owner: actor,
        plot: PlotId(0),
        population: 1,
        ..City::default()
    });
    let target = game.cities.insert(City {
        owner: PlayerId(1),
        plot: PlotId(1),
        population: 1,
        ..City::default()
    });
    let district = game.districts.insert(District {
        city: holy,
        kind: "holy_site".into(),
        plot: PlotId(0),
        ..District::default()
    });
    game.cities.get_mut(holy).unwrap().districts.push(district);
    game.players.get_mut(actor).unwrap().cities.push(holy);
    game.players.get_mut(actor).unwrap().faith = 20_000;
    let command = SystemCommand::FoundReligion {
        city: holy,
        name: "Test faith".into(),
    };
    assert!(systems::validate(&rules, &game, actor, &command).is_ok());
    systems::apply(&rules, &mut game, actor, command);
    let religion = game.players.get(actor).unwrap().religion.unwrap();
    assert_eq!(
        game.cities.get(holy).unwrap().religion_followers[&religion],
        1
    );
    systems::on_round(&rules, &mut game);
    assert_eq!(
        game.cities.get(target).unwrap().religious_pressure[&religion],
        6
    );
    assert_eq!(
        game.cities.get(target).unwrap().religion_followers[&religion],
        0
    );
}

#[test]
fn congress_waits_for_explicit_votes_and_uses_favor_cost() {
    let (rules, mut game) = fixture();
    game.turn = 30;
    systems::on_round(&rules, &mut game);
    assert!(game.world.congress.is_some());
    assert!(game.systems.congress_votes.is_empty());
    let a = PlayerId(0);
    game.players.get_mut(a).unwrap().diplomatic_favor = 30;
    let command = SystemCommand::CongressVote {
        candidate: a,
        votes: 3,
    };
    assert!(systems::validate(&rules, &game, a, &command).is_ok());
    systems::apply(&rules, &mut game, a, command);
    assert_eq!(game.players.get(a).unwrap().diplomatic_favor, 0);
    assert_eq!(game.players.get(a).unwrap().diplomatic_victory_points, 0);
    game.turn = 31;
    systems::on_round(&rules, &mut game);
    assert!(game.world.congress.is_none());
    assert_eq!(game.players.get(a).unwrap().diplomatic_victory_points, 2);
}
