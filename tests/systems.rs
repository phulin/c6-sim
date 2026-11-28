use c6_sim::model::DistrictKind;
use c6_sim::religion::BeliefId;
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    Simulator,
    content::stock_ruleset,
    ids::*,
    model::*,
    setup::{GameConfig, new_game},
    space_race::{EXPEDITION_DESTINATION, Expedition, SpaceRacePhase},
    systems::{self, SystemCommand},
};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
#[path = "support/vegetation.rs"]
mod vegetation_fixture;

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
fn persisted_advanced_state_is_json_safe() {
    let (_, mut game) = fixture();
    let phase = SpaceRacePhase::Expedition(Expedition {
        light_years: 3,
        lagrange_stations: 2,
    });
    game.players.get_mut(PlayerId(0)).unwrap().space_race = phase;
    let encoded = serde_json::to_string(&game).unwrap();
    let restored: Game = serde_json::from_str(&encoded).unwrap();
    assert_eq!(restored.players.get(PlayerId(0)).unwrap().space_race, phase);
}

#[test]
fn legal_targets_do_not_reveal_hidden_foreign_cities() {
    let (mut rules, mut game) = fixture();
    let actor = PlayerId(0);
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::ForeignTrade);
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    let other = PlayerId(1);
    let a = game.cities.insert(City {
        owner: actor,
        founder: actor,
        territory: [PlotId(0)].into(),
        plot: PlotId(0),
        population: 1,
        hp: 200,
        loyalty: 100,
        ..City::default()
    });
    let b = game.cities.insert(City {
        owner: other,
        founder: other,
        territory: [PlotId(1)].into(),
        plot: PlotId(1),
        population: 1,
        hp: 200,
        loyalty: 100,
        ..City::default()
    });
    game.board.get_mut(PlotId(0)).unwrap().city = Some(a);
    game.board.get_mut(PlotId(1)).unwrap().city = Some(b);
    game.players.get_mut(actor).unwrap().cities.push(a);
    game.players.get_mut(other).unwrap().cities.push(b);
    game.players.get_mut(actor).unwrap().met.insert(other);
    ensure_trade_center(&mut game, a);
    ensure_trade_center(&mut game, b);
    let trader = game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Trader,
        plot: PlotId(0),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(rules.units[UnitKind::Trader].movement),
        ..Unit::default()
    });
    game.players.get_mut(actor).unwrap().units.push(trader);
    let missionary = game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Missionary,
        plot: PlotId(2),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(200),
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
    for plot in [PlotId(0), PlotId(1)] {
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
        tile.hills = false;
    }
    game.players
        .get_mut(actor)
        .unwrap()
        .discovered
        .extend([PlotId(0), PlotId(1)]);
    let trade = SystemCommand::EstablishTradeRoute { from: a, to: b };
    let spread = SystemCommand::SpreadReligion {
        unit: missionary,
        city: b,
    };
    let trade_option = c6_sim::trade::Command::Establish {
        trader,
        destination: b,
    };
    let spread_option = c6_sim::engine::Command::System(SystemCommand::Religion(
        c6_sim::religion::Command::Spread {
            unit: missionary,
            city: b,
        },
    ));
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    assert!(systems::validate(&sim.rules, &sim.game, actor, &trade).is_err());
    assert!(systems::validate(&sim.rules, &sim.game, actor, &spread).is_err());
    let view = sim.player_view().unwrap();
    assert!(!view.trade_options(trader).contains(&trade_option));
    assert!(!view.allows(&spread_option).unwrap());

    let remembered = sim.game.board.get(PlotId(1)).unwrap().clone();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(PlotId(1), remembered);
    assert!(systems::validate(&sim.rules, &sim.game, actor, &trade).is_ok());
    assert!(systems::validate(&sim.rules, &sim.game, actor, &spread).is_err());
    let view = sim.player_view().unwrap();
    assert!(view.trade_options(trader).contains(&trade_option));
    assert!(!view.allows(&spread_option).unwrap());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(PlotId(1));
    assert!(systems::validate(&sim.rules, &sim.game, actor, &spread).is_ok());
    let view = sim.player_view().unwrap();
    assert!(view.allows(&spread_option).unwrap());
    assert!(
        !view
            .allows(&c6_sim::engine::Command::System(trade))
            .unwrap()
    );
    assert!(
        !view
            .allows(&c6_sim::engine::Command::System(spread))
            .unwrap()
    );
}

#[test]
fn passive_pressure_converts_a_one_population_city_and_spreads_in_source_order() {
    use c6_sim::{religion, setup::GameSpeed};

    let (rules, mut game) = fixture();
    let actor = PlayerId(0);
    let neighbor = PlayerId(1);
    game.systems.environment.speed_percent = GameSpeed::Epic.percent();
    let holy = game.cities.insert(City {
        owner: actor,
        plot: PlotId(0),
        population: 1,
        ..City::default()
    });
    let target = game.cities.insert(City {
        owner: neighbor,
        plot: PlotId(1),
        population: 1,
        ..City::default()
    });
    let district = game.districts.insert(District {
        city: holy,
        kind: DistrictKind::HolySite,
        plot: PlotId(0),
        ..District::default()
    });
    game.cities.get_mut(holy).unwrap().districts.push(district);
    game.players.get_mut(actor).unwrap().cities.push(holy);
    game.players.get_mut(neighbor).unwrap().cities.push(target);
    game.players.get_mut(actor).unwrap().faith = 20_000.into();
    let pantheon = SystemCommand::Religion(c6_sim::religion::Command::SelectPantheon {
        belief: BeliefId::GodOfTheSea,
    });
    assert!(systems::validate(&rules, &game, actor, &pantheon).is_ok());
    systems::apply(&rules, &mut game, actor, pantheon);
    let prophet = game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::GreatProphet,
        plot: PlotId(0),
        hp: 100,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().units.push(prophet);
    let command = SystemCommand::Religion(c6_sim::religion::Command::Found {
        prophet,
        city: holy,
        name: "Test faith".into(),
        additional_belief: BeliefId::Tithe,
        follower: BeliefId::ChoralMusic,
    });
    assert!(systems::validate(&rules, &game, actor, &command).is_ok());
    systems::apply(&rules, &mut game, actor, command);
    let religion = game.players.get(actor).unwrap().religion.unwrap();
    assert_eq!(
        game.cities.get(holy).unwrap().religion_followers[&religion],
        1
    );
    systems::on_round(&rules, &mut game);
    religion::on_player_turn(&rules, &mut game, neighbor);
    assert!(
        game.cities
            .get(target)
            .unwrap()
            .religious_pressure
            .is_empty()
    );
    religion::on_player_turn(&rules, &mut game, actor);
    assert_eq!(
        game.cities.get(target).unwrap().religious_pressure[&religion],
        2
    );
    assert_eq!(
        game.cities.get(target).unwrap().religious_pressure_subunits[&religion],
        170
    );
    assert_eq!(
        game.cities.get(target).unwrap().religion_followers[&religion],
        0
    );
    let relay_plot = PlotId(11);
    assert!(game.board.distance(PlotId(0), relay_plot).unwrap() > 10);
    assert_eq!(game.board.distance(PlotId(1), relay_plot), Some(10));
    let relay = game.cities.insert(City {
        owner: neighbor,
        plot: relay_plot,
        population: 1,
        ..Default::default()
    });
    game.players.get_mut(neighbor).unwrap().cities.push(relay);
    religion::add_pressure(&mut game, target, religion, 47);
    assert_eq!(religion::majority(game.cities.get(target).unwrap()), None);
    religion::on_player_turn(&rules, &mut game, actor);
    assert_eq!(
        game.cities.get(target).unwrap().religious_pressure[&religion],
        52
    );
    assert_eq!(
        religion::majority(game.cities.get(target).unwrap()),
        Some(religion)
    );
    assert_eq!(
        game.cities.get(relay).unwrap().religious_pressure[&religion],
        0
    );
    assert_eq!(
        game.cities.get(relay).unwrap().religious_pressure_subunits[&religion],
        170
    );
    religion::on_player_turn(&rules, &mut game, actor);
    assert_eq!(
        game.cities.get(relay).unwrap().religious_pressure[&religion],
        1
    );
    assert_eq!(
        game.cities.get(relay).unwrap().religious_pressure_subunits[&religion],
        84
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
    assert!(game.systems.congress.session.is_none());
    game.world.era = Era::Medieval;
    systems::on_round(&rules, &mut game);
    assert!(game.systems.congress.session.is_none());
    assert!(congress::open_voting(&rules, &mut game, &mut Vec::new()));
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
    let agenda_count = game.systems.congress.session.as_ref().unwrap().agenda.len();
    game.players.get_mut(a).unwrap().diplomatic_favor = 30;
    game.players.get_mut(b).unwrap().diplomatic_favor = 10;
    let option = congress::ballot_options(&rules, &game, a).remove(0);
    let first_agenda = option.agenda;
    let command = SystemCommand::Congress(Command::Vote {
        agenda: first_agenda,
        side: Side::A,
        target: option.targets[0].clone(),
        votes: 3,
    });
    assert!(systems::validate(&rules, &game, a, &command).is_ok());
    systems::apply(&rules, &mut game, a, command);
    assert_eq!(game.players.get(a).unwrap().diplomatic_favor, 0);
    assert_eq!(game.players.get(a).unwrap().diplomatic_victory_points, 0);
    // Upkeep cannot silently cast the other participant's ballot or close the session.
    assert!(congress::on_round(&rules, &mut game).is_empty());
    assert_eq!(game.turn, 30);
    assert!(game.systems.congress.session.is_some());
    for actor in [a, b] {
        for option in congress::ballot_options(&rules, &game, actor) {
            let command = SystemCommand::Congress(Command::Vote {
                agenda: option.agenda,
                side: if actor == a { Side::A } else { Side::B },
                target: option.targets[0].clone(),
                votes: if actor == b && option.agenda != first_agenda {
                    2
                } else {
                    1
                },
            });
            assert!(systems::validate(&rules, &game, actor, &command).is_ok());
            systems::apply(&rules, &mut game, actor, command);
        }
    }
    assert!(game.systems.congress.session.is_none());
    assert_eq!(game.systems.congress.history.len(), agenda_count);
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
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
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
        loyalty: 100,
        hp: 200,
        territory: [plot].into(),
        ..City::default()
    });
    let p = game.players.get_mut(owner).unwrap();
    p.cities.push(id);
    if capital {
        if owner == founder {
            p.capital = Some(id);
        }
        game.players.get_mut(founder).unwrap().capital_identity =
            Some(c6_sim::capital::CapitalIdentity {
                first_founded_plot: plot,
                domination_city: id,
            });
    }
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(id);
    tile.owner = Some(owner);
    id
}
fn won(rules: &c6_sim::rules::Ruleset, game: &Game, player: PlayerId, kind: VictoryKind) -> bool {
    systems::victories(rules, game)
        .iter()
        .any(|v| v.player == player && v.kind == kind)
}

#[test]
fn domination_needs_every_original_capital_and_waits_for_living_unfounded_opponents() {
    let (rules, mut game) = empty_world();
    let a = PlayerId(0);
    let b = PlayerId(1);
    add_city(&mut game, a, a, PlotId(0), true);
    assert!(
        !won(&rules, &game, a, VictoryKind::Domination),
        "an unfounded rival capital cannot be counted as conquered"
    );
    let rival = add_city(&mut game, b, b, PlotId(4), true);
    assert!(!won(&rules, &game, a, VictoryKind::Domination));
    game.cities.get_mut(rival).unwrap().owner = a;
    game.board.get_mut(PlotId(4)).unwrap().owner = Some(a);
    game.players.get_mut(b).unwrap().cities.clear();
    game.players.get_mut(b).unwrap().capital = None;
    game.players.get_mut(a).unwrap().cities.push(rival);
    assert!(won(&rules, &game, a, VictoryKind::Domination));
}

#[test]
fn domination_with_an_npc_still_alive_requires_the_survivor_to_have_founded() {
    let (rules, mut game) = empty_world();
    let a = PlayerId(0);
    game.players.get_mut(PlayerId(1)).unwrap().alive = false;

    assert!(!won(&rules, &game, a, VictoryKind::Domination));
    add_city(&mut game, a, a, PlotId(0), true);
    assert!(won(&rules, &game, a, VictoryKind::Domination));
}

#[test]
fn domination_accepts_acquiring_a_city_without_founding_one() {
    let (rules, mut game) = empty_world();
    let [a, b] = [PlayerId(0), PlayerId(1)];
    let capital = add_city(&mut game, b, b, PlotId(4), true);
    add_city(&mut game, b, b, PlotId(8), false);
    c6_sim::engine::transfer_city(&rules, &mut game, capital, a).unwrap();

    assert!(game.players.get(a).unwrap().capital_identity.is_none());
    assert!(game.players.get(b).unwrap().alive);
    assert!(won(&rules, &game, a, VictoryKind::Domination));
}

#[test]
fn domination_still_requires_an_eliminated_rivals_original_capital() {
    let (rules, mut game) = empty_world();
    let a = PlayerId(0);
    let b = PlayerId(1);
    let city_state = game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::CityState)
        .unwrap()
        .0;
    add_city(&mut game, a, a, PlotId(0), true);
    let rival = add_city(&mut game, city_state, b, PlotId(4), true);
    game.players.get_mut(b).unwrap().alive = false;

    assert!(!won(&rules, &game, a, VictoryKind::Domination));
    c6_sim::engine::transfer_city(&rules, &mut game, rival, a).unwrap();
    assert!(won(&rules, &game, a, VictoryKind::Domination));
}

#[test]
fn domination_pools_capitals_held_by_teammates() {
    let (rules, mut game) = empty_world();
    let [representative, teammate] = [PlayerId(0), PlayerId(1)];
    let rival = game.players.insert(Player {
        alive: true,
        ..Player::default()
    });
    let opposing_capital = add_city(&mut game, rival, rival, PlotId(8), true);
    add_city(&mut game, rival, rival, PlotId(12), false);
    add_city(&mut game, representative, representative, PlotId(0), true);
    add_city(&mut game, teammate, teammate, PlotId(4), true);
    game.players.get_mut(representative).unwrap().team = Some(19);
    c6_sim::engine::transfer_city(&rules, &mut game, opposing_capital, teammate).unwrap();
    assert!(game.players.get(rival).unwrap().alive);
    assert!(!won(&rules, &game, representative, VictoryKind::Domination));
    game.players.get_mut(teammate).unwrap().team = Some(19);
    assert!(won(&rules, &game, representative, VictoryKind::Domination));
    assert!(!won(&rules, &game, teammate, VictoryKind::Domination));
}

#[test]
fn domination_ignores_missing_capitals_of_previously_founded_majors() {
    let (rules, mut game) = empty_world();
    let [a, b] = [PlayerId(0), PlayerId(1)];
    add_city(&mut game, a, a, PlotId(0), true);
    let missing = add_city(&mut game, b, b, PlotId(4), true);
    add_city(&mut game, b, b, PlotId(8), false);
    game.cities.remove(missing).unwrap();
    game.board.get_mut(PlotId(4)).unwrap().city = None;
    game.players
        .get_mut(b)
        .unwrap()
        .cities
        .retain(|&id| id != missing);
    game.players.get_mut(b).unwrap().capital = None;

    assert!(won(&rules, &game, a, VictoryKind::Domination));
    assert!(!won(&rules, &game, b, VictoryKind::Domination));
}

#[test]
fn domination_shortcut_requires_all_living_players_to_share_the_team() {
    let (rules, mut game) = empty_world();
    let [a, b] = [PlayerId(0), PlayerId(1)];
    for id in [a, b] {
        game.players.get_mut(id).unwrap().team = Some(19);
    }
    let city_state = game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::CityState)
        .unwrap()
        .0;
    assert!(!won(&rules, &game, a, VictoryKind::Domination));
    game.players.get_mut(city_state).unwrap().alive = false;
    let free_cities = game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap();
    let seat = game.players.get(free_cities).unwrap();
    assert!(seat.alive && seat.cities.is_empty());
    assert!(!won(&rules, &game, a, VictoryKind::Domination));
    assert!(!won(&rules, &game, free_cities, VictoryKind::Domination));

    // The shortcut can still fire in an authored game with no Free Cities seat.
    game.players.remove(free_cities).unwrap();
    game.players.get_mut(city_state).unwrap().alive = true;
    assert!(!won(&rules, &game, a, VictoryKind::Domination));
    game.players.get_mut(city_state).unwrap().alive = false;
    assert!(won(&rules, &game, a, VictoryKind::Domination));
    assert!(!won(&rules, &game, b, VictoryKind::Domination));
    game.world.victory_conditions = VictoryConditions::from_enabled([]);
    assert!(systems::victories(&rules, &game).is_empty());
}

#[test]
fn religious_victory_requires_strict_majority_of_cities_in_each_major() {
    let (rules, mut game) = empty_world();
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
        !won(&rules, &game, a, VictoryKind::Religion),
        "one of two rival cities is only half"
    );
    game.cities
        .get_mut(second)
        .unwrap()
        .religion_followers
        .insert(religion, 1);
    assert!(
        !won(&rules, &game, a, VictoryKind::Religion),
        "one follower out of three is not a city majority"
    );
    game.cities
        .get_mut(second)
        .unwrap()
        .religion_followers
        .insert(religion, 2);
    assert!(won(&rules, &game, a, VictoryKind::Religion));
}
#[test]
fn culture_victory_must_exceed_largest_opponent_domestic_total() {
    let (rules, mut game) = empty_world();
    let a = PlayerId(0);
    game.systems
        .culture
        .lifetime_culture
        .insert(PlayerId(1), 300_000.into());
    let third = game.players.insert(Player {
        name: "Third".into(),
        alive: true,
        ..Player::default()
    });
    game.systems
        .culture
        .lifetime_culture
        .insert(third, 210_000.into());
    game.players
        .get_mut(a)
        .unwrap()
        .met
        .extend([PlayerId(1), third]);
    for rival in [PlayerId(1), third] {
        game.players.get_mut(rival).unwrap().met.insert(a);
    }
    let threshold = c6_sim::culture::tourist_threshold(&game);
    c6_sim::culture::accrue_tourism(&mut game, a, PlayerId(1), 19 * threshold);
    c6_sim::culture::accrue_tourism(&mut game, a, third, threshold);
    assert!(!won(&rules, &game, a, VictoryKind::Culture));
    c6_sim::culture::accrue_tourism(&mut game, a, PlayerId(1), threshold);
    assert!(won(&rules, &game, a, VictoryKind::Culture));
}
#[test]
fn diplomatic_victory_requires_twenty_points() {
    let (rules, mut game) = empty_world();
    let a = PlayerId(0);
    game.players.get_mut(a).unwrap().diplomatic_victory_points = 19;
    assert!(!won(&rules, &game, a, VictoryKind::Diplomacy));
    game.players.get_mut(a).unwrap().diplomatic_victory_points = 20;
    assert!(won(&rules, &game, a, VictoryKind::Diplomacy));
}
#[test]
fn score_waits_for_limit_and_breaks_ties_by_team_id() {
    let (rules, mut game) = empty_world();
    let a = PlayerId(0);
    let b = PlayerId(1);
    game.players.get_mut(a).unwrap().era_score = 0;
    game.players.get_mut(b).unwrap().era_score = 0;
    add_city(&mut game, a, a, PlotId(0), true);
    add_city(&mut game, b, b, PlotId(4), true);
    game.turn = game.world.turn_limit - 1;
    assert!(!won(&rules, &game, a, VictoryKind::Score));
    assert!(!won(&rules, &game, b, VictoryKind::Score));
    game.turn += 1;
    assert!(won(&rules, &game, a, VictoryKind::Score));
    assert!(!won(&rules, &game, b, VictoryKind::Score));
    game.players.get_mut(b).unwrap().era_score += 1;
    assert!(won(&rules, &game, b, VictoryKind::Score));
    assert!(!won(&rules, &game, a, VictoryKind::Score));
}
fn ensure_trade_center(game: &mut Game, city: CityId) {
    let (owner, plot) = game.cities.get(city).map(|c| (c.owner, c.plot)).unwrap();
    let capital = game.players.get(owner).unwrap().capital.is_none();
    let center = game
        .cities
        .get(city)
        .unwrap()
        .districts
        .iter()
        .copied()
        .find(|id| {
            game.districts
                .get(*id)
                .is_some_and(|d| d.kind == DistrictKind::CityCenter)
        });
    let center = center.unwrap_or_else(|| {
        let id = game.districts.insert(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(id);
        id
    });
    let tile = game.board.get_mut(plot).unwrap();
    tile.district = Some(center);
    tile.owner = Some(owner);
    tile.city = Some(city);
    game.cities.get_mut(city).unwrap().territory.insert(plot);
    if capital {
        game.players.get_mut(owner).unwrap().capital = Some(city);
        game.players.get_mut(owner).unwrap().capital_identity =
            Some(c6_sim::capital::CapitalIdentity {
                first_founded_plot: plot,
                domination_city: city,
            });
    }
}
fn returning_trade_fixture(
    game: &mut Game,
    actor: PlayerId,
    origin: CityId,
    destination: CityId,
) -> (TradeRouteId, UnitId) {
    ensure_trade_center(game, origin);
    ensure_trade_center(game, destination);
    let known: Vec<_> = game
        .board
        .ids()
        .filter_map(|id| game.board.get(id).cloned().map(|p| (id, p)))
        .collect();
    let p = game.players.get_mut(actor).unwrap();
    p.discovered.extend(known.iter().map(|(id, _)| *id));
    p.known_plots.extend(known);
    let trader = game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Trader,
        plot: PlotId(1),
        hp: 100,
        ..Unit::default()
    });
    game.players.get_mut(actor).unwrap().units.push(trader);
    let route = game.trade_routes.insert(TradeRoute {
        path_domains: Vec::new(),
        owner: actor,
        origin,
        destination,
        trader,
        path: (0..=4).map(PlotId).collect(),
        path_index: 1,
        returning: true,
        elapsed_turns: 23,
        started_turn: None,
    });
    (route, trader)
}
#[test]
fn completed_route_retains_trader_identity_and_rules_movement() {
    use c6_sim::{MovementPoints, Simulator, engine::Command};
    use std::sync::Arc;

    let (rules, mut game) = fixture();
    game.board.cliff_edges.clear();
    for (_, player) in game.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    for plot in game.board.plots.iter_mut().take(5) {
        plot.terrain = Terrain::Grassland;
        plot.hills = false;
        vegetation_fixture::clear_feature(plot);
    }
    let actor = PlayerId(0);
    game.players
        .get_mut(actor)
        .unwrap()
        .modifiers
        .push(c6_sim::modifier::Modifier {
            target: c6_sim::modifier::Target::Unit,
            condition: c6_sim::modifier::Condition::Always,
            effect: c6_sim::modifier::Effect::Movement(1),
        });
    let origin = add_city(&mut game, actor, actor, PlotId(0), true);
    let destination = add_city(&mut game, actor, actor, PlotId(4), false);
    let (route, trader) = returning_trade_fixture(&mut game, actor, origin, destination);
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let rival = PlayerId(1);
    for id in [actor, rival] {
        let player = sim.game.players.get_mut(id).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    for city in [origin, destination] {
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: Production::Unit(UnitKind::Warrior.into()),
            },
        )
        .unwrap();
    }
    let report = sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!(report.next_player, Some(rival));
    assert!(!sim.game.trade_routes.contains(route));
    assert!(c6_sim::trade::has_post(&sim.game, destination, actor));
    let unit = sim.game.units.get(trader).unwrap();
    assert_eq!(unit.plot, PlotId(0));
    assert_eq!(unit.movement, MovementPoints::ZERO);
    assert!(sim.game.players.get(actor).unwrap().units.contains(&trader));

    let city_state = sim
        .game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
        .unwrap();
    assert_eq!(
        sim.execute(rival, Command::EndTurn).unwrap().next_player,
        Some(city_state)
    );
    assert_eq!(
        sim.game.units.get(trader).unwrap().movement,
        MovementPoints::ZERO
    );
    let free_cities = sim
        .execute(city_state, Command::EndTurn)
        .unwrap()
        .next_player
        .unwrap();
    assert_eq!(
        sim.game.players.get(free_cities).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert_eq!(
        sim.game.units.get(trader).unwrap().movement,
        MovementPoints::ZERO
    );
    assert_eq!(
        sim.execute(free_cities, Command::EndTurn)
            .unwrap()
            .next_player,
        Some(actor)
    );
    assert_eq!(
        sim.game.units.get(trader).unwrap().movement,
        MovementPoints::from_whole(sim.rules.units[UnitKind::Trader].movement + 1)
    );
    assert_eq!(
        sim.game
            .units
            .iter()
            .filter(|(_, u)| u.kind == UnitKind::Trader)
            .count(),
        1
    );
}
#[test]
fn returning_route_preserves_live_trader_without_respawning_through_deployment() {
    let (rules, mut game) = empty_world();
    let actor = PlayerId(0);
    let origin = add_city(&mut game, actor, actor, PlotId(0), true);
    let destination = add_city(&mut game, actor, actor, PlotId(4), false);
    let (route, trader) = returning_trade_fixture(&mut game, actor, origin, destination);
    for plot in std::iter::once(PlotId(0)).chain(game.board.neighbors(PlotId(0))) {
        let id = game.units.insert(Unit {
            owner: actor,
            kind: UnitKind::Builder,
            plot,
            hp: 100,
            charges: 3,
            ..Unit::default()
        });
        game.players.get_mut(actor).unwrap().units.push(id);
    }
    let before = game.units.len();
    systems::on_player_turn(&rules, &mut game, actor);
    assert!(!game.trade_routes.contains(route));
    assert_eq!(game.units.len(), before);
    assert_eq!(game.units.get(trader).unwrap().plot, PlotId(0));
    let income = c6_sim::query::city_yields(&rules, &game, origin);
    systems::on_player_turn(&rules, &mut game, actor);
    assert_eq!(c6_sim::query::city_yields(&rules, &game, origin), income);
    assert_eq!(
        game.units
            .iter()
            .filter(|(_, u)| u.kind == UnitKind::Trader)
            .count(),
        1
    );
}

#[test]
fn single_major_other_victories_remain_available_with_domination_disabled() {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 1,
            city_states: 0,
            barbarians: false,
            turn_limit: 10,
            victory_conditions: VictoryConditions::from_enabled(
                VictoryKind::ALL
                    .into_iter()
                    .filter(|&kind| kind != VictoryKind::Domination),
            ),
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
    game.turn = game.world.turn_limit - 1;
    assert!(systems::victories(&rules, &game).is_empty());
    game.turn += 1;
    let victories = systems::victories(&rules, &game);
    assert_eq!(victories.len(), 1);
    assert_eq!(victories[0].player, actor);
    assert_eq!(victories[0].kind, VictoryKind::Score);
    game.turn -= 1;
    game.players.get_mut(actor).unwrap().space_race = SpaceRacePhase::Expedition(Expedition {
        light_years: EXPEDITION_DESTINATION,
        lagrange_stations: 0,
    });
    assert!(won(&rules, &game, actor, VictoryKind::Science));
    game.players.get_mut(actor).unwrap().space_race = SpaceRacePhase::BeforeLaunch;
    game.players
        .get_mut(actor)
        .unwrap()
        .diplomatic_victory_points = 20;
    assert!(won(&rules, &game, actor, VictoryKind::Diplomacy));
}

#[test]
fn trade_capacity_modifiers_change_command_eligibility() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};
    let (mut rules, mut game) = empty_world();
    let actor = PlayerId(0);
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(CivicId::ForeignTrade);
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    let origin = add_city(&mut game, actor, actor, PlotId(0), true);
    let destination = add_city(&mut game, actor, actor, PlotId(4), false);
    let _ = returning_trade_fixture(&mut game, actor, origin, destination);
    let second_destination = add_city(&mut game, actor, actor, PlotId(8), false);
    ensure_trade_center(&mut game, second_destination);
    let unit = game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Trader,
        plot: PlotId(0),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(rules.units[UnitKind::Trader].movement),
        ..Unit::default()
    });
    game.players.get_mut(actor).unwrap().units.push(unit);
    let command = SystemCommand::EstablishTradeRoute {
        from: origin,
        to: second_destination,
    };
    let trade_option = c6_sim::trade::Command::Establish {
        trader: unit,
        destination: second_destination,
    };
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    assert_eq!(systems::trade_capacity(&sim.rules, &sim.game, actor), 1);
    assert!(systems::validate(&sim.rules, &sim.game, actor, &command).is_err());
    assert!(
        !sim.player_view()
            .unwrap()
            .trade_options(unit)
            .contains(&trade_option)
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Player,
            condition: Condition::Always,
            effect: Effect::TradeCapacity(1),
        });
    assert_eq!(systems::trade_capacity(&sim.rules, &sim.game, actor), 2);
    assert!(systems::validate(&sim.rules, &sim.game, actor, &command).is_ok());
    assert!(
        sim.player_view()
            .unwrap()
            .trade_options(unit)
            .contains(&trade_option)
    );
}
