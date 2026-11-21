use c6_sim::{
    congress::{Enactment, Resolution, Side, Target},
    engine::{Command, Simulator, complete_city_production},
    ids::{CityId, DistrictId, PlayerId},
    model::{District, Production, Religion},
    production::{self, QueueEdit},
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
        .decision()
        .legal_commands
        .into_iter()
        .find(|command| matches!(command, Command::FoundCity { .. }))
        .unwrap();
    sim.execute(actor, founding).unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    let city = player.cities[0];
    (sim, actor, city)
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
        kind: def.district.clone().unwrap(),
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

#[test]
fn active_projects_earn_their_recurring_yield_once_per_turn() {
    let cases: [(&str, fn(i32) -> Yields, i32); 7] = [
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
        let city_yields = query::city_yields(&sim.rules, &sim.game, city);
        let rate = query::production_yield(&sim.rules, &sim.game, city, city_yields.production);
        assert!(rate > 0);
        let expected = currency(rate * percent / 100);
        assert_eq!(city_yields - base, expected, "{key}");
        sim.execute(actor, Command::EndTurn).unwrap();
        control.execute(actor, Command::EndTurn).unwrap();
        assert_eq!(production::progress(&sim.game, city), 725 + rate, "{key}");
        assert_eq!(
            sim.game.cities.get(city).unwrap().production.as_ref(),
            Some(&project)
        );
        let p = sim.game.players.get(actor).unwrap();
        let c = control.game.players.get(actor).unwrap();
        assert_eq!(p.gold - c.gold, expected.gold, "{key}");
        assert_eq!(p.faith - c.faith, expected.faith, "{key}");
        assert_eq!(
            p.research.invested("pottery") - c.research.invested("pottery"),
            expected.science,
            "{key}"
        );
        assert_eq!(
            p.civic_research.invested("code_of_laws") - c.civic_research.invested("code_of_laws"),
            expected.culture,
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
        assert_eq!(cost(&sim), 2_500 * speed / 100);
        install_project_district(&mut sim, actor, city, key);
        select(&mut sim, actor, city, item.clone());
        let opening_cost = cost(&sim);
        production::add(&sim.rules, &mut sim.game, city, opening_cost).unwrap();

        let player = sim.game.players.get_mut(actor).unwrap();
        player.civics.extend(sim.rules.civics.keys().cloned());
        player.civic_research.selected = None;
        assert_eq!(cost(&sim), 37_500 * speed / 100);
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
    let before_faith = sim.game.players.get(actor).unwrap().faith;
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
    assert_eq!(p.faith, before_faith);
    assert_eq!(p.civic_research.invested("code_of_laws"), 0);
    let c = sim.game.cities.get(city).unwrap();
    assert_eq!(c.completed_projects[key], 1);
    assert_eq!(c.production.as_ref(), Some(&item));
    assert_eq!(c.production_bank.overflow, 0);
    assert_eq!(production::progress(&sim.game, city), 123);
}

#[test]
fn waiting_and_pillaged_projects_preserve_work_without_yield() {
    let (mut sim, actor, city) = fixture(GameSpeed::Standard);
    let key = "holy_site_prayers";
    let district = install_project_district(&mut sim, actor, city, key);
    let item = Production::Project(key.into());
    select(&mut sim, actor, city, item.clone());
    production::add(&sim.rules, &mut sim.game, city, 123).unwrap();
    let waiting_item = Production::Unit("scout".into());
    select(&mut sim, actor, city, waiting_item.clone());
    let inactive_yields = query::city_yields(&sim.rules, &sim.game, city);
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append { item: item.clone() },
        },
    )
    .unwrap();
    assert_eq!(
        query::city_yields(&sim.rules, &sim.game, city),
        inactive_yields
    );
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: QueueEdit::SwapActive { index: 0 },
        },
    )
    .unwrap();
    assert!(query::city_yields(&sim.rules, &sim.game, city).faith > inactive_yields.faith);
    sim.game.districts.get_mut(district).unwrap().pillaged = true;
    let invalid_yield = query::city_yields(&sim.rules, &sim.game, city);
    assert!(invalid_yield.faith <= inactive_yields.faith);
    sim.execute(actor, Command::EndTurn).unwrap();
    let c = sim.game.cities.get(city).unwrap();
    assert_eq!(c.production.as_ref(), Some(&waiting_item));
    assert_eq!(c.production_bank.invested(&item), 123);
    assert_eq!(c.completed_projects.get(key), None);
}

#[test]
fn holy_site_prayers_sample_the_selected_order_after_turn_production() {
    let (mut sim, actor, city) = fixture(GameSpeed::Marathon);
    let key = "holy_site_prayers";
    let prayers = Production::Project(key.into());
    let scout = Production::Unit("scout".into());
    install_project_district(&mut sim, actor, city, key);
    select(&mut sim, actor, city, scout.clone());
    sim.execute(actor, Command::EndTurn).unwrap();

    let neighbor = sim.game.active_player;
    let command = sim
        .decision()
        .legal_commands
        .into_iter()
        .find(|command| matches!(command, Command::FoundCity { .. }))
        .unwrap();
    let Command::FoundCity { settler, .. } = command else {
        unreachable!();
    };
    let source_plot = sim.game.cities.get(city).unwrap().plot;
    // Place the test settler inside the normal passive pressure range.
    let nearby: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&plot| matches!(sim.game.board.distance(source_plot, plot), Some(4..=10)))
        .collect();
    let destination = nearby.into_iter().find(|&plot| {
        sim.game.units.get_mut(settler).unwrap().plot = plot;
        sim.validate(neighbor, &command).is_ok()
    });
    assert!(
        destination.is_some(),
        "no nearby city site for pressure test"
    );
    sim.execute(neighbor, command).unwrap();
    let player = sim.game.players.get_mut(neighbor).unwrap();
    player.research.selected = Some("pottery".into());
    player.civic_research.selected = Some("code_of_laws".into());
    let target = player.cities[0];
    select(&mut sim, neighbor, target, scout.clone());
    sim.execute(neighbor, Command::EndTurn).unwrap();

    let faith = sim.game.world.religions.insert(Religion {
        name: "Test Faith".into(),
        founder: actor,
        holy_city: Some(city),
        ..Default::default()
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

    completing.execute(actor, Command::EndTurn).unwrap();
    sim.execute(actor, Command::EndTurn).unwrap();
    let completed = completing.game.cities.get(city).unwrap();
    assert_eq!(completed.completed_projects[key], 1);
    assert_eq!(completed.production, None);
    assert_eq!(sim.game.cities.get(city).unwrap().production, Some(prayers));

    completing.execute(neighbor, Command::EndTurn).unwrap();
    sim.execute(neighbor, Command::EndTurn).unwrap();
    let pressure_at_target =
        |sim: &Simulator| sim.game.cities.get(target).unwrap().religious_pressure[&faith];
    assert_eq!(pressure_at_target(&completing), 8);
    assert_eq!(pressure_at_target(&sim), 16);
}
