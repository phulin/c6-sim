use c6_sim::model::DistrictKind;
use c6_sim::model::{CivilizationKind, LeaderKind};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::model::UnitKind;
use c6_sim::{
    Command, GameConfig, GameDifficulty, Simulator,
    civilization::CivilizationSelection,
    engine::{complete_city_production, grant_research},
    geography::Discovery,
    ids::{CityId, PlayerId},
    model::{DistrictLayout, Game, PlayerKind, Production},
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
        civilization: CivilizationKind::Rome,
        leader: LeaderKind::Trajan,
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

fn unit_count(game: &Game, actor: PlayerId, kind: UnitKind) -> usize {
    game.units
        .iter()
        .filter(|(_, u)| u.owner == actor && u.kind == kind)
        .count()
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
    assert_eq!(unit_count(&hard, FIRST, UnitKind::Settler), 3);
    assert_eq!(unit_count(&hard, FIRST, UnitKind::Warrior), 5);
    assert_eq!(unit_count(&hard, FIRST, UnitKind::Builder), 2);
    assert_eq!(unit_count(&hard, SECOND, UnitKind::Settler), 1);
    assert_eq!(unit_count(&hard, SECOND, UnitKind::Warrior), 1);
    assert_eq!(unit_count(&hard, SECOND, UnitKind::Builder), 0);
    let player = hard.players.get(FIRST).unwrap();
    assert_eq!(
        player.boosted_techs.iter().copied().collect::<Vec<_>>(),
        [
            TechnologyId::Archery,
            TechnologyId::Astrology,
            TechnologyId::BronzeWorking
        ]
    );
    assert_eq!(
        player
            .boosted_civics
            .iter()
            .copied()
            .filter(|&key| key != CivicId::ForeignTrade)
            .collect::<Vec<_>>(),
        [CivicId::Craftsmanship, CivicId::EarlyEmpire]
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
    assert!(player.boosted_civics.contains(&CivicId::ForeignTrade));
    let occupied: BTreeSet<_> = player
        .units
        .iter()
        .map(|&id| {
            let unit = hard.units.get(id).unwrap();
            (
                unit.plot,
                query::stacking_layer(rules.units[unit.kind].class),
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
            .find(|(_, u)| u.owner == actor && u.kind == UnitKind::Warrior)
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
        .find(|(_, u)| u.owner == actor && u.kind == UnitKind::Settler)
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
        let settlers: Vec<_> = units
            .iter()
            .filter(|unit| unit.kind == UnitKind::Settler)
            .collect();
        assert_eq!(settlers.len(), 1, "{difficulty:?}");
        let start = settlers[0].plot;
        let occupied: BTreeSet<_> = units
            .iter()
            .filter_map(|unit| (unit.kind == UnitKind::Warrior).then_some(unit.plot))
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
fn later_city_state_openings_get_era_units_and_the_city_center_trader() {
    use GameDifficulty::{Deity, Emperor, Immortal, Prince};
    use StartEra::*;
    let rules = Arc::new(Ruleset::stock());
    type OpeningCase = (StartEra, GameDifficulty, &'static [(UnitKind, usize)]);
    let cases: [OpeningCase; 7] = [
        (
            Classical,
            Deity,
            &[(UnitKind::Warrior, 4), (UnitKind::Spearman, 1)],
        ),
        (
            Medieval,
            Emperor,
            &[
                (UnitKind::Builder, 1),
                (UnitKind::Spearman, 1),
                (UnitKind::Archer, 1),
                (UnitKind::Swordsman, 1),
            ],
        ),
        (
            Renaissance,
            Prince,
            &[
                (UnitKind::Builder, 1),
                (UnitKind::Pikeman, 1),
                (UnitKind::Crossbowman, 1),
            ],
        ),
        (
            Industrial,
            Immortal,
            &[
                (UnitKind::Builder, 1),
                (UnitKind::PikeAndShot, 1),
                (UnitKind::Crossbowman, 1),
                (UnitKind::Musketman, 2),
                (UnitKind::Trader, 1),
            ],
        ),
        (
            Modern,
            Prince,
            &[
                (UnitKind::Builder, 1),
                (UnitKind::PikeAndShot, 1),
                (UnitKind::FieldCannon, 1),
                (UnitKind::Trader, 1),
            ],
        ),
        (
            Atomic,
            Prince,
            &[
                (UnitKind::Builder, 1),
                (UnitKind::Infantry, 1),
                (UnitKind::FieldCannon, 1),
                (UnitKind::Trader, 1),
            ],
        ),
        (
            Information,
            Deity,
            &[
                (UnitKind::Builder, 1),
                (UnitKind::Infantry, 4),
                (UnitKind::MachineGun, 1),
                (UnitKind::Trader, 1),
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
                unit_count(&game, city_state, *kind),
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
        .get_mut(DistrictKind::CityCenter)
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
    let item = Production::Unit(UnitKind::Builder.into());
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
            technology: TechnologyId::Pottery,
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
            technology: TechnologyId::Pottery,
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
        player
            .research
            .invested_work(&ResearchKey::Technology(TechnologyId::Pottery))
            .raw_q8(),
        science_q8
    );
    assert_eq!(
        player
            .civic_research
            .invested_work(&ResearchKey::Civic(CivicId::CodeOfLaws))
            .raw_q8(),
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
    assert_eq!(unit_count(&sim.game, FIRST, UnitKind::Builder), 0);
    for (tech, kind) in [
        (
            &ResearchKey::Technology(TechnologyId::Writing),
            DistrictKind::Campus,
        ),
        (
            &ResearchKey::Technology(TechnologyId::Astrology),
            DistrictKind::HolySite,
        ),
    ] {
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
        assert_eq!(unit_count(&sim.game, FIRST, UnitKind::Builder), 1);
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
            player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
            player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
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
                    && rules.units[u.kind]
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
