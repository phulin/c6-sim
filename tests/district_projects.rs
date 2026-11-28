use c6_sim::model::DistrictKind;
use c6_sim::{
    congress::{Enactment, Resolution, Side, Target},
    diplomacy,
    engine::{Command, Simulator, complete_city_production},
    ids::{CityId, DistrictId, PlayerId},
    model::{City, District, Game, PlayerKind, Production, Religion},
    production::{self, ConstructionStatus, QueueEdit},
    query, religion,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game},
    yields::Yields,
};
use std::sync::Arc;

fn fixture(speed: GameSpeed) -> (Simulator, PlayerId, CityId) {
    let mut rules = Ruleset::stock();
    rules.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
    let game = new_game(
        &rules,
        GameConfig {
            width: 20,
            height: 14,
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            game_speed: speed,
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let actor = sim.game.active_player;
    let founding = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(actor, founding).unwrap();
    for (_, player) in sim
        .game
        .players
        .iter_mut()
        .filter(|(_, player)| player.kind == PlayerKind::Major)
    {
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    let city = sim.game.players.get(actor).unwrap().cities[0];
    (sim, actor, city)
}

fn free_cities(game: &Game) -> PlayerId {
    game.players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0
}

fn end_free_cities_turn(sim: &mut Simulator) {
    sim.execute(free_cities(&sim.game), Command::EndTurn)
        .unwrap();
}

fn install_project_district(
    sim: &mut Simulator,
    actor: PlayerId,
    city: CityId,
    project: &str,
) -> DistrictId {
    let def = &sim.rules.projects[project];
    let player = sim.game.players.get_mut(actor).unwrap();
    player
        .technologies
        .extend(def.requirements.technology.iter().cloned());
    player.civics.extend(def.requirements.civic.iter().cloned());
    let c = sim.game.cities.get_mut(city).unwrap();
    let plot = c
        .territory
        .iter()
        .copied()
        .find(|plot| sim.game.board.get(*plot).unwrap().district.is_none())
        .unwrap();
    let district = sim.game.districts.insert(District {
        city,
        plot,
        kind: def.district.unwrap(),
        ..Default::default()
    });
    c.districts.push(district);
    sim.game.board.get_mut(plot).unwrap().district = Some(district);
    c6_sim::fortifications::initialize_district(&sim.rules, &mut sim.game, district);
    district
}

fn select(sim: &mut Simulator, actor: PlayerId, city: CityId, item: Production) {
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: item,
        },
    )
    .unwrap();
}

fn found_nearby_city(sim: &mut Simulator, owner: PlayerId, source: CityId) -> CityId {
    let command = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    let Command::FoundCity { settler, .. } = command else {
        unreachable!();
    };
    let source_plot = sim.game.cities.get(source).unwrap().plot;
    let nearby: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&plot| matches!(sim.game.board.distance(source_plot, plot), Some(4..=9)))
        .collect();
    let destination = nearby.into_iter().find(|&plot| {
        sim.game.units.get_mut(settler).unwrap().plot = plot;
        sim.validate(owner, &command).is_ok()
    });
    assert!(
        destination.is_some(),
        "no nearby city site for pressure test"
    );
    sim.execute(owner, command).unwrap();
    let player = sim.game.players.get_mut(owner).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    player.cities[0]
}

#[test]
fn district_project_conversion_is_paid_at_the_following_owner_activation() {
    type ProjectCase = (&'static str, fn(i32) -> Yields, i32);
    let cases: [ProjectCase; 7] = [
        (
            "campus_research_grants",
            |science| Yields {
                science,
                ..Yields::ZERO
            },
            15,
        ),
        (
            "holy_site_prayers",
            |faith| Yields {
                faith,
                ..Yields::ZERO
            },
            15,
        ),
        (
            "theater_square_festival",
            |culture| Yields {
                culture,
                ..Yields::ZERO
            },
            15,
        ),
        (
            "commercial_hub_investment",
            |gold| Yields {
                gold,
                ..Yields::ZERO
            },
            30,
        ),
        (
            "encampment_training",
            |gold| Yields {
                gold,
                ..Yields::ZERO
            },
            15,
        ),
        (
            "harbor_shipping",
            |gold| Yields {
                gold,
                ..Yields::ZERO
            },
            15,
        ),
        ("industrial_zone_logistics", |_| Yields::ZERO, 0),
    ];
    for (key, currency, percent) in cases {
        let (mut sim, actor, city) = fixture(GameSpeed::Marathon);
        install_project_district(&mut sim, actor, city, key);
        let mut control = Simulator {
            rules: sim.rules.clone(),
            game: sim.game.clone(),
        };
        select(&mut control, actor, city, Production::Unit("scout".into()));
        let project = Production::Project(key.into());
        select(&mut sim, actor, city, project.clone());
        production::add(&sim.rules, &mut sim.game, city, 725).unwrap();
        let base = query::city_yields(&control.rules, &control.game, city);
        assert_eq!(
            query::city_yields(&sim.rules, &sim.game, city),
            base,
            "{key}"
        );
        let raw_production = (i64::from(base.production) * 256 + 50) / 100;
        let rate_q8 = i64::from(percent) * 256 / 100;
        let conversion_q8 = raw_production * rate_q8 / 256;
        let expected = currency((conversion_q8 * 100 / 256) as i32);
        let expected_research_q8 = currency(conversion_q8 as i32);
        let assert_projection = |sim: &Simulator, control: &Simulator| {
            let difference = query::city_yields(&sim.rules, &sim.game, city)
                - query::city_yields(&control.rules, &control.game, city);
            // The displayed difference can cross a hundredth boundary when the
            // conversion combines with the city's fractional research yield.
            let upper = if expected_research_q8.science != 0 || expected_research_q8.culture != 0 {
                currency(((conversion_q8 * 100 + 255) / 256) as i32)
            } else {
                expected
            };
            assert!(
                difference == expected || difference == upper,
                "{key}: got {difference:?}, expected {expected:?} or {upper:?}",
            );
        };
        let advance = |sim: &mut Simulator| {
            sim.execute(actor, Command::EndTurn).unwrap();
            sim.execute(sim.game.active_player, Command::EndTurn)
                .unwrap();
            end_free_cities_turn(sim);
        };
        advance(&mut sim);
        advance(&mut control);
        let exact = sim
            .game
            .cities
            .get(city)
            .unwrap()
            .production_bank
            .exact_investment(&project);
        assert_eq!(exact.raw_q8(), raw_production + 725 * 256 / 100, "{key}");
        assert_projection(&sim, &control);
        let income_difference = |sim: &Simulator, control: &Simulator| {
            let p = sim.game.players.get(actor).unwrap();
            let c = control.game.players.get(actor).unwrap();
            (
                p.gold.cents() - c.gold.cents(),
                p.faith.hundredths() - c.faith.hundredths(),
                p.research.invested_work("pottery").raw_q8()
                    - c.research.invested_work("pottery").raw_q8(),
                p.civic_research.invested_work("code_of_laws").raw_q8()
                    - c.civic_research.invested_work("code_of_laws").raw_q8(),
            )
        };
        assert_eq!(income_difference(&sim, &control), (0, 0, 0, 0), "{key}");

        select(&mut sim, actor, city, Production::Unit("scout".into()));
        let bank = &mut sim.game.cities.get_mut(city).unwrap().production_bank;
        *bank = serde_json::from_str(&serde_json::to_string(bank).unwrap()).unwrap();
        assert_projection(&sim, &control);
        advance(&mut sim);
        advance(&mut control);
        assert_eq!(
            income_difference(&sim, &control),
            (
                expected.gold,
                expected.faith,
                i64::from(expected_research_q8.science),
                i64::from(expected_research_q8.culture),
            ),
            "{key}"
        );
        assert_eq!(
            query::city_yields(&sim.rules, &sim.game, city),
            query::city_yields(&control.rules, &control.game, city),
            "{key}"
        );
    }
}

#[test]
fn progressive_cost_updates_live_and_points_use_the_larger_research_tree_at_each_speed() {
    for speed in [GameSpeed::Online, GameSpeed::Marathon] {
        let (mut sim, actor, city) = fixture(speed);
        let key = "campus_research_grants";
        let item = Production::Project(key.into());
        let cost = |sim: &Simulator| {
            query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap()
        };
        let speed = speed.percent() as i32;
        assert_eq!(query::production_cost(&sim.rules, &item), Some(2_500));
        assert_eq!(cost(&sim), 25 * speed / 100 * 100);
        install_project_district(&mut sim, actor, city, key);
        select(&mut sim, actor, city, item.clone());
        let opening_cost = cost(&sim);
        production::add(&sim.rules, &mut sim.game, city, opening_cost).unwrap();

        let player = sim.game.players.get_mut(actor).unwrap();
        player.civics.extend(sim.rules.civics.keys().cloned());
        player.civic_research.selected = None;
        assert_eq!(cost(&sim), 375 * speed / 100 * 100);
        assert!(!complete_city_production(
            &sim.rules,
            &mut sim.game,
            city,
            &mut vec![]
        ));
        assert_eq!(production::progress(&sim.game, city), opening_cost);
        let remaining = cost(&sim) - opening_cost;
        production::add(&sim.rules, &mut sim.game, city, remaining).unwrap();
        assert!(complete_city_production(
            &sim.rules,
            &mut sim.game,
            city,
            &mut vec![]
        ));
        let player = sim.game.players.get(actor).unwrap();
        assert_eq!(player.great_people_points["scientist"], 8_000);
        assert_eq!(player.research.invested("pottery"), 0);
    }
}

#[test]
fn district_project_floors_research_before_quick_speed_and_awards_whole_points() {
    let (mut sim, actor, city) = fixture(GameSpeed::Quick);
    let key = "campus_research_grants";
    let item = Production::Project(key.into());
    install_project_district(&mut sim, actor, city, key);
    assert_eq!(
        query::production_cost_in_city(&sim.rules, &sim.game, city, &item),
        Some(1_800)
    );
    select(&mut sim, actor, city, item.clone());

    let player = sim.game.players.get_mut(actor).unwrap();
    player.civics = sim.rules.civics.keys().take(15).cloned().collect();
    player.civic_research.selected = None;
    assert_eq!(
        query::production_cost_in_city(&sim.rules, &sim.game, city, &item),
        Some(7_300)
    );
    production::add(&sim.rules, &mut sim.game, city, 7_299).unwrap();
    assert!(!complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    production::add(&sim.rules, &mut sim.game, city, 1).unwrap();
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    assert_eq!(
        sim.game.players.get(actor).unwrap().great_people_points["scientist"],
        2_600
    );
}

#[test]
fn festival_rewards_follow_patronage_and_overflow_starts_the_next_copy() {
    let (mut sim, actor, city) = fixture(GameSpeed::Standard);
    let key = "theater_square_festival";
    install_project_district(&mut sim, actor, city, key);
    let item = Production::Project(key.into());
    select(&mut sim, actor, city, item.clone());
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append { item: item.clone() },
        },
    )
    .unwrap();
    for (class, side) in [("writer", Side::B), ("artist", Side::A)] {
        sim.game.systems.congress.active.push(Enactment {
            resolution: Resolution::Patronage,
            side,
            target: Target::GreatPersonClass(class.into()),
            expires: sim.game.turn + 10,
        });
    }
    let before_faith = sim.game.players.get(actor).unwrap().faith.hundredths();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost + 123).unwrap();
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut vec![]
    ));
    let p = sim.game.players.get(actor).unwrap();
    assert_eq!(p.great_people_points.get("writer"), None);
    assert_eq!(p.great_people_points["artist"], 1_000);
    assert_eq!(p.great_people_points["musician"], 500);
    assert_eq!(p.faith.hundredths(), before_faith);
    assert_eq!(p.civic_research.invested("code_of_laws"), 0);
    let c = sim.game.cities.get(city).unwrap();
    assert_eq!(c.completed_projects[key], 1);
    assert_eq!(c.production.as_ref(), Some(&item));
    assert_eq!(c.production_bank.overflow, 123);
    assert_eq!(production::progress(&sim.game, city), 0);
}

#[test]
fn committed_district_project_promotes_earns_yields_and_completes_after_pillage() {
    let (mut sim, actor, city) = fixture(GameSpeed::Standard);
    let key = "encampment_training";
    let district = install_project_district(&mut sim, actor, city, key);
    let item = Production::Project(key.into());
    select(&mut sim, actor, city, item.clone());
    production::add(&sim.rules, &mut sim.game, city, 123).unwrap();
    let waiting_item = Production::Unit("scout".into());
    select(&mut sim, actor, city, waiting_item.clone());
    let baseline = query::city_yields(&sim.rules, &sim.game, city);
    let enqueue = Command::EditProductionQueue {
        city,
        edit: QueueEdit::Append { item: item.clone() },
    };
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    assert!(query::can_produce(&sim.rules, &sim.game, city, &item).is_err());
    assert!(sim.validate(actor, &enqueue).is_err());
    sim.game.districts.get_mut(district).unwrap().pillaged = false;
    sim.execute(actor, enqueue).unwrap();
    assert_eq!(query::city_yields(&sim.rules, &sim.game, city), baseline);

    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::SwapActive { index: 0 },
        },
    )
    .unwrap();
    assert_eq!(production::progress(&sim.game, city), 123);
    let active_yields = query::city_yields(&sim.rules, &sim.game, city);
    assert_eq!(active_yields.gold, baseline.gold);
    sim.execute(actor, Command::EndTurn).unwrap();
    sim.execute(sim.game.active_player, Command::EndTurn)
        .unwrap();
    end_free_cities_turn(&mut sim);
    assert!(production::progress(&sim.game, city) > 123);
    assert!(query::city_yields(&sim.rules, &sim.game, city).gold > active_yields.gold);
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    let mut trace = Vec::new();
    assert!(complete_city_production(
        &sim.rules,
        &mut sim.game,
        city,
        &mut trace
    ));
    let c = sim.game.cities.get(city).unwrap();
    assert_eq!(c.completed_projects.get(key), Some(&1));
    assert_eq!(c.production.as_ref(), Some(&waiting_item));
    assert!(sim.game.districts.get(district).unwrap().pillaged);
}

#[test]
fn founder_activation_spreads_pressure_before_completing_its_selected_project() {
    let (mut sim, actor, city) = fixture(GameSpeed::Marathon);
    let key = "holy_site_prayers";
    let prayers = Production::Project(key.into());
    let scout = Production::Unit("scout".into());
    install_project_district(&mut sim, actor, city, key);
    select(&mut sim, actor, city, scout.clone());
    sim.execute(actor, Command::EndTurn).unwrap();

    let neighbor = sim.game.active_player;
    let target = found_nearby_city(&mut sim, neighbor, city);
    select(&mut sim, neighbor, target, scout.clone());
    sim.execute(neighbor, Command::EndTurn).unwrap();
    end_free_cities_turn(&mut sim);

    let faith = sim.game.world.religions.insert(Religion {
        name: "Test Faith".into(),
        founder: actor,
        holy_city: Some(city),
        beliefs: ["scripture".into()].into(),
    });
    sim.game.players.get_mut(actor).unwrap().religion = Some(faith);
    let source = sim.game.cities.get_mut(city).unwrap();
    source.religious_pressure.insert(faith, 2_000);
    religion::recompute_followers(source);

    let mut completing = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    select(&mut completing, actor, city, prayers.clone());
    let cost = query::production_cost_in_city(&completing.rules, &completing.game, city, &prayers)
        .unwrap();
    production::add(&completing.rules, &mut completing.game, city, cost).unwrap();
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append {
                item: prayers.clone(),
            },
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &scout).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();

    for sim in [&mut completing, &mut sim] {
        sim.execute(actor, Command::EndTurn).unwrap();
        assert!(
            !sim.game
                .cities
                .get(target)
                .unwrap()
                .religious_pressure
                .contains_key(&faith)
        );
        sim.execute(neighbor, Command::EndTurn).unwrap();
        end_free_cities_turn(sim);
    }
    let completed = completing.game.cities.get(city).unwrap();
    assert_eq!(completed.completed_projects[key], 1);
    assert_eq!(completed.production, None);
    assert_eq!(sim.game.cities.get(city).unwrap().production, Some(prayers));

    let pressure_at_target =
        |sim: &Simulator| sim.game.cities.get(target).unwrap().religious_pressure[&faith];
    // Holy City pressure is 4 × (100% + 25% + 100%) with Prayers.
    // Marathon divides the result by three and carries the remainder.
    assert_eq!(pressure_at_target(&completing), 3);
    assert_eq!(pressure_at_target(&sim), 1);
    select(&mut completing, actor, city, scout);
    for sim in [&mut completing, &mut sim] {
        sim.execute(actor, Command::EndTurn).unwrap();
        sim.execute(neighbor, Command::EndTurn).unwrap();
        end_free_cities_turn(sim);
        assert_eq!(pressure_at_target(sim), 4);
    }
}

#[test]
fn bread_and_circuses_project_discovery_cost_and_repeatable_completion() {
    for (key, replacement, wrong_district) in [
        (
            "bread_and_circuses",
            DistrictKind::StreetCarnival,
            DistrictKind::WaterPark,
        ),
        (
            "bread_and_circuses_coastal",
            DistrictKind::Copacabana,
            DistrictKind::EntertainmentComplex,
        ),
    ] {
        let (mut sim, actor, city) = fixture(GameSpeed::Marathon);
        let item = Production::Project(key.into());
        let select = Command::SetProduction {
            city,
            production: item.clone(),
        };
        assert!(
            !sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&select)
        );
        assert!(sim.execute(actor, select.clone()).is_err());

        let district = install_project_district(&mut sim, actor, city, key);
        let site = sim.game.districts.get_mut(district).unwrap();
        site.kind = wrong_district;
        assert!(sim.validate(actor, &select).is_err());
        sim.game.districts.get_mut(district).unwrap().kind = replacement;
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&select)
        );
        sim.execute(actor, select.clone()).unwrap();

        let cost = |sim: &Simulator| {
            query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap()
        };
        assert_eq!(cost(&sim), 7_500);
        let player = sim.game.players.get_mut(actor).unwrap();
        player
            .technologies
            .extend(sim.rules.technologies.keys().cloned());
        player.research.selected = None;
        assert_eq!(cost(&sim), 112_500);

        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .set_loyalty_units(70 * City::LOYALTY_SCALE + 100);
        let player = sim.game.players.get(actor).unwrap();
        let pre_award = (
            player.gold.cents(),
            player.faith.hundredths(),
            player.great_people_points.clone(),
        );
        for (times, loyalty) in [
            (1, 90 * City::LOYALTY_SCALE + 100),
            (2, City::MAX_LOYALTY_UNITS),
        ] {
            let required = cost(&sim);
            production::add(&sim.rules, &mut sim.game, city, required).unwrap();
            assert!(complete_city_production(
                &sim.rules,
                &mut sim.game,
                city,
                &mut vec![]
            ));
            let c = sim.game.cities.get(city).unwrap();
            assert_eq!(c.completed_projects[key], times);
            assert_eq!(c.loyalty_units(), loyalty);
            assert_eq!(c.production, None);
            assert!(!complete_city_production(
                &sim.rules,
                &mut sim.game,
                city,
                &mut vec![]
            ));
            if times == 1 {
                sim.execute(actor, select.clone()).unwrap();
            }
        }
        let player = sim.game.players.get(actor).unwrap();
        assert_eq!(
            (
                player.gold.cents(),
                player.faith.hundredths(),
                player.great_people_points.clone()
            ),
            pre_award
        );
    }
}

#[test]
fn bread_and_circuses_pressure_follows_the_queue_front() {
    for key in ["bread_and_circuses", "bread_and_circuses_coastal"] {
        let (mut sim, actor, city) = fixture(GameSpeed::Standard);
        let district = install_project_district(&mut sim, actor, city, key);
        let c = sim.game.cities.get_mut(city).unwrap();
        c.population = 5;
        let source = c.plot;
        let rival = sim.game.players.ids().find(|&id| id != actor).unwrap();
        sim.game.players.get_mut(actor).unwrap().met.insert(rival);
        sim.game.players.get_mut(rival).unwrap().met.insert(actor);
        let targets = [4, 9, 10].map(|distance| {
            let plot = sim
                .game
                .board
                .ids()
                .find(|&plot| sim.game.board.distance(source, plot) == Some(distance))
                .unwrap();
            sim.game.cities.insert(City {
                owner: rival,
                plot,
                population: 1,
                ..Default::default()
            })
        });
        let pressure = |sim: &Simulator, target| {
            diplomacy::citizen_pressure(&sim.rules, &sim.game, target)
                .get(&actor)
                .copied()
                .unwrap_or(0)
        };
        let order = Production::Project(key.into());
        let scout = Production::Unit("scout".into());
        select(&mut sim, actor, city, scout.clone());
        let base = [city, targets[0], targets[1], targets[2]].map(|target| pressure(&sim, target));
        assert_eq!(base[3], 0);

        sim.execute(
            actor,
            Command::EditProductionQueue {
                city,
                edit: QueueEdit::Append {
                    item: order.clone(),
                },
            },
        )
        .unwrap();
        assert_eq!(pressure(&sim, city), base[0]);
        sim.execute(
            actor,
            Command::EditProductionQueue {
                city,
                edit: QueueEdit::SwapActive { index: 0 },
            },
        )
        .unwrap();
        for ((target, attenuation), baseline) in [city, targets[0], targets[1], targets[2]]
            .into_iter()
            .zip([256, 153, 25, 0])
            .zip(base)
        {
            assert_eq!(pressure(&sim, target), baseline + 5 * attenuation);
        }

        production::add(&sim.rules, &mut sim.game, city, 123).unwrap();
        sim.game.districts.get_mut(district).unwrap().pillaged = true;
        assert_eq!(pressure(&sim, city), base[0] + 5 * 256);
        assert!(query::can_produce(&sim.rules, &sim.game, city, &order).is_err());
        production::add(&sim.rules, &mut sim.game, city, 60).unwrap();
        assert_eq!(production::progress(&sim.game, city), 183);
        sim.game.districts.get_mut(district).unwrap().pillaged = false;
        sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Placed;
        assert_eq!(pressure(&sim, city), base[0] + 5 * 256);
        sim.game.districts.get_mut(district).unwrap().construction = ConstructionStatus::Complete;
        select(&mut sim, actor, city, scout);
        assert_eq!(pressure(&sim, city), base[0]);
        assert_eq!(
            sim.game
                .cities
                .get(city)
                .unwrap()
                .production_bank
                .invested(&order),
            183
        );
    }
}

#[test]
fn bread_and_circuses_pressure_uses_the_order_at_the_other_owners_activation() {
    let (mut completing, actor, city) = fixture(GameSpeed::Marathon);
    let key = "bread_and_circuses";
    let project = Production::Project(key.into());
    install_project_district(&mut completing, actor, city, key);
    select(
        &mut completing,
        actor,
        city,
        Production::Unit("scout".into()),
    );
    completing.execute(actor, Command::EndTurn).unwrap();
    let neighbor = completing.game.active_player;
    completing
        .game
        .players
        .get_mut(actor)
        .unwrap()
        .met
        .insert(neighbor);
    completing
        .game
        .players
        .get_mut(neighbor)
        .unwrap()
        .met
        .insert(actor);
    let target = found_nearby_city(&mut completing, neighbor, city);
    select(
        &mut completing,
        neighbor,
        target,
        Production::Unit("scout".into()),
    );
    completing.execute(neighbor, Command::EndTurn).unwrap();
    end_free_cities_turn(&mut completing);

    let distance = completing
        .game
        .board
        .distance(
            completing.game.cities.get(city).unwrap().plot,
            completing.game.cities.get(target).unwrap().plot,
        )
        .unwrap();
    let source = completing.game.cities.get_mut(city).unwrap();
    source.set_loyalty(100);
    source.population = 30 / (10 - distance);
    let target_city = completing.game.cities.get_mut(target).unwrap();
    target_city.set_loyalty(70);
    target_city.population = 3;
    target_city.modifiers.push(c6_sim::modifier::Modifier {
        target: c6_sim::modifier::Target::City,
        condition: c6_sim::modifier::Condition::Always,
        effect: c6_sim::modifier::Effect::FlatYields(Yields {
            food: 1_200,
            ..Yields::ZERO
        }),
    });
    select(&mut completing, actor, city, project.clone());
    let cost = query::production_cost_in_city(&completing.rules, &completing.game, city, &project)
        .unwrap();
    production::add(&completing.rules, &mut completing.game, city, cost).unwrap();
    let mut repeating = Simulator {
        rules: completing.rules.clone(),
        game: completing.game.clone(),
    };
    repeating
        .execute(
            actor,
            Command::EditProductionQueue {
                city,
                edit: QueueEdit::Append {
                    item: project.clone(),
                },
            },
        )
        .unwrap();

    for sim in [&mut completing, &mut repeating] {
        sim.execute(actor, Command::EndTurn).unwrap();
        assert_eq!(
            sim.game.cities.get(city).unwrap().production,
            Some(project.clone())
        );
        sim.game.cities.get_mut(target).unwrap().set_loyalty(70);
        sim.execute(neighbor, Command::EndTurn).unwrap();
        end_free_cities_turn(sim);
        assert_eq!(sim.game.cities.get(target).unwrap().loyalty, 70);
    }
    assert_eq!(completing.game.cities.get(city).unwrap().production, None);
    assert_eq!(
        repeating.game.cities.get(city).unwrap().production,
        Some(project)
    );
    let without = diplomacy::loyalty_change(&completing.rules, &completing.game, target);
    let with = diplomacy::loyalty_change(&repeating.rules, &repeating.game, target);
    assert!(with < without);

    select(
        &mut completing,
        actor,
        city,
        Production::Unit("scout".into()),
    );
    let [without, with] = [completing, repeating].map(|mut sim| {
        let before = sim.game.cities.get(target).unwrap().loyalty_units();
        let forecast = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, target);
        sim.execute(actor, Command::EndTurn).unwrap();
        let loyalty = sim.game.cities.get(target).unwrap().loyalty_units();
        assert_eq!(loyalty, before + forecast.total_units());
        loyalty
    });
    assert!(with < without);
}

#[test]
fn bread_and_circuses_contributes_to_free_city_pressure() {
    let (mut sim, actor, city) = fixture(GameSpeed::Standard);
    let key = "bread_and_circuses_coastal";
    install_project_district(&mut sim, actor, city, key);
    let free_cities = free_cities(&sim.game);
    let plot = sim.game.cities.get(city).unwrap().plot;
    let nearby = sim
        .game
        .board
        .ids()
        .find(|&tile| sim.game.board.distance(plot, tile) == Some(5))
        .unwrap();
    let target = sim.game.cities.insert(City {
        owner: free_cities,
        plot: nearby,
        loyalty: 100,
        population: 1,
        ..Default::default()
    });
    sim.game
        .players
        .get_mut(free_cities)
        .unwrap()
        .cities
        .push(target);
    sim.game.board.get_mut(nearby).unwrap().city = Some(target);

    select(&mut sim, actor, city, Production::Project(key.into()));
    let pressure = diplomacy::citizen_pressure(&sim.rules, &sim.game, target)[&actor];
    assert_eq!(pressure, 384);
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, target);
    assert_eq!(
        sim.game.systems.diplomacy.free_city_pressure_units[&target][&actor],
        pressure
    );
}
