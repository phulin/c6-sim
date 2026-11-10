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
    let terms = c6_sim::diplomacy::Terms {
        peace: true,
        ..Default::default()
    };
    let peace = SystemCommand::Diplomacy(c6_sim::diplomacy::Command::Propose {
        target: b,
        give: terms.clone(),
        receive: terms,
        duration: 10,
    });
    assert!(
        systems::validate(&rules, &game, a, &peace).is_err(),
        "new wars cannot immediately conclude peace"
    );
    game.turn += 10;
    assert!(systems::validate(&rules, &game, a, &peace).is_ok());
    systems::apply(&rules, &mut game, a, peace);
    assert!(systems::is_at_war(&game, a, b));
    systems::apply(
        &rules,
        &mut game,
        b,
        SystemCommand::Diplomacy(c6_sim::diplomacy::Command::Respond {
            offer: 0,
            accept: true,
        }),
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
    for _ in 0..49 {
        systems::on_player_turn(&rules, &mut game, actor);
    }
    assert!(!won(&game, actor, VictoryKind::Science));
    systems::on_player_turn(&rules, &mut game, actor);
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
        .science
        .entry(PlayerId(0))
        .or_default()
        .expedition_speed = 3;
    systems::on_player_turn(&rules, &mut game, PlayerId(0));
    let encoded = serde_json::to_string(&game).unwrap();
    let restored: Game = serde_json::from_str(&encoded).unwrap();
    assert_eq!(
        restored.systems.science[&PlayerId(0)].expedition_distance,
        game.systems.science[&PlayerId(0)].expedition_distance
    );
    assert_eq!(restored.systems.science[&PlayerId(0)].expedition_speed, 3);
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
        hp: 100,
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
    let pantheon = SystemCommand::Religion(c6_sim::religion::Command::SelectPantheon {
        belief: "god_of_the_sea".into(),
    });
    assert!(systems::validate(&rules, &game, actor, &pantheon).is_ok());
    systems::apply(&rules, &mut game, actor, pantheon);
    let prophet = game.units.insert(Unit {
        owner: actor,
        kind: "great_prophet".into(),
        plot: PlotId(0),
        hp: 100,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(prophet);
    let command = SystemCommand::Religion(c6_sim::religion::Command::Found {
        prophet,
        city: holy,
        name: "Test faith".into(),
        additional_belief: "tithe".into(),
        follower: "choral_music".into(),
    });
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
        8
    );
    assert_eq!(
        game.cities.get(target).unwrap().religion_followers[&religion],
        0
    );
    let relay_plot = PlotId(11);
    assert!(game.board.distance(PlotId(0), relay_plot).unwrap() > 10);
    assert_eq!(game.board.distance(PlotId(1), relay_plot), Some(10));
    let relay = game.cities.insert(City {
        owner: PlayerId(1),
        plot: relay_plot,
        population: 1,
        ..Default::default()
    });
    game.cities
        .get_mut(target)
        .unwrap()
        .religious_pressure
        .insert(religion, 49);
    c6_sim::religion::recompute_followers(game.cities.get_mut(target).unwrap());
    assert_eq!(
        c6_sim::religion::majority(game.cities.get(target).unwrap()),
        None
    );
    systems::on_round(&rules, &mut game);
    assert_eq!(
        c6_sim::religion::majority(game.cities.get(target).unwrap()),
        Some(religion)
    );
    assert_eq!(
        game.cities
            .get(relay)
            .unwrap()
            .religious_pressure
            .get(&religion),
        None,
        "new conversion cannot become a source in the same round"
    );
    systems::on_round(&rules, &mut game);
    assert_eq!(
        game.cities.get(relay).unwrap().religious_pressure[&religion],
        1
    );
}

#[test]
fn congress_waits_for_explicit_votes_and_uses_favor_cost() {
    use c6_sim::congress::{self, Command, Side};
    let (rules, mut game) = fixture();
    let a = PlayerId(0);
    let b = PlayerId(1);
    game.turn = 30;
    game.players.get_mut(a).unwrap().era = Era::Medieval;
    systems::on_round(&rules, &mut game);
    assert!(game.systems.congress.session.is_some());
    assert!(
        game.systems
            .congress
            .session
            .as_ref()
            .unwrap()
            .agenda
            .iter()
            .all(|agenda| agenda.ballots.is_empty())
    );
    game.players.get_mut(a).unwrap().diplomatic_favor = 30;
    let option = congress::ballot_options(&rules, &game, a).remove(0);
    let command = SystemCommand::Congress(Command::Vote {
        agenda: option.agenda,
        side: Side::A,
        target: option.targets[0].clone(),
        votes: 3,
    });
    assert!(systems::validate(&rules, &game, a, &command).is_ok());
    systems::apply(&rules, &mut game, a, command);
    assert_eq!(game.players.get(a).unwrap().diplomatic_favor, 0);
    assert_eq!(game.players.get(a).unwrap().diplomatic_victory_points, 0);
    // Upkeep cannot silently cast the other participant's ballot or close the session.
    game.turn = 31;
    systems::on_round(&rules, &mut game);
    assert!(game.systems.congress.session.is_some());
    for actor in [a, b] {
        for option in congress::ballot_options(&rules, &game, actor) {
            let command = SystemCommand::Congress(Command::Abstain {
                agenda: option.agenda,
            });
            assert!(systems::validate(&rules, &game, actor, &command).is_ok());
            systems::apply(&rules, &mut game, actor, command);
        }
    }
    assert!(game.systems.congress.session.is_none());
    assert_eq!(game.systems.congress.history.len(), 1);
    assert_eq!(game.players.get(a).unwrap().diplomatic_victory_points, 1);
}

fn empty_world() -> (c6_sim::rules::Ruleset, Game) {
    let (rules, mut game) = fixture();
    let units: Vec<_> = game.units.ids().collect();
    for id in units {
        game.units.remove(id);
    }
    for (_, p) in game.players.iter_mut() {
        p.units.clear();
    }
    for plot in game.board.plots.iter_mut().take(20) {
        plot.terrain = Terrain::Grassland;
        plot.hills = false;
        plot.feature = None;
    }
    (rules, game)
}
fn add_city(
    game: &mut Game,
    owner: PlayerId,
    founder: PlayerId,
    plot: PlotId,
    capital: bool,
) -> CityId {
    let id = game.cities.insert(City {
        owner,
        founder,
        plot,
        name: format!("City {}", plot.0),
        population: 3,
        capital,
        loyalty: 100,
        hp: 200,
        territory: [plot].into(),
        ..City::default()
    });
    let p = game.players.get_mut(owner).unwrap();
    p.cities.push(id);
    if capital && owner == founder {
        p.capital = Some(id);
    }
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(id);
    tile.owner = Some(owner);
    id
}
fn won(game: &Game, player: PlayerId, kind: VictoryKind) -> bool {
    systems::victories(game)
        .iter()
        .any(|v| v.player == player && v.kind == kind)
}

#[test]
fn domination_needs_every_original_capital_including_unfounded_opponents() {
    let (_, mut game) = empty_world();
    let a = PlayerId(0);
    let b = PlayerId(1);
    add_city(&mut game, a, a, PlotId(0), true);
    assert!(
        !won(&game, a, VictoryKind::Domination),
        "an unfounded rival capital cannot be counted as conquered"
    );
    let rival = add_city(&mut game, b, b, PlotId(4), true);
    assert!(!won(&game, a, VictoryKind::Domination));
    game.cities.get_mut(rival).unwrap().owner = a;
    game.board.get_mut(PlotId(4)).unwrap().owner = Some(a);
    game.players.get_mut(b).unwrap().cities.clear();
    game.players.get_mut(b).unwrap().capital = None;
    game.players.get_mut(a).unwrap().cities.push(rival);
    assert!(won(&game, a, VictoryKind::Domination));
}
#[test]
fn religious_victory_requires_strict_majority_of_cities_in_each_major() {
    let (_, mut game) = empty_world();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let holy = add_city(&mut game, a, a, PlotId(0), true);
    let religion = game.world.religions.insert(Religion {
        founder: a,
        holy_city: Some(holy),
        name: "Faith".into(),
        ..Religion::default()
    });
    game.players.get_mut(a).unwrap().religion = Some(religion);
    game.cities
        .get_mut(holy)
        .unwrap()
        .religion_followers
        .insert(religion, 2);
    let first = add_city(&mut game, b, b, PlotId(4), true);
    let second = add_city(&mut game, b, b, PlotId(8), false);
    game.cities
        .get_mut(first)
        .unwrap()
        .religion_followers
        .insert(religion, 2);
    assert!(
        !won(&game, a, VictoryKind::Religion),
        "one of two rival cities is only half"
    );
    game.cities
        .get_mut(second)
        .unwrap()
        .religion_followers
        .insert(religion, 1);
    assert!(
        !won(&game, a, VictoryKind::Religion),
        "one follower out of three is not a city majority"
    );
    game.cities
        .get_mut(second)
        .unwrap()
        .religion_followers
        .insert(religion, 2);
    assert!(won(&game, a, VictoryKind::Religion));
}
#[test]
fn culture_victory_must_exceed_largest_opponent_domestic_total() {
    let (_, mut game) = empty_world();
    let a = PlayerId(0);
    game.systems
        .culture
        .lifetime_culture
        .insert(PlayerId(1), 100_000);
    let third = game.players.insert(Player {
        name: "Third".into(),
        alive: true,
        ..Player::default()
    });
    game.systems.culture.lifetime_culture.insert(third, 200_000);
    let threshold = c6_sim::culture::tourist_threshold(&game);
    game.systems
        .culture
        .tourism_by_target
        .entry(a)
        .or_default()
        .insert(PlayerId(1), 20 * threshold);
    assert!(!won(&game, a, VictoryKind::Culture));
    game.systems
        .culture
        .tourism_by_target
        .entry(a)
        .or_default()
        .insert(PlayerId(1), 21 * threshold);
    assert!(won(&game, a, VictoryKind::Culture));
}
#[test]
fn diplomatic_victory_requires_twenty_points() {
    let (_, mut game) = empty_world();
    let a = PlayerId(0);
    game.players.get_mut(a).unwrap().diplomatic_victory_points = 19;
    assert!(!won(&game, a, VictoryKind::Diplomacy));
    game.players.get_mut(a).unwrap().diplomatic_victory_points = 20;
    assert!(won(&game, a, VictoryKind::Diplomacy));
}
#[test]
fn score_waits_for_limit_and_breaks_ties_by_player_id() {
    let (_, mut game) = empty_world();
    let a = PlayerId(0);
    let b = PlayerId(1);
    game.players.get_mut(a).unwrap().era_score = 0;
    game.players.get_mut(b).unwrap().era_score = 0;
    add_city(&mut game, a, a, PlotId(0), true);
    add_city(&mut game, b, b, PlotId(4), true);
    game.turn = game.world.turn_limit - 1;
    assert!(!won(&game, a, VictoryKind::Score));
    assert!(!won(&game, b, VictoryKind::Score));
    game.turn += 1;
    assert!(won(&game, a, VictoryKind::Score));
    assert!(!won(&game, b, VictoryKind::Score));
    game.players.get_mut(b).unwrap().era_score += 1;
    assert!(won(&game, b, VictoryKind::Score));
    assert!(!won(&game, a, VictoryKind::Score));
}
#[test]
fn expired_route_restores_trader_with_rules_movement_and_membership() {
    let (rules, mut game) = empty_world();
    let a = PlayerId(0);
    game.players
        .get_mut(a)
        .unwrap()
        .modifiers
        .push(c6_sim::modifier::Modifier {
            target: c6_sim::modifier::Target::Unit,
            condition: c6_sim::modifier::Condition::Always,
            effect: c6_sim::modifier::Effect::Movement(1),
        });
    let origin = add_city(&mut game, a, a, PlotId(0), true);
    let destination = add_city(&mut game, a, a, PlotId(4), false);
    let route = game.trade_routes.insert(TradeRoute {
        owner: a,
        origin,
        destination,
        remaining_turns: 1,
        yields: c6_sim::yields::Yields {
            gold: 300,
            ..Default::default()
        },
    });
    systems::on_player_turn(&rules, &mut game, a);
    assert!(!game.trade_routes.contains(route));
    let (id, trader) = game.units.iter().find(|(_, u)| u.kind == "trader").unwrap();
    assert_eq!(trader.plot, PlotId(0));
    assert_eq!(trader.movement, rules.units["trader"].movement + 1);
    assert!(game.players.get(a).unwrap().units.contains(&id));
    systems::on_player_turn(&rules, &mut game, a);
    assert_eq!(
        game.units
            .iter()
            .filter(|(_, u)| u.kind == "trader")
            .count(),
        1
    );
}
#[test]
fn blocked_expired_route_waits_without_income_then_returns_when_space_opens() {
    let (rules, mut game) = empty_world();
    let a = PlayerId(0);
    let origin = add_city(&mut game, a, a, PlotId(0), true);
    let destination = add_city(&mut game, a, a, PlotId(4), false);
    let route = game.trade_routes.insert(TradeRoute {
        owner: a,
        origin,
        destination,
        remaining_turns: 1,
        yields: c6_sim::yields::Yields {
            gold: 300,
            ..Default::default()
        },
    });
    let plots: Vec<_> = std::iter::once(PlotId(0))
        .chain(game.board.neighbors(PlotId(0)))
        .collect();
    let mut blockers = vec![];
    for plot in plots {
        let id = game.units.insert(Unit {
            owner: a,
            kind: "builder".into(),
            plot,
            hp: 100,
            charges: 3,
            ..Unit::default()
        });
        game.players.get_mut(a).unwrap().units.push(id);
        blockers.push(id);
    }
    systems::on_player_turn(&rules, &mut game, a);
    assert_eq!(game.trade_routes.get(route).unwrap().remaining_turns, 0);
    assert!(!game.units.iter().any(|(_, u)| u.kind == "trader"));
    let income = c6_sim::query::city_yields(&rules, &game, origin);
    game.trade_routes.get_mut(route).unwrap().yields.gold = 999_999;
    assert_eq!(
        c6_sim::query::city_yields(&rules, &game, origin).gold,
        income.gold
    );
    let released = blockers[0];
    game.units.remove(released);
    game.players
        .get_mut(a)
        .unwrap()
        .units
        .retain(|&id| id != released);
    systems::on_player_turn(&rules, &mut game, a);
    assert!(!game.trade_routes.contains(route));
    assert!(
        game.units
            .iter()
            .any(|(_, u)| u.kind == "trader" && u.plot == PlotId(0))
    );
}

#[test]
fn single_major_reaches_score_limit_without_trivial_competitive_victory() {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 1,
            city_states: 0,
            barbarians: false,
            turn_limit: 10,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let actor = PlayerId(0);
    let city = add_city(&mut game, actor, actor, PlotId(0), true);
    let religion = game.world.religions.insert(Religion {
        founder: actor,
        holy_city: Some(city),
        name: "Solo faith".into(),
        ..Religion::default()
    });
    game.players.get_mut(actor).unwrap().religion = Some(religion);
    game.cities
        .get_mut(city)
        .unwrap()
        .religion_followers
        .insert(religion, 3);
    game.turn = 9;
    assert!(systems::victories(&game).is_empty());
    game.turn = 10;
    let victories = systems::victories(&game);
    assert_eq!(victories.len(), 1);
    assert_eq!(victories[0].player, actor);
    assert_eq!(victories[0].kind, VictoryKind::Score);
    game.turn = 9;
    game.systems
        .science
        .entry(actor)
        .or_default()
        .expedition_distance = 50;
    assert!(won(&game, actor, VictoryKind::Science));
    game.systems
        .science
        .get_mut(&actor)
        .unwrap()
        .expedition_distance = 0;
    game.players
        .get_mut(actor)
        .unwrap()
        .diplomatic_victory_points = 20;
    assert!(won(&game, actor, VictoryKind::Diplomacy));
}

#[test]
fn trade_capacity_modifiers_change_command_eligibility() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};
    let (rules, mut game) = empty_world();
    let actor = PlayerId(0);
    let origin = add_city(&mut game, actor, actor, PlotId(0), true);
    let destination = add_city(&mut game, actor, actor, PlotId(4), false);
    game.trade_routes.insert(TradeRoute {
        owner: actor,
        origin,
        destination,
        remaining_turns: 20,
        yields: Default::default(),
    });
    let unit = game.units.insert(Unit {
        owner: actor,
        kind: "trader".into(),
        plot: PlotId(0),
        hp: 100,
        ..Unit::default()
    });
    game.players.get_mut(actor).unwrap().units.push(unit);
    let command = SystemCommand::EstablishTradeRoute {
        from: origin,
        to: destination,
    };
    assert_eq!(systems::trade_capacity(&rules, &game, actor), 1);
    assert!(systems::validate(&rules, &game, actor, &command).is_err());
    game.players
        .get_mut(actor)
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Player,
            condition: Condition::Always,
            effect: Effect::TradeCapacity(1),
        });
    assert_eq!(systems::trade_capacity(&rules, &game, actor), 2);
    assert!(systems::validate(&rules, &game, actor, &command).is_ok());
    assert!(systems::legal_commands(&rules, &game, actor).contains(&command));
}
