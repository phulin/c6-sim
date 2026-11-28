use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/city_state_opening.rs"]
mod city_state_opening;

use c6_sim::{
    Command, Simulator,
    civilization::CivilizationSelection,
    ids::{CityId, PlayerId, UnitId},
    model::{Era, Game, PlayerKind, Production, VictoryConditions, VictoryKind},
    query,
    research::{self, ResearchKind},
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, StartEra, new_game_with_roster},
};
use std::{collections::BTreeSet, sync::Arc};

const ACTOR: PlayerId = PlayerId(0);

fn settlement_fixture(
    rules: &Ruleset,
    start_era: StartEra,
    leader: (&str, &str),
) -> Result<Game, String> {
    fixture(
        rules,
        GameConfig {
            start_era,
            victory_conditions: VictoryConditions::from_enabled(
                VictoryKind::ALL
                    .into_iter()
                    .filter(|&kind| kind != VictoryKind::Domination),
            ),
            ..GameConfig::default()
        },
        leader,
    )
}

fn fixture(rules: &Ruleset, mut config: GameConfig, leader: (&str, &str)) -> Result<Game, String> {
    config.major_players = 1;
    config.city_states = 0;
    config.barbarians = false;
    config.tribal_villages = false;
    new_game_with_roster(
        rules,
        config,
        &[CivilizationSelection {
            civilization: leader.0.into(),
            leader: leader.1.into(),
        }],
    )
}

fn found(sim: &mut Simulator, settler: UnitId, name: &str) -> CityId {
    sim.execute(
        ACTOR,
        Command::FoundCity {
            settler,
            name: name.into(),
        },
    )
    .unwrap();
    *sim.game.players.get(ACTOR).unwrap().cities.last().unwrap()
}

fn configure_policies(sim: &mut Simulator) {
    sim.execute(
        ACTOR,
        Command::SetPolicies {
            policies: vec!["discipline".into(), "urban_planning".into()],
        },
    )
    .unwrap();
}

#[test]
fn every_start_era_initializes_a_valid_deterministic_opening_with_prior_civic_rewards() {
    let rules = Arc::new(Ruleset::stock());
    let openings = [
        (StartEra::Ancient, 1, 10, 0, 0, 0, 2, 1),
        (StartEra::Classical, 76, 110, 10, 1, 0, 4, 1),
        (StartEra::Medieval, 136, 210, 20, 3, 0, 4, 2),
        (StartEra::Renaissance, 196, 250, 20, 5, 0, 5, 2),
        (StartEra::Industrial, 256, 360, 400, 5, 4, 6, 2),
        (StartEra::Modern, 316, 485, 800, 13, 6, 8, 3),
        (StartEra::Atomic, 366, 550, 1600, 16, 10, 9, 3),
        (StartEra::Information, 416, 710, 2400, 19, 14, 10, 4),
    ];
    let governor_titles = [0, 2, 4, 6, 6, 8, 10, 10];
    let starting_strengths = [
        (20, 0),
        (35, 0),
        (35, 25),
        (50, 40),
        (50, 40),
        (50, 60),
        (70, 60),
        (70, 75),
    ];
    let highest_granted_eras = [
        Era::Ancient,
        Era::Ancient,
        Era::Classical,
        Era::Medieval,
        Era::Renaissance,
        Era::Industrial,
        Era::Modern,
        Era::Atomic,
    ];
    for (
        (((start, turn, gold, faith, envoys, points, units, settlers), (melee, ranged)), titles),
        personal_era,
    ) in openings
        .into_iter()
        .zip(starting_strengths)
        .zip(governor_titles)
        .zip(highest_granted_eras)
    {
        // Isolate the era's historical grants from live opening discoveries.
        let config = GameConfig {
            start_era: start,
            natural_wonder_pool: Some(Vec::new()),
            ..GameConfig::default()
        };
        let game = fixture(&rules, config.clone(), ("rome", "trajan")).unwrap();
        let player = game.players.get(ACTOR).unwrap();
        let history = &game.systems.tactics;
        assert_eq!(history.strongest_melee[&ACTOR], melee);
        assert_eq!(
            history.strongest_ranged.get(&ACTOR).copied().unwrap_or(0),
            ranged
        );
        assert_eq!(
            (game.turn, game.world.era, player.era),
            (turn, start.era(), personal_era)
        );
        assert_eq!(game.world.turn_limit, 501);
        assert_eq!(game.systems.environment.world_era_started, turn);
        assert!(
            game.systems
                .environment
                .historic_moments
                .values()
                .flatten()
                .all(|moment| moment.starts_with("continent:"))
        );
        assert_eq!(player.era_score, 0);
        assert_eq!(player.diplomatic_favor, 0);
        assert_eq!(
            player.gold.cents(),
            gold * 100 - c6_sim::unit_economy::total_gold_maintenance(&rules, &game, ACTOR)
        );
        assert_eq!(player.faith.hundredths(), faith * 100);
        assert_eq!(player.unassigned_envoys, envoys);
        assert_eq!(
            (player.governor_titles, player.governor_titles_spent),
            (titles, Some(0))
        );
        assert_eq!(player.diplomatic_victory_points, points);
        assert_eq!(player.free_configuration, start != StartEra::Ancient);
        assert_eq!(player.government, "chiefdom");
        assert!(player.cities.is_empty());
        for kind in ResearchKind::ALL {
            for (key, def) in kind.definitions(&rules) {
                assert_eq!(
                    kind.completed(player, key),
                    def.era < start.era(),
                    "{start:?} {key}"
                );
            }
            assert_eq!(kind.track(player).overflow, 0);
            let starting_civic = (start == StartEra::Ancient && kind == ResearchKind::Civic)
                .then_some("code_of_laws");
            assert_eq!(kind.track(player).selected.as_deref(), starting_civic);
        }
        assert_eq!(game.units.len(), units);
        assert_eq!(
            game.units
                .iter()
                .filter(|(_, unit)| unit.kind == "settler")
                .count(),
            settlers
        );
        let occupancy: BTreeSet<_> = game
            .units
            .iter()
            .map(|(_, u)| {
                (
                    u.plot,
                    query::stacking_layer(rules.units[u.kind.as_str()].class),
                )
            })
            .collect();
        assert_eq!(occupancy.len(), units);
        let sim = Simulator::new(rules.clone(), game).unwrap();
        let snapshot = sim.snapshot_json().unwrap();
        assert_eq!(snapshot.contains("\"start_era\""), turn != 1);
        let restored = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
        assert!(snapshot == restored.snapshot_json().unwrap());
        let replay = fixture(&rules, config, ("rome", "trajan")).unwrap();
        assert!(
            snapshot
                == Simulator::new(rules.clone(), replay)
                    .unwrap()
                    .snapshot_json()
                    .unwrap()
        );
    }
}

#[test]
fn stock_starting_gold_scales_with_game_speed_before_opening_maintenance() {
    let rules = Ruleset::stock();
    for (start_era, game_speed, gold) in [
        (StartEra::Ancient, GameSpeed::Quick, 6),
        (StartEra::Classical, GameSpeed::Quick, 73),
        (StartEra::Modern, GameSpeed::Epic, 727),
        (StartEra::Information, GameSpeed::Marathon, 2_130),
    ] {
        let game = fixture(
            &rules,
            GameConfig {
                start_era,
                game_speed,
                ..GameConfig::default()
            },
            ("rome", "trajan"),
        )
        .unwrap();
        assert_eq!(
            game.players.get(ACTOR).unwrap().gold.cents(),
            gold * 100 - c6_sim::unit_economy::total_gold_maintenance(&rules, &game, ACTOR),
            "{start_era:?} at {game_speed:?}",
        );
    }

    let game = new_game_with_roster(
        &rules,
        GameConfig {
            major_players: 1,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            start_era: StartEra::Classical,
            game_speed: GameSpeed::Quick,
            ..GameConfig::default()
        },
        &[CivilizationSelection {
            civilization: "rome".into(),
            leader: "trajan".into(),
        }],
    )
    .unwrap();
    assert_eq!(game.players.get(PlayerId(1)).unwrap().gold.cents(), 7_300);
}

#[test]
fn stock_starting_faith_floors_speed_scaled_grants_for_majors_and_city_states() {
    let rules = Ruleset::stock();
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            major_players: 1,
            city_states: 1,
            barbarians: true,
            tribal_villages: false,
            start_era: StartEra::Classical,
            game_speed: GameSpeed::Quick,
            ..GameConfig::default()
        },
        &[CivilizationSelection {
            civilization: "rome".into(),
            leader: "trajan".into(),
        }],
    )
    .unwrap();
    for (id, player) in game.players.iter() {
        assert_eq!(player.faith.raw_q8(), if id.0 <= 1 { 6 * 256 } else { 0 });
    }
}

#[test]
fn ancient_opening_selects_code_of_laws_before_the_first_city() {
    let rules = Ruleset::stock();
    let game = fixture(&rules, GameConfig::default(), ("rome", "trajan")).unwrap();
    let sim = Simulator::new(Arc::new(rules), game).unwrap();
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.research_queue(ResearchKind::Civic)
            .iter()
            .map(|key| key.as_str())
            .collect::<Vec<_>>(),
        ["code_of_laws"]
    );
    assert!(
        !view
            .obligations()
            .contains(&c6_sim::engine::Obligation::Civic)
    );
}

#[test]
fn ancient_city_states_find_their_capital_on_the_first_activation() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            major_players: 1,
            city_states: 1,
            city_state_pool: Some(vec!["geneva".into()]),
            barbarians: false,
            ..GameConfig::default()
        },
        &[CivilizationSelection {
            civilization: "rome".into(),
            leader: "trajan".into(),
        }],
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = PlayerId(1);
    assert!(sim.game.players.get(actor).unwrap().capital.is_none());
    city_state_opening::found_city_state_capital(&mut sim, actor);
    let player = sim.game.players.get(actor).unwrap();
    let capital = player.capital.unwrap();
    assert_eq!(player.cities, [capital]);
    let city = sim.game.cities.get(capital).unwrap();
    assert_eq!((city.name.as_str(), city.founded_turn), ("Geneva", 1));
}

#[test]
fn opening_combat_history_is_independent_of_the_units_on_the_map() {
    let rules = Ruleset::stock();
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            major_players: 1,
            city_states: 1,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        },
        &[CivilizationSelection {
            civilization: "aztec".into(),
            leader: "montezuma".into(),
        }],
    )
    .unwrap();
    let player = game.players.get(ACTOR).unwrap();
    assert!(
        player
            .units
            .iter()
            .any(|&id| game.units.get(id).unwrap().kind == "eagle_warrior")
    );
    assert!(rules.units["eagle_warrior"].melee > 20);
    assert_eq!(game.systems.tactics.strongest_melee[&ACTOR], 20);
    assert_eq!(game.systems.tactics.strongest_melee[&PlayerId(1)], 25);
}

#[test]
fn opening_boosts_use_scaled_research_credit_without_gameplay_completion_rewards() {
    let rules = Ruleset::stock();
    let config = GameConfig {
        start_era: StartEra::Classical,
        game_speed: GameSpeed::Online,
        natural_wonder_pool: Some(Vec::new()),
        ..GameConfig::default()
    };
    let game = fixture(&rules, config.clone(), ("rome", "trajan")).unwrap();
    assert_eq!(game.turn, 38);
    assert_eq!(game.world.turn_limit, 251);
    let player = game.players.get(ACTOR).unwrap();
    for (kind, key) in [
        (ResearchKind::Technology, "iron_working"),
        (ResearchKind::Civic, "political_philosophy"),
    ] {
        assert!(kind.boosted(player, key));
        assert!(!kind.completed(player, key));
        let price = research::full_cost(&rules, &game, kind, key).unwrap();
        assert_eq!(kind.track(player).invested(key), price * 40 / 100);
    }
    let babylon = fixture(&rules, config, ("babylon", "hammurabi")).unwrap();
    let player = babylon.players.get(ACTOR).unwrap();
    assert!(player.technologies.contains("iron_working"));
    assert!(player.boosted_techs.contains("iron_working"));
    assert_eq!(player.research.invested("iron_working"), 0);
    assert_eq!(player.era_score, 0);
    assert!(babylon.systems.environment.world_firsts.is_empty());
}

#[test]
fn custom_score_limit_counts_from_the_opening_turn() {
    let rules = Arc::new(Ruleset::stock());
    let config = GameConfig {
        start_era: StartEra::Renaissance,
        turn_limit: 1,
        ..GameConfig::default()
    };
    let game = fixture(&rules, config.clone(), ("rome", "trajan")).unwrap();
    assert_eq!((game.turn, game.world.turn_limit), (196, 197));
    assert!(!game.world.turn_limit_reached(game.turn));
    assert!(
        fixture(
            &rules,
            GameConfig {
                turn_limit: u32::MAX,
                ..config.clone()
            },
            ("rome", "trajan"),
        )
        .unwrap_err()
        .contains("custom turn limit exceeds the supported turn number")
    );
    let game = fixture(
        &rules,
        GameConfig {
            turn_limit: 0,
            no_turn_limit: true,
            ..config
        },
        ("rome", "trajan"),
    )
    .unwrap();
    assert!(!game.world.victory_conditions.is_enabled(VictoryKind::Score));
    let mut sim = Simulator::new(rules, game).unwrap();
    configure_policies(&mut sim);
    sim.execute(
        ACTOR,
        Command::ChooseResearch {
            technology: "gunpowder".into(),
        },
    )
    .unwrap();
    sim.execute(
        ACTOR,
        Command::ChooseCivic {
            civic: "humanism".into(),
        },
    )
    .unwrap();
    let free_cities = sim
        .game
        .players
        .iter()
        .find_map(|(id, player)| (player.kind == PlayerKind::FreeCities).then_some(id))
        .unwrap();
    let report = sim.execute(ACTOR, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (196, Some(free_cities)));
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.turn, 197);
    assert_eq!(sim.game.world.era, StartEra::Renaissance.era());
    assert_eq!(sim.game.systems.environment.world_era_started, 196);
}

#[test]
fn starting_settlers_deliver_saved_grants_and_later_cities_keep_the_founding_profile() {
    let rules = Arc::new(Ruleset::stock());
    let game = settlement_fixture(&rules, StartEra::Renaissance, ("rome", "trajan")).unwrap();
    let settlers: Vec<_> = game
        .units
        .iter()
        .filter_map(|(id, u)| (u.opening_settler_for == Some(ACTOR)).then_some(id))
        .collect();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    configure_policies(&mut sim);
    let capital = found(&mut sim, settlers[0], "Capital");
    let city = sim.game.cities.get(capital).unwrap();
    assert_eq!(
        (city.population, city.housing_bonus, city.amenities_bonus),
        (7, 5, 3)
    );
    assert_eq!(
        city.territory.len(),
        sim.game.board.neighbors(city.plot).len() + 4
    );
    let center = sim.game.districts.get(city.districts[0]).unwrap();
    for building in ["monument", "granary", "ancient_walls"] {
        assert!(center.building_operational(building), "{building}");
    }
    for key in ["builder", "pikeman", "trader"] {
        assert_eq!(
            sim.game
                .units
                .iter()
                .filter(|(_, unit)| unit.kind == key)
                .count(),
            1
        );
    }
    assert!(sim.game.units.iter().any(|(_, unit)| {
        unit.kind == "trader" && unit.owner == ACTOR && unit.plot == city.plot
    }));

    let saved = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(rules, &saved).unwrap();
    let center = sim.game.cities.get(capital).unwrap().plot;
    let next = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            sim.game.board.distance(plot, center).unwrap() >= 5
                && query::is_passable_land(sim.game.board.get(plot).unwrap())
                && c6_sim::geography::natural_wonder_at(&sim.game, plot).is_none()
        })
        .unwrap();
    sim.game.units.get_mut(settlers[1]).unwrap().plot = next;
    let second = found(&mut sim, settlers[1], "Second");
    let city = sim.game.cities.get(second).unwrap();
    assert_eq!(
        (city.population, city.housing_bonus, city.amenities_bonus),
        (2, 1, 0)
    );
    for (key, count) in [("builder", 2), ("pikeman", 2), ("trader", 1)] {
        assert_eq!(
            sim.game
                .units
                .iter()
                .filter(|(_, unit)| unit.kind == key)
                .count(),
            count
        );
    }

    let plot = sim
        .game
        .cities
        .get(capital)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            let draft = Production::District {
                kind: DistrictKind::Campus,
                plot,
                layout: Default::default(),
            };
            sim.validate(
                ACTOR,
                &Command::SetProduction {
                    city: capital,
                    production: draft,
                },
            )
            .is_ok()
        })
        .unwrap();
    let campus = Production::District {
        kind: DistrictKind::Campus,
        plot,
        layout: Default::default(),
    };
    sim.execute(
        ACTOR,
        Command::SetProduction {
            city: capital,
            production: campus.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, capital, &campus).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, capital, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        capital,
        &mut Vec::new()
    ));
    let district = sim.game.board.get(plot).unwrap().district.unwrap();
    assert!(
        sim.game
            .districts
            .get(district)
            .unwrap()
            .building_operational("library")
    );

    let train = Production::Unit("settler".into());
    sim.execute(
        ACTOR,
        Command::SetProduction {
            city: capital,
            production: train.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, capital, &train).unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, capital, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        &sim.rules,
        &mut sim.game,
        capital,
        &mut Vec::new()
    ));
    let trained = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.kind == "settler")
        .unwrap()
        .0;
    let third_plot = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            sim.game
                .cities
                .iter()
                .all(|(_, city)| sim.game.board.distance(plot, city.plot).unwrap() >= 5)
                && query::is_passable_land(sim.game.board.get(plot).unwrap())
                && c6_sim::geography::natural_wonder_at(&sim.game, plot).is_none()
        })
        .unwrap();
    sim.game.units.get_mut(trained).unwrap().plot = third_plot;
    let units_before = sim.game.units.len();
    let third = found(&mut sim, trained, "Third");
    assert_eq!(sim.game.cities.get(third).unwrap().population, 2);
    assert_eq!(sim.game.units.len(), units_before - 1);
}

#[test]
fn future_is_not_a_start_era() {
    assert!("future".parse::<StartEra>().is_err());
    assert!(serde_json::from_str::<StartEra>(r#""future""#).is_err());
}

#[test]
fn later_starts_count_completed_research_in_plot_prices_and_block_past_wonders() {
    use c6_sim::city_economy;
    let rules = Arc::new(Ruleset::stock());
    let game = settlement_fixture(&rules, StartEra::Medieval, ("rome", "trajan")).unwrap();
    let settler = game
        .units
        .iter()
        .find(|(_, u)| u.kind == "settler")
        .unwrap()
        .0;
    let mut sim = Simulator::new(rules, game).unwrap();
    configure_policies(&mut sim);
    let city = found(&mut sim, settler, "Capital");
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim.game.board.neighbors(center)[0];
    let wonder = Command::SetProduction {
        city,
        production: Production::Wonder {
            kind: WonderKind::Pyramids,
            plot,
            layout: Default::default(),
        },
    };
    let error = sim.validate(ACTOR, &wonder).unwrap_err();
    assert!(format!("{error:?}").contains("unavailable for the selected Start Era"));
    assert!(!sim.player_view().unwrap().allows(&wonder).unwrap());

    let plot = sim
        .game
        .board
        .ids()
        .find(|&plot| city_economy::eligible_border_tile(&sim.game, city, plot, 3))
        .unwrap();
    let distance = f64::from(sim.game.board.distance(center, plot).unwrap());
    let player = sim.game.players.get(ACTOR).unwrap();
    let tech = player.technologies.len() as f64 / sim.rules.technologies.len() as f64;
    let civic = player.civics.len() as f64 / sim.rules.civics.len() as f64;
    let gold = (25.0 * distance * (1.0 + 4.0 * tech.max(civic)) / 5.0).floor() as i32 * 5;
    assert!(f64::from(gold) > 25.0 * distance);
    assert_eq!(
        city_economy::tile_purchase_cost(&sim.rules, &sim.game, city, plot),
        Some(gold * 100)
    );
}

#[test]
fn renaissance_start_waits_for_the_first_regular_congress_at_each_game_speed() {
    let rules = Ruleset::stock();
    for (speed, interval) in [
        (GameSpeed::Online, 20),
        (GameSpeed::Quick, 25),
        (GameSpeed::Standard, 30),
        (GameSpeed::Epic, 40),
        (GameSpeed::Marathon, 60),
    ] {
        let mut game = fixture(
            &rules,
            GameConfig {
                start_era: StartEra::Renaissance,
                game_speed: speed,
                ..GameConfig::default()
            },
            ("rome", "trajan"),
        )
        .unwrap();
        assert!(game.systems.congress.session.is_none(), "{speed:?}");
        let first_due = game.turn + interval - 1;
        game.turn = first_due - 1;
        c6_sim::congress::on_round(&rules, &mut game);
        assert!(game.systems.congress.session.is_none(), "{speed:?}");
        game.turn = first_due;
        c6_sim::congress::on_round(&rules, &mut game);
        assert!(game.systems.congress.session.is_none(), "{speed:?}");
        assert!(c6_sim::congress::open_voting(
            &rules,
            &mut game,
            &mut Vec::new()
        ));
        assert_eq!(
            game.systems.congress.session.as_ref().unwrap().opened,
            first_due
        );
    }
}
