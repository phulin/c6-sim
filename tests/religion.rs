use c6_sim::model::DistrictKind;
use c6_sim::{
    Simulator,
    content::stock_ruleset,
    ids::*,
    model::*,
    religion::{self, Command},
    setup::{GameConfig, new_game},
    systems,
    yields::Yields,
};
use std::sync::Arc;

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

#[test]
fn reconcile_prunes_references_to_removed_cities_and_units() {
    let (_, mut game, removed_city, live_city) = fixture();
    let actor = PlayerId(0);
    let plot = game.cities.get(live_city).unwrap().plot;
    let removed_unit = add_unit(&mut game, actor, plot, "apostle", None, 0);
    let live_unit = add_unit(&mut game, actor, plot, "apostle", None, 0);
    let lost_holy_city = game.world.religions.insert(Religion {
        holy_city: Some(removed_city),
        ..Default::default()
    });
    let kept_holy_city = game.world.religions.insert(Religion {
        holy_city: Some(live_city),
        ..Default::default()
    });
    let religion = &mut game.systems.religion;
    religion
        .secular_pressure
        .extend([(removed_city, 24), (live_city, 32)]);
    religion
        .extra_promotions
        .extend([(removed_unit, 1), (live_unit, 2)]);
    religion.indulgence_cities.extend([
        (removed_unit, live_city),
        (live_unit, removed_city),
        (live_unit, live_city),
    ]);
    game.cities.remove(removed_city).unwrap();
    game.units.remove(removed_unit).unwrap();

    religion::reconcile(&mut game);

    let religion = &game.systems.religion;
    assert_eq!(religion.secular_pressure, [(live_city, 32)].into());
    assert_eq!(religion.extra_promotions, [(live_unit, 2)].into());
    assert_eq!(religion.indulgence_cities, [(live_unit, live_city)].into());
    assert_eq!(
        game.world.religions.get(lost_holy_city).unwrap().holy_city,
        None
    );
    assert_eq!(
        game.world.religions.get(kept_holy_city).unwrap().holy_city,
        Some(live_city)
    );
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
fn choices_are_explicit_unique_and_faith_is_spent() {
    let (r, mut g, a, _) = fixture();
    let before = g.players.get(PlayerId(0)).unwrap().faith.hundredths();
    let id = found(&r, &mut g, a);
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().faith.hundredths(),
        before - 2500
    );
    assert_eq!(g.world.religions.get(id).unwrap().beliefs.len(), 3);
    assert!(
        religion::validate(
            &r,
            &g,
            PlayerId(1),
            &Command::SelectPantheon {
                belief: "god_of_the_sea".into()
            }
        )
        .is_err()
    );
    assert_eq!(g.world.religions.get(id).unwrap().holy_city, Some(a));
    assert_eq!(religion::majority(g.cities.get(a).unwrap()), Some(id));
}
#[test]
fn spread_consumes_last_charge_and_hides_unknown_targets() {
    use c6_sim::{Command as EngineCommand, engine::Error, systems::SystemCommand};

    let (r, mut g, a, b) = fixture();
    let actor = PlayerId(0);
    let faith = found(&r, &mut g, a);
    g.cities.get_mut(b).unwrap().population = 3;
    let plot = g
        .board
        .neighbors(PlotId(11))
        .into_iter()
        .find(|&plot| {
            g.board
                .distance(plot, PlotId(10))
                .is_some_and(|distance| distance > 1)
        })
        .unwrap();
    let unit = add_unit(&mut g, actor, plot, "missionary", Some(faith), 1);
    let cmd = Command::Spread { unit, city: b };
    g.players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&PlotId(11));
    let reason = "visible city in reach and religious charge required";
    let legacy_system = SystemCommand::SpreadReligion { unit, city: b };
    let mut direct = g.clone();
    let mut system = g.clone();
    let initial = serde_json::to_value(&g).unwrap();
    assert_eq!(
        religion::validate(&r, &direct, actor, &cmd),
        Err(reason.into())
    );
    assert_eq!(
        systems::validate(&r, &system, actor, &legacy_system),
        Err(reason.into())
    );
    let rejected = vec![format!("rejected religion command: {reason}")];
    assert_eq!(
        religion::apply(&r, &mut direct, actor, cmd.clone()),
        rejected
    );
    assert_eq!(
        systems::apply(&r, &mut system, actor, legacy_system.clone()),
        rejected
    );
    for game in [&mut direct, &mut system] {
        assert_eq!(serde_json::to_value(&game).unwrap(), initial);
        game.players
            .get_mut(actor)
            .unwrap()
            .visible
            .insert(PlotId(11));
    }
    assert_eq!(religion::validate(&r, &direct, actor, &cmd), Ok(()));
    assert_eq!(
        systems::validate(&r, &system, actor, &legacy_system),
        Ok(())
    );
    let direct_events = religion::apply(&r, &mut direct, actor, cmd.clone());
    assert_eq!(direct_events, ["religion command completed"]);
    assert_eq!(
        systems::apply(&r, &mut system, actor, legacy_system.clone()),
        direct_events
    );
    assert_eq!(
        serde_json::to_value(&direct).unwrap(),
        serde_json::to_value(&system).unwrap()
    );
    assert!(!direct.units.contains(unit));
    assert!(direct.cities.get(b).unwrap().religion_followers[&faith] >= 2);

    let mut typed = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let mut legacy = Simulator {
        rules: Arc::clone(&typed.rules),
        game: typed.game.clone(),
    };
    let typed_cmd = EngineCommand::System(SystemCommand::Religion(cmd));
    let offers_spread = |sim: &Simulator| {
        sim.player_view()
            .unwrap()
            .religion_unit_options(unit)
            .iter()
            .any(|family| family.choices.contains(&typed_cmd))
    };
    assert!(!offers_spread(&typed));
    let legacy_cmd = EngineCommand::System(legacy_system);
    let expected_error = Error::Invalid(reason.into());
    let [typed_report, legacy_report] =
        [(&mut typed, typed_cmd.clone()), (&mut legacy, legacy_cmd)].map(|(sim, command)| {
            assert_eq!(sim.validate(actor, &command), Err(expected_error.clone()));
            assert_eq!(
                sim.execute(actor, command.clone()).unwrap_err(),
                expected_error
            );
            assert_eq!(serde_json::to_value(&sim.game).unwrap(), initial);
            sim.game
                .players
                .get_mut(actor)
                .unwrap()
                .visible
                .insert(PlotId(11));
            assert!(offers_spread(sim));
            assert_eq!(sim.validate(actor, &command), Ok(()));
            let report = sim.execute(actor, command).unwrap();
            assert!(report.movement.is_none());
            assert_eq!(report.next_player, None);
            assert_eq!(sim.game.phase, Phase::Finished);
            let victory = sim.game.world.winner.as_ref().unwrap();
            assert_eq!(
                (victory.player, victory.kind, victory.turn),
                (actor, VictoryKind::Religion, report.round),
            );
            assert!(report.events.starts_with(&direct_events));
            assert_eq!(sim.game.rng, direct.rng);
            serde_json::to_value(report).unwrap()
        });
    assert_eq!(typed_report, legacy_report);
    assert_eq!(
        serde_json::to_value(&typed.game).unwrap(),
        serde_json::to_value(&legacy.game).unwrap()
    );
    assert!(!typed.game.units.contains(unit));
    assert!(!typed.game.players.get(actor).unwrap().units.contains(&unit));
    assert!(typed.game.cities.get(b).unwrap().religion_followers[&faith] >= 2);
}

#[test]
fn guru_heal_restores_nearby_friendly_units_of_its_religion_and_spends_charges() {
    use c6_sim::{Command as EngineCommand, systems::SystemCommand};

    let (rules, mut game, city, foreign_city) = fixture();
    let (actor, ally) = (PlayerId(0), PlayerId(1));
    let faith = found(&rules, &mut game, city);
    let other_faith = game.world.religions.insert(Religion {
        founder: ally,
        name: "Other Faith".into(),
        holy_city: Some(foreign_city),
        ..Default::default()
    });
    game.diplomacy.relation_mut(actor, ally).alliance = true;
    let center = PlotId(0);
    let wrapped = PlotId(game.board.width - 1);
    let distant = PlotId(3);
    assert_eq!(game.board.distance(center, wrapped), Some(1));
    let guru = add_unit(&mut game, actor, center, "guru", Some(faith), 2);
    let own = add_unit(&mut game, actor, center, "apostle", Some(faith), 3);
    let allied = add_unit(&mut game, ally, wrapped, "missionary", Some(faith), 3);
    let other = add_unit(&mut game, ally, wrapped, "apostle", Some(other_faith), 3);
    let far = add_unit(&mut game, actor, distant, "missionary", Some(faith), 3);
    for (id, hp) in [(guru, 41), (own, 80), (allied, 10), (other, 20), (far, 30)] {
        game.units.get_mut(id).unwrap().hp = hp;
    }
    game.systems.religion.initialized_units.insert(guru);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);
    let rng = game.rng.clone();
    let command = Command::Heal { guru };
    let engine = EngineCommand::System(SystemCommand::Religion(command.clone()));
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    assert!(sim.validate(actor, &engine).is_ok());
    let report = sim.execute(actor, engine.clone()).unwrap();
    assert!(report.events.contains(&"religion command completed".into()));
    assert!(report.movement.is_none());
    for (id, hp) in [(guru, 81), (own, 100), (allied, 50), (other, 20), (far, 30)] {
        assert_eq!(sim.game.units.get(id).unwrap().hp, hp);
    }
    let unit = sim.game.units.get_mut(guru).unwrap();
    assert_eq!(unit.charges, 1);
    assert!(unit.movement.is_empty());
    assert_eq!(unit.activity, UnitActivity::Active);
    assert!(sim.execute(actor, engine).is_err());

    sim.game.units.get_mut(guru).unwrap().movement = c6_sim::MovementPoints::from_whole(4);
    assert_eq!(
        religion::apply(&sim.rules, &mut sim.game, actor, command),
        ["religion command completed"]
    );
    assert_eq!(sim.game.units.get(allied).unwrap().hp, 90);
    assert!(!sim.game.units.contains(guru));
    assert!(!sim.game.players.get(actor).unwrap().units.contains(&guru));
    assert!(!sim.game.systems.religion.initialized_units.contains(&guru));
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn guru_heal_observation_preserves_private_ally_religion_and_visibility() {
    use c6_sim::action_space::{ActionFamily, Availability};

    let (rules, mut game, city, _) = fixture();
    let (actor, ally) = (PlayerId(0), PlayerId(1));
    let rules = Arc::new(rules);
    let faith = found(&rules, &mut game, city);
    let adjacent = PlotId(11);
    let allied = add_unit(&mut game, ally, adjacent, "missionary", Some(faith), 3);
    let guru = add_unit(&mut game, actor, PlotId(10), "guru", Some(faith), 2);
    game.units.get_mut(allied).unwrap().hp = 60;
    let command = Command::Heal { guru };
    let check = |game: &Game, legal| {
        assert_eq!(
            religion::validate(&rules, game, actor, &command).is_ok(),
            legal
        );
        let sim = Simulator {
            rules: Arc::clone(&rules),
            game: game.clone(),
        };
        sim.player_view().unwrap().religion_unit_options(guru)
            .into_iter()
            .find(|option| {
                matches!(&option.choices, ActionFamily::Religion(commands) if commands.contains(&command))
            })
            .map(|option| option.availability)
    };
    assert_eq!(check(&game, false), None);
    game.diplomacy.relation_mut(actor, ally).alliance = true;
    game.players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&adjacent);
    assert_eq!(check(&game, true), None);
    game.players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(adjacent);
    let conditional = check(&game, true);
    assert!(matches!(
        conditional,
        Some(Availability::Conditional { .. })
    ));
    game.units.get_mut(allied).unwrap().religion = None;
    assert_eq!(check(&game, false), conditional);
    let before = serde_json::to_value(&game).unwrap();
    assert_eq!(
        religion::apply(&rules, &mut game, actor, command.clone()),
        [
            "rejected religion command: guru requires charge and nearby damaged unit of same religion"
        ]
    );
    assert_eq!(serde_json::to_value(&game).unwrap(), before);
    game.units.get_mut(guru).unwrap().hp = 60;
    assert_eq!(check(&game, true), Some(Availability::Known));
}

#[test]
fn spread_from_a_city_center_requires_current_ownership() {
    use c6_sim::{
        Command as EngineCommand,
        action_space::{ActionFamily, Availability},
        systems::SystemCommand,
    };

    let (rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    assert!(game.board.wrap_x);
    let center = PlotId(game.board.width);
    let adjacent = PlotId(2 * game.board.width - 1);
    let distant = PlotId(adjacent.0 - 1);
    assert_eq!(game.board.distance(adjacent, center), Some(1));
    assert_eq!(game.board.distance(distant, center), Some(2));

    let home = game.cities.get_mut(city).unwrap();
    home.plot = center;
    home.territory.insert(center);
    game.districts.get_mut(home.districts[0]).unwrap().plot = center;
    let tile = game.board.get_mut(center).unwrap();
    tile.city = Some(city);
    tile.owner = Some(actor);
    let discovered = game.board.neighbors(adjacent);
    game.players
        .get_mut(actor)
        .unwrap()
        .visible
        .extend(discovered);
    let faith = found(&rules, &mut game, city);
    let unit = add_unit(&mut game, actor, center, "missionary", Some(faith), 3);
    let command = Command::Spread { unit, city };
    let typed = EngineCommand::System(SystemCommand::Religion(command.clone()));
    let legacy = EngineCommand::System(SystemCommand::SpreadReligion { unit, city });
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let check = |sim: &Simulator, expected: bool| {
        assert_eq!(sim.validate(actor, &typed).is_ok(), expected);
        assert_eq!(sim.validate(actor, &legacy).is_ok(), expected);
        let view = sim.player_view().unwrap();
        assert_eq!(
            view.religion_unit_options(unit)
                .iter()
                .find(|option| {
                    matches!(&option.choices, ActionFamily::Religion(commands) if commands.contains(&command))
                })
                .map(|option| &option.availability),
            expected.then_some(&Availability::Known),
        );
    };
    check(&sim, true);
    c6_sim::engine::transfer_city(&sim.rules, &mut sim.game, city, rival).unwrap();
    assert_eq!(sim.game.units.get(unit).unwrap().plot, center);
    check(&sim, false);
    let before = serde_json::to_value(&sim.game).unwrap();
    for command in [&typed, &legacy] {
        assert!(sim.execute(actor, command.clone()).is_err());
        assert_eq!(serde_json::to_value(&sim.game).unwrap(), before);
    }

    sim.game.units.get_mut(unit).unwrap().plot = adjacent;
    check(&sim, true);
    sim.game.units.get_mut(unit).unwrap().plot = distant;
    check(&sim, false);
}

#[test]
fn stock_spread_targets_the_first_eligible_city_and_respects_fog() {
    use c6_sim::{Command as EngineCommand, action_space::Availability, systems::SystemCommand};

    let (rules, mut game, home, east) = fixture();
    let actor = PlayerId(0);
    let rival = PlayerId(1);
    let faith = found(&rules, &mut game, home);
    let from = PlotId(50);
    let origin = game.board.hex(from).unwrap();
    let [ne_plot, e_plot, nw_plot] =
        [5, 0, 4].map(|i| game.board.id_at(origin.neighbor(i)).unwrap());
    game.cities.get_mut(home).unwrap().plot = from;
    game.cities.get_mut(east).unwrap().plot = e_plot;
    let northeast = game.cities.insert(City {
        owner: rival,
        founder: rival,
        plot: ne_plot,
        population: 4,
        ..Default::default()
    });
    game.players.get_mut(rival).unwrap().cities.push(northeast);
    game.players
        .get_mut(actor)
        .unwrap()
        .visible
        .extend([from, ne_plot, e_plot, nw_plot]);
    let missionary = add_unit(&mut game, actor, from, "missionary", Some(faith), 3);
    let inquisitor = add_unit(&mut game, actor, from, "inquisitor", Some(faith), 3);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let order = |city| {
        EngineCommand::System(SystemCommand::Religion(Command::Spread {
            unit: missionary,
            city,
        }))
    };
    let availability = |sim: &Simulator, city| {
        let view = sim.player_view().unwrap();
        let command = order(city);
        let family = view
            .religion_unit_options(missionary)
            .into_iter()
            .find(|family| family.choices.contains(&command));
        assert_eq!(view.allows(&command).unwrap(), family.is_some());
        family.map(|family| family.availability)
    };
    assert!(sim.validate(actor, &order(home)).is_ok());
    assert!(matches!(
        availability(&sim, home),
        Some(Availability::Known)
    ));
    assert!(sim.validate(actor, &order(northeast)).is_err());
    assert!(availability(&sim, northeast).is_none());

    sim.game.cities.get_mut(home).unwrap().plot = nw_plot;
    assert!(sim.validate(actor, &order(northeast)).is_ok());
    assert!(matches!(
        availability(&sim, northeast),
        Some(Availability::Known)
    ));
    assert!(sim.validate(actor, &order(east)).is_err());
    assert!(availability(&sim, east).is_none());
    let remove = EngineCommand::System(SystemCommand::Religion(Command::RemoveHeresy {
        unit: inquisitor,
        city: home,
    }));
    assert!(sim.validate(actor, &remove).is_ok());
    assert!(sim.player_view().unwrap().allows(&remove).unwrap());

    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&ne_plot);
    assert!(matches!(
        availability(&sim, east),
        Some(Availability::Conditional { .. })
    ));
    assert!(availability(&sim, northeast).is_none());
    let before = serde_json::to_value(&sim.game).unwrap();
    let legacy = EngineCommand::System(SystemCommand::SpreadReligion {
        unit: missionary,
        city: east,
    });
    for command in [order(east), legacy] {
        assert!(sim.execute(actor, command).is_err());
        assert_eq!(serde_json::to_value(&sim.game).unwrap(), before);
    }

    Arc::make_mut(&mut sim.rules).id = "authored-spread".into();
    assert!(sim.validate(actor, &order(east)).is_ok());
    assert!(matches!(
        availability(&sim, east),
        Some(Availability::Known)
    ));
}

#[test]
fn apostle_decision_does_not_auto_select_and_unlocks_inquisition() {
    use c6_sim::{Command as EngineCommand, systems::SystemCommand};

    let (r, mut g, a, _) = fixture();
    let actor = PlayerId(0);
    let faith = found(&r, &mut g, a);
    g.board.get_mut(PlotId(10)).unwrap().owner = Some(actor);
    let u = add_unit(&mut g, actor, PlotId(10), "apostle", Some(faith), 3);
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let evangelize = EngineCommand::System(SystemCommand::Religion(Command::Evangelize {
        apostle: u,
        belief: "mosque".into(),
    }));
    assert!(
        sim.player_view()
            .unwrap()
            .religion_unit_options(u)
            .iter()
            .any(|family| family.choices.contains(&evangelize))
    );
    assert_eq!(
        sim.game.world.religions.get(faith).unwrap().beliefs.len(),
        3
    );
    religion::apply(
        &sim.rules,
        &mut sim.game,
        actor,
        Command::LaunchInquisition { apostle: u },
    );
    assert!(sim.game.systems.religion.inquisitions.contains(&faith));
    assert!(!sim.game.units.contains(u));
    assert!(religion::purchase_allowed(&sim.rules, &sim.game, actor, a, "inquisitor").is_ok());
}
#[test]
fn theology_at_peace_uses_only_gameplay_rng_and_replays() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let other = g.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Other".into(),
        ..Default::default()
    });
    let attacker = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    let defender = add_unit(
        &mut g,
        PlayerId(1),
        PlotId(11),
        "missionary",
        Some(other),
        3,
    );
    g.units.get_mut(defender).unwrap().hp = 1;
    let cmd = Command::TheologicalCombat { attacker, defender };
    assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_ok());
    let mut expected_rng = g.rng.clone();
    for _ in 0..2 {
        expected_rng.gameplay.below(12).unwrap();
    }
    let mut replay = g.clone();
    religion::apply(&r, &mut g, PlayerId(0), cmd.clone());
    religion::apply(&r, &mut replay, PlayerId(0), cmd);
    assert_eq!(g.rng, expected_rng);
    assert!(matches!(
        g.flow.pending_events.back(),
        Some(c6_sim::engine::GameEvent::TheologicalCombat {
            actor: PlayerId(0),
            attacker: event_attacker,
            defender: event_defender,
            defender_owner: PlayerId(1),
            defender_killed: true,
            plot: PlotId(11),
        }) if *event_attacker == attacker && *event_defender == defender
    ));
    assert_eq!(
        serde_json::to_string(&g).unwrap(),
        serde_json::to_string(&replay).unwrap()
    );
    assert!(!g.units.contains(defender));
}

fn theological_combat_fixture() -> (c6_sim::rules::Ruleset, Game, UnitId, UnitId) {
    let (rules, mut game, home, _) = fixture();
    let faith = found(&rules, &mut game, home);
    let rival = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Rival".into(),
        ..Default::default()
    });
    let from = PlotId(10);
    let to = PlotId(11);
    for plot in [from, to] {
        *game.board.get_mut(plot).unwrap() = Plot {
            terrain: Terrain::Grassland,
            ..Default::default()
        };
    }
    assert!(game.board.set_river(from, to, false));
    assert!(game.board.set_cliff(from, to, false));
    let attacker = add_unit(&mut game, PlayerId(0), from, "apostle", Some(faith), 3);
    let defender = add_unit(&mut game, PlayerId(1), to, "missionary", Some(rival), 3);
    (rules, game, attacker, defender)
}

#[test]
fn stock_theological_combat_resolves_mutual_lethal_damage_by_overkill() {
    use c6_sim::{MovementPoints, rng::Rng};

    let (rules, game, attacker, defender) = theological_combat_fixture();
    let rules = Arc::new(rules);
    let command = c6_sim::Command::System(systems::SystemCommand::Religion(
        Command::TheologicalCombat { attacker, defender },
    ));
    for (seed, next_state, winner, loser, destination, moves, attacks) in [
        // Equal strengths with rolls 24 and 33, 30 and 28, or 32 and 32.
        (0, 3554416254, defender, attacker, PlotId(11), 4, 1),
        (2, 1495354192, attacker, defender, PlotId(11), 0, 0),
        (34, 2910099568, attacker, defender, PlotId(11), 0, 0),
    ] {
        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game: game.clone(),
        };
        sim.game.rng.gameplay = Rng::stock_gameplay(seed);
        let mut expected_rng = sim.game.rng.clone();
        expected_rng.gameplay = Rng::stock_gameplay(next_state);
        for unit in [attacker, defender] {
            sim.game.units.get_mut(unit).unwrap().hp = 10;
        }

        sim.execute(PlayerId(0), command.clone()).unwrap();

        assert_eq!(sim.game.rng, expected_rng);
        assert!(!sim.game.units.contains(loser));
        let survivor = sim.game.units.get(winner).unwrap();
        assert_eq!(survivor.hp, 1);
        assert_eq!(survivor.plot, destination);
        assert_eq!(survivor.movement, MovementPoints::from_whole(moves));
        assert_eq!(survivor.attacks_remaining, attacks);
    }
}

#[test]
fn stock_theological_combat_spends_the_edge_price_without_advancing_on_survival() {
    use c6_sim::{MovementPoints, RouteTier, rng::Rng};

    let (rules, mut game, attacker, defender) = theological_combat_fixture();
    let from = PlotId(10);
    let to = PlotId(11);
    for plot in [from, to] {
        game.board.get_mut(plot).unwrap().road = RouteTier::Industrial;
    }
    let unit = game.units.get_mut(attacker).unwrap();
    unit.attacks_remaining = 2;
    unit.hp = 94;
    game.rng.gameplay = Rng::stock_gameplay(0);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let command = c6_sim::Command::System(systems::SystemCommand::Religion(
        Command::TheologicalCombat { attacker, defender },
    ));
    sim.execute(PlayerId(0), command.clone()).unwrap();

    let survivor = sim.game.units.get(attacker).unwrap();
    assert_eq!(survivor.hp, 60);
    assert_eq!(survivor.plot, from);
    assert_eq!(survivor.movement, MovementPoints::from_quarters(13));
    assert_eq!(survivor.attacks_remaining, 1);
    assert_eq!(survivor.activity, UnitActivity::Attacked);
    assert_eq!(sim.game.units.get(defender).unwrap().hp, 77);
    assert!(sim.validate(PlayerId(0), &command).is_ok());
    sim.execute(PlayerId(0), command).unwrap();
    let attacker = sim.game.units.get(attacker).unwrap();
    assert_eq!(attacker.attacks_remaining, 0);
    assert_eq!(attacker.movement, MovementPoints::ZERO);
}

#[test]
fn stock_theological_flanking_matches_carried_religion_on_adjacent_tiles() {
    use c6_sim::rng::Rng;

    let (rules, mut game, attacker, defender) = theological_combat_fixture();
    let from = PlotId(10);
    let to = PlotId(11);
    let edge = game
        .board
        .neighbors(to)
        .into_iter()
        .find(|&plot| plot != from)
        .unwrap();
    game.board.get_mut(edge).unwrap().terrain = Terrain::Grassland;
    let faith = game.units.get(attacker).unwrap().religion;
    game.rng.gameplay = Rng::stock_gameplay(0);
    let rules = Arc::new(rules);
    let command = c6_sim::Command::System(systems::SystemCommand::Religion(
        Command::TheologicalCombat { attacker, defender },
    ));
    for (owner, plot, attacker_hp, defender_hp) in
        [(PlayerId(0), to, 67, 76), (PlayerId(1), edge, 69, 74)]
    {
        let mut candidate = game.clone();
        add_unit(&mut candidate, owner, plot, "missionary", faith, 3);
        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game: candidate,
        };
        sim.execute(PlayerId(0), command.clone()).unwrap();
        assert_eq!(sim.game.units.get(attacker).unwrap().hp, attacker_hp);
        assert_eq!(sim.game.units.get(defender).unwrap().hp, defender_hp);
    }
}

#[test]
fn checked_theological_combat_uses_live_unit_modifier_sources_once() {
    use c6_sim::{
        Simulator,
        modifier::{Condition, Effect, Modifier, Target},
        systems::SystemCommand,
    };

    let (mut rules, mut game, attacker, defender) = theological_combat_fixture();
    let (actor, rival) = (PlayerId(0), PlayerId(1));
    let city = game.players.get(actor).unwrap().cities[0];
    let district = game.cities.get(city).unwrap().districts[0];
    let faith = game.players.get(actor).unwrap().religion.unwrap();
    let warrior = add_unit(&mut game, actor, PlotId(10), "warrior", None, 0);
    let ordinary_base = c6_sim::query::unit_stats(&rules, &game, warrior)
        .unwrap()
        .melee;
    let unit_modifier = |condition, effect| Modifier {
        target: Target::Unit,
        condition,
        effect,
    };

    game.players
        .get_mut(actor)
        .unwrap()
        .modifiers
        .push(unit_modifier(
            Condition::Always,
            Effect::ReligiousStrength(1),
        ));
    game.cities.get_mut(city).unwrap().modifiers.extend([
        unit_modifier(
            Condition::UnitClass("religious".into()),
            Effect::ReligiousStrength(2),
        ),
        unit_modifier(
            Condition::UnitClass("melee".into()),
            Effect::ReligiousStrength(20),
        ),
        unit_modifier(Condition::Always, Effect::CombatStrength(25)),
        Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::ReligiousStrength(20),
        },
    ]);
    rules
        .buildings
        .get_mut("shrine")
        .unwrap()
        .modifiers
        .push(unit_modifier(
            Condition::HasTechnology("astrology".into()),
            Effect::ReligiousStrength(4),
        ));
    rules
        .wonders
        .get_mut("great_lighthouse")
        .unwrap()
        .modifiers
        .push(unit_modifier(
            Condition::Terrain(Terrain::Grassland),
            Effect::ReligiousStrength(7),
        ));
    rules
        .beliefs
        .get_mut("tithe")
        .unwrap()
        .modifiers
        .push(unit_modifier(
            Condition::Always,
            Effect::ReligiousStrength(5),
        ));
    let rules = Arc::new(rules);
    assert_eq!(
        c6_sim::query::unit_stats(&rules, &game, warrior)
            .unwrap()
            .melee,
        ordinary_base + 25
    );

    let command = c6_sim::Command::System(SystemCommand::Religion(Command::TheologicalCombat {
        attacker,
        defender,
    }));
    let check_damage = |game: &Game, delta: i32| {
        let mut expected_rng = game.rng.clone();
        let roll = 24 + expected_rng.gameplay.below(12).unwrap();
        let counterroll = 24 + expected_rng.gameplay.below(12).unwrap();
        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game: game.clone(),
        };
        sim.execute(actor, command.clone()).unwrap();
        assert_eq!(
            sim.game.units.get(defender).unwrap().hp,
            100 - c6_sim::tactics::combat_damage(delta, roll),
            "defender HP at strength difference {delta}"
        );
        assert_eq!(
            sim.game.units.get(attacker).unwrap().hp,
            100 - c6_sim::tactics::combat_damage(-delta, counterroll),
            "attacker HP at strength difference {delta}"
        );
        assert_eq!(sim.game.rng, expected_rng);
    };

    check_damage(&game, 8); // Player, city and belief.
    game.world.wonders.insert("great_lighthouse".into(), city);
    check_damage(&game, 15); // Wonder matches the attacker's terrain. Astrology is absent.
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("astrology".into());
    check_damage(&game, 19);
    let shrine_pillaged = |game: &mut Game, pillaged| {
        game.districts
            .get_mut(district)
            .unwrap()
            .buildings
            .set_pillaged("shrine", pillaged);
    };
    shrine_pillaged(&mut game, true);
    check_damage(&game, 15);
    shrine_pillaged(&mut game, false);
    game.districts.get_mut(district).unwrap().pillaged = true;
    check_damage(&game, 19); // The Shrine still operates when only its district is pillaged.
    game.districts.get_mut(district).unwrap().pillaged = false;
    check_damage(&game, 19);

    c6_sim::engine::transfer_city(&rules, &mut game, city, rival).unwrap();
    check_damage(&game, -3); // City and wonder switch sides, while founder belief stays.
    game.players
        .get_mut(rival)
        .unwrap()
        .technologies
        .insert("astrology".into());
    check_damage(&game, -11); // The defender now has two operating shrines.
    game.board.get_mut(PlotId(11)).unwrap().terrain = Terrain::Plains;
    check_damage(&game, -4); // The wonder follows the defender's terrain after capture.
    game.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .remove("tithe");
    check_damage(&game, -9);
}

#[track_caller]
fn check_theological_engagement(
    rules: &Arc<c6_sim::rules::Ruleset>,
    game: &mut Game,
    command: &Command,
    expected: bool,
) {
    use c6_sim::action_space::{ActionFamily, Availability};
    let actor = PlayerId(0);
    c6_sim::visibility::refresh_visibility(rules, game);
    let sim = Simulator {
        rules: Arc::clone(rules),
        game: game.clone(),
    };
    let Command::TheologicalCombat { attacker, .. } = command else {
        panic!("expected a theological combat command");
    };
    let options = sim.player_view().unwrap().religion_unit_options(*attacker);
    let option = options.iter().find(|family| {
        matches!(&family.choices, ActionFamily::Religion(commands) if commands.contains(command))
    });
    assert_eq!(option.is_some(), expected, "observed combat action");
    if let Some(option) = option {
        assert!(matches!(
            option.availability,
            Availability::Conditional { .. }
        ));
    }
    assert_eq!(
        religion::validate(rules, game, actor, command).is_ok(),
        expected,
        "checked combat action"
    );
}

#[test]
fn theology_requires_the_direct_terrain_price_and_a_distinct_adjacent_tile() {
    use c6_sim::{
        Command as EngineCommand, MovementPoints, RouteTier, engine::Error, systems::SystemCommand,
    };

    let (rules, mut game, attacker, defender) = theological_combat_fixture();
    let rules = Arc::new(rules);
    let actor = PlayerId(0);
    let from = PlotId(10);
    let to = PlotId(11);
    let command = Command::TheologicalCombat { attacker, defender };
    game.board.get_mut(to).unwrap().hills = true;
    // Ordinary movement can spend an entire insufficient allowance on one step.
    let unit = game.units.get_mut(attacker).unwrap();
    unit.movement = MovementPoints::ONE;
    unit.movement_start = Some(MovementPoints::ONE);
    check_theological_engagement(&rules, &mut game, &command, false);
    let before = serde_json::to_value(&game).unwrap();
    let error = religion::validate(&rules, &game, actor, &command).unwrap_err();
    assert_eq!(
        religion::apply(&rules, &mut game, actor, command.clone()),
        [format!("rejected religion command: {error}")]
    );
    assert_eq!(serde_json::to_value(&game).unwrap(), before);
    let mut sim = Simulator {
        rules: Arc::clone(&rules),
        game: game.clone(),
    };
    let checked = EngineCommand::System(SystemCommand::Religion(command.clone()));
    let error = Error::Invalid(error);
    assert_eq!(sim.validate(actor, &checked), Err(error.clone()));
    assert_eq!(sim.execute(actor, checked).unwrap_err(), error);
    assert_eq!(serde_json::to_value(&sim.game).unwrap(), before);
    game.units.get_mut(attacker).unwrap().movement = MovementPoints::from_whole(2);
    check_theological_engagement(&rules, &mut game, &command, true);

    game.board.get_mut(to).unwrap().hills = false;
    assert!(game.board.set_river(from, to, true));
    check_theological_engagement(&rules, &mut game, &command, false);
    game.units.get_mut(attacker).unwrap().movement = MovementPoints::from_whole(3);
    check_theological_engagement(&rules, &mut game, &command, true);
    let faith = game.units.get(attacker).unwrap().religion.unwrap();
    let beliefs = &mut game.world.religions.get_mut(faith).unwrap().beliefs;
    beliefs.insert("missionary_zeal".into());
    game.units.get_mut(attacker).unwrap().movement = MovementPoints::ONE;
    check_theological_engagement(&rules, &mut game, &command, true);
    for plot in [from, to] {
        game.board.get_mut(plot).unwrap().road = RouteTier::Industrial;
    }
    game.units.get_mut(attacker).unwrap().movement = MovementPoints::from_quarters(3);
    check_theological_engagement(&rules, &mut game, &command, true);
    game.units.get_mut(defender).unwrap().plot = from;
    check_theological_engagement(&rules, &mut game, &command, false);
}

#[test]
fn theology_shore_attacks_require_embarkation_and_advance_on_defeat() {
    use c6_sim::{MovementPoints, engine, systems::SystemCommand};
    let (rules, mut game, attacker, defender) = theological_combat_fixture();
    let rules = Arc::new(rules);
    let from = PlotId(10);
    let to = PlotId(11);
    let actor = PlayerId(0);
    let command = Command::TheologicalCombat { attacker, defender };
    game.board.get_mut(to).unwrap().terrain = Terrain::Coast;
    let target = game.units.get_mut(defender).unwrap();
    target.embarked = true;
    target.hp = 1;
    check_theological_engagement(&rules, &mut game, &command, false);
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    game.units.get_mut(attacker).unwrap().movement = MovementPoints::from_whole(2);
    check_theological_engagement(&rules, &mut game, &command, false);
    game.units.get_mut(attacker).unwrap().movement = MovementPoints::from_whole(3);
    check_theological_engagement(&rules, &mut game, &command, true);

    game.board.get_mut(from).unwrap().hills = true;
    assert!(game.board.set_cliff(from, to, true));
    check_theological_engagement(&rules, &mut game, &command, false);
    assert!(game.board.set_cliff(from, to, false));
    game.board.get_mut(from).unwrap().terrain = Terrain::Coast;
    game.units.get_mut(attacker).unwrap().embarked = true;
    check_theological_engagement(&rules, &mut game, &command, false);

    for (embarked_before, embarked_after) in [(false, true), (true, false)] {
        let mut candidate = game.clone();
        for (plot, water) in [(from, embarked_before), (to, embarked_after)] {
            candidate.board.get_mut(plot).unwrap().terrain = if water {
                Terrain::Coast
            } else {
                Terrain::Grassland
            };
        }
        candidate.units.get_mut(attacker).unwrap().embarked = embarked_before;
        candidate.units.get_mut(defender).unwrap().embarked = embarked_after;
        check_theological_engagement(&rules, &mut candidate, &command, true);
        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game: candidate,
        };
        let report = sim
            .execute(
                actor,
                engine::Command::System(SystemCommand::Religion(command.clone())),
            )
            .unwrap();
        assert!(report.movement.is_none());
        assert!(
            report
                .events
                .iter()
                .any(|event| event == "religion command completed")
        );
        assert!(!sim.game.units.contains(defender));
        let survivor = sim.game.units.get(attacker).unwrap();
        assert_eq!(survivor.plot, to);
        assert_eq!(survivor.embarked, embarked_after);
        assert_eq!(survivor.movement, MovementPoints::ZERO);
        assert_eq!(survivor.attacks_remaining, 0);
        assert_eq!(survivor.activity, UnitActivity::Attacked);
    }
}
#[test]
fn conversion_persists_across_capture_growth_and_drives_victory() {
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    g.cities
        .get_mut(b)
        .unwrap()
        .religious_pressure
        .insert(faith, 2000);
    religion::on_player_turn(&r, &mut g, PlayerId(0));
    assert!(
        c6_sim::systems::victories(&r, &g)
            .iter()
            .any(|v| v.kind == VictoryKind::Religion)
    );
    let c = g.cities.get_mut(b).unwrap();
    c.owner = PlayerId(0);
    c.population = 7;
    religion::recompute_followers(c);
    assert_eq!(religion::majority(c), Some(faith));
    assert!(c.religion_followers.values().sum::<u32>() <= 7);
}
#[test]
fn holy_site_prayers_boost_only_the_active_city_source() {
    use c6_sim::production;
    let (rules, mut game, source, target) = fixture();
    let faith = found(&rules, &mut game, source);
    game.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("scripture".into());
    let owner = PlayerId(0);
    game.players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("astrology".into());
    let other_plot = PlotId(12);
    let other = game.cities.insert(City {
        owner,
        founder: owner,
        plot: other_plot,
        population: 4,
        religious_pressure: [(faith, 2000)].into(),
        ..Default::default()
    });
    let other_site = game.districts.insert(District {
        city: other,
        kind: DistrictKind::HolySite,
        plot: other_plot,
        ..Default::default()
    });
    let city = game.cities.get_mut(other).unwrap();
    city.districts.push(other_site);
    religion::recompute_followers(city);
    game.players.get_mut(owner).unwrap().cities.push(other);
    let trader = add_unit(&mut game, owner, PlotId(10), "trader", None, 0);
    game.trade_routes.insert(TradeRoute {
        owner,
        origin: source,
        destination: target,
        trader,
        path: vec![PlotId(10), PlotId(11)],
        path_domains: vec![],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    });
    let pressure_at_target = |mut game: Game| {
        religion::on_player_turn(&rules, &mut game, PlayerId(0));
        game.cities.get(target).unwrap().religious_pressure[&faith]
    };

    // Scripture increases both city sources. The second site and route contribute
    // the same 2.5 and 1 pressure throughout while their source remains religious.
    assert_eq!(pressure_at_target(game.clone()), 8);
    let prayers = Production::Project("holy_site_prayers".into());
    production::select(&rules, &mut game, source, prayers.clone()).unwrap();
    production::add(&rules, &mut game, source, 100).unwrap();
    assert_eq!(pressure_at_target(game.clone()), 12);

    let mut pillaged = game.clone();
    let site = pillaged.cities.get(source).unwrap().districts[0];
    pillaged.districts.get_mut(site).unwrap().pillaged = true;
    assert_eq!(pressure_at_target(pillaged), 12);

    let mut secular = game.clone();
    let city = secular.cities.get_mut(source).unwrap();
    city.religion_followers.clear();
    city.religious_pressure.clear();
    city.religion_status = None;
    assert_eq!(pressure_at_target(secular), 2);

    let scout = Production::Unit("scout".into());
    production::select(&rules, &mut game, source, scout).unwrap();
    assert_eq!(pressure_at_target(game.clone()), 8);
    let city = game.cities.get_mut(source).unwrap();
    assert_eq!(city.production_bank.invested(&prayers), 100);
    city.production_bank.queue.push(prayers);
    assert_eq!(pressure_at_target(game), 8);
}
#[test]
fn purchased_units_use_local_faith_and_beliefs_not_owner_faith() {
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    g.cities
        .get_mut(b)
        .unwrap()
        .religious_pressure
        .insert(faith, 2000);
    religion::recompute_followers(g.cities.get_mut(b).unwrap());
    let before = g.players.get(PlayerId(1)).unwrap().faith.hundredths();
    let cmd = Command::Purchase {
        city: b,
        kind: "missionary".into(),
    };
    assert!(religion::validate(&r, &g, PlayerId(1), &cmd).is_ok());
    religion::apply(&r, &mut g, PlayerId(1), cmd);
    assert_eq!(
        g.players.get(PlayerId(1)).unwrap().faith.hundredths(),
        before - 15000
    );
    assert!(g.units.iter().any(|(_, u)| u.owner == PlayerId(1)
        && u.kind == "missionary"
        && u.religion == Some(faith)));
    assert_eq!(religion::city_yields(&r, &g, b).culture, 600);
}
#[test]
fn named_faith_purchases_agree_across_domain_and_engine() {
    use c6_sim::{Command as EngineCommand, engine::Error, systems::SystemCommand};

    let (rules, mut game, city, _) = fixture();
    let actor = PlayerId(0);
    let faith = found(&rules, &mut game, city);
    game.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("warrior_monks".into());
    let rules = Arc::new(rules);
    for kind in ["missionary", "apostle", "warrior_monk"] {
        let mut sim = Simulator {
            rules: Arc::clone(&rules),
            game: game.clone(),
        };
        let cost = religion::purchase_cost(&rules, &game, city, kind).unwrap();
        sim.game.players.get_mut(actor).unwrap().faith = (cost - 1).into();
        let mut direct = sim.game.clone();
        let cmd = Command::Purchase {
            city,
            kind: kind.into(),
        };
        let engine_cmd = EngineCommand::System(SystemCommand::Religion(cmd.clone()));
        let initial = serde_json::to_value(&sim.game).unwrap();
        let reason = "insufficient faith";
        assert_eq!(
            religion::validate(&rules, &direct, actor, &cmd),
            Err(reason.into())
        );
        assert_eq!(
            religion::apply(&rules, &mut direct, actor, cmd.clone()),
            [format!("rejected religion command: {reason}")]
        );
        let error = Error::Invalid(reason.into());
        assert_eq!(sim.validate(actor, &engine_cmd), Err(error.clone()));
        assert_eq!(sim.execute(actor, engine_cmd.clone()).unwrap_err(), error);
        assert_eq!(serde_json::to_value(&direct).unwrap(), initial);
        assert_eq!(serde_json::to_value(&sim.game).unwrap(), initial);

        sim.game.players.get_mut(actor).unwrap().faith = cost.into();
        direct = sim.game.clone();
        assert_eq!(religion::validate(&rules, &direct, actor, &cmd), Ok(()));
        assert_eq!(sim.validate(actor, &engine_cmd), Ok(()));
        let events = religion::apply(&rules, &mut direct, actor, cmd);
        assert_eq!(events, ["religion command completed"]);
        let report = sim.execute(actor, engine_cmd).unwrap();
        assert!(report.events.starts_with(&events));
        assert_eq!(sim.game.rng, direct.rng);
        for game in [&direct, &sim.game] {
            assert_eq!(game.players.get(actor).unwrap().faith.hundredths(), 0);
            let (_, unit) = game
                .units
                .iter()
                .find(|(_, unit)| unit.kind == kind)
                .unwrap();
            assert_eq!((unit.owner, unit.religion), (actor, Some(faith)));
        }
    }
}

#[test]
fn legacy_founding_requires_an_explicit_prophet_and_beliefs() {
    use c6_sim::{Command as EngineCommand, engine::Error, systems::SystemCommand};

    let (rules, game, city, _) = fixture();
    let actor = PlayerId(0);
    let legacy = SystemCommand::FoundReligion {
        city,
        name: "Chosen Faith".into(),
    };
    let reason = "use Religion::Found with explicit prophet and beliefs";
    assert_eq!(
        systems::validate(&rules, &game, actor, &legacy),
        Err(reason.into())
    );
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let command = EngineCommand::System(legacy);
    let initial = serde_json::to_value(&sim.game).unwrap();
    let error = Error::Invalid(reason.into());
    assert_eq!(sim.validate(actor, &command), Err(error.clone()));
    assert_eq!(sim.execute(actor, command).unwrap_err(), error);
    assert_eq!(serde_json::to_value(&sim.game).unwrap(), initial);
}

#[test]
fn invalid_command_is_atomic_and_enumeration_is_pure() {
    use c6_sim::{Command as EngineCommand, systems::SystemCommand};

    let (r, mut g, a, b) = fixture();
    let actor = PlayerId(0);
    let faith = found(&r, &mut g, a);
    let unit = add_unit(&mut g, actor, PlotId(10), "missionary", Some(faith), 1);
    let mut sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = serde_json::to_string(&sim.game).unwrap();
    let spread = EngineCommand::System(SystemCommand::Religion(Command::Spread { unit, city: a }));
    assert!(
        sim.player_view()
            .unwrap()
            .religion_unit_options(unit)
            .iter()
            .any(|family| family.choices.contains(&spread))
    );
    assert_eq!(before, serde_json::to_string(&sim.game).unwrap());
    religion::apply(
        &sim.rules,
        &mut sim.game,
        PlayerId(1),
        Command::RemoveHeresy {
            unit: UnitId(99999),
            city: b,
        },
    );
    assert_eq!(before, serde_json::to_string(&sim.game).unwrap());
}
#[test]
fn god_of_craftsmen_requires_revealed_operating_extraction() {
    use c6_sim::{
        rules::ResourceDef,
        tactics::{self, Command as Tactical, PillageTarget},
    };

    let (mut r, mut g, a, _) = fixture();
    let owner = PlayerId(0);
    let rival = PlayerId(1);
    let plot = PlotId(12);
    religion::apply(
        &r,
        &mut g,
        owner,
        Command::SelectPantheon {
            belief: "god_of_craftsmen".into(),
        },
    );
    *g.board.get_mut(plot).unwrap() = Plot {
        owner: Some(owner),
        terrain: Terrain::Grassland,
        hills: true,
        resource: Some("iron".into()),
        improvement: Some(Improvement {
            kind: "mine".into(),
            pillaged: false,
        }),
        ..Default::default()
    };
    let yields = |rules: &_, game: &_| religion::plot_yields(rules, game, owner, plot);
    let expected = Yields {
        production: 100,
        faith: 100,
        ..Yields::ZERO
    };
    assert_eq!(yields(&r, &g), Yields::ZERO);
    g.players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("bronze_working".into());
    assert_eq!(yields(&r, &g), expected);

    g.diplomacy.relation_mut(owner, rival).at_war = true;
    let raider = add_unit(&mut g, rival, plot, "warrior", None, 0);
    let pillage = Tactical::Pillage {
        unit: raider,
        target: PillageTarget::Improvement,
    };
    tactics::validate(&r, &g, rival, &pillage).unwrap();
    tactics::apply(&r, &mut g, rival, pillage);
    assert_eq!(yields(&r, &g), Yields::ZERO);

    let builder = add_unit(&mut g, owner, plot, "builder", None, 3);
    let repair = Tactical::Repair {
        unit: builder,
        target: PillageTarget::Improvement,
    };
    tactics::validate(&r, &g, owner, &repair).unwrap();
    tactics::apply(&r, &mut g, owner, repair);
    assert_eq!(yields(&r, &g), expected);

    let tile = g.board.get_mut(plot).unwrap();
    tile.improvement.as_mut().unwrap().kind = "farm".into();
    assert_eq!(yields(&r, &g), Yields::ZERO);
    let tile = g.board.get_mut(plot).unwrap();
    tile.improvement.as_mut().unwrap().kind = "mine".into();
    tile.city = Some(a);
    assert_eq!(yields(&r, &g), Yields::ZERO);

    r.resources.insert(
        "test_ore".into(),
        ResourceDef {
            name: "Test Ore".into(),
            reveal_technology: Some("mining".into()),
            ..r.resources["iron"].clone()
        },
    );
    let tile = g.board.get_mut(plot).unwrap();
    tile.city = None;
    tile.resource = Some("test_ore".into());
    assert_eq!(yields(&r, &g), Yields::ZERO);
    g.systems
        .culture
        .people_effects
        .revealed_resources
        .entry(owner)
        .or_default()
        .insert("test_ore".into());
    assert_eq!(yields(&r, &g), expected);
}
#[test]
fn pantheon_plot_yields_use_the_selected_owner_and_installed_rules() {
    use c6_sim::{
        modifier::{Operation::Add, RecipientCondition::OperatingImprovement, Value},
        query,
        rules::BeliefDef,
    };
    let (mut r, mut g, city, _) = fixture();
    let owner = PlayerId(0);
    let rival = PlayerId(1);
    let plot = PlotId(12);
    *g.board.get_mut(plot).unwrap() = Plot {
        owner: Some(owner),
        terrain: Terrain::Coast,
        resource: Some("fish".into()),
        improvement: Some(Improvement {
            kind: "fishing_boats".into(),
            pillaged: false,
        }),
        ..Default::default()
    };
    let before = query::tile_yields(&r, &g, plot);
    for (player, key) in [(owner, "god_of_the_sea"), (rival, "god_of_the_open_sky")] {
        religion::apply(
            &r,
            &mut g,
            player,
            Command::SelectPantheon { belief: key.into() },
        );
    }
    let yield_bonus = Yields {
        production: 100,
        ..Yields::ZERO
    };
    assert_eq!(query::tile_yields(&r, &g, plot), before + yield_bonus);
    assert_eq!(religion::plot_yields(&r, &g, rival, plot), Yields::ZERO);

    let mut legacy = r.clone();
    legacy.beliefs.insert(
        "god_of_the_sea".into(),
        serde_json::from_str::<BeliefDef>(r#"{"name":"God of the Sea","modifiers":[]}"#).unwrap(),
    );
    assert_eq!(religion::plot_yields(&legacy, &g, owner, plot), yield_bonus);

    r.beliefs.get_mut("god_of_the_sea").unwrap().modifier_rules[0].operations =
        vec![Add(Value::Gold(175))];
    assert_eq!(
        query::tile_yields(&r, &g, plot),
        before
            + Yields {
                gold: 175,
                ..Yields::ZERO
            }
    );
    let rival_rule = &mut r
        .beliefs
        .get_mut("god_of_the_open_sky")
        .unwrap()
        .modifier_rules[0];
    rival_rule.conditions = vec![OperatingImprovement("fishing_boats".into())];
    g.board.get_mut(plot).unwrap().owner = Some(rival);
    assert_eq!(religion::plot_yields(&r, &g, owner, plot), Yields::ZERO);
    assert_eq!(religion::plot_yields(&r, &g, rival, plot).culture, 100);

    g.board.get_mut(plot).unwrap().owner = Some(owner);
    let holy_site = g.cities.get(city).unwrap().districts[0];
    let holy_site_plot = g.districts.get(holy_site).unwrap().plot;
    g.board.get_mut(holy_site_plot).unwrap().river = true;
    let plot_rule = r.beliefs["god_of_the_sea"].modifier_rules[0].clone();
    let mut housing_rule = r.beliefs["river_goddess"].modifier_rules[0].clone();
    housing_rule.operations = vec![Add(Value::Housing(4))];
    for key in ["river_goddess", "divine_spark"] {
        r.beliefs.get_mut(key).unwrap().modifier_rules = vec![plot_rule.clone()];
        g.players.get_mut(owner).unwrap().pantheon = Some(key.into());
        assert_eq!(religion::plot_yields(&r, &g, owner, plot).gold, 175);
        if key == "river_goddess" {
            assert_eq!(religion::housing(&r, &g, city), 2);
            assert_eq!(religion::amenities(&r, &g, city), 2);
            r.beliefs
                .get_mut(key)
                .unwrap()
                .modifier_rules
                .push(housing_rule.clone());
            assert_eq!(religion::housing(&r, &g, city), 4);
            assert_eq!(religion::amenities(&r, &g, city), 2);
        } else {
            assert_eq!(religion::great_person_bonus(&r, &g, city, "prophet"), 100);
        }
    }
}
#[test]
fn pantheon_plot_alternatives_apply_a_single_grant() {
    let (r, mut g, _, _) = fixture();
    let owner = PlayerId(0);
    let plot = PlotId(12);
    let tile = g.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.feature = Some(Feature::Geothermal);
    g.players.get_mut(owner).unwrap().pantheon = Some("fire_goddess".into());
    let yields = |game: &_| religion::plot_yields(&r, game, owner, plot);
    assert_eq!(yields(&g).faith, 200);
    g.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .volcanic_soil = true;
    assert_eq!(yields(&g).faith, 200);
    g.board.get_mut(plot).unwrap().feature = None;
    assert_eq!(yields(&g).faith, 200);

    g.players.get_mut(owner).unwrap().pantheon = Some("lady_of_the_reeds_and_marshes".into());
    for (terrain, feature, production) in [
        (Terrain::Desert, Some(Feature::Oasis), 200),
        (Terrain::Grassland, Some(Feature::Marsh), 200),
        (Terrain::Desert, Some(Feature::Floodplains), 200),
        (Terrain::Plains, Some(Feature::Floodplains), 0),
        (Terrain::Desert, None, 0),
    ] {
        let tile = g.board.get_mut(plot).unwrap();
        tile.terrain = terrain;
        tile.feature = feature;
        assert_eq!(yields(&g).production, production);
    }
}
#[test]
fn pantheon_plot_rules_distinguish_resource_classes_and_live_appeal() {
    let (r, mut g, _, _) = fixture();
    let owner = PlayerId(0);
    let plot = PlotId(12);
    *g.board.get_mut(plot).unwrap() = Plot {
        owner: Some(owner),
        terrain: Terrain::Grassland,
        hills: true,
        improvement: Some(Improvement {
            kind: "mine".into(),
            pillaged: false,
        }),
        ..Default::default()
    };
    g.players.get_mut(owner).unwrap().pantheon = Some("religious_idols".into());
    let yields = |game: &_| religion::plot_yields(&r, game, owner, plot);
    for (resource, faith) in [
        (Some("copper"), 200),
        (Some("diamonds"), 200),
        (Some("iron"), 0),
        (None, 0),
    ] {
        g.board.get_mut(plot).unwrap().resource = resource.map(Into::into);
        assert_eq!(yields(&g).faith, faith);
    }

    g.players.get_mut(owner).unwrap().pantheon = Some("earth_goddess".into());
    let current = c6_sim::geography::appeal_value(&g, plot);
    g.board.get_mut(plot).unwrap().appeal = 3 - current;
    assert_eq!(yields(&g).faith, 0);
    g.board.get_mut(plot).unwrap().appeal += 1;
    assert_eq!(yields(&g).faith, 100);
}
#[test]
fn pantheon_plot_validation_rejects_unsupported_declarations() {
    use c6_sim::{
        modifier::{Operation, RecipientCondition, RecipientKind, Value},
        validation::validate_game,
    };
    let rules = stock_ruleset();
    let game = new_game(&rules, GameConfig::default()).unwrap();
    validate_game(&rules, &game).unwrap();
    for invalid in [
        Operation::AddPercent(Value::Production(50)),
        Operation::Add(Value::Housing(2)),
    ] {
        let mut rules = rules.clone();
        rules
            .beliefs
            .get_mut("god_of_the_sea")
            .unwrap()
            .modifier_rules[0]
            .operations = vec![invalid];
        assert!(
            validate_game(&rules, &game)
                .unwrap_err()
                .contains("owned plot and additive yields")
        );
    }
    let mut rules = rules;
    let definition = rules.beliefs.get_mut("god_of_the_sea").unwrap();
    definition.modifier_rules[0]
        .conditions
        .push(RecipientCondition::AnyOf(vec![vec![]]));
    assert!(
        validate_game(&rules, &game)
            .unwrap_err()
            .contains("alternatives must contain")
    );
    let rule = &mut rules
        .beliefs
        .get_mut("god_of_the_sea")
        .unwrap()
        .modifier_rules[0];
    rule.conditions.pop();
    rule.recipient = RecipientKind::City;
    assert!(
        validate_game(&rules, &game)
            .unwrap_err()
            .contains("unsupported city Pantheon condition")
    );
}
#[test]
fn warrior_monks_purchase_gates_are_explicit() {
    let (r, mut g, a, _) = fixture();
    assert!(religion::beliefs().iter().any(|b| b.key == "warrior_monks"));
    let faith = found(&r, &mut g, a);
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("warrior_monks".into());
    assert!(religion::purchase_allowed(&r, &g, PlayerId(0), a, "warrior_monk").is_ok());
    let saved_faith = g.players.get(PlayerId(0)).unwrap().faith.hundredths();
    g.players.get_mut(PlayerId(0)).unwrap().faith = 0.into();
    assert!(religion::purchase_allowed(&r, &g, PlayerId(0), a, "warrior_monk").is_err());
    g.players.get_mut(PlayerId(0)).unwrap().faith = saved_faith.into();
    let site = g.cities.get(a).unwrap().districts[0];
    g.districts
        .get_mut(site)
        .unwrap()
        .buildings
        .remove("temple");
    assert!(religion::purchase_allowed(&r, &g, PlayerId(0), a, "warrior_monk").is_err());
    assert!(
        religion::validate(
            &r,
            &g,
            PlayerId(1),
            &Command::SelectPantheon {
                belief: "fertility_rites".into()
            }
        )
        .is_err()
    );
}
#[test]
fn founder_benefits_and_worship_category_are_exclusive() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let apostle = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    religion::apply(
        &r,
        &mut g,
        PlayerId(0),
        Command::Evangelize {
            apostle,
            belief: "mosque".into(),
        },
    );
    let second = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    assert!(
        religion::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Evangelize {
                apostle: second,
                belief: "wat".into()
            }
        )
        .is_err()
    );
    let before = g.players.get(PlayerId(0)).unwrap().gold.cents();
    religion::on_player_turn(&r, &mut g, PlayerId(0));
    assert!(g.players.get(PlayerId(0)).unwrap().gold.cents() > before);
    assert!(!religion::worship_building_allowed(&r, &g, a, "wat"));
    assert!(religion::worship_building_allowed(&r, &g, a, "mosque"));
}
#[test]
fn gathering_storm_beliefs_use_adjacency_housing_and_city_income() {
    let (mut r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    let plot = g.cities.get(a).unwrap().plot;
    let neighbor = g.board.neighbors(plot)[0];
    g.board.get_mut(neighbor).unwrap().terrain = Terrain::Mountain;
    let base = c6_sim::query::district_adjacency(&r, &g, plot, DistrictKind::HolySite).faith;
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("work_ethic".into());
    assert_eq!(religion::city_yields(&r, &g, a).production, base);
    g.cities.get_mut(a).unwrap().population = 40;
    g.cities
        .get_mut(a)
        .unwrap()
        .religion_followers
        .insert(faith, 40);
    assert_eq!(religion::city_yields(&r, &g, a).production, base);
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("feed_the_world".into());
    assert_eq!(religion::housing(&r, &g, a), 4);
    assert_eq!(religion::city_yields(&r, &g, a).food, 600);
    let gold = g.players.get(PlayerId(0)).unwrap().gold.cents();
    religion::on_player_turn(&r, &mut g, PlayerId(0));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().gold.cents() - gold, 300);

    let campus = g.districts.insert(District {
        city: a,
        kind: DistrictKind::Campus,
        plot: g.board.neighbors(plot)[1],
        ..Default::default()
    });
    let city = g.cities.get_mut(a).unwrap();
    city.districts.push(campus);
    city.religion_followers = [(faith, city.population)].into();
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("zen_meditation".into());
    let building_rule = r.beliefs["feed_the_world"].modifier_rules[0].clone();
    r.beliefs.get_mut("zen_meditation").unwrap().modifier_rules = vec![building_rule];
    assert_eq!(religion::amenities(&r, &g, a), 1);
    assert_eq!(religion::housing(&r, &g, a), 6);
    assert_eq!(religion::city_yields(&r, &g, a).food, 900);
}
#[test]
fn work_ethic_uses_local_followers_after_capture_and_dharma_applies_once() {
    let (rules, mut game, city, _) = fixture();
    let owner = PlayerId(0);
    let captor = PlayerId(1);
    for actor in [owner, captor] {
        let player = game.players.get_mut(actor).unwrap();
        player.civilization = "rome".into();
        player.leader = "trajan".into();
    }
    let district = game.cities.get(city).unwrap().districts[0];
    let plot = game.districts.get(district).unwrap().plot;
    game.board.get_mut(plot).unwrap().owner = Some(owner);
    game.board.get_mut(plot).unwrap().district = Some(district);
    game.cities.get_mut(city).unwrap().territory.insert(plot);
    let adjacent = game.board.neighbors(plot);
    for neighbor in adjacent.iter().copied() {
        let tile = game.board.get_mut(neighbor).unwrap();
        tile.terrain = Terrain::Grassland;
        tile.feature = None;
    }
    game.board.get_mut(adjacent[0]).unwrap().terrain = Terrain::Mountain;
    let add_faith = |game: &mut Game, name: &str| {
        game.world.religions.insert(Religion {
            founder: captor,
            name: name.into(),
            beliefs: ["work_ethic".into()].into(),
            holy_city: None,
        })
    };
    let faith = add_faith(&mut game, "Work Ethic");
    let duplicate = add_faith(&mut game, "Also Work Ethic");
    let production = |game: &Game| religion::city_yields(&rules, game, city).production;
    let state = game.cities.get_mut(city).unwrap();
    state.religious_pressure = [(faith, 600)].into();
    religion::recompute_followers(state);
    assert_eq!(production(&game), 100);

    c6_sim::engine::transfer_city(&rules, &mut game, city, captor).unwrap();
    assert_eq!(production(&game), 100);
    let state = game.cities.get_mut(city).unwrap();
    state.religious_pressure = [(faith, 100), (duplicate, 100)].into();
    religion::recompute_followers(state);
    assert_eq!(production(&game), 0);

    let player = game.players.get_mut(captor).unwrap();
    player.civilization = "india".into();
    player.leader = "gandhi".into();
    assert_eq!(production(&game), 100);
}

#[test]
fn current_worship_upkeep_applies_without_a_founded_religion_and_age_survives_capture() {
    let (r, mut g, a, b) = fixture();
    let d = g.cities.get(b).unwrap().districts[0];
    g.districts
        .get_mut(d)
        .unwrap()
        .buildings
        .extend(["pagoda".into(), "dar_e_mehr".into()]);
    g.world.era = Era::Classical;
    religion::building_completed(&mut g, b, "dar_e_mehr");
    g.world.era = Era::Renaissance;
    let actor = PlayerId(1);
    let mut without_pagoda = g.clone();
    without_pagoda
        .districts
        .get_mut(d)
        .unwrap()
        .buildings
        .remove("pagoda");
    g.turn += 1;
    without_pagoda.turn += 1;
    c6_sim::congress::on_round(&r, &mut g);
    c6_sim::congress::on_round(&r, &mut without_pagoda);
    assert_eq!(
        g.players.get(actor).unwrap().diplomatic_favor
            - without_pagoda.players.get(actor).unwrap().diplomatic_favor,
        1
    );
    assert_eq!(religion::city_yields(&r, &g, b).faith, 200);
    g.cities.get_mut(b).unwrap().owner = PlayerId(0);
    assert_eq!(religion::city_yields(&r, &g, b).faith, 200);
    religion::building_repaired(&mut g, b, "dar_e_mehr");
    assert_eq!(religion::city_yields(&r, &g, b).faith, 0);
    assert!(
        !religion::beliefs()
            .iter()
            .any(|b| b.key == "church_property")
    );
    let _ = a;
}
#[test]
fn religious_community_grants_no_housing() {
    let (r, mut g, a, _) = fixture();
    let faith = found(&r, &mut g, a);
    g.world
        .religions
        .get_mut(faith)
        .unwrap()
        .beliefs
        .insert("religious_community".into());
    assert_eq!(religion::housing(&r, &g, a), 0);
}
#[test]
fn pantheon_rewards_are_atomic_and_growth_hooks_are_bonuses() {
    let (r, mut g, a, _) = fixture();
    assert_eq!(religion::border_growth_percent(&g, PlayerId(0)), 0);
    let cmd = Command::SelectPantheon {
        belief: "religious_settlements".into(),
    };
    let before = serde_json::to_string(&g).unwrap();
    assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_err());
    religion::apply(&r, &mut g, PlayerId(0), cmd.clone());
    assert_eq!(serde_json::to_string(&g).unwrap(), before);
    g.players.get_mut(PlayerId(0)).unwrap().capital = Some(a);
    let plot = g.cities.get(a).unwrap().plot;
    for id in std::iter::once(plot).chain(g.board.neighbors(plot)) {
        g.board.get_mut(id).unwrap().terrain = Terrain::Grassland;
    }
    assert!(religion::validate(&r, &g, PlayerId(0), &cmd).is_ok());
    let n = g
        .units
        .iter()
        .filter(|(_, u)| u.kind == "settler" && u.owner == PlayerId(0))
        .count();
    religion::apply(&r, &mut g, PlayerId(0), cmd);
    assert_eq!(
        g.units
            .iter()
            .filter(|(_, u)| u.kind == "settler" && u.owner == PlayerId(0))
            .count(),
        n + 1
    );
    assert_eq!(religion::border_growth_percent(&g, PlayerId(0)), 15);
}
#[test]
fn religious_strength_and_moksha_pressure_have_executable_consumers() {
    use c6_sim::modifier::{Condition, Effect, Modifier, Target};
    let (r, mut g, a, b) = fixture();
    let faith = found(&r, &mut g, a);
    let other = g.world.religions.insert(Religion {
        founder: PlayerId(1),
        name: "Other".into(),
        ..Default::default()
    });
    let attacker = add_unit(&mut g, PlayerId(0), PlotId(10), "apostle", Some(faith), 3);
    let defender = add_unit(&mut g, PlayerId(1), PlotId(11), "apostle", Some(other), 3);
    let cmd = Command::TheologicalCombat { attacker, defender };
    let mut control = g.clone();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .modifiers
        .push(Modifier {
            target: Target::Unit,
            condition: Condition::Always,
            effect: Effect::ReligiousStrength(15),
        });
    religion::apply(&r, &mut control, PlayerId(0), cmd.clone());
    religion::apply(&r, &mut g, PlayerId(0), cmd);
    assert!(
        control.units.get(defender).unwrap().hp > g.units.get(defender).unwrap().hp,
        "the same exponential combat roll must deal more damage with +15 strength"
    );
    assert_eq!(g.rng, control.rng);
    g.cities.get_mut(b).unwrap().religious_pressure.clear();
    g.cities.get_mut(b).unwrap().religion_followers.clear();
    let mut control = g.clone();
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .governors
        .push(Governor {
            kind: "moksha".into(),
            city: Some(a),
            established_turn: 0,
            ..Default::default()
        });
    religion::on_player_turn(&r, &mut g, PlayerId(0));
    religion::on_player_turn(&r, &mut control, PlayerId(0));
    assert_eq!(
        g.cities.get(b).unwrap().religious_pressure[&faith],
        control.cities.get(b).unwrap().religious_pressure[&faith] * 2
    );
}

fn assert_theological_damage(
    rules: &c6_sim::rules::Ruleset,
    game: &Game,
    attacker: UnitId,
    defender: UnitId,
    delta: i32,
) {
    let mut sim = c6_sim::Simulator {
        rules: std::sync::Arc::new(rules.clone()),
        game: game.clone(),
    };
    let mut rng = game.rng.gameplay.clone();
    let attack_roll = 24 + rng.below(12).unwrap();
    let defense_roll = 24 + rng.below(12).unwrap();
    let command = c6_sim::Command::System(systems::SystemCommand::Religion(
        Command::TheologicalCombat { attacker, defender },
    ));
    sim.execute(game.units.get(attacker).unwrap().owner, command)
        .unwrap();
    assert_eq!(
        sim.game.units.get(defender).unwrap().hp,
        100 - c6_sim::tactics::combat_damage(delta, attack_roll),
    );
    assert_eq!(
        sim.game.units.get(attacker).unwrap().hp,
        100 - c6_sim::tactics::combat_damage(-delta, defense_roll),
    );
}

#[test]
fn theological_holy_ground_uses_the_defenders_territory_and_live_majority() {
    let (rules, mut game, attacker, defender) = theological_combat_fixture();
    let foreign = game.players.get(PlayerId(1)).unwrap().cities[0];
    let attack_faith = game.units.get(attacker).unwrap().religion.unwrap();
    let defend_faith = game.units.get(defender).unwrap().religion.unwrap();

    let check_damage = |game: &Game, delta| {
        assert_theological_damage(&rules, game, attacker, defender, delta);
    };

    // The attacker's Holy City does not add attacking strength.
    check_damage(&game, 0);
    religion::force_majority(&mut game, foreign, defend_faith);
    check_damage(&game, -5);
    game.world
        .religions
        .get_mut(defend_faith)
        .unwrap()
        .holy_city = Some(foreign);
    check_damage(&game, -15);
    religion::force_majority(&mut game, foreign, attack_faith);
    check_damage(&game, 0);
}

#[test]
fn theological_lavras_use_the_strongest_matching_faith_output() {
    let (mut rules, mut game, attacker, defender) = theological_combat_fixture();
    let home = game.players.get(PlayerId(0)).unwrap().cities[0];
    let foreign = game.players.get(PlayerId(1)).unwrap().cities[0];
    let attack_faith = game.units.get(attacker).unwrap().religion.unwrap();
    let defend_faith = game.units.get(defender).unwrap().religion.unwrap();
    game.board = c6_sim::hex::Board::new(
        12,
        8,
        false,
        Plot {
            terrain: Terrain::Grassland,
            ..Plot::default()
        },
    );
    game.systems.geography.wonders.clear();
    let (from, to, weaker, mountain) = (PlotId(41), PlotId(42), PlotId(43), PlotId(30));
    let nearby = game.board.neighbors(to);
    assert!(nearby.contains(&from) && nearby.contains(&weaker) && nearby.contains(&mountain));
    assert!(!game.board.neighbors(weaker).contains(&mountain));
    game.board.get_mut(mountain).unwrap().terrain = Terrain::Mountain;
    game.units.get_mut(attacker).unwrap().plot = from;
    game.units.get_mut(defender).unwrap().plot = to;
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .visible
        .extend([from, to]);

    let city = game.cities.get_mut(foreign).unwrap();
    city.territory.insert(to);
    let strongest = city.districts[0];
    let district = game.districts.get_mut(strongest).unwrap();
    district.plot = to;
    game.board.get_mut(to).unwrap().district = Some(strongest);
    game.board.get_mut(to).unwrap().owner = Some(PlayerId(1));

    let hostile = game.cities.get(home).unwrap().districts[0];
    let district = game.districts.get_mut(hostile).unwrap();
    district.plot = from;
    district.buildings.install("synagogue".into());
    game.board.get_mut(from).unwrap().district = Some(hostile);
    game.board.get_mut(from).unwrap().owner = Some(PlayerId(0));
    let second = game.cities.insert(City {
        owner: PlayerId(0),
        plot: PlotId(55),
        population: 4,
        territory: [weaker].into(),
        ..City::default()
    });
    let second_site = game.districts.insert(District {
        city: second,
        plot: weaker,
        kind: DistrictKind::HolySite,
        buildings: ["shrine".into()].into(),
        ..District::default()
    });
    game.cities
        .get_mut(second)
        .unwrap()
        .districts
        .push(second_site);
    game.board.get_mut(weaker).unwrap().district = Some(second_site);
    game.board.get_mut(weaker).unwrap().owner = Some(PlayerId(0));
    for kind in [DistrictKind::HolySite, DistrictKind::Lavra] {
        rules
            .districts
            .get_mut(kind)
            .unwrap()
            .adjacency_rules
            .retain(|rule| rule.source == c6_sim::rules::DistrictAdjacencySource::Mountain);
    }

    religion::force_majority(&mut game, foreign, defend_faith);
    religion::force_majority(&mut game, second, defend_faith);
    game.world
        .religions
        .get_mut(defend_faith)
        .unwrap()
        .holy_city = Some(foreign);
    let check_damage = |game: &Game, delta| {
        assert_theological_damage(&rules, game, attacker, defender, delta);
    };

    // Ordinary Holy Sites leave the defender's territorial +15.
    check_damage(&game, -15);
    for id in [strongest, hostile, second_site] {
        game.districts.get_mut(id).unwrap().kind = DistrictKind::Lavra;
    }
    let mut reserved = game.clone();
    let district = reserved.districts.get_mut(strongest).unwrap();
    district.construction = c6_sim::production::ConstructionStatus::Placed;
    district.buildings = BuildingInventory::default();
    reserved.districts.get_mut(second_site).unwrap().buildings = BuildingInventory::default();
    assert_eq!(
        c6_sim::query::district_adjacency(&rules, &reserved, to, DistrictKind::Lavra).faith,
        0
    );
    assert_eq!(
        c6_sim::query::starting_district_adjacency(
            &rules,
            &reserved,
            to,
            DistrictKind::Lavra.as_str()
        )
        .faith,
        0
    );
    check_damage(&reserved, -16);

    reserved.units.get_mut(defender).unwrap().hp = 50;
    religion::on_unit_turn(&rules, &mut reserved, defender);
    assert_eq!(reserved.units.get(defender).unwrap().hp, 50);

    // The on-tile Lavra adds 1 adjacency, 2 Shrine, and 4 Temple Faith to +15.
    check_damage(&game, -22);
    game.districts
        .get_mut(strongest)
        .unwrap()
        .buildings
        .set_pillaged("temple", true);
    check_damage(&game, -18);
    game.districts
        .get_mut(strongest)
        .unwrap()
        .buildings
        .set_pillaged("shrine", true);
    game.districts.get_mut(strongest).unwrap().pillaged = true;
    // When the stronger site's district and buildings are pillaged, the foreign site adds +2.
    check_damage(&game, -17);

    let mut flooded = game.clone();
    let district = flooded.districts.get_mut(strongest).unwrap();
    district.pillaged = false;
    district.buildings.install("dar_e_mehr".into());
    flooded.world.era = Era::Classical;
    religion::building_completed(&mut flooded, foreign, "dar_e_mehr");
    flooded.world.era = Era::Renaissance;
    flooded.board.get_mut(to).unwrap().river = true;
    c6_sim::environment::resolve_disaster(
        &rules,
        &mut flooded,
        c6_sim::environment::DisasterKind::Flood,
        to,
        1,
    );
    let district = flooded.districts.get(strongest).unwrap();
    assert!(district.pillaged);
    assert!(district.buildings.is_unpillaged("dar_e_mehr"));
    assert!(
        flooded
            .systems
            .religion
            .surviving_dar_e_mehr
            .contains(&foreign)
    );
    // The site's adjacency and the Dar-e Mehr age bonus are absent from the raw +3.
    flooded.units.get_mut(defender).unwrap().hp = 100;
    check_damage(&flooded, -18);

    game.districts.get_mut(strongest).unwrap().pillaged = false;
    religion::force_majority(&mut game, foreign, attack_faith);
    check_damage(&game, -2);
    religion::force_majority(&mut game, second, attack_faith);
    check_damage(&game, 0);
}
