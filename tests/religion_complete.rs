use c6_sim::model::{DistrictKind, WonderKind};
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    ids::*,
    model::*,
    religion::{self, Command, DecisionScope},
    setup::{GameConfig, new_game},
};
fn fixture() -> (c6_sim::rules::Ruleset, Game, CityId, CityId) {
    let mut r = stock_ruleset();
    religion::install_rules(&mut r);
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    let a = g.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: PlotId(10),
        population: 4,
        ..Default::default()
    });
    let b = g.cities.insert(City {
        owner: PlayerId(1),
        founder: PlayerId(1),
        plot: PlotId(11),
        population: 4,
        ..Default::default()
    });
    for (p, c) in [(PlayerId(0), a), (PlayerId(1), b)] {
        g.players.get_mut(p).unwrap().cities.push(c);
        g.players.get_mut(p).unwrap().faith = 100000.into();
        g.players
            .get_mut(p)
            .unwrap()
            .visible
            .extend([PlotId(10), PlotId(11)]);
        let d = g.districts.insert(District {
            city: c,
            kind: DistrictKind::HolySite,
            plot: g.cities.get(c).unwrap().plot,
            buildings: ["shrine".into(), "temple".into()].into(),
            ..Default::default()
        });
        g.cities.get_mut(c).unwrap().districts.push(d);
    }
    (r, g, a, b)
}
fn adjacent_only(game: &Game, target: PlotId, other: PlotId) -> PlotId {
    game.board
        .neighbors(target)
        .into_iter()
        .find(|&plot| {
            game.board
                .distance(plot, other)
                .is_some_and(|distance| distance > 1)
        })
        .unwrap()
}
fn add_unit(
    g: &mut Game,
    owner: PlayerId,
    plot: PlotId,
    kind: &str,
    religion: Option<ReligionId>,
    charges: u32,
) -> UnitId {
    let id = g.units.insert(Unit {
        owner,
        plot,
        kind: kind.into(),
        religion,
        charges,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(4),
        attacks_remaining: 1,
        religious_strength: 110,
        ..Default::default()
    });
    g.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn found(r: &c6_sim::rules::Ruleset, g: &mut Game, city: CityId) -> ReligionId {
    religion::apply(
        r,
        g,
        PlayerId(0),
        Command::SelectPantheon {
            belief: "god_of_the_sea".into(),
        },
    );
    let prophet = add_unit(
        g,
        PlayerId(0),
        g.cities.get(city).unwrap().plot,
        "great_prophet",
        None,
        0,
    );
    let cmd = Command::Found {
        prophet,
        city,
        name: "Chosen Faith".into(),
        additional_belief: "tithe".into(),
        follower: "choral_music".into(),
    };
    assert!(religion::validate(r, g, PlayerId(0), &cmd).is_ok());
    religion::apply(r, g, PlayerId(0), cmd);
    g.players.get(PlayerId(0)).unwrap().religion.unwrap()
}
#[test]
fn full_gathering_storm_catalog_and_remaining_belief_consumers() {
    let (r, mut g, a, _) = fixture();
    assert_eq!(religion::beliefs().len(), 59);
    assert!(religion::unsupported_beliefs().is_empty());
    for b in religion::beliefs() {
        assert!(r.beliefs.contains_key(b.key));
        if b.category == religion::Category::Pantheon {
            let mut candidate = g.clone();
            candidate.players.get_mut(PlayerId(0)).unwrap().capital = Some(a);
            assert!(
                religion::validate(
                    &r,
                    &candidate,
                    PlayerId(0),
                    &Command::SelectPantheon {
                        belief: b.key.into()
                    }
                )
                .is_ok(),
                "{}",
                b.key
            );
        }
    }
    g.players.get_mut(PlayerId(0)).unwrap().pantheon = Some("god_of_the_forge".into());
    use c6_sim::production_rules::{ProductionRuleSource, adapter::unit_production_breakdown};
    let forge = ProductionRuleSource::Pantheon("god_of_the_forge".into());
    let forge_percent = |unit| {
        unit_production_breakdown(&r, &g, a, unit, 100)
            .unwrap()
            .contributions
            .into_iter()
            .filter(|c| c.source == forge)
            .map(|c| c.percent)
            .sum::<i32>()
    };
    assert_eq!(forge_percent("warrior"), 25);
    assert_eq!(forge_percent("builder"), 0);
    g.players.get_mut(PlayerId(0)).unwrap().pantheon = Some("god_of_healing".into());
    g.board.get_mut(PlotId(10)).unwrap().district = Some(g.cities.get(a).unwrap().districts[0]);
    let u = add_unit(&mut g, PlayerId(0), PlotId(10), "warrior", None, 0);
    assert_eq!(religion::healing_bonus(&r, &g, g.units.get(u).unwrap()), 30);
    g.players.get_mut(PlayerId(0)).unwrap().pantheon = Some("initiation_rites".into());
    g.units.get_mut(u).unwrap().hp = 1;
    let faith = g.players.get(PlayerId(0)).unwrap().faith.hundredths();
    religion::on_barbarian_camp_cleared(&mut g, PlayerId(0), u);
    assert_eq!(g.units.get(u).unwrap().hp, 100);
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().faith.hundredths(),
        faith + 5000
    );
}
#[test]
fn apostle_promotion_offer_is_persistent_external_and_serialized() {
    use c6_sim::{Command as EngineCommand, Simulator, systems::SystemCommand};
    use std::sync::Arc;

    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    religion::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::Purchase {
            city: a,
            kind: "apostle".into(),
        },
    );
    let id = g
        .players
        .get(PlayerId(0))
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| g.units.get(*id).unwrap().kind == "apostle")
        .unwrap();
    assert!(g.units.get(id).unwrap().movement.is_empty());
    // This promotion fixture starts from the Apostle's next activation.
    g.units.get_mut(id).unwrap().movement = c6_sim::query::unit_stats(&r, &g, id).unwrap().movement;
    let choices = religion::promotion_choices(&g, id);
    assert_eq!(choices.len(), 3);
    let sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = serde_json::to_string(&sim.game).unwrap();
    let options = sim.player_view().unwrap().religion_unit_options(id);
    for promotion in &choices {
        let command = EngineCommand::System(SystemCommand::Religion(Command::Promote {
            apostle: id,
            promotion: promotion.clone(),
        }));
        assert!(
            options
                .iter()
                .any(|family| family.choices.contains(&command))
        );
    }
    assert_eq!(before, serde_json::to_string(&sim.game).unwrap());
    let mut loaded: Game = serde_json::from_str(&before).unwrap();
    assert_eq!(choices, religion::promotion_choices(&loaded, id));
    let chosen = choices[0].clone();
    let cmd = Command::Promote {
        apostle: id,
        promotion: chosen.clone(),
    };
    assert!(religion::validate(&sim.rules, &loaded, PlayerId(0), &cmd).is_ok());
    religion::apply(&sim.rules, &mut loaded, PlayerId(0), cmd);
    assert!(loaded.units.get(id).unwrap().promotions.contains(&chosen));
    assert_eq!(loaded.units.get(id).unwrap().religion, Some(faith));
    assert!(religion::promotion_choices(&loaded, id).is_empty());
    assert!(religion::purchase_cost(&sim.rules, &loaded, a, "apostle").unwrap() > 40000);
}
fn assert_apostle_rejection(
    sim: &mut c6_sim::Simulator,
    actor: PlayerId,
    command: Command,
    reason: &str,
) {
    use c6_sim::{Command as EngineCommand, engine::Error, systems::SystemCommand};

    let before = serde_json::to_vec(&sim.game).unwrap();
    let checked = EngineCommand::System(SystemCommand::Religion(command.clone()));
    assert!(matches!(sim.validate(actor, &checked), Err(Error::Invalid(error)) if error == reason));
    assert!(matches!(sim.execute(actor, checked), Err(Error::Invalid(error)) if error == reason));
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
    assert_eq!(
        religion::apply(&sim.rules, &mut sim.game, actor, command),
        [format!("rejected religion command: {reason}")]
    );
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
}

#[test]
fn checked_apostle_promotion_consumes_the_offer_and_draws_extras_once() {
    use c6_sim::{Command as EngineCommand, Simulator, systems::SystemCommand};
    use std::sync::Arc;

    let (rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    let faith = found(&rules, &mut game, city);
    let apostle = add_unit(&mut game, actor, PlotId(10), "apostle", Some(faith), 3);
    let state = &mut game.systems.religion;
    state
        .promotion_choices
        .insert(apostle, vec!["orator".into(), "martyr".into()]);
    state.extra_promotions.insert(apostle, 1);
    state
        .promotion_cycle
        .insert(actor, ["martyr".into(), "debater".into()].into());
    let command = |promotion: &str| Command::Promote {
        apostle,
        promotion: promotion.into(),
    };

    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let mut expected_rng = sim.game.rng.clone();
    let mut pool: Vec<_> = religion::apostle_promotions()
        .into_iter()
        .filter(|key| !matches!(*key, "orator" | "martyr" | "debater"))
        .collect();
    let expected_choices: Vec<_> = (0..3)
        .map(|_| {
            let draw = expected_rng.gameplay.below(pool.len() as u32).unwrap();
            pool.remove(draw as usize)
        })
        .collect();

    let selection = EngineCommand::System(SystemCommand::Religion(command("orator")));
    let before = serde_json::to_vec(&sim.game).unwrap();
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&selection)
    );
    sim.validate(actor, &selection).unwrap();
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
    let unavailable = "available apostle promotion required";
    assert_apostle_rejection(&mut sim, actor, command("debater"), unavailable);

    let mut replay = Simulator {
        rules: Arc::clone(&sim.rules),
        game: serde_json::from_slice(&before).unwrap(),
    };
    let report = sim.execute(actor, selection.clone()).unwrap();
    assert!(report.events.contains(&"religion command completed".into()));
    replay.execute(actor, selection).unwrap();
    assert_eq!(
        serde_json::to_vec(&sim.game).unwrap(),
        serde_json::to_vec(&replay.game).unwrap()
    );
    assert_eq!(sim.game.rng, expected_rng);
    let promoted = sim.game.units.get(apostle).unwrap();
    assert!(promoted.promotions.contains("orator"));
    assert_eq!(promoted.charges, 5);
    assert!(promoted.movement.is_empty());
    assert_eq!(promoted.activity, UnitActivity::Active);
    assert!(sim.game.systems.religion.promotion_cycle[&actor].contains("orator"));
    assert_eq!(sim.game.systems.religion.extra_promotions[&apostle], 0);
    assert_eq!(
        religion::promotion_choices(&sim.game, apostle),
        expected_choices
    );

    sim.game.units.get_mut(apostle).unwrap().movement = c6_sim::MovementPoints::from_whole(2);
    assert_apostle_rejection(&mut sim, actor, command("martyr"), unavailable);
}

#[test]
fn translators_proselytizers_and_indulgence_rewards_are_atomic() {
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    let rival = g.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Rival".into(),
        beliefs: Default::default(),
        holy_city: Some(b),
    });
    g.cities
        .get_mut(b)
        .unwrap()
        .religious_pressure
        .insert(rival, 1001);
    religion::recompute_followers(g.cities.get_mut(b).unwrap());
    let plot = adjacent_only(&g, PlotId(11), PlotId(10));
    let id = add_unit(&mut g, PlayerId(0), plot, "apostle", Some(faith), 3);
    g.units.get_mut(id).unwrap().promotions.extend([
        "translator".into(),
        "proselytizer".into(),
        "indulgence_vendor".into(),
    ]);
    g.cities.get_mut(b).unwrap().population = 3;
    let gold = g.players.get(PlayerId(0)).unwrap().gold.cents();
    religion::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::Spread { unit: id, city: b },
    );
    assert_eq!(g.cities.get(b).unwrap().religious_pressure[&rival], 250);
    assert_eq!(
        g.cities.get(b).unwrap().religious_pressure_subunits[&rival],
        64
    );
    assert_eq!(g.cities.get(b).unwrap().religious_pressure[&faith], 660);
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().gold.cents(),
        gold + 10000
    );
    let before = serde_json::to_string(&g).unwrap();
    let restored: Game = serde_json::from_str(&before).unwrap();
    assert_eq!(
        restored.cities.get(b).unwrap().religious_pressure_subunits[&rival],
        64
    );
    religion::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::Spread { unit: id, city: b },
    );
    assert_eq!(before, serde_json::to_string(&g).unwrap());
}

#[test]
fn stock_active_spread_subtracts_damage_and_ignores_game_speed() {
    use c6_sim::setup::GameSpeed;

    let (rules, mut game, home, foreign) = fixture();
    let actor = PlayerId(0);
    let faith = found(&rules, &mut game, home);
    let home_plot = game.cities.get(home).unwrap().plot;
    let foreign_plot = game.cities.get(foreign).unwrap().plot;
    for (kind, strength, target, hp, translator, expected) in [
        ("missionary", 100, foreign, 100, false, 200),
        ("missionary", 100, foreign, 63, false, 163),
        ("apostle", 110, foreign, 1, false, 121),
        ("apostle", 110, foreign, 63, true, 549),
        ("apostle", 110, home, 63, true, 183),
    ] {
        for speed in [GameSpeed::Online, GameSpeed::Marathon] {
            let mut game = game.clone();
            game.systems.environment.speed_percent = speed.percent();
            let (target_plot, other_plot) = if target == home {
                (home_plot, foreign_plot)
            } else {
                (foreign_plot, home_plot)
            };
            let plot = adjacent_only(&game, target_plot, other_plot);
            let id = add_unit(&mut game, actor, plot, kind, Some(faith), 2);
            let unit = game.units.get_mut(id).unwrap();
            unit.religious_strength = strength;
            unit.hp = hp;
            if translator {
                unit.promotions.insert("translator".into());
            }
            let command = Command::Spread {
                unit: id,
                city: target,
            };
            let before = game
                .cities
                .get(target)
                .unwrap()
                .religious_pressure
                .get(&faith)
                .copied()
                .unwrap_or(0);
            let rng = game.rng.clone();
            assert!(religion::validate(&rules, &game, actor, &command).is_ok());
            religion::apply(&rules, &mut game, actor, command);
            assert_eq!(
                game.cities.get(target).unwrap().religious_pressure[&faith] - before,
                expected
            );
            let unit = game.units.get(id).unwrap();
            assert_eq!(unit.charges, 1);
            assert!(unit.movement.is_empty());
            assert_eq!(game.rng, rng);
        }
    }
}

#[test]
fn stock_followers_use_truncated_pressure_per_follower_and_allow_exact_half() {
    let (rules, mut game, _, target) = fixture();
    let actor = PlayerId(0);
    let [first, second] = [actor, PlayerId(1)].map(|founder| {
        game.world.religions.insert(Religion {
            founder,
            ..Default::default()
        })
    });
    let city = game.cities.get_mut(target).unwrap();
    city.population = 9;
    city.religious_pressure = [(first, 20), (second, 7)].into();
    city.religious_pressure_order = vec![first, second];
    game.systems.religion.secular_pressure.insert(target, 75);
    religion::add_pressure(&mut game, target, first, 0);
    let city = game.cities.get(target).unwrap();
    assert_eq!(city.religion_followers, [(first, 2), (second, 0)].into());
    assert_eq!(religion::majority(city), None);

    let city = game.cities.get_mut(target).unwrap();
    city.population = 4;
    city.religious_pressure = [(first, 100)].into();
    game.systems.religion.population.insert(target, 4);
    game.systems.religion.secular_pressure.insert(target, 99);
    religion::add_pressure(&mut game, target, first, 0);
    let city = game.cities.get(target).unwrap();
    assert_eq!(city.religion_followers[&first], 2);
    assert_eq!(religion::majority(city), Some(first));

    let mut authored = game.clone();
    authored.cities.get_mut(target).unwrap().religion_status = None;
    religion::on_population_changed(&mut authored, target, 4);
    let city = authored.cities.get(target).unwrap();
    assert_eq!(city.religion_followers[&first], 2);
    assert_eq!(religion::majority(city), None);
    assert!(religion::validate_state(&rules, &game).is_ok());
}

#[test]
fn stock_city_founding_initializes_secular_pressure_for_starting_population() {
    use c6_sim::setup::GameSpeed;

    let (_, mut game, _, city) = fixture();
    game.systems.environment.speed_percent = GameSpeed::Online.percent();
    religion::on_city_founded(&mut game, city);
    assert_eq!(game.systems.religion.population[&city], 4);
    assert_eq!(game.systems.religion.secular_pressure[&city], 200);
    let state = game.cities.get(city).unwrap();
    assert_eq!(religion::majority(state), None);
    assert!(state.religion_followers.is_empty());
    assert!(state.religious_pressure.is_empty());
}

#[test]
fn stock_population_changes_add_pressure_to_the_previous_majority_bucket() {
    use c6_sim::setup::GameSpeed;

    let (_, mut game, _, city) = fixture();
    game.systems.environment.speed_percent = GameSpeed::Epic.percent();
    let religion = game.world.religions.insert(Religion::default());
    game.systems.religion.secular_pressure.insert(city, 100);
    religion::add_pressure(&mut game, city, religion, 50);
    let state = game.cities.get_mut(city).unwrap();
    state.population = 6;
    assert_eq!(religion::majority(state), None);
    religion::on_population_changed(&mut game, city, 4);
    assert_eq!(game.systems.religion.secular_pressure[&city], 200);

    religion::add_pressure(&mut game, city, religion, 400);
    let state = game.cities.get_mut(city).unwrap();
    assert_eq!(religion::majority(state), Some(religion));
    state.religious_pressure_subunits.insert(religion, 17);
    state.population = 7;
    religion::on_population_changed(&mut game, city, 6);
    let state = game.cities.get_mut(city).unwrap();
    assert_eq!(state.religious_pressure[&religion], 500);
    assert_eq!(state.religious_pressure_subunits[&religion], 17);
    assert_eq!(state.religion_followers[&religion], 5);
    assert_eq!(game.systems.religion.secular_pressure[&city], 200);

    game.cities.get_mut(city).unwrap().population = 3;
    religion::on_population_changed(&mut game, city, 7);
    let state = game.cities.get(city).unwrap();
    assert_eq!(state.religious_pressure[&religion], 500);
    assert_eq!(state.religious_pressure_subunits[&religion], 17);
    assert_eq!(state.religion_followers[&religion], 2);
    assert_eq!(game.systems.religion.secular_pressure[&city], 200);
    assert_eq!(game.systems.religion.population[&city], 3);

    game.cities
        .get_mut(city)
        .unwrap()
        .religious_pressure
        .insert(religion, 1);
    let before = serde_json::to_value(&game).unwrap();
    religion::on_population_changed(&mut game, city, 3);
    assert_eq!(serde_json::to_value(&game).unwrap(), before);
}

#[test]
fn stock_partial_eviction_keeps_a_live_bucket_that_rounds_to_zero() {
    let (rules, mut game, home, target) = fixture();
    let actor = PlayerId(0);
    let faith = found(&rules, &mut game, home);
    let rival = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        ..Default::default()
    });
    let city = game.cities.get_mut(target).unwrap();
    city.religious_pressure.insert(rival, 0);
    city.religious_pressure_subunits.insert(rival, 1);
    city.religion_status = Some(CityReligionStatus {
        majority: None,
        initiated: [rival].into(),
        ..CityReligionStatus::default()
    });
    let plot = adjacent_only(&game, PlotId(11), PlotId(10));
    let unit = add_unit(&mut game, actor, plot, "missionary", Some(faith), 1);
    religion::apply(
        &rules,
        &mut game,
        actor,
        Command::Spread { unit, city: target },
    );
    let city = game.cities.get(target).unwrap();
    assert_eq!(city.religious_pressure[&rival], 0);
    assert!(!city.religious_pressure_subunits.contains_key(&rival));
    assert_eq!(city.religious_pressure_order, [rival, faith]);
    assert!(
        city.religion_status
            .as_ref()
            .unwrap()
            .initiated
            .contains(&rival)
    );
    assert!(!game.units.contains(unit));
}
#[test]
fn secular_pressure_births_deaths_trade_and_holy_city_sources() {
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    g.cities.get_mut(b).unwrap().religious_pressure.clear();
    g.cities.get_mut(b).unwrap().religion_followers.clear();
    g.cities.get_mut(a).unwrap().population += 1;
    religion::on_population_changed(&mut g, a, 4);
    let secular = g.systems.religion.secular_pressure[&a];
    let before = g.cities.get(a).unwrap().religious_pressure[&faith];
    g.cities.get_mut(a).unwrap().population -= 1;
    religion::on_population_changed(&mut g, a, 5);
    assert_eq!(g.systems.religion.secular_pressure[&a], secular);
    assert_eq!(g.cities.get(a).unwrap().religious_pressure[&faith], before);
    let without = g.clone();
    let trader = add_unit(&mut g, PlayerId(0), PlotId(10), "trader", None, 0);
    g.trade_routes.insert(TradeRoute {
        path_domains: Vec::new(),
        owner: PlayerId(0),
        origin: a,
        destination: b,
        trader,
        path: vec![PlotId(10), PlotId(11)],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    });
    let pressure_at_destination = |mut game: Game| {
        religion::on_player_turn(&r, &mut game, PlayerId(0));
        game.cities.get(b).unwrap().religious_pressure[&faith]
    };
    assert_eq!(pressure_at_destination(without), 4);
    assert_eq!(pressure_at_destination(g.clone()), 5);

    let (owner, foreign) = (PlayerId(0), PlayerId(1));
    let mut at_war = g.clone();
    at_war.diplomacy.relation_mut(owner, foreign).at_war = true;
    assert_eq!(pressure_at_destination(at_war), 4);

    use c6_sim::congress::{Enactment, Resolution, Side, Target};
    let mut embargoed = g.clone();
    embargoed.systems.congress.active.push(Enactment {
        resolution: Resolution::TradePolicy,
        side: Side::B,
        target: Target::Player(foreign),
        expires: g.turn + 1,
    });
    assert_eq!(pressure_at_destination(embargoed), 4);

    g.units.remove(trader).unwrap();
    g.players
        .get_mut(owner)
        .unwrap()
        .units
        .retain(|id| *id != trader);
    assert_eq!(pressure_at_destination(g.clone()), 4);
    c6_sim::trade::on_player_turn(&r, &mut g, owner);
    assert!(g.trade_routes.is_empty());
    assert!(!g.units.contains(trader));
}
#[test]
fn holy_cities_and_jerusalem_use_a_single_passive_base_rate() {
    use c6_sim::diplomacy::{CityState, CityStateCategory, CityStateIdentity};

    let (rules, mut game, source, target) = fixture();
    let faith = found(&rules, &mut game, source);
    let owner = game.cities.get(source).unwrap().owner;
    let site = game.cities.get(source).unwrap().districts[0];
    let pressure_at_target = |mut game: Game| {
        religion::on_player_turn(&rules, &mut game, PlayerId(0));
        game.cities.get(target).unwrap().religious_pressure[&faith]
    };

    assert_eq!(pressure_at_target(game.clone()), 4);
    game.districts.get_mut(site).unwrap().pillaged = true;
    assert_eq!(pressure_at_target(game.clone()), 4);

    game.world.religions.get_mut(faith).unwrap().holy_city = None;
    assert_eq!(pressure_at_target(game.clone()), 2);
    let mut stonehenge = game.clone();
    stonehenge.cities.get_mut(source).unwrap().districts.clear();
    assert_eq!(pressure_at_target(stonehenge.clone()), 1);
    stonehenge
        .world
        .wonders
        .insert(WonderKind::Stonehenge, source);
    assert_eq!(pressure_at_target(stonehenge), 2);

    game.districts.get_mut(site).unwrap().pillaged = false;
    assert_eq!(pressure_at_target(game.clone()), 2);

    let jerusalem = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    game.systems.diplomacy.city_states.insert(
        jerusalem,
        CityState {
            identity: CityStateIdentity::Jerusalem,
            category: CityStateCategory::Religious,
            quests: Default::default(),
        },
    );
    game.players
        .get_mut(owner)
        .unwrap()
        .envoys
        .insert(jerusalem, 3);
    assert_eq!(pressure_at_target(game.clone()), 4);
    game.districts.get_mut(site).unwrap().pillaged = true;
    assert_eq!(pressure_at_target(game), 4);
}
#[test]
fn remaining_enhancer_follower_and_founder_beliefs_have_effects() {
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    g.world.religions.get_mut(faith).unwrap().beliefs.extend([
        "warrior_monks".into(),
        "religious_colonization".into(),
        "papal_primacy".into(),
        "missionary_zeal".into(),
        "crusade".into(),
        "holy_waters".into(),
    ]);
    g.board.get_mut(PlotId(10)).unwrap().district = Some(g.cities.get(a).unwrap().districts[0]);
    let id = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    assert!(religion::movement_ignores_terrain(
        &g,
        g.units.get(id).unwrap()
    ));
    assert_eq!(
        religion::healing_bonus(&r, &g, g.units.get(id).unwrap()),
        10
    );
    assert!(religion::purchase_allowed(&r, &g, PlayerId(0), a, "warrior_monk").is_ok());
    religion::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::Purchase {
            city: a,
            kind: "warrior_monk".into(),
        },
    );
    assert!(
        g.units
            .iter()
            .any(|(_, u)| u.kind == "warrior_monk" && u.religion == Some(faith))
    );
    religion::force_majority(&mut g, b, faith);
    let foreign_center = g.cities.get(b).unwrap().plot;
    g.cities
        .get_mut(b)
        .unwrap()
        .territory
        .insert(foreign_center);
    g.board.get_mut(foreign_center).unwrap().owner = Some(PlayerId(1));
    let military = add_unit(&mut g, PlayerId(0), foreign_center, "warrior", None, 0);
    assert_eq!(
        religion::military_strength_bonus(&r, &g, g.units.get(military).unwrap()),
        10
    );
    let c = g.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: PlotId(12),
        population: 1,
        ..Default::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().cities.push(c);
    religion::on_city_founded(&mut g, c);
    assert_eq!(religion::majority(g.cities.get(c).unwrap()), Some(faith));
    assert_eq!(religion::loyalty_bonus(&g, a), 3);
}
#[test]
fn territorial_beliefs_follow_the_current_city_assignment_owner_and_majority() {
    let (rules, mut game, home, foreign) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let faith = found(&rules, &mut game, home);
    game.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("crusade".into());
    religion::force_majority(&mut game, foreign, faith);
    let foreign_center = game.cities.get(foreign).unwrap().plot;
    let plot = game
        .board
        .neighbors(foreign_center)
        .into_iter()
        .find(|&plot| plot != game.cities.get(home).unwrap().plot)
        .unwrap();
    let warrior = add_unit(&mut game, actor, plot, "warrior", None, 0);
    let bonus = |game: &Game| {
        religion::military_strength_bonus(&rules, game, game.units.get(warrior).unwrap())
    };

    game.board.get_mut(plot).unwrap().owner = None;
    assert_eq!(bonus(&game), 0, "unclaimed tile inside the old radius");
    game.board.get_mut(plot).unwrap().owner = Some(rival);
    assert_eq!(bonus(&game), 0, "ownership alone does not assign a city");

    let unconverted = game.cities.insert(City {
        owner: rival,
        founder: rival,
        population: 4,
        territory: [plot].into(),
        ..Default::default()
    });
    game.players
        .get_mut(rival)
        .unwrap()
        .cities
        .push(unconverted);
    assert_eq!(bonus(&game), 0, "nearby converted city has no effect");

    let district = game.districts.insert(District {
        city: unconverted,
        plot,
        kind: DistrictKind::HolySite,
        ..Default::default()
    });
    game.board.get_mut(plot).unwrap().district = Some(district);
    game.cities.get_mut(foreign).unwrap().territory.insert(plot);
    assert_eq!(
        bonus(&game),
        0,
        "the district link resolves overlapping claims"
    );

    game.board.get_mut(plot).unwrap().district = None;
    game.districts.remove(district);
    game.cities
        .get_mut(unconverted)
        .unwrap()
        .territory
        .remove(&plot);
    assert_eq!(bonus(&game), 10);

    let apostle = add_unit(&mut game, actor, plot, "apostle", Some(faith), 3);
    assert_eq!(
        religion::military_strength_bonus(&rules, &game, game.units.get(apostle).unwrap()),
        0
    );
    let city = game.cities.get_mut(foreign).unwrap();
    city.religious_pressure.insert(faith, 150);
    religion::recompute_followers(city);
    assert_eq!(bonus(&game), 0, "secular pressure wins at equal followers");
    let city = game.cities.get_mut(foreign).unwrap();
    city.religious_pressure.insert(faith, 350);
    religion::recompute_followers(city);
    assert_eq!(bonus(&game), 10);

    let set_enhancer = |game: &mut Game, previous: &str, next: &str| {
        let beliefs = &mut game.world.religions.get_mut(faith).unwrap().beliefs;
        beliefs.remove(previous);
        beliefs.insert(next.into());
    };
    set_enhancer(&mut game, "crusade", "defender_of_the_faith");
    assert_eq!(
        bonus(&game),
        0,
        "a foreign rival's city is outside friendly territory"
    );
    let alliance = c6_sim::diplomacy::Alliance {
        a: actor,
        b: rival,
        kind: c6_sim::diplomacy::AllianceKind::Military,
        experience: 0,
        until: game.turn + 1,
        boost_elapsed: 0,
    };
    game.systems
        .diplomacy
        .alliances
        .insert(Diplomacy::key(actor, rival), alliance);
    assert_eq!(bonus(&game), 5, "an ally's converted city is friendly");
    game.turn += 1;
    assert_eq!(bonus(&game), 0, "the alliance is no longer active");
    set_enhancer(&mut game, "defender_of_the_faith", "crusade");

    c6_sim::engine::transfer_city(&rules, &mut game, foreign, actor).unwrap();
    assert_eq!(bonus(&game), 0, "Crusade ends when the city changes hands");
    set_enhancer(&mut game, "crusade", "defender_of_the_faith");
    assert_eq!(bonus(&game), 5, "the city is now friendly");
}

#[test]
fn territorial_beliefs_apply_once_to_ranged_attack_and_defense() {
    use c6_sim::{
        engine::{AttackMode, AttackTarget, Command as EngineCommand, Simulator},
        tactics::combat_damage,
    };
    use std::sync::Arc;

    let (mut rules, mut game, home, foreign) = fixture();
    for civilization in rules.civilizations.values_mut() {
        civilization.abilities.clear();
    }
    for leader in rules.leaders.values_mut() {
        leader.abilities.clear();
    }
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    game.units = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
    }
    game.diplomacy.relation_mut(actor, rival).at_war = true;
    let target_plot = game.cities.get(foreign).unwrap().plot;
    let origin = game
        .board
        .neighbors(target_plot)
        .into_iter()
        .find(|&plot| plot != game.cities.get(home).unwrap().plot)
        .unwrap();
    for plot in [origin, target_plot] {
        *game.board.get_mut(plot).unwrap() = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    game.board.get_mut(target_plot).unwrap().owner = Some(rival);
    game.cities
        .get_mut(foreign)
        .unwrap()
        .territory
        .insert(target_plot);
    game.players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(target_plot);

    let attacker = add_unit(&mut game, actor, origin, "archer", None, 0);
    let defender = add_unit(&mut game, rival, target_plot, "warrior", None, 0);
    let command = EngineCommand::Attack {
        mode: AttackMode::Ranged,
        attacker,
        target: AttackTarget::Unit(defender),
    };
    let rules = Arc::new(rules);
    let damage = |game: Game| {
        let mut sim = Simulator {
            rules: rules.clone(),
            game,
        };
        sim.execute(actor, command.clone()).unwrap();
        100 - sim.game.units.get(defender).unwrap().hp
    };
    let roll = 24 + game.rng.gameplay.clone().below(12).unwrap();
    let baseline = rules.units["archer"].ranged - rules.units["warrior"].melee;
    assert_eq!(damage(game.clone()), combat_damage(baseline, roll));

    let crusade = found(&rules, &mut game, home);
    game.world
        .religions
        .get_mut(crusade)
        .unwrap()
        .beliefs
        .insert("crusade".into());
    religion::force_majority(&mut game, foreign, crusade);
    assert_eq!(
        damage(game.clone()),
        combat_damage(baseline, roll),
        "the attacker remains outside the converted border"
    );
    let mut crusading = game.clone();
    crusading.board.get_mut(origin).unwrap().owner = Some(rival);
    crusading
        .cities
        .get_mut(foreign)
        .unwrap()
        .territory
        .insert(origin);
    assert_eq!(damage(crusading), combat_damage(baseline + 10, roll));

    let defender_faith = game.world.religions.insert(Religion {
        founder: rival,
        beliefs: ["defender_of_the_faith".into()].into(),
        ..Default::default()
    });
    game.players.get_mut(rival).unwrap().religion = Some(defender_faith);
    religion::force_majority(&mut game, foreign, defender_faith);
    assert_eq!(damage(game), combat_damage(baseline - 5, roll));
}

#[test]
fn player_view_redacts_foreign_city_pressure_and_promotion_offers() {
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    let foreign_city = g.cities.get_mut(b).unwrap();
    foreign_city.religious_pressure.insert(faith, 1000);
    religion::recompute_followers(foreign_city);
    let own = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    g.units
        .get_mut(own)
        .unwrap()
        .promotions
        .insert("martyr".into());
    g.systems.religion.promotion_choices.insert(
        own,
        vec!["orator".into(), "martyr".into(), "debater".into()],
    );
    let enemy = add_unit(&mut g, PlayerId(1), PlotId(11), "apostle", Some(faith), 3);
    g.systems
        .religion
        .promotion_choices
        .insert(enemy, vec!["debater".into()]);
    let mut sim = c6_sim::Simulator {
        rules: std::sync::Arc::new(r),
        game: g,
    };
    let view = sim.player_view().unwrap();
    assert!(view.own_city_religious_pressure(b).is_none());
    assert_eq!(view.known_city_majority(b), Some(Some(faith)));
    assert_eq!(
        view.pending_apostle_promotion_choices(own)
            .collect::<Vec<_>>(),
        ["orator", "debater"]
    );
    assert!(
        view.pending_apostle_promotion_choices(enemy)
            .next()
            .is_none()
    );
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .remove(&PlotId(11));
    assert_eq!(sim.player_view().unwrap().known_city_majority(b), None);
}
#[test]
fn every_current_belief_category_is_selectable_through_its_actual_decision() {
    for choice in religion::beliefs()
        .into_iter()
        .filter(|b| b.category != religion::Category::Pantheon)
    {
        let (r, mut g, a, _) = fixture();
        match choice.category {
            religion::Category::Founder | religion::Category::Follower => {
                religion::apply(
                    &r,
                    &mut g,
                    PlayerId(0),
                    Command::SelectPantheon {
                        belief: "god_of_the_sea".into(),
                    },
                );
                let prophet = add_unit(&mut g, PlayerId(0), PlotId(10), "great_prophet", None, 0);
                let cmd = Command::Found {
                    prophet,
                    city: a,
                    name: "Test".into(),
                    additional_belief: if choice.category == religion::Category::Founder {
                        choice.key.into()
                    } else {
                        "tithe".into()
                    },
                    follower: if choice.category == religion::Category::Follower {
                        choice.key.into()
                    } else {
                        "choral_music".into()
                    },
                };
                assert!(
                    religion::validate(&r, &g, PlayerId(0), &cmd).is_ok(),
                    "{}",
                    choice.key
                );
                religion::apply(&r, &mut g, PlayerId(0), cmd);
            }
            religion::Category::Worship | religion::Category::Enhancer => {
                let faith = found(&r, &mut g, a);
                let apostle = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
                let cmd = Command::Evangelize {
                    apostle,
                    belief: choice.key.into(),
                };
                assert!(
                    religion::validate(&r, &g, PlayerId(0), &cmd).is_ok(),
                    "{}",
                    choice.key
                );
                religion::apply(&r, &mut g, PlayerId(0), cmd);
                assert!(!g.units.contains(apostle));
            }
            _ => unreachable!(),
        }
        let faith = g.players.get(PlayerId(0)).unwrap().religion.unwrap();
        assert!(
            g.world
                .religions
                .get(faith)
                .unwrap()
                .beliefs
                .contains(choice.key)
        );
    }
}
#[test]
fn martyr_combat_creates_relic_and_condemnation_does_not() {
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    let rival = g.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Rival".into(),
        holy_city: Some(b),
        ..Default::default()
    });
    let attacker = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    let defender = add_unit(&mut g, PlayerId(1), PlotId(11), "apostle", Some(rival), 3);
    g.units.get_mut(defender).unwrap().hp = 1;
    g.units
        .get_mut(defender)
        .unwrap()
        .promotions
        .insert("martyr".into());
    let before = g.systems.culture.works.len();
    let cmd = Command::TheologicalCombat { attacker, defender };
    assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_ok());
    religion::apply(&r, &mut g, PlayerId(0), cmd);
    assert!(!g.units.contains(defender));
    assert_eq!(g.systems.culture.works.len(), before + 1);
    let doomed = add_unit(&mut g, PlayerId(1), PlotId(11), "apostle", Some(rival), 3);
    g.units
        .get_mut(doomed)
        .unwrap()
        .promotions
        .insert("martyr".into());
    let military = add_unit(&mut g, PlayerId(0), PlotId(11), "warrior", None, 0);
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    let cmd = Command::Condemn {
        military,
        religious: doomed,
    };
    assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_ok());
    religion::apply(&r, &mut g, PlayerId(0), cmd);
    assert!(!g.units.contains(doomed));
    assert_eq!(g.systems.culture.works.len(), before + 1);
}
#[test]
fn pilgrim_chaplain_and_heathen_conversion_have_live_effects() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let apostle = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    g.units.get_mut(apostle).unwrap().promotions.extend([
        "pilgrim".into(),
        "chaplain".into(),
        "heathen_conversion".into(),
    ]);
    g.board.get_mut(PlotId(11)).unwrap().wonder = Some(WonderKind::Oracle);
    religion::on_unit_moved(&r, &mut g);
    assert_eq!(g.units.get(apostle).unwrap().charges, 6);
    religion::on_unit_moved(&r, &mut g);
    assert_eq!(g.units.get(apostle).unwrap().charges, 6);
    let warrior = add_unit(&mut g, PlayerId(0), PlotId(11), "warrior", None, 0);
    assert_eq!(
        religion::healing_bonus(&r, &g, g.units.get(warrior).unwrap()),
        20
    );
    assert_eq!(
        religion::healing_bonus(&r, &g, g.units.get(apostle).unwrap()),
        0
    );
    let barb = g.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        ..Default::default()
    });
    let convert = add_unit(&mut g, barb, PlotId(11), "warrior", None, 0);
    let cmd = Command::ConvertBarbarians { apostle };
    assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_ok());
    religion::apply(&r, &mut g, PlayerId(0), cmd);
    assert_eq!(g.units.get(convert).unwrap().owner, PlayerId(0));
    assert!(!g.players.get(barb).unwrap().units.contains(&convert));
    assert_eq!(g.units.get(apostle).unwrap().charges, 5);
}
#[test]
fn checked_heathen_conversion_transfers_only_visible_targets_and_pays_once() {
    use c6_sim::{
        Command as EngineCommand, Simulator, action_space::Availability, systems::SystemCommand,
        visibility::unit_visible,
    };
    use std::sync::Arc;

    let (rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    let faith = found(&rules, &mut game, city);
    let start = PlotId(10);
    let visible = PlotId(11);
    assert_eq!(game.board.distance(start, visible), Some(1));
    let hidden = game
        .board
        .neighbors(start)
        .into_iter()
        .find(|plot| *plot != visible)
        .unwrap();
    let distant = game
        .board
        .ids()
        .find(|&plot| game.board.distance(start, plot) == Some(2))
        .unwrap();
    game.players.get_mut(actor).unwrap().visible = [start, visible, distant].into();

    let apostle = add_unit(&mut game, actor, start, "apostle", Some(faith), 1);
    game.units
        .get_mut(apostle)
        .unwrap()
        .promotions
        .insert("heathen_conversion".into());
    game.systems
        .religion
        .promotion_choices
        .insert(apostle, vec!["orator".into()]);
    let barbarian = game.players.insert(Player {
        kind: PlayerKind::Barbarian,
        alive: true,
        ..Default::default()
    });
    let concealed_spy = add_unit(&mut game, barbarian, visible, "spy", None, 0);
    let unseen = add_unit(&mut game, barbarian, hidden, "warrior", None, 0);
    let out_of_range = add_unit(&mut game, barbarian, distant, "warrior", None, 0);
    let command = Command::ConvertBarbarians { apostle };
    let order = EngineCommand::System(SystemCommand::Religion(command.clone()));

    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let availability = |sim: &Simulator| {
        sim.player_view()
            .unwrap()
            .religion_unit_options(apostle)
            .into_iter()
            .find(|family| family.choices.contains(&order))
            .map(|family| family.availability)
    };
    assert_eq!(availability(&sim), None);
    assert_apostle_rejection(
        &mut sim,
        actor,
        command.clone(),
        "adjacent visible barbarian and Heathen Conversion charge required",
    );

    let first = add_unit(&mut sim.game, barbarian, start, "warrior", None, 0);
    let second = add_unit(&mut sim.game, barbarian, visible, "archer", None, 0);
    let mut unsupported = Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    };
    add_unit(
        &mut unsupported.game,
        barbarian,
        visible,
        "archaeologist",
        None,
        0,
    );
    assert_apostle_rejection(
        &mut unsupported,
        actor,
        command.clone(),
        "exceptional archaeologist ownership transfer unsupported",
    );

    assert_eq!(availability(&sim), Some(Availability::Known));
    assert!(sim.player_view().unwrap().allows(&order).unwrap());

    let mut standalone = sim.game.clone();
    assert_eq!(
        religion::apply(&sim.rules, &mut standalone, actor, command.clone()),
        ["religion command completed"]
    );
    assert_eq!(
        standalone.players.get(actor).unwrap().visible,
        sim.game.players.get(actor).unwrap().visible
    );

    let before = serde_json::to_vec(&sim.game).unwrap();
    let rng = sim.game.rng.clone();
    sim.validate(actor, &order).unwrap();
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
    let report = sim.execute(actor, order).unwrap();
    assert!(report.events.contains(&"religion command completed".into()));
    assert_eq!(sim.game.rng, rng);

    assert!(
        sim.game
            .players
            .get(actor)
            .unwrap()
            .units
            .ends_with(&[first, second])
    );
    for target in [first, second] {
        let unit = sim.game.units.get(target).unwrap();
        assert_eq!(unit.owner, actor);
        assert!(unit.movement.is_empty());
        assert_eq!(unit.attacks_remaining, 0);
    }
    for target in [concealed_spy, unseen, out_of_range] {
        assert_eq!(sim.game.units.get(target).unwrap().owner, barbarian);
    }
    assert_eq!(
        sim.game.players.get(barbarian).unwrap().units,
        [concealed_spy, unseen, out_of_range]
    );
    assert!(!unit_visible(&sim.rules, &sim.game, actor, concealed_spy));
    assert!(!sim.game.units.contains(apostle));
    assert!(
        !sim.game
            .players
            .get(actor)
            .unwrap()
            .units
            .contains(&apostle)
    );
    assert!(
        !sim.game
            .systems
            .religion
            .promotion_choices
            .contains_key(&apostle)
    );
}

#[test]
fn papal_primacy_and_dharma_consume_real_pressure_and_minority_beliefs() {
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("papal_primacy".into());
    g.players.get_mut(PlayerId(1)).unwrap().kind = PlayerKind::CityState;
    religion::on_envoys_added(&mut g, PlayerId(0), PlayerId(1), 2);
    assert_eq!(g.cities.get(b).unwrap().religious_pressure[&faith], 400);
    let minority = g.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Minority".into(),
        beliefs: ["feed_the_world".into()].into(),
        holy_city: Some(b),
    });
    g.cities
        .get_mut(a)
        .unwrap()
        .religion_followers
        .insert(minority, 1);
    g.players.get_mut(PlayerId(0)).unwrap().civilization = "india".into();
    assert_eq!(religion::housing(&r, &g, a), 4);
    assert_eq!(religion::city_yields(&r, &g, a).food, 600);
}
#[test]
fn warrior_monk_holy_sites_claim_eligible_natural_wonders_and_preserve_world_wonders() {
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("warrior_monks".into());
    let site = g.cities.get(a).unwrap().districts[0];
    let adjacent = g.board.neighbors(g.districts.get(site).unwrap().plot);
    let natural = adjacent[0];
    let world = adjacent[1];
    *g.board.get_mut(natural).unwrap() = Plot::default();
    c6_sim::geography::place_wonder(
        &mut g,
        c6_sim::geography::NaturalWonder::MountVesuvius,
        [natural].into(),
    )
    .unwrap();
    for plot in [natural, world] {
        g.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
        g.cities.get_mut(b).unwrap().territory.insert(plot);
    }
    g.board.get_mut(world).unwrap().wonder = Some(WonderKind::Pyramids);
    g.world.wonders.insert(WonderKind::Pyramids, b);
    religion::district_completed(&r, &mut g, a, site);
    assert_eq!(g.board.get(natural).unwrap().owner, Some(PlayerId(0)));
    assert!(!g.cities.get(b).unwrap().territory.contains(&natural));
    assert_eq!(g.board.get(world).unwrap().owner, Some(PlayerId(1)));
}
#[test]
fn dar_e_mehr_survives_real_flood_damage_but_military_pillaging_removes_its_output() {
    let (r, mut g, a, _) = fixture();
    let _ = found(&r, &mut g, a);
    let site = g.cities.get(a).unwrap().districts[0];
    g.districts
        .get_mut(site)
        .unwrap()
        .buildings
        .install("dar_e_mehr".into());
    g.world.era = Era::Classical;
    religion::building_completed(&mut g, a, "dar_e_mehr");
    g.world.era = Era::Renaissance;
    let plot = g.districts.get(site).unwrap().plot;
    g.cities.get_mut(a).unwrap().territory.insert(plot);
    let p = g.board.get_mut(plot).unwrap();
    p.district = Some(site);
    p.owner = Some(PlayerId(0));
    p.river = true;
    c6_sim::environment::resolve_disaster(
        &r,
        &mut g,
        c6_sim::environment::DisasterKind::Flood,
        plot,
        1,
    );
    assert!(g.districts.get(site).unwrap().pillaged);
    assert!(g.systems.religion.surviving_dar_e_mehr.contains(&a));
    assert_eq!(religion::city_yields(&r, &g, a).faith, 500);
    let mut loaded: Game = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
    assert_eq!(religion::city_yields(&r, &loaded, a).faith, 500);
    religion::on_military_district_pillaged(&mut loaded, site);
    assert_eq!(religion::city_yields(&r, &loaded, a).faith, 0);
    loaded.districts.get_mut(site).unwrap().pillaged = false;
    religion::building_repaired(&mut loaded, a, "dar_e_mehr");
    assert!(!loaded.systems.religion.surviving_dar_e_mehr.contains(&a));
    assert_eq!(religion::city_yields(&r, &loaded, a).faith, 0);
}
#[test]
fn religious_wonders_grant_units_charges_promotions_and_guru_auras_once() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let apostle = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    g.world.wonders.insert(WonderKind::HagiaSophia, a);
    religion::wonder_completed(&r, &mut g, a, WonderKind::HagiaSophia);
    religion::wonder_completed(&r, &mut g, a, WonderKind::HagiaSophia);
    assert_eq!(g.units.get(apostle).unwrap().charges, 4);
    g.world.wonders.insert(WonderKind::MeenakshiTemple, a);
    religion::wonder_completed(&r, &mut g, a, WonderKind::MeenakshiTemple);
    assert_eq!(
        g.units
            .iter()
            .filter(|(_, u)| u.kind == "guru" && u.owner == PlayerId(0))
            .count(),
        2
    );
    assert_eq!(religion::purchase_cost(&r, &g, a, "guru"), Some(20_000));
    assert_eq!(
        religion::movement_bonus(&r, &g, g.units.get(apostle).unwrap()),
        1
    );
    g.world.wonders.insert(WonderKind::MontStMichel, a);
    religion::wonder_completed(&r, &mut g, a, WonderKind::MontStMichel);
    assert!(g.units.get(apostle).unwrap().promotions.contains("martyr"));
    // Automatic Martyr must not prevent the other eight choices cycling again.
    g.systems.religion.promotion_cycle.insert(
        PlayerId(0),
        religion::apostle_promotions()
            .into_iter()
            .filter(|k| *k != "martyr")
            .map(String::from)
            .collect(),
    );
    let before = g.units.len();
    g.world.wonders.insert(WonderKind::MahabodhiTemple, a);
    religion::wonder_completed(&r, &mut g, a, WonderKind::MahabodhiTemple);
    religion::wonder_completed(&r, &mut g, a, WonderKind::MahabodhiTemple);
    let spawned = g.units.len() - before;
    let pending: u32 = g
        .systems
        .religion
        .pending_unit_grants
        .iter()
        .map(|r| r.count)
        .sum();
    assert_eq!(spawned as u32 + pending, 2);
    for (id, u) in g
        .units
        .iter()
        .filter(|(_, u)| u.kind == "apostle" && u.owner == PlayerId(0) && u.plot != PlotId(10))
    {
        assert_eq!(u.charges, 4);
        assert!(!religion::promotion_choices(&g, id).is_empty());
        assert_eq!(u.religious_strength, 110);
    }
}
#[test]
fn founding_can_choose_worship_or_enhancer_and_later_evangelize_a_founder() {
    for additional in ["mosque", "holy_order"] {
        let (r, mut g, a, _) = fixture();
        religion::apply(
            &r,
            &mut g,
            PlayerId(0),
            Command::SelectPantheon {
                belief: "god_of_the_sea".into(),
            },
        );
        let prophet = add_unit(&mut g, PlayerId(0), PlotId(10), "great_prophet", None, 0);
        let cmd = Command::Found {
            prophet,
            city: a,
            name: "Flexible religion".into(),
            additional_belief: additional.into(),
            follower: "choral_music".into(),
        };
        assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_ok());
        religion::apply(&r, &mut g, PlayerId(0), cmd);
        let faith = g.players.get(PlayerId(0)).unwrap().religion.unwrap();
        if additional == "mosque" {
            let item = Production::Building("mosque".into());
            assert_eq!(
                c6_sim::query::purchase_cost(&r, &g, PlayerId(0), a, &item, true),
                Some(38000)
            );
            assert_eq!(
                c6_sim::query::purchase_cost(&r, &g, PlayerId(0), a, &item, false),
                None
            );
            let site = g.cities.get(a).unwrap().districts[0];
            g.districts
                .get_mut(site)
                .unwrap()
                .buildings
                .install("cathedral".into());
            assert!(
                c6_sim::query::can_produce(&r, &g, a, &item).is_err(),
                "an existing worship building survives conversion and prevents a second"
            );
            g.districts
                .get_mut(site)
                .unwrap()
                .buildings
                .remove("cathedral");
        }
        let apostle = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
        let cmd = Command::Evangelize {
            apostle,
            belief: "tithe".into(),
        };
        assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_ok());
        religion::apply(&r, &mut g, PlayerId(0), cmd);
        assert!(
            g.world
                .religions
                .get(faith)
                .unwrap()
                .beliefs
                .contains("tithe")
        );
        assert!(
            g.world
                .religions
                .get(faith)
                .unwrap()
                .beliefs
                .contains(additional)
        );
    }
}
#[test]
fn checked_evangelize_exhausts_apostles_and_completes_the_religion_once() {
    use c6_sim::{
        Command as EngineCommand, Simulator,
        engine::{Error, GameEvent},
        systems::SystemCommand,
    };
    use std::sync::Arc;

    let (rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let faith = found(&rules, &mut game, city);
    let rival_faith = game.world.religions.insert(Religion {
        founder: rival,
        beliefs: ["cathedral".into()].into(),
        ..Default::default()
    });
    let first = add_unit(&mut game, actor, PlotId(10), "apostle", Some(faith), 3);
    let second = add_unit(&mut game, actor, PlotId(10), "apostle", Some(faith), 4);
    let rival_apostle = add_unit(&mut game, rival, PlotId(11), "apostle", Some(faith), 3);
    let foreign_faith = add_unit(
        &mut game,
        actor,
        PlotId(10),
        "apostle",
        Some(rival_faith),
        3,
    );
    game.systems.religion.extra_promotions.insert(first, 1);
    game.systems.religion.initialized_units.insert(second);
    game.flow.pending_events.clear();

    let evangelize = |apostle, belief: &str| Command::Evangelize {
        apostle,
        belief: belief.into(),
    };
    let engine_religion = |command| EngineCommand::System(SystemCommand::Religion(command));
    let add_mosque = evangelize(first, "mosque");
    let add_holy_order = evangelize(second, "holy_order");
    let stale_category = engine_religion(evangelize(second, "pagoda"));
    let mut standalone = game.clone();
    assert_eq!(
        religion::apply(&rules, &mut standalone, actor, add_mosque.clone()),
        ["religion command completed"]
    );
    assert!(standalone.flow.pending_events.is_empty());
    assert_eq!(
        religion::apply(&rules, &mut standalone, actor, add_holy_order.clone()),
        ["religion command completed"]
    );
    assert_eq!(standalone.flow.pending_events.len(), 1);
    assert!(matches!(
        standalone.flow.pending_events.front(),
        Some(GameEvent::ReligionCompleted { actor: completing_actor, religion })
            if *completing_actor == actor && *religion == faith
    ));

    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let space = sim.player_view().unwrap().action_space().unwrap();
    assert!(space.contains(&engine_religion(add_mosque.clone())));
    assert!(space.contains(&stale_category));
    let before = serde_json::to_vec(&sim.game).unwrap();
    for command in [
        evangelize(first, "cathedral"),
        evangelize(first, "choral_music"),
        evangelize(rival_apostle, "mosque"),
        evangelize(foreign_faith, "mosque"),
    ] {
        let command = engine_religion(command);
        assert!(!space.contains(&command));
        assert!(matches!(
            sim.execute(actor, command),
            Err(Error::Invalid(_))
        ));
        assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
    }
    let report = sim.execute(actor, engine_religion(add_mosque)).unwrap();
    assert!(report.events.contains(&"religion command completed".into()));
    assert!(!sim.game.units.contains(first));
    assert!(
        !sim.game
            .systems
            .religion
            .extra_promotions
            .contains_key(&first)
    );
    assert!(!sim.game.systems.environment.historic_moments[&actor].contains("religion-completed"));
    let before = serde_json::to_vec(&sim.game).unwrap();
    assert!(matches!(
        sim.execute(actor, stale_category),
        Err(Error::Invalid(_))
    ));
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);

    let finish = engine_religion(add_holy_order);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&finish)
    );
    sim.execute(actor, finish.clone()).unwrap();
    assert!(!sim.game.units.contains(second));
    assert!(!sim.game.players.get(actor).unwrap().units.contains(&second));
    assert!(
        !sim.game
            .systems
            .religion
            .initialized_units
            .contains(&second)
    );
    assert!(sim.game.systems.environment.historic_moments[&actor].contains("religion-completed"));
    assert_eq!(
        sim.game.world.religions.get(faith).unwrap().beliefs,
        [
            "god_of_the_sea",
            "tithe",
            "choral_music",
            "mosque",
            "holy_order"
        ]
        .map(str::to_owned)
        .into()
    );
    let before = serde_json::to_vec(&sim.game).unwrap();
    assert!(matches!(sim.execute(actor, finish), Err(Error::Invalid(_))));
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
}

#[test]
fn apostle_decision_previews_defer_stock_inquisition_territory_check() {
    use c6_sim::{
        Command as EngineCommand, Simulator, action_space::Availability, engine::Error,
        systems::SystemCommand,
    };
    use std::sync::Arc;

    let (rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    let faith = found(&rules, &mut game, city);
    let plot = PlotId(14);
    let apostle = add_unit(&mut game, actor, plot, "apostle", Some(faith), 3);
    let player = game.players.get_mut(actor).unwrap();
    player.known_plots.remove(&plot);
    player.visible.remove(&plot);
    game.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let [evangelize, launch] = [
        Command::Evangelize {
            apostle,
            belief: "mosque".into(),
        },
        Command::LaunchInquisition { apostle },
    ]
    .map(|command| EngineCommand::System(SystemCommand::Religion(command)));
    let space = sim.player_view().unwrap().action_space().unwrap();
    let before = serde_json::to_vec(&sim.game).unwrap();
    assert!(matches!(
        space.availability(&evangelize),
        Some(Availability::Conditional { .. })
    ));
    assert_eq!(space.availability(&launch), Some(&Availability::Known));
    for command in [&evangelize, &launch] {
        assert!(matches!(
            sim.execute(actor, command.clone()),
            Err(Error::Invalid(_))
        ));
        assert_eq!(serde_json::to_vec(&sim.game).unwrap(), before);
    }
    let tile = sim.game.board.get(plot).unwrap().clone();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .known_plots
        .insert(plot, tile);
    let space = sim.player_view().unwrap().action_space().unwrap();
    assert!(space.availability(&evangelize).is_none());
    assert_eq!(space.availability(&launch), Some(&Availability::Known));
}

#[test]
fn typed_inquisition_policy_lowers_actual_launch_requirement_to_one_charge() {
    use c6_sim::{Command as EngineCommand, Simulator, engine::Error, systems::SystemCommand};
    use std::sync::Arc;

    let (mut r, mut g, a, _) = fixture();
    let actor = PlayerId(0);
    let faith = found(&r, &mut g, a);
    g.board.get_mut(PlotId(10)).unwrap().owner = Some(actor);
    let apostle = add_unit(&mut g, actor, PlotId(10), "apostle", None, 1);
    let reserve = add_unit(&mut g, actor, PlotId(10), "apostle", Some(faith), 3);
    let cmd = Command::LaunchInquisition { apostle };
    assert!(religion::validate(&r, &g, actor, &cmd).is_err());
    g.players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert("inquisition".into());
    g.world.era = Era::Classical;
    g.systems.environment.eras.get_mut(&actor).unwrap().age = c6_sim::environment::Age::Dark;
    configuration_fixture::neutral_government(&mut r, &mut g, actor, [0, 0, 0, 1]);
    assert!(religion::validate(&r, &g, actor, &cmd).is_ok());
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let command = EngineCommand::System(SystemCommand::Religion(cmd));
    let stale = EngineCommand::System(SystemCommand::Religion(Command::LaunchInquisition {
        apostle: reserve,
    }));
    let view = sim.player_view().unwrap();
    for (unit, order) in [(apostle, &command), (reserve, &stale)] {
        assert!(
            view.religion_unit_options(unit)
                .iter()
                .any(|family| family.choices.contains(order))
        );
    }
    let mut preserves_apostle = Simulator {
        rules: Arc::clone(&sim.rules),
        game: sim.game.clone(),
    };
    preserves_apostle.execute(actor, stale.clone()).unwrap();
    let surviving_apostle = preserves_apostle.game.units.get(reserve).unwrap();
    assert_eq!(surviving_apostle.charges, 2);
    assert!(surviving_apostle.movement.is_empty());

    let report = sim.execute(actor, command).unwrap();
    assert!(report.events.contains(&"religion command completed".into()));
    assert!(!sim.game.units.contains(apostle));
    assert!(sim.game.systems.religion.inquisitions.contains(&faith));
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&stale)
    );
    let state = serde_json::to_vec(&sim.game).unwrap();
    assert_eq!(
        sim.execute(actor, stale).unwrap_err(),
        Error::Invalid(
            "movable Apostle and an unused Inquisition for the founded religion required".into()
        )
    );
    assert_eq!(serde_json::to_vec(&sim.game).unwrap(), state);
}
#[test]
fn holy_site_healing_uses_the_strongest_local_operating_site_on_wrapped_boards() {
    let rules = stock_ruleset();
    let owner = PlayerId(0);
    let rival = PlayerId(1);
    let mut template = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
    )
    .unwrap();
    template.units = Default::default();
    template.systems.geography = Default::default();
    let environment = &mut template.systems.environment;
    environment.hazards.clear();
    environment.volcano_sites = Some(Vec::new());
    environment.volcano_active_until.clear();
    environment.volcano_erupting_through.clear();
    for (_, player) in template.players.iter_mut() {
        player.units.clear();
        player.visible.clear();
        player.discovered.clear();
        player.known_plots.clear();
        player.known_cliff_edges.clear();
    }

    for width in [1, 8] {
        let mut game = template.clone();
        game.board = c6_sim::hex::Board::new(width, 8, true, Plot::default());
        let origin = PlotId(2 * width);
        let across_seam = PlotId(2 * width - 1);
        game.board.get_mut(PlotId(width - 1)).unwrap().terrain = Terrain::Mountain;
        let [(_, weak), (strong_city, strong), (foreign_city, _)] = [
            (
                owner,
                PlotId(4 * width),
                origin,
                DistrictKind::HolySite,
                &["shrine"][..],
            ),
            (
                owner,
                PlotId(5 * width),
                across_seam,
                DistrictKind::Lavra,
                &["shrine", "temple", "dar_e_mehr"][..],
            ),
            (
                rival,
                PlotId(6 * width),
                PlotId(3 * width),
                DistrictKind::HolySite,
                &["shrine", "temple", "cathedral"][..],
            ),
        ]
        .map(|(owner, center, site, kind, buildings)| {
            let city = game.cities.insert(City {
                owner,
                founder: owner,
                plot: center,
                population: 1,
                hp: 200,
                loyalty: 100,
                territory: [center, site].into(),
                ..Default::default()
            });
            game.players.get_mut(owner).unwrap().cities.push(city);
            game.board.get_mut(center).unwrap().city = Some(city);
            let [_, site] = [
                (center, DistrictKind::CityCenter, &[][..]),
                (site, kind, buildings),
            ]
            .map(|(plot, kind, buildings)| {
                let id = game.districts.insert(District {
                    city,
                    kind: kind.into(),
                    plot,
                    buildings: buildings.iter().map(|&key| key.to_owned()).collect(),
                    ..Default::default()
                });
                game.cities.get_mut(city).unwrap().districts.push(id);
                let tile = game.board.get_mut(plot).unwrap();
                tile.owner = Some(owner);
                tile.district = Some(id);
                id
            });
            (city, site)
        });
        religion::building_completed(&mut game, strong_city, "dar_e_mehr");
        game.world.era = Era::Medieval;
        let faith = game.world.religions.insert(Religion {
            name: "Test Faith".into(),
            founder: owner,
            beliefs: ["holy_waters".into()].into(),
            ..Default::default()
        });
        game.players.get_mut(owner).unwrap().religion = Some(faith);
        let unit = add_unit(&mut game, owner, origin, "apostle", Some(faith), 3);
        c6_sim::validation::validate_game(&rules, &game).unwrap();

        let assert_heal = |game: &mut Game, heal: i32| {
            game.units.get_mut(unit).unwrap().hp = 10;
            religion::on_unit_turn(&rules, game, unit);
            assert_eq!(game.units.get(unit).unwrap().hp, 10 + heal, "width {width}");
        };
        assert_heal(&mut game, 36);
        game.districts
            .get_mut(strong)
            .unwrap()
            .buildings
            .set_pillaged("dar_e_mehr", true);
        assert_heal(&mut game, 21);
        game.districts.get_mut(strong).unwrap().pillaged = true;
        assert_heal(&mut game, 6);

        // An owned site needs no majority for God of Healing. Holy Waters can
        // come from a foreign city that follows the unit's religion.
        game.players.get_mut(owner).unwrap().pantheon = Some("god_of_healing".into());
        assert_heal(&mut game, 36);
        religion::force_majority(&mut game, foreign_city, faith);
        assert_heal(&mut game, 46);
        game.units.get_mut(unit).unwrap().activity = UnitActivity::Active;
        assert_heal(&mut game, 40);
        game.units.get_mut(unit).unwrap().activity = UnitActivity::Attacked;
        assert_heal(&mut game, 0);
        game.units.get_mut(unit).unwrap().activity = UnitActivity::Idle;
        game.districts.get_mut(weak).unwrap().pillaged = true;
        assert_heal(&mut game, 10);
        game.units.get_mut(unit).unwrap().plot = PlotId(7 * width);
        assert_heal(&mut game, 0);
    }
}

#[test]
fn monastery_healing_checks_friendly_tile_and_prior_attack_before_turn_refresh() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let id = add_unit(&mut g, PlayerId(0), PlotId(100), "apostle", Some(faith), 3);
    g.units.get_mut(id).unwrap().hp = 50;
    let p = g.board.get_mut(PlotId(100)).unwrap();
    p.owner = Some(PlayerId(1));
    p.improvement = Some(Improvement {
        kind: "monastery".into(),
        pillaged: false,
    });
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).alliance = true;
    let rng = g.rng.clone();
    g.units.get_mut(id).unwrap().attacks_remaining = 0;
    g.units.get_mut(id).unwrap().activity = c6_sim::model::UnitActivity::Attacked;
    religion::on_unit_turn(&r, &mut g, id);
    assert_eq!(g.units.get(id).unwrap().hp, 50);
    g.units.get_mut(id).unwrap().attacks_remaining = 1;
    // Existing monastery recovery permits movement, but never an attack.
    g.units.get_mut(id).unwrap().activity = c6_sim::model::UnitActivity::Active;
    religion::on_unit_turn(&r, &mut g, id);
    assert_eq!(g.units.get(id).unwrap().hp, 65);
    g.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).alliance = false;
    religion::on_unit_turn(&r, &mut g, id);
    assert_eq!(g.units.get(id).unwrap().hp, 65);
    assert_eq!(rng, g.rng);
}
#[test]
fn unique_and_custom_holy_site_metadata_support_founding_and_religious_purchases() {
    use c6_sim::civilization::UniqueDistrict;
    for kind in [DistrictKind::Lavra, DistrictKind::Ikanda] {
        let (mut r, mut g, a, _) = fixture();
        if kind == DistrictKind::Ikanda {
            r.districts
                .insert(kind, r.districts[DistrictKind::HolySite].clone());
            r.unique_districts.insert(
                kind,
                UniqueDistrict {
                    constructible: true,
                    civilization: None,
                    leader: None,
                    replaces: Some(DistrictKind::HolySite),
                },
            );
        }
        let site = g.cities.get(a).unwrap().districts[0];
        g.districts.get_mut(site).unwrap().kind = kind;
        let faith = found(&r, &mut g, a);
        assert_eq!(religion::majority(g.cities.get(a).unwrap()), Some(faith));
        assert!(
            religion::purchase_allowed(&r, &g, PlayerId(0), a, "apostle").is_ok(),
            "{kind}"
        );
        religion::apply(
            &r,
            &mut g,
            PlayerId(0),
            Command::Purchase {
                city: a,
                kind: "apostle".into(),
            },
        );
        assert!(
            g.units
                .iter()
                .any(|(_, u)| u.kind == "apostle" && u.religion == Some(faith))
        );
    }
}
#[test]
fn unique_temple_families_preserve_prerequisites_intrinsic_choir_and_feed_the_world() {
    for kind in ["prasat", "stave_church"] {
        let (r, mut g, a, _) = fixture();
        let faith = found(&r, &mut g, a);
        let site = g.cities.get(a).unwrap().districts[0];
        let d = g.districts.get_mut(site).unwrap();
        d.buildings.remove("temple");
        d.buildings.install(kind.into());
        assert!(
            religion::purchase_allowed(&r, &g, PlayerId(0), a, "apostle").is_ok(),
            "{kind}"
        );
        assert_eq!(
            religion::city_yields(&r, &g, a).culture,
            r.buildings["shrine"].yields.faith + r.buildings[kind].yields.faith
        );
        let beliefs = &mut g.world.religions.get_mut(faith).unwrap().beliefs;
        beliefs.remove("choral_music");
        beliefs.insert("feed_the_world".into());
        assert_eq!(religion::city_yields(&r, &g, a).food, 600);
        assert_eq!(religion::housing(&r, &g, a), 4);
    }
}

#[test]
fn choral_music_copies_only_operating_buildings_intrinsic_yields() {
    use c6_sim::{
        modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value, YieldChannel},
        ordinary_content::CityCondition,
        production::ConstructionStatus,
        query,
        yields::Yields,
    };
    let (mut rules, mut game, city, other) = fixture();
    game.players.get_mut(PlayerId(0)).unwrap().civilization = "rome".into();
    game.cities.get_mut(city).unwrap().loyalty = 100;
    found(&rules, &mut game, city);
    let site = game.cities.get(city).unwrap().districts[0];
    let district = game.districts.get_mut(site).unwrap();
    district.buildings.remove("temple");
    district.buildings.install("prasat".into());
    rules.buildings.get_mut("shrine").unwrap().yields.faith = 275;
    let prasat = rules.buildings.get_mut("prasat").unwrap();
    prasat.yields.faith = 631;
    prasat.yields.science = 345;
    rules
        .districts
        .get_mut(DistrictKind::HolySite)
        .unwrap()
        .building_bonus_yields
        .faith = 900;

    let unrelated = Rule {
        recipient: RecipientKind::City,
        conditions: vec![RecipientCondition::City(CityCondition::Building(
            "shrine".into(),
        ))],
        operations: vec![Operation::Add(Value::Faith(731))],
    };
    let choral = rules.beliefs.get_mut("choral_music").unwrap();
    assert_eq!(choral.modifier_rules.len(), 2);
    choral.modifier_rules.push(unrelated.clone());
    let local = |rules: &_, game: &_| religion::city_yields(rules, game, city);
    let initial = Yields {
        faith: 731,
        culture: 906,
        ..Yields::ZERO
    };
    assert_eq!(local(&rules, &game), initial);
    assert_eq!(religion::city_yields(&rules, &game, other), Yields::ZERO);
    let mut no_choir = rules.clone();
    no_choir.beliefs.remove("choral_music");
    let amenity_balance = query::amenities(&rules, &game, city);
    game.cities.get_mut(city).unwrap().amenities_bonus -= amenity_balance;
    let normal = query::city_yields(&no_choir, &game, city);
    assert!(normal.faith > 906);
    assert_eq!(query::city_yields(&rules, &game, city) - normal, initial);

    game.districts
        .get_mut(site)
        .unwrap()
        .buildings
        .set_pillaged("shrine", true);
    assert_eq!(local(&rules, &game).culture, 631);
    game.districts.get_mut(site).unwrap().pillaged = true;
    assert_eq!(local(&rules, &game), Yields::ZERO);
    let district = game.districts.get_mut(site).unwrap();
    district.pillaged = false;
    district.buildings.set_pillaged("shrine", false);
    district.construction = ConstructionStatus::Placed;
    assert_eq!(local(&rules, &game), Yields::ZERO);
    game.districts.get_mut(site).unwrap().construction = ConstructionStatus::Complete;
    assert_eq!(local(&rules, &game), initial);

    let mut older = rules.clone();
    let choral = older.beliefs.get_mut("choral_music").unwrap();
    choral.modifier_rules = vec![unrelated.clone()];
    let encoded = serde_json::to_string(choral).unwrap();
    *choral = serde_json::from_str(&encoded).unwrap();
    assert_eq!(local(&older, &game), initial);
    older.beliefs.remove("choral_music");
    assert_eq!(local(&older, &game), Yields::ZERO);

    let choral = rules.beliefs.get_mut("choral_music").unwrap();
    choral.modifier_rules = vec![
        unrelated,
        Rule {
            recipient: RecipientKind::CityPerOperatingBuilding,
            conditions: vec![RecipientCondition::BuildingFamily("prasat".into())],
            operations: vec![Operation::Add(Value::IntrinsicBuildingYield {
                source: YieldChannel::Science,
                target: YieldChannel::Gold,
            })],
        },
    ];
    let encoded = serde_json::to_string(choral).unwrap();
    *choral = serde_json::from_str(&encoded).unwrap();
    assert_eq!(
        local(&rules, &game),
        Yields {
            faith: 731,
            gold: 345,
            ..Yields::ZERO
        }
    );
}

#[test]
fn divine_inspiration_counts_local_completed_wonders_after_capture() {
    use c6_sim::{
        engine::transfer_city,
        modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value},
        ordinary_content::CityCondition,
        production::ConstructionStatus,
        yields::Yields,
    };
    let (mut rules, mut game, city, other) = fixture();
    game.players.get_mut(PlayerId(0)).unwrap().civilization = "rome".into();
    let religion = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        beliefs: ["divine_inspiration".into()].into(),
        ..Default::default()
    });
    let state = game.cities.get_mut(city).unwrap();
    state.religious_pressure = [(religion, 2_000)].into();
    religion::recompute_followers(state);
    game.cities.get_mut(other).unwrap().religion_followers = [(religion, 4)].into();
    let planned = game.board.neighbors(PlotId(10))[0];
    game.world.wonder_sites.insert(
        planned,
        WonderSite {
            city,
            kind: WonderKind::HangingGardens,
            layout: WonderLayout::SinglePlot,
            status: ConstructionStatus::Placed,
            admitted_feature: None,
        },
    );
    game.world.wonders.insert(WonderKind::Pyramids, other);
    let local = |rules: &_, game: &_, id| religion::city_yields(rules, game, id);
    assert_eq!(local(&rules, &game, city).faith, 0);
    assert_eq!(local(&rules, &game, other).faith, 400);

    game.world.wonders.insert(WonderKind::Stonehenge, city);
    assert_eq!(local(&rules, &game, city).faith, 400);
    game.world.wonder_sites.get_mut(&planned).unwrap().status = ConstructionStatus::Complete;
    game.board.get_mut(planned).unwrap().wonder = Some(WonderKind::HangingGardens);
    game.world.wonders.insert(WonderKind::HangingGardens, city);
    assert_eq!(local(&rules, &game, city).faith, 800);
    transfer_city(&rules, &mut game, city, PlayerId(1)).unwrap();
    assert_eq!(local(&rules, &game, city).faith, 800);

    let unrelated = Rule {
        recipient: RecipientKind::City,
        conditions: vec![RecipientCondition::City(CityCondition::Building(
            "shrine".into(),
        ))],
        operations: vec![Operation::Add(Value::Faith(103))],
    };
    let mut older = rules.clone();
    older
        .beliefs
        .get_mut("divine_inspiration")
        .unwrap()
        .modifier_rules = vec![unrelated.clone()];
    assert_eq!(local(&older, &game, city).faith, 903);
    older.beliefs.remove("divine_inspiration");
    assert_eq!(local(&older, &game, city), Yields::ZERO);

    let definition = rules.beliefs.get_mut("divine_inspiration").unwrap();
    definition.modifier_rules[0].operations = vec![
        Operation::Add(Value::Faith(157)),
        Operation::Add(Value::Culture(25)),
    ];
    definition.modifier_rules.push(unrelated);
    let authored = Yields {
        faith: 417,
        culture: 50,
        ..Yields::ZERO
    };
    assert_eq!(local(&rules, &game, city), authored);
    game.players.get_mut(PlayerId(1)).unwrap().civilization = "rome".into();
    let state = game.cities.get_mut(city).unwrap();
    state.religious_pressure.insert(religion, 100);
    religion::recompute_followers(state);
    assert_eq!(local(&rules, &game, city), Yields::ZERO);
    game.players.get_mut(PlayerId(1)).unwrap().civilization = "india".into();
    let duplicate = game.world.religions.insert(Religion {
        founder: PlayerId(0),
        beliefs: ["divine_inspiration".into()].into(),
        ..Default::default()
    });
    let state = game.cities.get_mut(city).unwrap();
    state.religious_pressure.insert(duplicate, 100);
    religion::recompute_followers(state);
    assert_eq!(local(&rules, &game, city), authored);
}

#[test]
fn feed_the_world_food_and_housing_follow_the_same_installed_rules() {
    use c6_sim::{
        modifier::{
            Condition, Effect, Modifier, Operation::Add, RecipientCondition, Target, Value,
        },
        ordinary_content::CityCondition,
        query::{self, housing::HousingSource},
        rules::BeliefDef,
        yields::Yields,
    };

    let (mut rules, mut game, city, _) = fixture();
    game.cities.get_mut(city).unwrap().loyalty = 100;
    let faith = found(&rules, &mut game, city);
    let beliefs = &mut game.world.religions.get_mut(faith).unwrap().beliefs;
    beliefs.remove("choral_music");
    beliefs.insert("feed_the_world".into());
    let housing = |rules: &_, game: &_| {
        query::housing::breakdown(rules, game, city)
            .contributions
            .into_iter()
            .filter_map(|entry| match entry.source {
                HousingSource::FollowerBelief {
                    belief: "feed_the_world",
                    building,
                } => Some((building.to_owned(), entry.hundredths)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let assert_effects = |rules: &_, game: &_, food, whole_housing, trace: &[(&str, i64)]| {
        assert_eq!(religion::city_yields(rules, game, city).food, food);
        assert_eq!(religion::housing(rules, game, city), whole_housing);
        assert_eq!(
            housing(rules, game),
            trace
                .iter()
                .map(|(key, amount)| (key.to_string(), *amount))
                .collect::<Vec<_>>()
        );
    };
    assert_effects(&rules, &game, 600, 4, &[("shrine", 200), ("temple", 200)]);

    let site = game.cities.get(city).unwrap().districts[0];
    let district = game.districts.get_mut(site).unwrap();
    district.buildings.remove("temple");
    district.buildings.install("prasat".into());
    district.buildings.set_pillaged("shrine", true);
    assert_effects(&rules, &game, 300, 2, &[("temple", 200)]);
    game.districts.get_mut(site).unwrap().pillaged = true;
    assert_effects(&rules, &game, 0, 0, &[]);
    game.districts.get_mut(site).unwrap().pillaged = false;

    let installed = rules.beliefs.get_mut("feed_the_world").unwrap();
    installed.modifier_rules[1].operations = vec![Add(Value::Food(435)), Add(Value::Housing(5))];
    installed.modifier_rules[1].conditions[0] =
        RecipientCondition::City(CityCondition::Building("prasat".into()));
    installed.modifiers.push(Modifier {
        target: Target::City,
        condition: Condition::Always,
        effect: Effect::FlatYields(Yields {
            food: 75,
            ..Yields::ZERO
        }),
    });
    let mut old_definition = serde_json::to_value(&*installed).unwrap();
    old_definition
        .as_object_mut()
        .unwrap()
        .remove("modifier_rules");
    let older: BeliefDef = serde_json::from_value(old_definition.clone()).unwrap();
    assert!(older.modifier_rules.is_empty());
    assert_eq!(serde_json::to_value(&older).unwrap(), old_definition);
    assert_effects(&rules, &game, 435, 5, &[("prasat", 500)]);

    let mut older_rules = rules.clone();
    older_rules.beliefs.insert("feed_the_world".into(), older);
    assert!(religion::follower_belief_active(
        &older_rules,
        &game,
        city,
        "feed_the_world"
    ));
    assert_effects(&older_rules, &game, 0, 0, &[]);
    assert_eq!(
        query::city_yields(&rules, &game, city).food
            - query::city_yields(&older_rules, &game, city).food,
        435,
    );
    older_rules
        .beliefs
        .get_mut("feed_the_world")
        .unwrap()
        .modifiers
        .clear();
    assert_eq!(
        query::city_yields(&rules, &game, city).food
            - query::city_yields(&older_rules, &game, city).food,
        510,
    );

    let duplicate = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        beliefs: ["feed_the_world".into()].into(),
        ..Default::default()
    });
    game.players.get_mut(PlayerId(0)).unwrap().civilization = "rome".into();
    game.players.get_mut(PlayerId(1)).unwrap().civilization = "india".into();
    let captured = game.cities.get_mut(city).unwrap();
    captured.religious_pressure = [(faith, 60), (duplicate, 60)].into();
    religion::recompute_followers(captured);
    assert_effects(&rules, &game, 0, 0, &[]);
    game.cities.get_mut(city).unwrap().owner = PlayerId(1);
    assert_effects(&rules, &game, 435, 5, &[("prasat", 500)]);

    rules.beliefs.remove("feed_the_world");
    assert_effects(&rules, &game, 0, 0, &[]);
}

#[test]
fn river_goddess_shares_a_live_riverside_district_across_housing_and_amenities() {
    use c6_sim::{
        engine::transfer_city,
        modifier::{Operation::Add, Value},
        production::ConstructionStatus,
        query::{self, housing::HousingSource},
    };
    let (mut rules, mut game, city, other) = fixture();
    game.players.get_mut(PlayerId(0)).unwrap().civilization = "russia".into();
    game.players.get_mut(PlayerId(0)).unwrap().pantheon = Some("river_goddess".into());
    let site = game.cities.get(city).unwrap().districts[0];
    let plot = game.board.neighbors(PlotId(10))[0];
    let district = game.districts.get_mut(site).unwrap();
    district.kind = DistrictKind::Lavra;
    district.plot = plot;
    game.board.get_mut(plot).unwrap().river = false;
    game.board.get_mut(PlotId(10)).unwrap().river = true;

    let assert_effects = |rules: &_, game: &_, city, housing, amenities| {
        assert_eq!(religion::housing(rules, game, city), housing);
        assert_eq!(religion::amenities(rules, game, city), amenities);
        let entries = query::housing::breakdown(rules, game, city).contributions;
        let pantheon = entries
            .iter()
            .find(|entry| entry.source == HousingSource::Pantheon("river_goddess"));
        assert_eq!(
            pantheon.map(|entry| entry.hundredths),
            (housing != 0).then_some(i64::from(housing) * 100)
        );
    };
    assert_effects(&rules, &game, city, 0, 0);
    game.board.get_mut(plot).unwrap().river = true;
    assert_effects(&rules, &game, city, 2, 2);
    assert_effects(&rules, &game, other, 0, 0);
    game.districts.get_mut(site).unwrap().pillaged = true;
    assert_effects(&rules, &game, city, 0, 0);
    game.districts.get_mut(site).unwrap().pillaged = false;
    game.districts.get_mut(site).unwrap().construction = ConstructionStatus::Placed;
    assert_effects(&rules, &game, city, 0, 0);
    game.districts.get_mut(site).unwrap().construction = ConstructionStatus::Complete;

    let mut older = rules.clone();
    let definition = older.beliefs.get_mut("river_goddess").unwrap();
    let mut encoded = serde_json::to_value(&*definition).unwrap();
    encoded.as_object_mut().unwrap().remove("modifier_rules");
    *definition = serde_json::from_value(encoded).unwrap();
    assert_effects(&older, &game, city, 2, 2);
    rules
        .beliefs
        .get_mut("river_goddess")
        .unwrap()
        .modifier_rules[0]
        .operations = vec![Add(Value::Housing(4)), Add(Value::Amenities(3))];
    assert_effects(&rules, &game, city, 4, 3);

    let mut without_pantheon = game.clone();
    without_pantheon
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .pantheon = None;
    assert_eq!(
        query::amenities(&rules, &game, city) - query::amenities(&rules, &without_pantheon, city),
        3
    );
    transfer_city(&rules, &mut game, city, PlayerId(1)).unwrap();
    assert_effects(&rules, &game, city, 0, 0);
}

#[test]
fn zen_meditation_applies_once_to_following_cities_with_two_placed_specialties() {
    use c6_sim::{
        modifier::{Operation::Add, Value},
        production::ConstructionStatus,
    };
    let (mut rules, mut game, city, other) = fixture();
    let faith = found(&rules, &mut game, city);
    game.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("zen_meditation".into());
    game.cities.get_mut(city).unwrap().religion_followers = [(faith, 4)].into();
    let extra = game.districts.insert(District {
        city,
        kind: DistrictKind::Aqueduct,
        plot: PlotId(12),
        construction: ConstructionStatus::Placed,
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(extra);
    assert_eq!(religion::amenities(&rules, &game, city), 0);
    game.districts.get_mut(extra).unwrap().kind = DistrictKind::Campus;
    assert_eq!(religion::amenities(&rules, &game, other), 0);
    assert_eq!(religion::amenities(&rules, &game, city), 1);
    let district = game.districts.get_mut(extra).unwrap();
    district.construction = ConstructionStatus::Complete;
    district.pillaged = true;
    assert_eq!(religion::amenities(&rules, &game, city), 1);

    let mut older = rules.clone();
    older
        .beliefs
        .get_mut("zen_meditation")
        .unwrap()
        .modifier_rules
        .clear();
    rules
        .beliefs
        .get_mut("zen_meditation")
        .unwrap()
        .modifier_rules[0]
        .operations = vec![Add(Value::Amenities(3))];
    assert_eq!(religion::amenities(&older, &game, city), 1);
    assert_eq!(religion::amenities(&rules, &game, city), 3);
    let duplicate = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        beliefs: ["zen_meditation".into()].into(),
        ..Default::default()
    });
    let state = game.cities.get_mut(city).unwrap();
    state.religious_pressure = [(faith, 60), (duplicate, 60)].into();
    religion::recompute_followers(state);
    game.players.get_mut(PlayerId(0)).unwrap().civilization = "rome".into();
    assert_eq!(religion::amenities(&rules, &game, city), 0);
    game.players.get_mut(PlayerId(0)).unwrap().civilization = "india".into();
    assert_eq!(religion::amenities(&rules, &game, city), 3);

    let state = game.cities.get_mut(city).unwrap();
    state.religious_pressure.clear();
    religion::recompute_followers(state);
    game.players.get_mut(PlayerId(0)).unwrap().pantheon = Some("zen_meditation".into());
    assert_eq!(religion::amenities(&rules, &game, city), 0);
}

#[test]
fn divine_spark_adds_local_points_before_the_city_multiplier() {
    use c6_sim::{
        culture::{self, Class},
        modifier::{Operation::Add, Value},
    };
    let (mut rules, mut game, city, other) = fixture();
    let owner = PlayerId(0);
    game.players.get_mut(owner).unwrap().pantheon = Some("divine_spark".into());
    let points =
        |rules: &_, game: &_, class| religion::great_person_bonus(rules, game, city, class);
    assert_eq!(points(&rules, &game, "great_prophet"), 100);
    assert_eq!(
        religion::great_person_bonus(&rules, &game, other, "prophet"),
        0
    );
    assert_eq!(points(&rules, &game, "scientist"), 0);
    for (district, building, plot, class) in [
        (DistrictKind::Campus, "library", 12, "scientist"),
        (
            DistrictKind::TheaterSquare,
            "amphitheater",
            13,
            "great_writer",
        ),
    ] {
        let id = game.districts.insert(District {
            city,
            kind: district.into(),
            plot: PlotId(plot),
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(id);
        assert_eq!(points(&rules, &game, class), 0);
        game.districts
            .get_mut(id)
            .unwrap()
            .buildings
            .install(building.into());
        assert_eq!(points(&rules, &game, class), 100);
        game.districts
            .get_mut(id)
            .unwrap()
            .buildings
            .set_pillaged(building, true);
        assert_eq!(points(&rules, &game, class), 0);
        game.districts
            .get_mut(id)
            .unwrap()
            .buildings
            .set_pillaged(building, false);
    }
    let theater = *game.cities.get(city).unwrap().districts.last().unwrap();
    game.districts.get_mut(theater).unwrap().pillaged = true;
    assert_eq!(points(&rules, &game, "writer"), 0);
    let mut older = rules.clone();
    older
        .beliefs
        .get_mut("divine_spark")
        .unwrap()
        .modifier_rules
        .clear();
    rules
        .beliefs
        .get_mut("divine_spark")
        .unwrap()
        .modifier_rules[1]
        .operations = vec![Add(Value::GreatPersonPoints {
        class: Class::Scientist,
        amount: 135,
    })];
    assert_eq!(points(&older, &game, "scientist"), 100);
    assert_eq!(points(&rules, &game, "scientist"), 135);

    game.players
        .get_mut(owner)
        .unwrap()
        .governors
        .push(Governor {
            kind: "pingala".into(),
            city: Some(city),
            promotions: ["grants".into()].into(),
            ..Default::default()
        });
    game.cities.get_mut(city).unwrap().governor = Some("pingala".into());
    let mut without_pantheon = game.clone();
    without_pantheon.players.get_mut(owner).unwrap().pantheon = None;
    let city_points =
        |game| culture::city_great_people_points(&rules, game, city)[&Class::Scientist];
    assert_eq!(city_points(&game) - city_points(&without_pantheon), 270);

    rules
        .beliefs
        .get_mut("divine_spark")
        .unwrap()
        .modifier_rules[1]
        .operations = vec![Add(Value::GreatPersonPoints {
        class: Class::Scientist,
        amount: i32::MAX,
    })];
    assert_eq!(
        culture::city_great_people_points(&rules, &game, city)[&Class::Scientist],
        i32::MAX / 100,
    );
}

#[test]
fn city_belief_modifiers_reject_unsupported_conditions_and_operations() {
    use c6_sim::{
        modifier::{
            Operation::{Add, AddPercent},
            RecipientCondition, Value,
        },
        validation::validate_game,
    };
    let rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    validate_game(&rules, &game).unwrap();
    for (key, condition, operation) in [
        (
            "river_goddess",
            // Removed from the ruleset below.
            RecipientCondition::CityOperatingDistrictOnRiver(DistrictKind::Observatory),
            Add(Value::Housing(2)),
        ),
        (
            "river_goddess",
            RecipientCondition::Freshwater,
            Add(Value::Housing(2)),
        ),
        (
            "river_goddess",
            RecipientCondition::CityOperatingDistrictOnRiver(DistrictKind::HolySite),
            AddPercent(Value::Amenities(25)),
        ),
        (
            "zen_meditation",
            RecipientCondition::CityPlacedSpecialtyDistricts(0),
            Add(Value::Amenities(1)),
        ),
        (
            "zen_meditation",
            RecipientCondition::CityPlacedSpecialtyDistricts(2),
            Add(Value::Housing(2)),
        ),
    ] {
        let mut invalid = rules.clone();
        invalid.districts.remove(DistrictKind::Observatory);
        let rule = &mut invalid.beliefs.get_mut(key).unwrap().modifier_rules[0];
        rule.conditions = vec![condition];
        rule.operations = vec![operation];
        assert!(validate_game(&invalid, &game).unwrap_err().contains(key));
    }
}

#[test]
fn follower_modifier_validation_rejects_unsupported_declarations() {
    use c6_sim::{
        modifier::{Operation, RecipientCondition, RecipientKind, Value, YieldChannel},
        rules::Ruleset,
        validation::validate_game,
    };
    let rules = stock_ruleset();
    let mut partial = Ruleset::default();
    partial
        .buildings
        .insert("shrine".into(), Default::default());
    religion::install_rules(&mut partial);
    assert_eq!(
        partial.beliefs["feed_the_world"].modifier_rules,
        rules.beliefs["feed_the_world"].modifier_rules[..1],
    );
    assert_eq!(
        partial.beliefs["choral_music"].modifier_rules,
        rules.beliefs["choral_music"].modifier_rules[..1],
    );

    let game = new_game(&rules, GameConfig::default()).unwrap();
    validate_game(&rules, &game).unwrap();
    let mut wrong_recipient = rules.clone();
    wrong_recipient
        .beliefs
        .get_mut("feed_the_world")
        .unwrap()
        .modifier_rules[0]
        .recipient = RecipientKind::Plot;
    assert!(
        validate_game(&wrong_recipient, &game)
            .unwrap_err()
            .contains("Building condition")
    );
    let mut wrong_operation = rules.clone();
    wrong_operation
        .beliefs
        .get_mut("feed_the_world")
        .unwrap()
        .modifier_rules[0]
        .operations[0] = Operation::AddPercent(Value::Food(50));
    assert!(
        validate_game(&wrong_operation, &game)
            .unwrap_err()
            .contains("additive yields or Housing")
    );

    for (key, condition, operation) in [
        (
            "choral_music",
            Some(RecipientCondition::BuildingFamily("missing".into())),
            Operation::Add(Value::IntrinsicBuildingYield {
                source: YieldChannel::Faith,
                target: YieldChannel::Culture,
            }),
        ),
        ("choral_music", None, Operation::Add(Value::Culture(200))),
        (
            "divine_inspiration",
            Some(RecipientCondition::SameCity),
            Operation::Add(Value::Faith(400)),
        ),
        (
            "divine_inspiration",
            None,
            Operation::AddPercent(Value::Faith(50)),
        ),
    ] {
        let mut invalid = rules.clone();
        let rule = &mut invalid.beliefs.get_mut(key).unwrap().modifier_rules[0];
        if let Some(condition) = condition {
            rule.conditions = vec![condition];
        }
        rule.operations = vec![operation];
        assert!(validate_game(&invalid, &game).unwrap_err().contains(key));
    }

    let mut wrong_belief = rules;
    let follower_rule = wrong_belief.beliefs["feed_the_world"].modifier_rules[0].clone();
    wrong_belief
        .beliefs
        .get_mut("tithe")
        .unwrap()
        .modifier_rules
        .push(follower_rule);
    assert!(
        validate_game(&wrong_belief, &game)
            .unwrap_err()
            .contains("catalog Follower Belief")
    );
}

#[test]
fn founder_follower_yields_include_partial_groups_in_non_majority_cities() {
    use c6_sim::{
        modifier::{FounderYieldScope, Operation::Add, Value},
        yields::Yields,
    };

    let (mut rules, mut game, own, foreign) = fixture();
    let actor = PlayerId(0);
    let faith = found(&rules, &mut game, own);
    game.cities
        .get_mut(own)
        .unwrap()
        .religion_followers
        .insert(faith, 3);
    game.cities
        .get_mut(foreign)
        .unwrap()
        .religion_followers
        .insert(faith, 2);
    assert_eq!(
        religion::majority(game.cities.get(own).unwrap()),
        Some(faith)
    );
    assert_eq!(religion::majority(game.cities.get(foreign).unwrap()), None);

    let set_belief = |game: &mut Game, key: &str| {
        game.world.religions.get_mut(faith).unwrap().beliefs = [key.into()].into();
    };
    set_belief(&mut game, "world_church");
    assert_eq!(
        religion::founder_recurring_yields(&rules, &game, actor),
        Yields {
            culture: 125,
            ..Yields::ZERO
        }
    );
    set_belief(&mut game, "cross_cultural_dialogue");
    assert_eq!(
        religion::founder_recurring_yields(&rules, &game, actor),
        Yields {
            science: 125,
            ..Yields::ZERO
        }
    );

    let effect = &mut rules
        .beliefs
        .get_mut("cross_cultural_dialogue")
        .unwrap()
        .founder_yield_modifiers[0];
    effect.scope = FounderYieldScope::Followers {
        group_size: 2.try_into().unwrap(),
    };
    effect.operations = vec![Add(Value::Science(175))];
    assert_eq!(
        religion::founder_recurring_yields(&rules, &game, actor),
        Yields {
            science: 437,
            ..Yields::ZERO
        }
    );
}

#[test]
fn founder_city_effects_credit_the_founder_and_preserve_mvemba() {
    use c6_sim::{
        modifier::{Operation, Value},
        yields::Yields,
    };
    let (mut rules, mut game, own, foreign) = fixture();
    let founder = PlayerId(0);
    let adopter = PlayerId(1);
    let faith = found(&rules, &mut game, own);
    religion::add_pressure(&mut game, foreign, faith, 600);
    game.players.get_mut(adopter).unwrap().leader = "trajan".into();

    assert_eq!(
        religion::founder_recurring_yields(&rules, &game, founder),
        Yields {
            gold: 600,
            ..Yields::ZERO
        }
    );
    assert_eq!(
        religion::founder_recurring_yields(&rules, &game, adopter),
        Yields::ZERO
    );
    let founder_gold = game.players.get(founder).unwrap().gold.cents();
    let adopter_gold = game.players.get(adopter).unwrap().gold.cents();
    religion::on_player_turn(&rules, &mut game, founder);
    religion::on_player_turn(&rules, &mut game, adopter);
    assert_eq!(
        game.players.get(founder).unwrap().gold.cents() - founder_gold,
        600
    );
    assert_eq!(
        game.players.get(adopter).unwrap().gold.cents(),
        adopter_gold
    );
    game.players.get_mut(adopter).unwrap().leader = "mvemba_a_nzinga".into();
    assert_eq!(
        religion::founder_recurring_yields(&rules, &game, adopter).gold,
        600
    );

    game.world.religions.get_mut(faith).unwrap().beliefs = ["pilgrimage".into()].into();
    let founder_faith = game.players.get(founder).unwrap().faith.hundredths();
    religion::on_player_turn(&rules, &mut game, founder);
    assert_eq!(
        game.players.get(founder).unwrap().faith.hundredths() - founder_faith,
        400
    );

    rules
        .beliefs
        .get_mut("pilgrimage")
        .unwrap()
        .founder_yield_modifiers[0]
        .operations = vec![Operation::Add(Value::Faith(i32::MAX))];
    religion::on_player_turn(&rules, &mut game, founder);
    assert_eq!(
        game.players.get(founder).unwrap().faith.raw_q8(),
        i64::from(i32::MAX)
    );

    rules
        .beliefs
        .get_mut("pilgrimage")
        .unwrap()
        .founder_yield_modifiers[0]
        .operations = vec![Operation::Add(Value::Faith(i32::MIN))];
    religion::on_player_turn(&rules, &mut game, founder);
    assert_eq!(game.players.get(founder).unwrap().faith.raw_q8(), -1);
}

#[test]
fn sacred_places_counts_only_majority_cities_once_each() {
    use c6_sim::yields::Yields;
    let (rules, mut game, own, foreign) = fixture();
    let actor = PlayerId(0);
    let faith = found(&rules, &mut game, own);
    game.world.religions.get_mut(faith).unwrap().beliefs = ["sacred_places".into()].into();
    game.cities
        .get_mut(foreign)
        .unwrap()
        .religion_followers
        .insert(faith, 2);
    game.world.wonders.insert(WonderKind::Pyramids, foreign);
    assert_eq!(
        religion::founder_recurring_yields(&rules, &game, actor),
        Yields::ZERO
    );

    game.world.wonders.insert(WonderKind::Stonehenge, own);
    game.world.wonders.insert(WonderKind::HangingGardens, own);
    assert_eq!(
        religion::founder_recurring_yields(&rules, &game, actor),
        Yields {
            gold: 200,
            science: 200,
            culture: 200,
            faith: 200,
            ..Yields::ZERO
        }
    );
}

#[test]
fn older_founder_definitions_keep_stock_yields_alongside_legacy_modifiers() {
    use c6_sim::{
        modifier::{Condition, Effect, Modifier, Target},
        rules::BeliefDef,
    };
    let (mut rules, mut game, own, _) = fixture();
    let actor = PlayerId(0);
    found(&rules, &mut game, own);

    let mut legacy = rules.beliefs["tithe"].clone();
    legacy.modifiers.push(Modifier {
        target: Target::Unit,
        condition: Condition::Always,
        effect: Effect::ReligiousStrength(5),
    });
    let mut json = serde_json::to_value(legacy).unwrap();
    json.as_object_mut()
        .unwrap()
        .remove("founder_yield_modifiers")
        .unwrap();
    let decoded: BeliefDef = serde_json::from_value(json.clone()).unwrap();
    assert!(decoded.founder_yield_modifiers.is_empty());
    assert_eq!(serde_json::to_value(&decoded).unwrap(), json);
    rules.beliefs.insert("tithe".into(), decoded);
    let initial = new_game(&rules, GameConfig::default()).unwrap();
    c6_sim::validation::validate_game(&rules, &initial).unwrap();
    assert_eq!(
        religion::founder_recurring_yields(&rules, &game, actor).gold,
        300
    );
    rules.beliefs.remove("tithe");
    assert_eq!(
        religion::founder_recurring_yields(&rules, &game, actor).gold,
        300
    );
}

#[test]
fn founder_yield_modifiers_validate_scope_operations_and_belief_category() {
    use c6_sim::{
        modifier::{FounderYieldModifier, FounderYieldScope, Operation, Value},
        validation::validate_game,
    };
    let mut rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    let effects = rules.beliefs["tithe"].founder_yield_modifiers.clone();
    let effect = &mut rules
        .beliefs
        .get_mut("tithe")
        .unwrap()
        .founder_yield_modifiers[0];
    effect.operations[0] = Operation::AddPercent(Value::Gold(30));
    assert!(
        validate_game(&rules, &game)
            .unwrap_err()
            .contains("requires additive Gold")
    );

    let effect = &mut rules
        .beliefs
        .get_mut("tithe")
        .unwrap()
        .founder_yield_modifiers[0];
    effect.operations[0] = Operation::Add(Value::Gold(30));
    effect.scope = FounderYieldScope::MajorityCityDistricts(DistrictKind::Observatory);
    let observatory = rules.districts.remove(DistrictKind::Observatory).unwrap();
    assert!(
        validate_game(&rules, &game)
            .unwrap_err()
            .contains("named district to exist")
    );
    rules
        .districts
        .insert(DistrictKind::Observatory, observatory);

    rules
        .beliefs
        .get_mut("tithe")
        .unwrap()
        .founder_yield_modifiers = effects.clone();
    rules
        .beliefs
        .get_mut("fertility_rites")
        .unwrap()
        .founder_yield_modifiers = effects;
    assert!(
        validate_game(&rules, &game)
            .unwrap_err()
            .contains("require a catalog Founder Belief")
    );

    let zero_group = serde_json::json!({
        "scope": { "Followers": { "group_size": 0 } },
        "operations": [{ "Add": { "Science": 100 } }],
    });
    assert!(serde_json::from_value::<FounderYieldModifier>(zero_group).is_err());
}

#[test]
fn unique_founder_districts_use_their_registered_base_families() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let site = g.cities.get(a).unwrap().districts[0];
    g.districts.get_mut(site).unwrap().kind = DistrictKind::Lavra;
    for (kind, plot) in [
        (DistrictKind::Seowon, 12),
        (DistrictKind::Suguba, 13),
        (DistrictKind::Acropolis, 14),
    ] {
        let id = g.districts.insert(District {
            city: a,
            kind: kind.into(),
            plot: PlotId(plot),
            ..Default::default()
        });
        g.cities.get_mut(a).unwrap().districts.push(id);
    }
    let beliefs = &mut g.world.religions.get_mut(faith).unwrap().beliefs;
    beliefs.remove("tithe");
    beliefs.insert("stewardship".into());
    let before = g.players.get(PlayerId(0)).unwrap().clone();
    religion::on_player_turn(&r, &mut g, PlayerId(0));
    let p = g.players.get(PlayerId(0)).unwrap();
    assert_eq!(p.gold.cents() - before.gold.cents(), 100);
    // Founder Science is credited once with frozen city income by ordinary
    // settlement, rather than again by this later religion-system helper.
    assert_eq!(p.research.overflow, before.research.overflow);
    assert_eq!(
        religion::founder_recurring_yields(&r, &g, PlayerId(0)).science,
        100
    );
    let beliefs = &mut g.world.religions.get_mut(faith).unwrap().beliefs;
    beliefs.remove("stewardship");
    beliefs.insert("lay_ministry".into());
    let before = g.players.get(PlayerId(0)).unwrap().clone();
    religion::on_player_turn(&r, &mut g, PlayerId(0));
    let p = g.players.get(PlayerId(0)).unwrap();
    assert_eq!(p.faith.hundredths() - before.faith.hundredths(), 100);
    // Founder Culture now shares the frozen national recurring boundary too.
    assert_eq!(p.civic_research.overflow, before.civic_research.overflow);
    assert_eq!(
        religion::founder_recurring_yields(&r, &g, PlayerId(0)).culture,
        100
    );

    let district_ids = &g.cities.get(a).unwrap().districts;
    let [seowon, acropolis] = [district_ids[1], district_ids[3]];
    g.districts.get_mut(seowon).unwrap().pillaged = true;
    g.districts.get_mut(acropolis).unwrap().pillaged = true;
    let lay_ministry = religion::founder_recurring_yields(&r, &g, PlayerId(0));
    assert_eq!((lay_ministry.culture, lay_ministry.faith), (0, 100));

    let beliefs = &mut g.world.religions.get_mut(faith).unwrap().beliefs;
    beliefs.remove("lay_ministry");
    beliefs.insert("stewardship".into());
    let stewardship = religion::founder_recurring_yields(&r, &g, PlayerId(0));
    assert_eq!((stewardship.science, stewardship.gold), (0, 100));
}

#[test]
fn religion_choices_do_not_read_foreign_unit_faith_or_rng() {
    use c6_sim::{Simulator, action_space::Availability, systems::SystemCommand};

    let (r, mut g, a, _) = fixture();
    assert_eq!(g.board.distance(PlotId(10), PlotId(11)), Some(1));
    let faith = found(&r, &mut g, a);
    let own = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    let enemy = add_unit(&mut g, PlayerId(1), PlotId(11), "apostle", Some(faith), 3);
    c6_sim::visibility::refresh_visibility(&r, &mut g);
    let mut sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let state = serde_json::to_value(&sim.game).unwrap();
    let choices = |sim: &Simulator| sim.player_view().unwrap().religion_unit_options(own);
    let first = choices(&sim);
    let attack = c6_sim::Command::System(SystemCommand::Religion(Command::TheologicalCombat {
        attacker: own,
        defender: enemy,
    }));
    assert!(first.iter().any(|family| {
        matches!(family.availability, Availability::Conditional { .. })
            && family.choices.contains(&attack)
    }));
    assert_eq!(state, serde_json::to_value(&sim.game).unwrap());

    let unit = sim.game.units.get_mut(enemy).unwrap();
    unit.religion = None;
    unit.charges = 0;
    unit.promotions.insert("debater".into());
    assert_eq!(
        serde_json::to_value(first).unwrap(),
        serde_json::to_value(choices(&sim)).unwrap()
    );
}

#[test]
fn founding_choices_expose_full_additional_categories_and_name_constraints() {
    use c6_sim::{Simulator, action_space::ActionFamily};
    let (r, mut g, a, _) = fixture();
    religion::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::SelectPantheon {
            belief: "god_of_the_sea".into(),
        },
    );
    let prophet = add_unit(&mut g, PlayerId(0), PlotId(10), "great_prophet", None, 0);
    let sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let view = sim.player_view().unwrap();
    let family = view.religion_founding_options(prophet).unwrap();
    let ActionFamily::FoundReligion(options) = family.choices else {
        panic!("expected compound founding choices");
    };
    for additional in ["tithe", "mosque", "holy_order"] {
        let cmd = Command::Found {
            prophet,
            city: a,
            name: "Policy chooses this name".into(),
            additional_belief: additional.into(),
            follower: "choral_music".into(),
        };
        assert!(options.contains(&cmd));
        assert!(religion::validate(&sim.rules, &sim.game, PlayerId(0), &cmd).is_ok());
    }
    assert!(!options.name.contains(" "));
}

#[test]
fn stock_founding_symbol_catalog_and_sampling_are_independent_of_legacy_names() {
    use c6_sim::{
        Simulator,
        action_space::ActionFamily,
        religion::{
            CustomReligionSymbol, NamedReligionSymbol, ReligionSymbol, ReligionSymbolChoice,
        },
        rng::Rng,
        systems::SystemCommand,
    };

    let (rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    let plot = game.cities.get(city).unwrap().plot;
    let prophet = add_unit(&mut game, actor, plot, "great_prophet", None, 0);
    game.players.get_mut(actor).unwrap().pantheon = Some("god_of_the_sea".into());
    let legacy = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Catholicism".into(),
        ..Default::default()
    });
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let view = sim.player_view().unwrap();
    let ActionFamily::FoundReligion(options) =
        view.religion_founding_options(prophet).unwrap().choices
    else {
        panic!("expected compound founding choices");
    };
    assert_eq!(options.symbols, ReligionSymbol::ALL);
    assert_eq!(
        options
            .symbols
            .iter()
            .map(|s| s.native_order())
            .collect::<Vec<_>>(),
        (0..24).collect::<Vec<_>>()
    );
    assert_eq!(
        options.symbols[0],
        ReligionSymbol::Named(NamedReligionSymbol::Buddhism)
    );
    assert_eq!(
        options.symbols[23],
        ReligionSymbol::Custom(CustomReligionSymbol::Twelve)
    );

    let mut stock_rng = Rng::new(19);
    let mut legacy_rng = stock_rng.clone();
    let mut symbol_free = options.clone();
    symbol_free.symbols.clear();
    let sample = options.sample(&mut stock_rng).unwrap();
    assert!(options.contains(&sample));
    let Command::FoundWithSymbol {
        prophet,
        city,
        choice,
        additional_belief,
        follower,
    } = sample
    else {
        panic!("stock sampling should select a symbol");
    };
    assert_eq!(
        choice,
        ReligionSymbolChoice::Custom {
            symbol: CustomReligionSymbol::One,
            name: options.suggested_name.clone(),
        }
    );
    assert_eq!(
        symbol_free.sample(&mut legacy_rng).unwrap(),
        Command::Found {
            prophet,
            city,
            name: options.suggested_name,
            additional_belief,
            follower,
        }
    );
    assert_eq!(stock_rng, legacy_rng);

    let symbol = NamedReligionSymbol::Catholicism;
    let command = c6_sim::Command::System(SystemCommand::Religion(Command::FoundWithSymbol {
        prophet,
        city,
        choice: ReligionSymbolChoice::Named(symbol),
        additional_belief: "tithe".into(),
        follower: "choral_music".into(),
    }));
    assert!(view.allows(&command).unwrap());
    assert!(view.action_space().unwrap().contains(&command));
    sim.execute(actor, command).unwrap();
    let id = sim.game.players.get(actor).unwrap().religion.unwrap();
    assert_eq!(
        sim.game.world.religions.get(id).unwrap().name,
        "Catholicism"
    );
    assert_eq!(
        religion::religion_symbol(&sim.game, id),
        Some(ReligionSymbol::Named(symbol))
    );
    assert_eq!(religion::religion_symbol(&sim.game, legacy), None);
}

#[test]
fn stock_custom_symbols_stay_claimed_after_defeat_and_allow_duplicate_labels() {
    use c6_sim::{
        Simulator,
        action_space::ActionFamily,
        religion::{CustomReligionSymbol, ReligionSymbol, ReligionSymbolChoice},
        systems::SystemCommand,
    };

    let (rules, mut game, home, rival) = fixture();
    let founder = PlayerId(0);
    let next = PlayerId(1);
    let home_plot = game.cities.get(home).unwrap().plot;
    let rival_plot = game.cities.get(rival).unwrap().plot;
    let home_prophet = add_unit(&mut game, founder, home_plot, "great_prophet", None, 0);
    let rival_prophet = add_unit(&mut game, next, rival_plot, "great_prophet", None, 0);
    game.players.get_mut(founder).unwrap().pantheon = Some("god_of_the_sea".into());
    game.players.get_mut(next).unwrap().pantheon = Some("divine_spark".into());
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let custom = |prophet, city, symbol, name: &str, additional: &str, follower: &str| {
        c6_sim::Command::System(SystemCommand::Religion(Command::FoundWithSymbol {
            prophet,
            city,
            choice: ReligionSymbolChoice::Custom {
                symbol,
                name: name.into(),
            },
            additional_belief: additional.into(),
            follower: follower.into(),
        }))
    };
    let first = |name| {
        custom(
            home_prophet,
            home,
            CustomReligionSymbol::One,
            name,
            "tithe",
            "choral_music",
        )
    };
    let original = serde_json::to_value(&sim.game).unwrap();
    assert!(
        original["systems"]["religion"]
            .get("religion_symbols")
            .is_none()
    );
    let legacy: Game = serde_json::from_value(original.clone()).unwrap();
    assert!(legacy.systems.religion.religion_symbols.is_empty());
    let actions = sim.player_view().unwrap().action_space().unwrap();
    let overlong = "x".repeat(33);
    for name in ["", "   ", "sET RELIGION NAME", &overlong] {
        let invalid = first(name);
        let view = sim.player_view().unwrap();
        assert!(!view.allows(&invalid).unwrap());
        assert!(!actions.contains(&invalid));
        assert!(sim.execute(founder, invalid).is_err());
        assert_eq!(serde_json::to_value(&sim.game).unwrap(), original);
    }

    let label = "  Shared Label  ";
    sim.execute(founder, first(label)).unwrap();
    let first_id = sim.game.players.get(founder).unwrap().religion.unwrap();
    sim.game.players.get_mut(founder).unwrap().alive = false;
    sim.game.active_player = next;
    sim.game = serde_json::from_str(&serde_json::to_string(&sim.game).unwrap()).unwrap();
    assert!(religion::validate_state(&sim.rules, &sim.game).is_ok());
    let second = |symbol| {
        custom(
            rival_prophet,
            rival,
            symbol,
            label,
            "mosque",
            "feed_the_world",
        )
    };
    let view = sim.player_view().unwrap();
    let ActionFamily::FoundReligion(options) = view
        .religion_founding_options(rival_prophet)
        .unwrap()
        .choices
    else {
        panic!("expected compound founding choices");
    };
    assert!(
        !options
            .symbols
            .contains(&ReligionSymbol::Custom(CustomReligionSymbol::One))
    );
    assert!(
        options
            .symbols
            .contains(&ReligionSymbol::Custom(CustomReligionSymbol::Two))
    );
    let colliding = second(CustomReligionSymbol::One);
    let distinct = second(CustomReligionSymbol::Two);
    assert!(!view.allows(&colliding).unwrap());
    assert!(view.allows(&distinct).unwrap());
    let actions = view.action_space().unwrap();
    assert!(!actions.contains(&colliding));
    assert!(actions.contains(&distinct));
    let before_collision = serde_json::to_value(&sim.game).unwrap();
    assert!(sim.execute(next, colliding).is_err());
    assert_eq!(serde_json::to_value(&sim.game).unwrap(), before_collision);
    sim.execute(next, distinct).unwrap();
    let second_id = sim.game.players.get(next).unwrap().religion.unwrap();
    assert_ne!(first_id, second_id);
    for (id, symbol) in [
        (first_id, CustomReligionSymbol::One),
        (second_id, CustomReligionSymbol::Two),
    ] {
        assert_eq!(
            religion::religion_symbol(&sim.game, id),
            Some(ReligionSymbol::Custom(symbol))
        );
        assert_eq!(sim.game.world.religions.get(id).unwrap().name, label);
    }
    assert!(religion::validate_state(&sim.rules, &sim.game).is_ok());
}

#[test]
fn stock_prophet_founding_settles_completed_sites_against_remaining_pressure() {
    use c6_sim::{production::ConstructionStatus, setup::GameSpeed};

    let (rules, mut game, home, foreign) = fixture();
    let actor = PlayerId(0);
    let mut other_city = |plot, population| {
        let city = game.cities.insert(City {
            owner: actor,
            founder: actor,
            plot: PlotId(plot),
            population,
            ..Default::default()
        });
        game.players.get_mut(actor).unwrap().cities.push(city);
        city
    };
    let lavra = other_city(12, 3);
    let stonehenge = other_city(13, 4);
    let unfinished = other_city(14, 3);
    for (city, kind, construction) in [
        (lavra, DistrictKind::Lavra, ConstructionStatus::Complete),
        (
            unfinished,
            DistrictKind::HolySite,
            ConstructionStatus::Placed,
        ),
    ] {
        let plot = game.cities.get(city).unwrap().plot;
        let district = game.districts.insert(District {
            city,
            kind: kind.into(),
            plot,
            construction,
            pillaged: city == lavra,
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
    }
    game.world
        .wonders
        .insert(WonderKind::Stonehenge, stonehenge);
    game.world.pillaged_wonders.insert(WonderKind::Stonehenge);
    game.systems.environment.speed_percent = GameSpeed::Marathon.percent();
    let rival = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        ..Default::default()
    });
    for (city, secular) in [(home, 200), (lavra, 901), (stonehenge, 875)] {
        game.systems.religion.secular_pressure.insert(city, secular);
        religion::add_pressure(&mut game, city, rival, 4000);
        let state = game.cities.get_mut(city).unwrap();
        state.religious_pressure_subunits.insert(rival, 127);
        assert_eq!(religion::majority(state), Some(rival));
    }

    let founded = found(&rules, &mut game, home);
    for (city, expected, subunits, secular) in [
        (home, 800, 0, 200),
        (lavra, 1202, 85, 901),
        (stonehenge, 876, 0, 875),
    ] {
        let state = game.cities.get(city).unwrap();
        assert_eq!(state.religious_pressure, [(founded, expected)].into());
        assert_eq!(
            state
                .religious_pressure_subunits
                .get(&founded)
                .copied()
                .unwrap_or(0),
            subunits
        );
        assert_eq!(state.religious_pressure_order, [founded]);
        assert_eq!(religion::majority(state), Some(founded));
        assert_eq!(
            state.religion_status.as_ref().unwrap().initiated,
            [founded].into()
        );
        assert_eq!(game.systems.religion.secular_pressure[&city], secular);
    }
    for city in [foreign, unfinished] {
        assert!(game.cities.get(city).unwrap().religious_pressure.is_empty());
    }
}

#[test]
fn founding_converts_selected_cities_in_order_and_expends_the_prophet() {
    use c6_sim::{
        Command as EngineCommand, Simulator,
        engine::GameEvent,
        systems::{self, SystemCommand},
    };
    use std::sync::Arc;

    let (rules, mut game, operating_site, foreign_site) = fixture();
    let actor = PlayerId(0);
    let holy_city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: PlotId(12),
        population: 4,
        ..Default::default()
    });
    game.players.get_mut(actor).unwrap().cities = vec![holy_city, operating_site];
    let prophet_plot = PlotId(14);
    game.world.wonders.insert(WonderKind::Stonehenge, holy_city);
    game.board.get_mut(prophet_plot).unwrap().wonder = Some(WonderKind::Stonehenge);
    let prophet = add_unit(&mut game, actor, prophet_plot, "great_prophet", None, 0);
    game.players.get_mut(actor).unwrap().pantheon = Some("god_of_the_sea".into());

    let command = SystemCommand::Religion(Command::Found {
        prophet,
        city: holy_city,
        name: "Chosen Faith".into(),
        additional_belief: "mosque".into(),
        follower: "choral_music".into(),
    });
    let mut standalone = game.clone();
    assert!(systems::validate(&rules, &standalone, actor, &command).is_ok());
    assert_eq!(
        systems::apply(&rules, &mut standalone, actor, command.clone()),
        ["religion command completed"]
    );
    let faith = standalone.players.get(actor).unwrap().religion.unwrap();
    let mut events = standalone.flow.pending_events.iter();
    for city in [holy_city, operating_site] {
        assert!(matches!(events.next(), Some(GameEvent::ReligionConverted {
            actor: None, source: religion::ConversionSource::Passive, city: actual_city,
            city_owner, religion: actual_faith,
        }) if *actual_city == city && *city_owner == actor && *actual_faith == faith));
    }
    assert!(matches!(events.next(), Some(GameEvent::ReligionFounded {
        actor: owner, religion, city,
    }) if *owner == actor && *religion == faith && *city == holy_city));
    assert!(events.next().is_none());

    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let command = EngineCommand::System(command);
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&command)
    );
    let report = sim.execute(actor, command).unwrap();
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "religion command completed")
    );
    for (city, expected) in [
        (operating_site, Some(faith)),
        (holy_city, Some(faith)),
        (foreign_site, None),
    ] {
        assert_eq!(
            religion::majority(sim.game.cities.get(city).unwrap()),
            expected
        );
    }
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.religion, Some(faith));
    assert!(!player.units.contains(&prophet));
    assert!(!sim.game.units.contains(prophet));
    let founded = sim.game.world.religions.get(faith).unwrap();
    assert_eq!(founded.holy_city, Some(holy_city));
    assert_eq!(founded.name, "Chosen Faith");
    assert_eq!(
        founded.beliefs,
        ["god_of_the_sea", "mosque", "choral_music"]
            .map(str::to_owned)
            .into()
    );
    assert!(sim.game.systems.environment.historic_moments[&actor].contains("religion-founded"));
}

#[test]
fn unseen_remembered_deployment_owner_is_conditional() {
    use c6_sim::{Simulator, action_space::Availability, systems::SystemCommand};

    let (rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let center = game.cities.get(city).unwrap().plot;
    let candidates = game.board.neighbors(center);
    let hidden = candidates
        .iter()
        .copied()
        .find(|&plot| plot != PlotId(11) && !game.units.iter().any(|(_, unit)| unit.plot == plot))
        .unwrap();
    let player = game.players.get_mut(actor).unwrap();
    player.capital = Some(city);
    for plot in std::iter::once(center).chain(candidates) {
        let tile = if plot == hidden {
            Plot {
                terrain: Terrain::Grassland,
                owner: Some(rival),
                ..Default::default()
            }
        } else {
            Plot {
                terrain: Terrain::Mountain,
                ..Default::default()
            }
        };
        player.known_plots.insert(plot, tile.clone());
        player.visible.insert(plot);
        *game.board.get_mut(plot).unwrap() = tile;
    }
    player.visible.remove(&hidden);

    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let command = c6_sim::Command::System(SystemCommand::Religion(Command::SelectPantheon {
        belief: "fertility_rites".into(),
    }));
    let availability = |sim: &Simulator| {
        let view = sim.player_view().unwrap();
        assert!(!view.is_visible(hidden));
        assert_eq!(view.known_plot(hidden).unwrap().owner, Some(rival));
        view.pantheon_options()
            .into_iter()
            .find(|family| family.choices.contains(&command))
            .map(|family| family.availability)
    };
    let expected = availability(&sim);
    assert!(matches!(expected, Some(Availability::Conditional { .. })));
    assert!(sim.validate(actor, &command).is_err());
    sim.game.board.get_mut(hidden).unwrap().owner = Some(actor);
    assert!(sim.validate(actor, &command).is_ok());
    assert_eq!(availability(&sim), expected);
}

#[test]
fn congress_religion_resolution_controls_combat_and_foreign_condemnation() {
    use c6_sim::{
        Simulator,
        action_space::Availability,
        congress::{Enactment, Resolution, Side, Target},
        systems::SystemCommand,
    };
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    assert_eq!(
        religion::founded_worship_building(&r, &g, PlayerId(0)),
        None
    );
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("mosque".into());
    assert_eq!(
        religion::founded_worship_building(&r, &g, PlayerId(0)),
        Some("mosque")
    );
    assert_eq!(
        religion::founded_worship_building(&r, &g, PlayerId(1)),
        None
    );
    let rival = g.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Rival".into(),
        beliefs: Default::default(),
        holy_city: None,
    });
    let apostle = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    let defender = add_unit(&mut g, PlayerId(1), PlotId(11), "apostle", Some(rival), 3);
    let combat = Command::TheologicalCombat {
        attacker: apostle,
        defender,
    };
    assert!(religion::validate(&r, &g, PlayerId(0), &combat).is_ok());
    let mut ordinary = g.clone();
    religion::apply(&r, &mut ordinary, PlayerId(0), combat.clone());
    g.systems.congress.active.push(Enactment {
        resolution: Resolution::WorldReligion,
        side: Side::A,
        target: Target::Religion(faith),
        expires: g.turn + 20,
    });
    let mut favored = g.clone();
    religion::apply(&r, &mut favored, PlayerId(0), combat);
    assert!(favored.units.get(defender).unwrap().hp < ordinary.units.get(defender).unwrap().hp);
    let military = add_unit(&mut g, PlayerId(0), PlotId(11), "warrior", None, 0);
    let condemn = Command::Condemn {
        military,
        religious: defender,
    };
    assert!(religion::validate(&r, &g, PlayerId(0), &condemn).is_err());
    g.systems.congress.active.push(Enactment {
        resolution: Resolution::WorldReligion,
        side: Side::B,
        target: Target::Religion(rival),
        expires: g.turn + 20,
    });
    assert!(religion::validate(&r, &g, PlayerId(0), &condemn).is_ok());
    let sim = Simulator {
        rules: r.into(),
        game: g,
    };
    let view = sim.player_view().unwrap();
    let order = c6_sim::Command::System(SystemCommand::Religion(condemn.clone()));
    assert!(view.religion_unit_options(military).iter().any(|family| {
        matches!(family.availability, Availability::Conditional { .. })
            && family.choices.contains(&order)
    }));
    let Simulator {
        rules: r,
        game: mut g,
    } = sim;
    let own = add_unit(
        &mut g,
        PlayerId(0),
        PlotId(11),
        "missionary",
        Some(rival),
        3,
    );
    assert!(
        religion::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Condemn {
                military,
                religious: own
            }
        )
        .is_err()
    );
    let before = g.players.get(PlayerId(0)).unwrap().diplomatic_favor;
    religion::apply(&r, &mut g, PlayerId(0), condemn);
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().diplomatic_favor,
        before + 25
    );
    assert!(!g.units.contains(defender));
}

#[test]
fn active_spread_reports_actual_actor_when_converting_a_holy_city() {
    use c6_sim::congress::EmergencyKind;
    let (r, mut g, a, b) = fixture();
    let [founder, victim] = [PlayerId(0), PlayerId(1)];
    let faith = found(&r, &mut g, a);
    let rival = g.world.religions.insert(Religion {
        founder: victim,
        name: "Rival".into(),
        beliefs: Default::default(),
        holy_city: Some(b),
    });
    let actor = g.players.insert(Player {
        alive: true,
        kind: PlayerKind::Major,
        met: [founder].into(),
        ..Default::default()
    });
    let actor_faith = g.world.religions.insert(Religion {
        founder: actor,
        ..Default::default()
    });
    let actor_state = g.players.get_mut(actor).unwrap();
    actor_state.visible.insert(PlotId(11));
    actor_state.religion = Some(actor_faith);
    g.players.get_mut(victim).unwrap().met.insert(founder);
    let c = g.cities.get_mut(b).unwrap();
    c.population = 1;
    c.religious_pressure = [(rival, 10)].into();
    c.religion_followers = [(rival, 1)].into();
    let missionary = add_unit(&mut g, actor, PlotId(10), "missionary", Some(faith), 3);
    let spread = Command::Spread {
        unit: missionary,
        city: b,
    };
    assert!(religion::validate(&r, &g, actor, &spread).is_ok());
    religion::apply(&r, &mut g, actor, spread);
    assert_eq!(religion::majority(g.cities.get(b).unwrap()), Some(faith));
    let conversion = g.systems.diplomacy.conversions.last().unwrap();
    assert_eq!(
        (conversion.by, conversion.victim, conversion.city),
        (actor, victim, b)
    );
    let opportunity = &g.systems.congress.opportunities[0];
    assert_eq!(
        opportunity.kind,
        EmergencyKind::Religious {
            victim,
            aggressor: founder,
            city: b,
            religion: faith,
        }
    );
    assert_eq!(opportunity.eligible_proposers, [victim, actor]);
}

#[test]
fn religious_defender_receives_independent_fort_automatic_fortification() {
    let (r, mut plain, a, b) = fixture();
    let faith = found(&r, &mut plain, a);
    let rival = plain.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Rival".into(),
        holy_city: Some(b),
        ..Default::default()
    });
    let attacker = add_unit(
        &mut plain,
        PlayerId(0),
        PlotId(10),
        "apostle",
        Some(faith),
        3,
    );
    let defender = add_unit(
        &mut plain,
        PlayerId(1),
        PlotId(11),
        "apostle",
        Some(rival),
        3,
    );
    let mut fortified = plain.clone();
    fortified.board.get_mut(PlotId(11)).unwrap().improvement = Some(Improvement {
        kind: "fort".into(),
        pillaged: false,
    });
    fortified.units.get_mut(defender).unwrap().fortified_turns = 2;
    assert!(!r.units["apostle"].can_fortify);
    let command = Command::TheologicalCombat { attacker, defender };
    religion::apply(&r, &mut plain, PlayerId(0), command.clone());
    religion::apply(&r, &mut fortified, PlayerId(0), command);
    assert!(fortified.units.get(defender).unwrap().hp > plain.units.get(defender).unwrap().hp);
    assert!(fortified.units.get(attacker).unwrap().hp < plain.units.get(attacker).unwrap().hp);
    assert_eq!(plain.rng, fortified.rng);
}

#[path = "support/government.rs"]
mod government_fixture;
#[test]
fn founder_income_stays_suppressed_even_on_zero_remaining_foreign_interval() {
    let (r, mut g, a, _) = fixture();
    found(&r, &mut g, a);
    assert_eq!(
        religion::founder_recurring_yields(&r, &g, PlayerId(0)).gold,
        300
    );
    government_fixture::enter(&r, &mut g, PlayerId(0));
    for left in [3, 1, 0] {
        g.players.get_mut(PlayerId(0)).unwrap().government_phase =
            c6_sim::government::GovernmentPhase::Anarchy {
                remaining_owner_settlements: left,
            };
        let before = g.players.get(PlayerId(0)).unwrap().clone();
        religion::on_player_turn(&r, &mut g, PlayerId(0));
        let after = g.players.get(PlayerId(0)).unwrap();
        assert_eq!(
            (after.gold.cents(), after.faith),
            (before.gold.cents(), before.faith)
        );
        assert_eq!(after.research.overflow, before.research.overflow);
        assert_eq!(
            after.civic_research.overflow,
            before.civic_research.overflow
        );
    }
}

#[test]
fn religion_orders_match_full_choices_for_owned_scopes_and_visible_contacts() {
    use c6_sim::{
        Simulator,
        action_space::Availability,
        systems::{PendingCapture, SystemCommand},
    };
    use std::sync::Arc;

    let (rules, mut game, home, rival_city) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let home_plot = game.cities.get(home).unwrap().plot;
    let rival_plot = game.cities.get(rival_city).unwrap().plot;
    let faith = found(&rules, &mut game, home);
    let rival_faith = game.world.religions.insert(Religion {
        founder: rival,
        name: "Rival".into(),
        ..Default::default()
    });
    for plot in [home_plot, rival_plot] {
        let tile = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
        *game.board.get_mut(plot).unwrap() = tile.clone();
        game.players
            .get_mut(actor)
            .unwrap()
            .known_plots
            .insert(plot, tile);
    }
    game.board.set_river(home_plot, rival_plot, false);
    game.board.set_cliff(home_plot, rival_plot, false);
    let apostle = add_unit(&mut game, actor, home_plot, "apostle", Some(faith), 3);
    let staging = adjacent_only(&game, rival_plot, home_plot);
    let missionary = add_unit(&mut game, actor, staging, "missionary", Some(faith), 3);
    let inquisitor = add_unit(&mut game, actor, home_plot, "inquisitor", Some(faith), 0);
    let defender = add_unit(
        &mut game,
        rival,
        rival_plot,
        "missionary",
        Some(rival_faith),
        3,
    );
    let injured = add_unit(&mut game, rival, rival_plot, "apostle", Some(faith), 3);
    game.units.get_mut(injured).unwrap().hp = 70;
    game.diplomacy.relation_mut(actor, rival).alliance = true;
    let guru = add_unit(&mut game, actor, home_plot, "guru", Some(faith), 2);
    game.systems
        .religion
        .promotion_choices
        .insert(apostle, vec!["orator".into()]);
    // Allow the Apostle's founder abilities from disclosed city territory.
    let military = add_unit(&mut game, actor, rival_plot, "warrior", None, 0);
    game.diplomacy.relation_mut(actor, rival).at_war = true;
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };

    let order = |command| c6_sim::Command::System(SystemCommand::Religion(command));
    let assert_admission = |sim: &Simulator, cases: &[(Command, bool)]| {
        let view = sim.player_view().unwrap();
        let actions = view.action_space().unwrap();
        for (command, expected) in cases {
            let wrapped = order(command.clone());
            assert_eq!(view.allows(&wrapped).unwrap(), *expected, "{wrapped:?}");
            assert_eq!(actions.contains(&wrapped), *expected, "{wrapped:?}");
        }
    };
    let spread = Command::Spread {
        unit: missionary,
        city: rival_city,
    };
    let attack = Command::TheologicalCombat {
        attacker: inquisitor,
        defender,
    };
    let heal = Command::Heal { guru };
    let condemn = Command::Condemn {
        military,
        religious: defender,
    };
    let promote = Command::Promote {
        apostle,
        promotion: "orator".into(),
    };
    let inquisition = Command::LaunchInquisition { apostle };
    let own_purchase = Command::Purchase {
        city: home,
        kind: "missionary".into(),
    };

    assert_admission(
        &sim,
        &[
            (spread.clone(), true),
            (attack.clone(), true),
            (heal.clone(), true),
            (condemn.clone(), true),
            (promote.clone(), true),
            (inquisition.clone(), true),
            (own_purchase.clone(), true),
        ],
    );
    // The target's affiliation is private even while the unit is visible.
    sim.game.units.get_mut(defender).unwrap().religion = Some(faith);
    assert_admission(&sim, &[(attack.clone(), true)]);
    assert!(religion::validate(&sim.rules, &sim.game, actor, &attack).is_err());
    sim.game.units.get_mut(defender).unwrap().religion = Some(rival_faith);

    assert_admission(
        &sim,
        &[
            (
                Command::Spread {
                    unit: defender,
                    city: home,
                },
                false,
            ),
            (
                Command::RemoveHeresy {
                    unit: inquisitor,
                    city: rival_city,
                },
                false,
            ),
            (
                Command::Purchase {
                    city: rival_city,
                    kind: "missionary".into(),
                },
                false,
            ),
        ],
    );

    let view = sim.player_view().unwrap();
    let full = view.action_space().unwrap();
    let assert_families = |unit, expected| {
        let local = view.religion_unit_options(unit);
        for family in &local {
            let encoded = serde_json::to_value(family).unwrap();
            assert!(
                full.families
                    .iter()
                    .any(|all| serde_json::to_value(all).unwrap() == encoded)
            );
        }
        let expected = order(expected);
        let availability = local.iter().find(|f| f.choices.contains(&expected));
        availability.map(|f| f.availability.clone())
    };
    assert!(matches!(
        assert_families(inquisitor, attack.clone()),
        Some(Availability::Conditional { .. })
    ));
    assert!(matches!(
        assert_families(guru, heal.clone()),
        Some(Availability::Conditional { .. })
    ));
    assert!(matches!(
        assert_families(apostle, inquisition.clone()),
        Some(Availability::Known)
    ));

    sim.game.units.get_mut(inquisitor).unwrap().charges = 2;
    assert_admission(
        &sim,
        &[(
            Command::RemoveHeresy {
                unit: inquisitor,
                city: home,
            },
            true,
        )],
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&rival_plot);
    assert_admission(
        &sim,
        &[
            (spread, false),
            (attack, false),
            (condemn, false),
            (heal, false),
        ],
    );
    for id in [apostle, inquisitor, guru] {
        sim.game.units.get_mut(id).unwrap().plot = rival_plot;
    }
    assert_admission(&sim, &[(own_purchase.clone(), true)]);
    let choices = sim.player_view().unwrap().religion_city_options(home);
    let own_purchase = order(own_purchase);
    assert!(choices.iter().any(|f| f.choices.contains(&own_purchase)));

    sim.game.systems.pending_captures.insert(
        home,
        PendingCapture {
            captor: actor,
            previous_owner: rival,
        },
    );
    let view = sim.player_view().unwrap();
    assert!(
        view.religion_city_options(home)
            .iter()
            .any(|family| family.choices.contains(&own_purchase))
    );
    assert_admission(&sim, &[(promote, true)]);
}

#[test]
fn borrowed_religion_founding_keeps_the_compound_selection() {
    use c6_sim::{Simulator, action_space::ActionFamily, systems::SystemCommand};
    use std::sync::Arc;

    let (rules, mut game, home, rival) = fixture();
    let actor = PlayerId(0);
    let plot = game.cities.get(home).unwrap().plot;
    let prophet = add_unit(&mut game, actor, plot, "great_prophet", None, 0);
    let foreign_prophet = add_unit(&mut game, PlayerId(1), plot, "great_prophet", None, 0);
    game.players.get_mut(actor).unwrap().pantheon = Some("god_of_the_sea".into());
    game.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Religion".into(),
        ..Default::default()
    });
    let sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let view = sim.player_view().unwrap();
    let scopes: Vec<_> = view
        .religion_scopes()
        .into_iter()
        .filter(|scope| matches!(scope, DecisionScope::Founding(_)))
        .collect();
    assert_eq!(scopes, [DecisionScope::Founding(prophet)]);
    assert!(
        view.religion_scope_options(DecisionScope::Founding(foreign_prophet))
            .is_empty()
    );
    let families = view.religion_scope_options(scopes[0]);
    let [family] = families.as_slice() else {
        panic!("expected one founding family");
    };
    let ActionFamily::FoundReligion(options) = &family.choices else {
        panic!("expected compound founding choices");
    };
    assert_eq!(options.cities, [home]);
    assert_eq!(options.suggested_name, "Religion 2");
    assert!(options.followers.len() > 1 && options.additional_beliefs.len() > 1);
    assert!(view.religion_founding_options(foreign_prophet).is_none());
    let all = view.action_space().unwrap();
    for (city, name, additional, expected) in [
        (home, "A Chosen Name", "mosque", true),
        (home, "Religion", "mosque", false),
        (home, "  ", "mosque", false),
        (home, "A Chosen Name", "divine_spark", false),
        (rival, "A Chosen Name", "mosque", false),
    ] {
        let command = c6_sim::Command::System(SystemCommand::Religion(Command::Found {
            prophet,
            city,
            name: name.into(),
            additional_belief: additional.into(),
            follower: "choral_music".into(),
        }));
        assert_eq!(family.choices.contains(&command), expected, "{command:?}");
        assert_eq!(view.allows(&command).unwrap(), expected, "{command:?}");
        assert_eq!(all.contains(&command), expected, "{command:?}");
    }
}

#[test]
fn borrowed_pantheon_matches_authored_air_reward_deployment() {
    use c6_sim::{Simulator, action_space::Availability, rules::Domain, systems::SystemCommand};
    use std::sync::Arc;

    let (mut rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    rules.units.get_mut("builder").unwrap().domain = Domain::Air;
    game.players.get_mut(actor).unwrap().capital = Some(city);
    let center = game.cities.get(city).unwrap().plot;
    let airfield = game
        .board
        .neighbors(center)
        .into_iter()
        .find(|&p| p != PlotId(11))
        .unwrap();
    let aerodrome = game.districts.insert(District {
        city,
        kind: DistrictKind::Aerodrome,
        plot: airfield,
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(aerodrome);
    for plot in [center, airfield] {
        let tile = Plot {
            terrain: Terrain::Grassland,
            owner: Some(actor),
            ..Default::default()
        };
        *game.board.get_mut(plot).unwrap() = tile.clone();
        let player = game.players.get_mut(actor).unwrap();
        player.known_plots.insert(plot, tile);
        player.visible.insert(plot);
    }
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let command = c6_sim::Command::System(SystemCommand::Religion(Command::SelectPantheon {
        belief: "fertility_rites".into(),
    }));
    let assert_availability = |sim: &Simulator, expected: Option<Availability>| {
        let view = sim.player_view().unwrap();
        let option = view
            .pantheon_options()
            .into_iter()
            .find(|f| f.choices.contains(&command));
        assert_eq!(option.map(|f| f.availability), expected);
        assert_eq!(
            view.action_space().unwrap().availability(&command).cloned(),
            expected
        );
        assert_eq!(view.allows(&command).unwrap(), expected.is_some());
    };
    assert_availability(&sim, Some(Availability::Known));
    for plot in [center, airfield] {
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&plot);
    }
    let conditional = Some(Availability::Conditional {
        reason: "Requires undiscovered occupancy, ownership, or foreign religious identity".into(),
    });
    assert_availability(&sim, conditional.clone());
    sim.game.districts.get_mut(aerodrome).unwrap().pillaged = true;
    assert_availability(&sim, conditional);
    sim.game.districts.get_mut(aerodrome).unwrap().construction =
        c6_sim::production::ConstructionStatus::Placed;
    assert_availability(&sim, None);
}
