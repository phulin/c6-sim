use c6_sim::{
    Command, DifficultySettings, GameConfig, GameDifficulty, Simulator,
    civilization::CivilizationSelection,
    engine::{complete_city_production, grant_research},
    fortifications,
    geography::Discovery,
    ids::{CityId, PlayerId},
    model::{DistrictLayout, Game, PlayerKind, Production},
    policy::{NpcPolicy, Policy},
    production, query,
    rules::{AttackMode, Ruleset},
    setup::{BuilderGrant, GameSpeed, StartEra, new_game_with_roster},
    tactics::{self, AttackMethod, Experience},
};
use std::{collections::BTreeSet, sync::Arc};

const FIRST: PlayerId = PlayerId(0);
const SECOND: PlayerId = PlayerId(1);

fn game(rules: &Ruleset, config: GameConfig) -> Game {
    let rome = CivilizationSelection {
        civilization: "rome".into(),
        leader: "trajan".into(),
    };
    new_game_with_roster(rules, config, &[rome.clone(), rome]).unwrap()
}

fn config(difficulty: Option<GameDifficulty>) -> GameConfig {
    GameConfig {
        seed: 37,
        major_players: 2,
        city_states: 1,
        barbarians: false,
        tribal_villages: false,
        difficulty,
        ..GameConfig::default()
    }
}

fn player_of_kind(game: &Game, kind: PlayerKind) -> PlayerId {
    game.players
        .iter()
        .find_map(|(id, player)| (player.kind == kind).then_some(id))
        .unwrap()
}

fn unit_count(game: &Game, actor: PlayerId, kind: &str) -> usize {
    game.units
        .iter()
        .filter(|(_, u)| u.owner == actor && u.kind == kind)
        .count()
}

#[test]
fn omitted_difficulty_keeps_symmetric_legacy_saves_and_prince_enables_opponent_boosts() {
    let rules = Arc::new(Ruleset::stock());
    let symmetric = Simulator::new(rules.clone(), game(&rules, config(None))).unwrap();
    let snapshot = symmetric.snapshot_json().unwrap();
    assert!(!snapshot.contains("\"difficulty\""));
    assert_eq!(
        Simulator::from_snapshot_json(rules.clone(), &snapshot)
            .unwrap()
            .game
            .world
            .difficulty,
        None
    );
    for actor in [FIRST, SECOND] {
        assert!(
            symmetric
                .game
                .players
                .get(actor)
                .unwrap()
                .boosted_techs
                .is_empty()
        );
        assert_eq!(unit_count(&symmetric.game, actor, "warrior"), 1);
    }

    let mut prince = Simulator::new(
        rules.clone(),
        game(&rules, config(Some(GameDifficulty::Prince))),
    )
    .unwrap();
    let settings = Some(DifficultySettings {
        level: GameDifficulty::Prince,
        human_player: FIRST,
    });
    assert_eq!(prince.game.world.difficulty, settings);
    assert_eq!(symmetric.player_view().unwrap().difficulty(), None);
    assert_eq!(prince.player_view().unwrap().difficulty(), settings);
    prince.game.active_player = SECOND;
    assert_eq!(prince.player_view().unwrap().difficulty(), settings);
    prince.game.active_player = FIRST;
    assert!(
        prince
            .game
            .players
            .get(FIRST)
            .unwrap()
            .boosted_techs
            .is_empty()
    );
    let opponent = prince.game.players.get(SECOND).unwrap();
    assert_eq!(opponent.boosted_techs.len(), 1);
    let tech = opponent.boosted_techs.first().unwrap();
    assert!(opponent.research.invested(tech) > 0);
    assert_eq!(
        query::recurring_science_percent(&rules, &prince.game, SECOND),
        0
    );
    assert_eq!(
        query::recurring_culture_percent(&rules, &prince.game, SECOND),
        0
    );
    let saved = prince.snapshot_json().unwrap();
    assert_eq!(
        Simulator::from_snapshot_json(rules.clone(), &saved)
            .unwrap()
            .snapshot_json()
            .unwrap(),
        saved
    );

    let city_state = player_of_kind(&prince.game, PlayerKind::CityState);
    for invalid in [
        GameConfig {
            difficulty_human: Some(FIRST),
            ..config(None)
        },
        GameConfig {
            difficulty_human: Some(city_state),
            ..config(Some(GameDifficulty::Prince))
        },
    ] {
        assert!(c6_sim::setup::new_game(&rules, invalid).is_err());
    }
    let mut invalid: serde_json::Value = serde_json::from_str(&saved).unwrap();
    invalid["game"]["world"]["difficulty"]["human_player"] = city_state.0.into();
    assert!(Simulator::from_snapshot_json(rules, &invalid.to_string()).is_err());
}

#[test]
fn deity_roles_drive_starting_rosters_combat_and_xp() {
    let rules = Ruleset::stock();
    let selected = GameConfig {
        difficulty_human: Some(SECOND),
        ..config(Some(GameDifficulty::Deity))
    };
    let hard = game(&rules, selected.clone());
    assert_eq!(
        serde_json::to_vec(&hard).unwrap(),
        serde_json::to_vec(&game(&rules, selected)).unwrap()
    );
    let city_state = player_of_kind(&hard, PlayerKind::CityState);
    assert!(hard.players.get(city_state).unwrap().cities.is_empty());
    assert_eq!(unit_count(&hard, FIRST, "settler"), 3);
    assert_eq!(unit_count(&hard, FIRST, "warrior"), 5);
    assert_eq!(unit_count(&hard, FIRST, "builder"), 2);
    assert_eq!(unit_count(&hard, SECOND, "settler"), 1);
    assert_eq!(unit_count(&hard, SECOND, "warrior"), 1);
    assert_eq!(unit_count(&hard, SECOND, "builder"), 0);
    let player = hard.players.get(FIRST).unwrap();
    assert_eq!(
        player
            .boosted_techs
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["archery", "astrology", "bronze_working"]
    );
    assert_eq!(
        player
            .boosted_civics
            .iter()
            .map(String::as_str)
            .filter(|&key| key != "foreign_trade")
            .collect::<Vec<_>>(),
        ["craftsmanship", "early_empire"]
    );
    // First-decision publication also awards the Inspiration earned by discovery.
    assert!(hard.systems.geography.discoveries.iter().any(|discovery| {
        matches!(
            discovery,
            Discovery::Continent {
                player: FIRST,
                foreign: true,
                ..
            }
        )
    }));
    assert!(player.boosted_civics.contains("foreign_trade"));
    let occupied: BTreeSet<_> = player
        .units
        .iter()
        .map(|&id| {
            let unit = hard.units.get(id).unwrap();
            (
                unit.plot,
                query::stacking_layer(rules.units[unit.kind.as_str()].class),
            )
        })
        .collect();
    assert_eq!(occupied.len(), player.units.len());

    let mut neutral = hard.clone();
    neutral.world.difficulty = None;
    let mut easy = hard.clone();
    easy.world.difficulty.as_mut().unwrap().level = GameDifficulty::Settler;
    let context = Experience::CityAttack {
        reduced_to_zero: true,
        already_zero: false,
        opponent: PlayerKind::Major,
    };
    for (actor, hard_combat, easy_combat, hard_xp, easy_xp) in [
        (FIRST, 4, -1, 15, 10),
        (SECOND, 0, 3, 10, 15),
        (city_state, 0, 0, 10, 10),
    ] {
        let unit = hard
            .units
            .iter()
            .find(|(_, u)| u.owner == actor && u.kind == "warrior")
            .unwrap()
            .0;
        let strength =
            |game| tactics::combat_bonus(&rules, game, unit, None, true, AttackMethod::Melee);
        assert_eq!(strength(&hard) - strength(&neutral), hard_combat);
        assert_eq!(strength(&easy) - strength(&neutral), easy_combat);
        assert_eq!(
            tactics::experience_gain(&rules, &hard, unit, context),
            hard_xp
        );
        assert_eq!(
            tactics::experience_gain(&rules, &easy, unit, context),
            easy_xp
        );
    }
}

fn found_capital(sim: &mut Simulator, actor: PlayerId) -> CityId {
    let settler = sim
        .game
        .units
        .iter()
        .find(|(_, u)| u.owner == actor && u.kind == "settler")
        .unwrap()
        .0;
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: "Rome".into(),
        },
    )
    .unwrap();
    sim.game.players.get(actor).unwrap().cities[0]
}

fn finish_major_opening(sim: &mut Simulator, actor: PlayerId) {
    for order in [
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
        Command::EndTurn,
    ] {
        sim.execute(actor, order).unwrap();
    }
}

#[test]
fn high_difficulty_city_states_deploy_ancient_warriors_on_separate_plots() {
    let rules = Arc::new(Ruleset::stock());
    for (difficulty, count) in [
        (None, 2),
        (Some(GameDifficulty::Settler), 2),
        (Some(GameDifficulty::Prince), 2),
        (Some(GameDifficulty::King), 2),
        (Some(GameDifficulty::Emperor), 3),
        (Some(GameDifficulty::Immortal), 4),
        (Some(GameDifficulty::Deity), 5),
    ] {
        let game = game(&rules, config(difficulty));
        let city_state = player_of_kind(&game, PlayerKind::CityState);
        let player = game.players.get(city_state).unwrap();
        let units: Vec<_> = player
            .units
            .iter()
            .map(|&id| game.units.get(id).unwrap())
            .collect();
        let settlers: Vec<_> = units.iter().filter(|unit| unit.kind == "settler").collect();
        assert_eq!(settlers.len(), 1, "{difficulty:?}");
        let start = settlers[0].plot;
        let occupied: BTreeSet<_> = units
            .iter()
            .filter_map(|unit| (unit.kind == "warrior").then_some(unit.plot))
            .collect();
        assert_eq!(units.len(), count + 1, "{difficulty:?}");
        assert_eq!(occupied.len(), count, "{difficulty:?}");
        assert!(occupied.contains(&start));
        assert!(
            occupied
                .iter()
                .all(|&plot| game.board.distance(plot, start).unwrap() <= 2)
        );
        Simulator::new(rules.clone(), game).unwrap();
    }
}

#[test]
fn stock_ancient_city_state_founds_its_capital_on_its_first_activation() {
    let rules = Arc::new(Ruleset::stock());
    let game = game(
        &rules,
        GameConfig {
            city_state_pool: Some(vec!["geneva".into()]),
            ..config(Some(GameDifficulty::Prince))
        },
    );
    let city_state = player_of_kind(&game, PlayerKind::CityState);
    let free_cities = player_of_kind(&game, PlayerKind::FreeCities);
    let (settler, unit) = game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == city_state && unit.kind == "settler")
        .unwrap();
    let plot = unit.plot;
    assert_eq!(unit.opening_settler_for, None);
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let command = Command::FoundCity {
        settler,
        name: "Geneva".into(),
    };
    assert!(sim.validate(city_state, &command).is_err());

    for (actor, next) in [(FIRST, SECOND), (SECOND, city_state)] {
        assert_eq!(sim.game.active_player, actor);
        let player = sim.game.players.get(city_state).unwrap();
        assert!(player.alive);
        assert_eq!(player.units.len(), 3);
        assert!(player.cities.is_empty());
        assert_eq!(player.capital, None);
        assert_eq!(player.capital_identity, None);
        let center = sim.game.board.get(plot).unwrap();
        assert_eq!(
            (center.owner, center.city, center.district),
            (None, None, None)
        );
        finish_major_opening(&mut sim, actor);
        assert_eq!((sim.game.turn, sim.game.active_player), (1, next));
    }

    let state = &sim.game.systems.diplomacy.city_states[&city_state];
    assert!(state.quests.is_empty());
    assert!(
        !sim.game
            .systems
            .geography
            .city_home_continents
            .contains_key(&city_state)
    );
    assert!(sim.game.players.get(city_state).unwrap().cities.is_empty());
    assert_eq!(
        query::player_recurring_science(&rules, &sim.game, city_state),
        0
    );
    assert_eq!(
        query::player_recurring_culture(&rules, &sim.game, city_state),
        0
    );
    let player = sim.game.players.get(city_state).unwrap();
    assert_eq!((player.gold.cents(), player.faith.hundredths()), (1000, 0));
    let view = sim.player_view().unwrap();
    assert!(view.allows(&command).unwrap());
    assert_eq!(
        NpcPolicy::new(37).choose_view(&view).unwrap(),
        Some(command.clone())
    );
    let report = sim.execute(city_state, command).unwrap();
    assert!(report.events.iter().any(|event| event == "Founded Geneva"));
    assert_eq!((report.round, report.next_player), (1, Some(city_state)));

    let player = sim.game.players.get(city_state).unwrap();
    let capital = player.capital.unwrap();
    assert_eq!(player.cities, [capital]);
    assert_eq!(player.capital_identity.unwrap().first_founded_plot, plot);
    assert_eq!(player.capital_identity.unwrap().domination_city, capital);
    assert_eq!(
        sim.game.systems.geography.city_home_continents[&city_state],
        c6_sim::geography::continent(&sim.game, plot)
    );
    assert_eq!((player.gold.cents(), player.faith.hundredths()), (1000, 0));
    let city = sim.game.cities.get(capital).unwrap();
    assert_eq!(
        (city.plot, city.population, city.founded_turn),
        (plot, 1, 1)
    );
    assert_eq!(city.name, "Geneva");
    assert_eq!(production::progress(&sim.game, capital), 0);
    assert_eq!(
        fortifications::city_remaining(&rules, &sim.game, capital),
        0
    );
    assert!(
        sim.player_view()
            .unwrap()
            .founding_options()
            .next()
            .is_none()
    );

    sim.execute(city_state, Command::EndTurn).unwrap();
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!((sim.game.turn, sim.game.active_player), (2, FIRST));
    assert_eq!(sim.game.players.get(city_state).unwrap().units.len(), 2);
    assert!(sim.game.units.get(settler).is_none());
}

#[test]
fn high_difficulty_ancient_city_states_receive_walls_when_they_found_their_capitals() {
    let rules = Arc::new(Ruleset::stock());
    for difficulty in [GameDifficulty::Immortal, GameDifficulty::Deity] {
        let mut sim =
            Simulator::new(rules.clone(), game(&rules, config(Some(difficulty)))).unwrap();
        assert!(sim.game.cities.is_empty());
        assert!(sim.game.districts.is_empty());
        finish_major_opening(&mut sim, FIRST);
        finish_major_opening(&mut sim, SECOND);
        let actor = sim.game.active_player;
        assert_eq!(
            sim.game.players.get(actor).unwrap().kind,
            PlayerKind::CityState
        );
        let command = NpcPolicy::new(37)
            .choose_view(&sim.player_view().unwrap())
            .unwrap()
            .unwrap();
        assert!(matches!(command, Command::FoundCity { .. }));
        sim.execute(actor, command).unwrap();
        let player = sim.game.players.get(actor).unwrap();
        assert!(!player.technologies.contains("masonry"));
        let capital = player.capital.unwrap();
        let center = sim.game.cities.get(capital).unwrap().districts[0];
        assert!(
            sim.game
                .districts
                .get(center)
                .unwrap()
                .building_operational("ancient_walls")
        );
        assert_eq!(
            fortifications::city_remaining(&rules, &sim.game, capital),
            100
        );
    }
}

#[test]
fn first_contact_with_a_cityless_stock_city_state_can_award_an_envoy_and_a_quest() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = game(&rules, config(Some(GameDifficulty::Prince)));
    let city_state = player_of_kind(&game, PlayerKind::CityState);
    assert!(game.players.get(city_state).unwrap().cities.is_empty());
    assert!(!game.players.get(FIRST).unwrap().met.contains(&city_state));
    let site = game.systems.culture.people_effects.starting_plots[&city_state];
    let approach = game
        .board
        .neighbors(site)
        .into_iter()
        .find(|&plot| {
            query::is_passable_land(game.board.get(plot).unwrap())
                && game.units.iter().all(|(_, unit)| unit.plot != plot)
        })
        .unwrap();
    let warrior = game
        .units
        .iter()
        .find(|(_, unit)| unit.owner == FIRST && unit.kind == "warrior")
        .unwrap()
        .0;
    game.units.get_mut(warrior).unwrap().plot = approach;
    c6_sim::visibility::refresh_visibility(&rules, &mut game);

    assert!(game.players.get(FIRST).unwrap().met.contains(&city_state));
    assert_eq!(game.systems.diplomacy.first_meet_envoys[&city_state], FIRST);
    assert_eq!(game.players.get(FIRST).unwrap().envoys[&city_state], 1);
    let quest = game.systems.diplomacy.city_states[&city_state].quests[&FIRST].clone();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(site));
    let known_site = view.known_plot(site).unwrap();
    assert_eq!((known_site.owner, known_site.city), (None, None));
    let snapshot = sim.snapshot_json().unwrap();
    sim = Simulator::from_snapshot_json(rules, &snapshot).unwrap();
    assert_eq!(
        sim.game.systems.diplomacy.city_states[&city_state].quests[&FIRST],
        quest
    );

    finish_major_opening(&mut sim, FIRST);
    finish_major_opening(&mut sim, SECOND);
    let order = NpcPolicy::new(37)
        .choose_view(&sim.player_view().unwrap())
        .unwrap()
        .unwrap();
    sim.execute(city_state, order).unwrap();
    assert_eq!(
        sim.game.systems.diplomacy.city_states[&city_state].quests[&FIRST],
        quest
    );
    let city = sim.game.players.get(city_state).unwrap().capital.unwrap();
    let known_site = &sim.game.players.get(FIRST).unwrap().known_plots[&site];
    assert_eq!(
        (known_site.owner, known_site.city),
        (Some(city_state), Some(city))
    );
}

#[test]
fn later_city_state_openings_get_era_units_and_the_city_center_trader() {
    use GameDifficulty::{Deity, Emperor, Immortal, Prince};
    use StartEra::*;
    let rules = Arc::new(Ruleset::stock());
    type OpeningCase = (StartEra, GameDifficulty, &'static [(&'static str, usize)]);
    let cases: [OpeningCase; 7] = [
        (Classical, Deity, &[("warrior", 4), ("spearman", 1)]),
        (
            Medieval,
            Emperor,
            &[
                ("builder", 1),
                ("spearman", 1),
                ("archer", 1),
                ("swordsman", 1),
            ],
        ),
        (
            Renaissance,
            Prince,
            &[("builder", 1), ("pikeman", 1), ("crossbowman", 1)],
        ),
        (
            Industrial,
            Immortal,
            &[
                ("builder", 1),
                ("pike_and_shot", 1),
                ("crossbowman", 1),
                ("musketman", 2),
                ("trader", 1),
            ],
        ),
        (
            Modern,
            Prince,
            &[
                ("builder", 1),
                ("pike_and_shot", 1),
                ("field_cannon", 1),
                ("trader", 1),
            ],
        ),
        (
            Atomic,
            Prince,
            &[
                ("builder", 1),
                ("infantry", 1),
                ("field_cannon", 1),
                ("trader", 1),
            ],
        ),
        (
            Information,
            Deity,
            &[
                ("builder", 1),
                ("infantry", 4),
                ("machine_gun", 1),
                ("trader", 1),
            ],
        ),
    ];
    for (start_era, difficulty, roster) in cases {
        let game = game(
            &rules,
            GameConfig {
                start_era,
                ..config(Some(difficulty))
            },
        );
        let city_state = player_of_kind(&game, PlayerKind::CityState);
        let player = game.players.get(city_state).unwrap();
        assert_eq!(
            player.units.len(),
            roster.iter().map(|(_, count)| count).sum::<usize>()
        );
        for (kind, count) in roster {
            assert_eq!(
                unit_count(&game, city_state, kind),
                *count,
                "{start_era:?} {kind}"
            );
        }
        Simulator::new(rules.clone(), game).unwrap();
    }
}

#[test]
fn prince_recurring_yields_apply_to_production_and_settlement() {
    let mut rules = Ruleset::stock();
    rules
        .districts
        .get_mut("city_center")
        .unwrap()
        .base_yields
        .faith = 101;
    let rules = Arc::new(rules);
    let chosen = GameConfig {
        difficulty_human: Some(SECOND),
        ..config(Some(GameDifficulty::Prince))
    };
    let mut sim = Simulator::new(rules.clone(), game(&rules, chosen)).unwrap();
    let city = found_capital(&mut sim, FIRST);
    let item = Production::Unit("builder".into());
    sim.execute(
        FIRST,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    sim.execute(
        FIRST,
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
    )
    .unwrap();
    sim.execute(
        FIRST,
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
    )
    .unwrap();
    let mut symmetric = sim.game.clone();
    symmetric.world.difficulty = None;
    let baseline = query::city_yields(&rules, &symmetric, city);
    let yields = query::city_yields(&rules, &sim.game, city);
    assert_eq!(yields.food, baseline.food);
    assert_eq!(yields.production, baseline.production * 120 / 100);
    let science_q8 = 640 + 640 * 8 / 100;
    let culture_q8 = 844 + 844 * 8 / 100;
    assert_eq!(
        query::player_recurring_science(&rules, &sim.game, FIRST),
        (science_q8 * 100 / 256) as i32
    );
    assert_eq!(
        query::player_recurring_culture(&rules, &sim.game, FIRST),
        (culture_q8 * 100 / 256) as i32
    );
    assert_eq!(yields.science, (science_q8 * 100 / 256) as i32);
    assert_eq!(yields.culture, (culture_q8 * 100 / 256) as i32);
    use c6_sim::action_space::{ActionFamily, Knowledge};

    sim.game.players.get_mut(FIRST).unwrap().met.insert(SECOND);
    sim.game.players.get_mut(SECOND).unwrap().met.insert(FIRST);
    let view = sim.player_view().unwrap();
    let deals = view.diplomatic_peer_options(SECOND);
    let budget = deals.iter().find_map(|family| match &family.choices {
        ActionFamily::NegotiatedDeal(deal) => Some(&deal.give.budget),
        _ => None,
    });
    let Some(Knowledge::Known(budget)) = budget else {
        panic!("expected the player's known recurring budget");
    };
    assert_eq!(budget.net_income, i64::from(baseline.gold * 120 / 100));
    let player = sim.game.players.get(FIRST).unwrap();
    let (gold, faith) = (player.gold.cents(), player.faith.raw_q8());
    sim.execute(FIRST, Command::EndTurn).unwrap();
    for command in [
        Command::ChooseResearch {
            technology: "pottery".into(),
        },
        Command::ChooseCivic {
            civic: "code_of_laws".into(),
        },
        Command::EndTurn,
    ] {
        sim.execute(SECOND, command).unwrap();
    }
    let city_state = player_of_kind(&sim.game, PlayerKind::CityState);
    let free_cities = player_of_kind(&sim.game, PlayerKind::FreeCities);
    sim.execute(city_state, Command::EndTurn).unwrap();
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, FIRST);
    let player = sim.game.players.get(FIRST).unwrap();
    assert_eq!(player.gold.cents() - gold, baseline.gold * 120 / 100);
    let city_faith_q8 = 101 * 256 / 100;
    assert_eq!(
        player.faith.raw_q8() - faith,
        city_faith_q8 + city_faith_q8 * 8 / 100
    );
    assert_eq!(
        player.research.invested_work("pottery").raw_q8(),
        science_q8
    );
    assert_eq!(
        player.civic_research.invested_work("code_of_laws").raw_q8(),
        culture_q8
    );
    assert_eq!(production::progress(&sim.game, city), yields.production);
}

#[test]
fn king_builder_is_granted_once_on_the_first_completed_district() {
    let rules = Arc::new(Ruleset::stock());
    let chosen = GameConfig {
        difficulty_human: Some(SECOND),
        ..config(Some(GameDifficulty::King))
    };
    let mut sim = Simulator::new(rules.clone(), game(&rules, chosen)).unwrap();
    let city = found_capital(&mut sim, FIRST);
    assert_eq!(unit_count(&sim.game, FIRST, "builder"), 0);
    for (tech, kind) in [("writing", "campus"), ("astrology", "holy_site")] {
        grant_research(&rules, &mut sim.game, FIRST, tech, false).unwrap();
        sim.game.cities.get_mut(city).unwrap().population = 4;
        let order = sim
            .game
            .cities
            .get(city)
            .unwrap()
            .territory
            .iter()
            .find_map(|&plot| {
                let order = Command::SetProduction {
                    city,
                    production: Production::District {
                        kind: kind.into(),
                        plot,
                        layout: DistrictLayout::SinglePlot,
                    },
                };
                sim.validate(FIRST, &order).is_ok().then_some(order)
            })
            .unwrap();
        sim.execute(FIRST, order).unwrap();
        let item = sim
            .game
            .cities
            .get(city)
            .unwrap()
            .production
            .clone()
            .unwrap();
        let cost = query::production_cost_in_city(&rules, &sim.game, city, &item).unwrap();
        production::add(&rules, &mut sim.game, city, cost).unwrap();
        assert!(complete_city_production(
            &rules,
            &mut sim.game,
            city,
            &mut Vec::new()
        ));
        assert_eq!(unit_count(&sim.game, FIRST, "builder"), 1);
        assert_eq!(
            sim.game.world.king_builder_grants.get(&FIRST),
            Some(&BuilderGrant::Granted)
        );
    }
}

#[test]
fn later_era_opening_roster_uses_its_era_package() {
    let rules = Ruleset::stock();
    let hard = game(
        &rules,
        GameConfig {
            start_era: StartEra::Classical,
            ..config(Some(GameDifficulty::Deity))
        },
    );
    let ordinary = game(
        &rules,
        GameConfig {
            start_era: StartEra::Classical,
            ..config(None)
        },
    );
    for actor in [FIRST, SECOND] {
        assert_eq!(
            hard.players.get(actor).unwrap().units.len(),
            ordinary.players.get(actor).unwrap().units.len()
        );
    }
    assert_eq!(query::recurring_science_percent(&rules, &hard, SECOND), 0);
}

#[test]
fn camp_reward_follows_the_human_seat_and_game_speed() {
    let rules = Arc::new(Ruleset::stock());
    let chosen = GameConfig {
        barbarians: true,
        game_speed: GameSpeed::Quick,
        ..config(Some(GameDifficulty::Settler))
    };
    let mut sim = Simulator {
        game: game(&rules, chosen),
        rules: rules.clone(),
    };
    for (_, player) in sim.game.players.iter_mut() {
        if player.kind == PlayerKind::Major {
            player.research.selected = Some("pottery".into());
            player.civic_research.selected = Some("code_of_laws".into());
        }
    }
    while sim.game.players.get(sim.game.active_player).unwrap().kind != PlayerKind::Barbarian {
        sim.execute(sim.game.active_player, Command::EndTurn)
            .unwrap();
    }
    let starting_game = sim.game;
    let plot = *starting_game.world.camps.keys().next().unwrap();
    for (actor, base) in [(FIRST, 65), (SECOND, 50)] {
        let mut game = starting_game.clone();
        let unit = game
            .units
            .iter()
            .find(|(_, u)| {
                u.owner == actor
                    && rules.units[u.kind.as_str()]
                        .attack_modes
                        .contains(&AttackMode::Melee)
            })
            .unwrap()
            .0;
        let before = game.players.get(actor).unwrap().gold.cents();
        assert!(tactics::clear_outpost(&rules, &mut game, unit, plot));
        let reward_q8 = base * 67 * 256 / 100;
        assert_eq!(
            game.players.get(actor).unwrap().gold.cents() - before,
            reward_q8 * 100 / 256
        );
    }
}
