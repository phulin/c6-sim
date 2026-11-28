use c6_sim::model::DistrictKind;
use c6_sim::{
    Simulator,
    content::stock_ruleset,
    culture::{
        self, Ability, ArtKind, Class, Command, DecisionScope, Payment, Slot, Target, Work,
        WorkKind,
    },
    ids::*,
    model::*,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
fn fixture() -> (c6_sim::rules::Ruleset, Game, CityId) {
    fixture_in(GameConfig::default())
}

fn fixture_in(config: GameConfig) -> (c6_sim::rules::Ruleset, Game, CityId) {
    let rules = stock_ruleset();
    let mut g = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..config
        },
    )
    .unwrap();
    let actor = PlayerId(0);
    let plot = g
        .players
        .get(actor)
        .unwrap()
        .units
        .first()
        .and_then(|id| g.units.get(*id))
        .unwrap()
        .plot;
    let city = g.cities.insert(City {
        owner: actor,
        founder: actor,
        plot,
        population: 3,
        territory: [plot].into(),
        ..City::default()
    });
    g.players.get_mut(actor).unwrap().cities.push(city);
    g.players.get_mut(actor).unwrap().capital = Some(city);
    g.board.get_mut(plot).unwrap().owner = Some(actor);
    g.board.get_mut(plot).unwrap().city = Some(city);
    for (kind, buildings) in [
        (
            DistrictKind::TheaterSquare,
            vec!["amphitheater", "art_museum", "broadcast_center"],
        ),
        (DistrictKind::Campus, vec!["library"]),
    ] {
        let d = g.districts.insert(District {
            city,
            kind: kind.into(),
            plot,
            buildings: buildings.into_iter().map(str::to_string).collect(),
            ..District::default()
        });
        g.cities.get_mut(city).unwrap().districts.push(d);
    }
    (rules, g, city)
}
fn select(g: &mut Game, class: Class, id: &str) {
    g.systems
        .culture
        .people_effects
        .races
        .get_mut(&class)
        .unwrap()
        .definition = id.into();
    for d in culture::roster()
        .iter()
        .filter(|d| d.class == class && d.id != id)
    {
        g.systems.culture.claimed.insert(d.id.clone());
    }
}
fn execute(r: &c6_sim::rules::Ruleset, g: &mut Game, c: Command) {
    culture::validate(r, g, PlayerId(0), &c).unwrap();
    culture::apply(r, g, PlayerId(0), c);
}
fn remove_founding_settler(g: &mut Game, city: CityId) {
    let center = g.cities.get(city).unwrap().plot;
    let founding_settler = g.units.iter().find_map(|(id, unit)| {
        (unit.owner == PlayerId(0) && unit.kind == "settler" && unit.plot == center).then_some(id)
    });
    if let Some(settler) = founding_settler {
        g.units.remove(settler);
        g.players
            .get_mut(PlayerId(0))
            .unwrap()
            .units
            .retain(|&id| id != settler);
    }
}

#[test]
fn points_are_independent_and_recruit_requires_targeted_activation() {
    let (r, mut g, city) = fixture();
    remove_founding_settler(&mut g, city);
    select(&mut g, Class::Writer, "homer");
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .great_people_points
        .insert("scientist".into(), 6000);
    assert!(
        culture::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Recruit {
                class: Class::Writer,
                payment: Payment::Points
            }
        )
        .is_err()
    );
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .great_people_points
        .insert("writer".into(), 6000);
    execute(
        &r,
        &mut g,
        Command::Recruit {
            class: Class::Writer,
            payment: Payment::Points,
        },
    );
    assert!(g.systems.culture.works.is_empty());
    let slot = Slot {
        city,
        building: "amphitheater".into(),
        index: 0,
    };
    execute(
        &r,
        &mut g,
        Command::Activate {
            person: 0,
            target: Target::Slot(slot.clone()),
        },
    );
    assert_eq!(g.systems.culture.works[0].name, "Iliad");
    assert_eq!(g.systems.culture.people[0].charges, 1);
    assert!(
        culture::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Activate {
                person: 0,
                target: Target::Slot(slot)
            }
        )
        .is_err()
    );
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().great_people_points["scientist"],
        6000
    );
    assert_eq!(culture::city_yields(&r, &g, city).culture, 200);
}
#[test]
fn works_validate_slots_swaps_and_theming() {
    let (r, mut g, city) = fixture();
    for (i, creator) in ["donatello", "michelangelo", "boris_orlovsky"]
        .into_iter()
        .enumerate()
    {
        g.systems.culture.works.push(Work {
            name: format!("work{i}"),
            creator: creator.into(),
            kind: WorkKind::Art(ArtKind::Sculpture),
            era: Era::Renaissance,
            origin: PlayerId(0),
            location: Slot {
                city,
                building: "art_museum".into(),
                index: i as u8,
            }
            .into(),
        });
    }
    assert!(culture::themed(&g, city, "art_museum"));
    assert_eq!(culture::city_yields(&r, &g, city).culture, 1800);
    assert_eq!(culture::tourism(&r, &g, PlayerId(0)), 1200);
    let wrong = Command::MoveWork {
        work: 0,
        to: Slot {
            city,
            building: "amphitheater".into(),
            index: 0,
        },
    };
    assert!(culture::validate(&r, &g, PlayerId(0), &wrong).is_err());
    execute(
        &r,
        &mut g,
        Command::SwapWorks {
            first: 0,
            second: 1,
        },
    );
    assert_eq!(g.systems.culture.works[0].location.slot().unwrap().index, 1);
    let move_to_palace = Command::MoveWork {
        work: 0,
        to: Slot {
            city,
            building: "palace".into(),
            index: 0,
        },
    };
    assert!(culture::validate(&r, &g, PlayerId(0), &move_to_palace).is_err());
    g.turn += 10;
    execute(&r, &mut g, move_to_palace);
    assert!(!culture::themed(&g, city, "art_museum"));
    c6_sim::engine::transfer_city(&r, &mut g, city, PlayerId(1)).unwrap();
    assert!(g.systems.culture.destroyed_works.contains(&0));
    assert_eq!(culture::tourism(&r, &g, PlayerId(0)), 0);
    assert_eq!(culture::tourism(&r, &g, PlayerId(1)), 400);
    assert!(
        culture::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::SwapWorks {
                first: 0,
                second: 1
            }
        )
        .is_err()
    );
}
#[test]
fn great_work_relocation_uses_pillaged_slots_and_preserves_rejected_state() {
    use c6_sim::{Simulator, action_space::Availability, engine::Error, systems::SystemCommand};
    use std::sync::Arc;

    let (rules, game, city) = fixture();
    let actor = PlayerId(0);
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    configuration_fixture::repair(&mut sim, actor);
    let theater = sim.game.cities.get(city).unwrap().districts[0];
    let museum_slots = [0, 1].map(|index| Slot {
        city,
        building: "art_museum".into(),
        index,
    });
    for (slot, artist) in museum_slots.iter().zip(["donatello", "michelangelo"]) {
        sim.game.systems.culture.works.push(Work {
            name: artist.into(),
            creator: artist.into(),
            kind: WorkKind::Art(ArtKind::Sculpture),
            era: Era::Renaissance,
            origin: actor,
            location: slot.clone().into(),
        });
    }
    let palace = Slot {
        city,
        building: "palace".into(),
        index: 0,
    };
    sim.game.systems.culture.works.push(Work {
        name: "Foreign writing".into(),
        creator: "foreign_writer".into(),
        kind: WorkKind::Writing,
        era: Era::Classical,
        origin: PlayerId(1),
        location: culture::WorkLocation::Reserve { owner: PlayerId(1) },
    });
    let move_work = Command::MoveWork {
        work: 0,
        to: palace.clone(),
    };
    let swap = Command::SwapWorks {
        first: 1,
        second: 0,
    };
    let wrap = |command| c6_sim::Command::System(SystemCommand::Culture(command));
    let availability =
        |sim: &Simulator, order: &Command| sim.player_view().unwrap().culture_availability(order);
    let check_scoped = |sim: &Simulator, order: &Command| {
        let player = sim.player_view().unwrap();
        let expected = availability(sim, order);
        assert_eq!(
            player.allows(&wrap(order.clone())).unwrap(),
            expected.is_some()
        );
        let canonical = match order {
            Command::SwapWorks { first, second } if first > second => Command::SwapWorks {
                first: *second,
                second: *first,
            },
            _ => order.clone(),
        };
        let works: Vec<_> = player
            .culture_scopes()
            .into_iter()
            .filter(|scope| matches!(scope, culture::DecisionScope::Work(_)))
            .collect();
        assert_eq!(
            works,
            [
                culture::DecisionScope::Work(0),
                culture::DecisionScope::Work(1),
            ]
        );
        let choices = player.culture_options(works[0]);
        assert_eq!(
            choices
                .iter()
                .find(|choice| choice.command == canonical)
                .map(|choice| &choice.availability),
            expected.as_ref(),
        );
        assert_eq!(player.culture_work_ids().collect::<Vec<_>>(), [0, 1]);
        assert!(
            player
                .culture_options(culture::DecisionScope::Work(2))
                .is_empty()
        );
        assert_eq!(
            player.culture_availability(&Command::MoveWork {
                work: 2,
                to: palace.clone()
            }),
            None
        );
    };
    let assert_rejected = |sim: &mut Simulator, command: Command| {
        let before = sim.snapshot_json().unwrap();
        let error = culture::validate(&sim.rules, &sim.game, actor, &command).unwrap_err();
        let engine_command = wrap(command.clone());
        assert_eq!(
            sim.validate(actor, &engine_command),
            Err(Error::Invalid(error.clone()))
        );
        assert_eq!(
            sim.execute(actor, engine_command).unwrap_err(),
            Error::Invalid(error.clone())
        );
        assert_eq!(
            culture::apply(&sim.rules, &mut sim.game, actor, command),
            [error]
        );
        assert_eq!(sim.snapshot_json().unwrap(), before);
    };

    sim.game
        .districts
        .get_mut(theater)
        .unwrap()
        .buildings
        .set_pillaged("art_museum", true);
    check_scoped(&sim, &swap);
    check_scoped(&sim, &move_work);
    assert_eq!(availability(&sim, &swap), Some(Availability::Known));
    assert_eq!(availability(&sim, &move_work), Some(Availability::Known));
    sim.validate(actor, &wrap(move_work.clone())).unwrap();
    for invalid in [
        Command::SwapWorks {
            first: 0,
            second: u32::MAX,
        },
        Command::MoveWork {
            work: u32::MAX,
            to: palace.clone(),
        },
        Command::MoveWork {
            work: 0,
            to: Slot {
                index: u8::MAX,
                ..palace.clone()
            },
        },
    ] {
        assert_rejected(&mut sim, invalid);
    }

    sim.game.districts.get_mut(theater).unwrap().pillaged = true;
    assert_eq!(availability(&sim, &swap), Some(Availability::Known));
    check_scoped(&sim, &swap);
    check_scoped(&sim, &move_work);
    let report = sim.execute(actor, wrap(swap.clone())).unwrap();
    assert!(report.events.contains(&"culture action completed".into()));
    for (id, slot) in [(0, &museum_slots[1]), (1, &museum_slots[0])] {
        assert_eq!(
            sim.game.systems.culture.works[id].location.slot(),
            Some(slot)
        );
        assert_eq!(
            sim.game.systems.culture.work_created_turn[&(id as u32)],
            sim.game.turn
        );
    }
    assert_eq!(availability(&sim, &move_work), None);
    assert_rejected(&mut sim, move_work.clone());

    sim.game.turn += 10;
    assert_eq!(availability(&sim, &move_work), Some(Availability::Known));
    check_scoped(&sim, &swap);
    check_scoped(&sim, &move_work);
    sim.execute(actor, wrap(move_work)).unwrap();
    assert_eq!(
        sim.game.systems.culture.works[0].location.slot(),
        Some(&palace)
    );
    assert_eq!(
        sim.game.systems.culture.work_created_turn[&0],
        sim.game.turn
    );
}
#[test]
fn great_writer_uses_a_pillaged_amphitheater_at_its_own_plot() {
    use c6_sim::{
        action_space::Availability, production::ConstructionStatus, systems::SystemCommand,
    };

    let (rules, mut game, city) = fixture();
    let actor = PlayerId(0);
    let city_center = game.cities.get(city).unwrap().plot;
    let theater = game.cities.get(city).unwrap().districts[0];
    let plot = game.board.neighbors(city_center)[0];
    game.cities.get_mut(city).unwrap().territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(actor);
    tile.district = Some(theater);
    let district = game.districts.get_mut(theater).unwrap();
    district.plot = plot;
    district.pillaged = true;
    district.buildings.set_pillaged("amphitheater", true);
    game.systems.culture.people.push(culture::Person {
        definition: "homer".into(),
        owner: actor,
        charges: 2,
        location: culture::PersonLocation::OnMap {
            embarked: false,
            plot: city_center,
            movement: c6_sim::MovementPoints::from_whole(4),
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    let slot = Slot {
        city,
        building: "amphitheater".into(),
        index: 0,
    };
    let activate = Command::Activate {
        person: 0,
        target: Target::Slot(slot.clone()),
    };
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    configuration_fixture::repair(&mut sim, actor);
    let order = c6_sim::Command::System(SystemCommand::Culture(activate.clone()));
    assert!(sim.validate(actor, &order).is_err());
    assert_eq!(
        sim.player_view().unwrap().culture_availability(&activate),
        None
    );

    sim.game.systems.culture.people[0].location = culture::PersonLocation::OnMap {
        embarked: false,
        plot,
        movement: c6_sim::MovementPoints::from_whole(4),
    };
    sim.game.districts.get_mut(theater).unwrap().construction = ConstructionStatus::Placed;
    assert!(!culture::slots(&sim.game, city).contains(&slot));
    assert!(sim.validate(actor, &order).is_err());
    assert_eq!(
        sim.player_view().unwrap().culture_availability(&activate),
        None
    );

    sim.game.districts.get_mut(theater).unwrap().construction = ConstructionStatus::Complete;
    assert!(culture::slots(&sim.game, city).contains(&slot));
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.culture_availability(&activate),
        Some(Availability::Known)
    );
    assert!(
        view.culture_options(DecisionScope::Person(0))
            .iter()
            .any(|choice| choice.command == activate)
    );
    sim.execute(actor, order).unwrap();
    assert_eq!(
        sim.game.systems.culture.works[0].location.slot(),
        Some(&slot)
    );
    assert_eq!(
        culture::city_yields(&sim.rules, &sim.game, city).culture,
        200
    );
}

#[test]
fn named_work_yield_exceptions_preserve_ordinary_gathering_storm_values() {
    for (creator, kind, culture_yield, tourism_yield) in [
        ("homer", WorkKind::Writing, 200, 200),
        ("sun_tzu", WorkKind::Writing, 400, 400),
        ("valmiki", WorkKind::Writing, 400, 400),
        ("rumi", WorkKind::Writing, 400, 400),
        ("beatrix_potter", WorkKind::Writing, 400, 400),
        ("gabriela_mistral", WorkKind::Writing, 400, 400),
        ("donatello", WorkKind::Art(ArtKind::Sculpture), 300, 200),
        (
            "kamal_ud_din_behzad",
            WorkKind::Art(ArtKind::Landscape),
            300,
            400,
        ),
        (
            "hasegawa_tohaku",
            WorkKind::Art(ArtKind::Landscape),
            300,
            400,
        ),
        (
            "wassily_kandinsky",
            WorkKind::Art(ArtKind::Landscape),
            300,
            400,
        ),
    ] {
        let (rules, mut game, city) = fixture();
        game.systems.culture.works.push(Work {
            name: creator.into(),
            creator: creator.into(),
            kind,
            era: Era::Renaissance,
            origin: PlayerId(0),
            location: Slot {
                city,
                building: "palace".into(),
                index: 0,
            }
            .into(),
        });
        assert_eq!(
            culture::city_yields(&rules, &game, city).culture,
            culture_yield,
            "{creator}"
        );
        assert_eq!(
            culture::tourism(&rules, &game, PlayerId(0)),
            tourism_yield,
            "{creator}"
        );
    }
}
#[test]
fn tourism_rounds_each_rival_and_queries_preserve_state() {
    let (r, mut g, city) = fixture();
    let actor = PlayerId(0);
    g.systems.culture.works.push(Work {
        name: "test".into(),
        creator: "homer".into(),
        kind: WorkKind::Writing,
        era: Era::Classical,
        origin: actor,
        location: Slot {
            city,
            building: "amphitheater".into(),
            index: 0,
        }
        .into(),
    });
    g.players
        .get_mut(actor)
        .unwrap()
        .met
        .extend([PlayerId(1), PlayerId(2)]);
    for rival in [PlayerId(1), PlayerId(2)] {
        g.players.get_mut(rival).unwrap().met.insert(actor);
    }
    culture::record_culture(&mut g, PlayerId(1), 10000);
    culture::record_culture(&mut g, PlayerId(2), 10000);
    g.systems
        .culture
        .tourism_by_target
        .insert(actor, [(PlayerId(1), 59999), (PlayerId(2), 59999)].into());
    culture::on_player_turn(&r, &mut g, actor);
    assert_eq!(culture::visiting_tourists(&g, actor), 2);
    assert!(culture::has_culture_victory(&g, actor));
    assert!(g.players.get(actor).unwrap().great_people_points["scientist"] > 0);
    assert!(g.players.get(actor).unwrap().great_people_points["writer"] > 0);
    let sim = Simulator {
        rules: Arc::new(r),
        game: g,
    };
    let before = serde_json::to_string(&sim.game).unwrap();
    let view = sim.player_view().unwrap();
    let scope = DecisionScope::Work(0);
    let choices = view.culture_options(scope);
    let move_work = Command::MoveWork {
        work: 0,
        to: Slot {
            city,
            building: "amphitheater".into(),
            index: 1,
        },
    };
    assert!(choices.iter().any(|choice| choice.command == move_work));
    assert_eq!(choices, view.culture_options(scope));
    assert_eq!(before, serde_json::to_string(&sim.game).unwrap());
}
#[test]
fn pass_retains_points_and_all_players_passing_advances_pool() {
    let (r, mut g, _) = fixture();
    let first = culture::candidate(&g, Class::Writer).unwrap().clone();
    for actor in [PlayerId(0), PlayerId(1), PlayerId(2)] {
        g.players
            .get_mut(actor)
            .unwrap()
            .great_people_points
            .insert("writer".into(), first.cost);
        g.systems
            .culture
            .people_effects
            .races
            .get_mut(&Class::Writer)
            .unwrap()
            .reservation = Some(actor);
        let sacrifice = culture::recruitment_cost(&g, actor, &first) / 500 * 100;
        let cmd = Command::Pass {
            class: Class::Writer,
        };
        culture::validate(&r, &g, actor, &cmd).unwrap();
        culture::apply(&r, &mut g, actor, cmd);
        assert_eq!(
            g.players.get(actor).unwrap().great_people_points["writer"],
            first.cost - sacrifice
        );
    }
    assert_ne!(culture::candidate(&g, Class::Writer).unwrap().id, first.id);
    assert_eq!(culture::roster().len(), 202);
    assert!(culture::roster().iter().all(|d| match &d.ability {
        Ability::Effects(e) => !e.is_empty(),
        Ability::Works(w) => !w.is_empty(),
        Ability::FoundReligion => true,
    }));
}
#[test]
fn prophet_recruit_spawns_real_unit_and_no_alternate_founding() {
    let (r, mut g, city) = fixture();
    remove_founding_settler(&mut g, city);
    let center = g.cities.get(city).unwrap().plot;
    // Leave space for all five recruits to remain near the city at once.
    for plot in g.board.neighbors(center) {
        g.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
    }
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .great_people_points
        .insert("prophet".into(), 10000);
    execute(
        &r,
        &mut g,
        Command::Recruit {
            class: Class::Prophet,
            payment: Payment::Points,
        },
    );
    assert!(
        g.players
            .get(PlayerId(0))
            .unwrap()
            .units
            .iter()
            .any(|id| g.units.get(*id).unwrap().kind == "great_prophet")
    );
    assert!(g.world.religions.is_empty());
    assert_eq!(g.systems.culture.people[0].charges, 0);
    assert!(g.flow.pending_events.iter().any(|event|matches!(event,c6_sim::engine::GameEvent::GreatPersonRecruited{actor,class:Class::Prophet,..} if *actor==PlayerId(0))));
    assert!(matches!(
        g.systems.culture.people[0].location,
        culture::PersonLocation::Unit(_)
    ));
    for class in [
        Class::Scientist,
        Class::Artist,
        Class::Musician,
        Class::Merchant,
    ] {
        let d = culture::candidate(&g, class).unwrap();
        let cost = culture::recruitment_cost(&g, PlayerId(0), d);
        g.players
            .get_mut(PlayerId(0))
            .unwrap()
            .great_people_points
            .insert(class.key().into(), cost);
        execute(
            &r,
            &mut g,
            Command::Recruit {
                class,
                payment: Payment::Points,
            },
        );
        assert_eq!(g.flow.pending_events.iter().filter(|event|matches!(event,c6_sim::engine::GameEvent::GreatPersonRecruited{actor,class:c,..} if *actor==PlayerId(0)&&*c==class)).count(),1);
        let cmd = Command::Recruit {
            class,
            payment: Payment::Points,
        };
        assert!(culture::validate(&r, &g, PlayerId(0), &cmd).is_err());
        assert_eq!(g.flow.pending_events.iter().filter(|event|matches!(event,c6_sim::engine::GameEvent::GreatPersonRecruited{actor,class:c,..} if *actor==PlayerId(0)&&*c==class)).count(),1);
    }
}
#[test]
fn archaeology_creates_artifacts_with_external_origin_choice() {
    for stock in [true, false] {
        let (mut r, mut g, city) = fixture();
        if !stock {
            r.id = "authored archaeology".into();
            g.ruleset_id = r.id.clone();
        }
        let actor = PlayerId(0);
        let plot = g.cities.get(city).unwrap().plot;
        let d = g.cities.get(city).unwrap().districts[0];
        g.districts
            .get_mut(d)
            .unwrap()
            .buildings
            .install("archaeological_museum".into());
        g.players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("natural_history".into());
        g.players.get_mut(actor).unwrap().visible.insert(plot);
        g.systems.culture.sites.insert(
            plot,
            culture::Site {
                kind: culture::SiteKind::Antiquity,
                era: Era::Ancient,
                civilizations: vec![PlayerId(0), PlayerId(1)],
                provenance: None,
            },
        );
        let unit = g.units.insert(Unit {
            owner: actor,
            kind: "archaeologist".into(),
            plot,
            hp: 100,
            movement: c6_sim::MovementPoints::from_whole(400),
            charges: 3,
            ..Unit::default()
        });
        g.players.get_mut(actor).unwrap().units.push(unit);
        g.systems.culture.archaeologist_museum.insert(unit, city);
        let legacy = Command::Excavate {
            unit,
            site: plot,
            origin: PlayerId(1),
            to: Slot {
                city,
                building: "archaeological_museum".into(),
                index: 0,
            },
        };
        let dig = Command::Dig { unit, site: plot };
        let choice = Command::ChooseArtifactOrigin {
            origin: PlayerId(1),
        };
        if stock {
            assert!(culture::validate(&r, &g, actor, &legacy).is_err());
            execute(&r, &mut g, dig);
            execute(&r, &mut g, choice);
        } else {
            assert!(culture::validate(&r, &g, actor, &dig).is_err());
            assert!(culture::validate(&r, &g, actor, &choice).is_err());
            execute(&r, &mut g, legacy);
        }
        assert_eq!(g.systems.culture.works[0].kind, WorkKind::Artifact);
        assert_eq!(g.systems.culture.works[0].origin, PlayerId(1));
        assert!(g.systems.culture.exhausted_sites.contains(&plot));
        assert!(!g.systems.culture.sites.contains_key(&plot));
        assert_eq!(g.units.get(unit).unwrap().charges, 2);
        assert_eq!(
            g.systems.research_boosts.players[&actor].counters
                [&c6_sim::research_boosts::Historical::ArtifactExtracted],
            1
        );
    }
}
#[test]
fn naturalist_speed_prices_match_quotes_and_checked_purchases() {
    let actor = PlayerId(0);
    for (speed, prices) in [
        (0, [60000, 70000]),
        (100, [60000, 70000]),
        (67, [40000, 46500]),
        (300, [180000, 210000]),
    ] {
        let r = stock_ruleset();
        let mut g = new_game(
            &r,
            GameConfig {
                major_players: 3,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        g.systems.environment.speed_percent = speed;
        let settler = g
            .units
            .iter()
            .find(|(_, u)| u.owner == actor && u.kind == "settler")
            .unwrap()
            .0;
        let mut sim = c6_sim::Simulator::new(std::sync::Arc::new(r), g).unwrap();
        sim.execute(
            actor,
            c6_sim::Command::FoundCity {
                settler,
                name: "Speed".into(),
            },
        )
        .unwrap();
        let city = sim.game.players.get(actor).unwrap().cities[0];
        let purchase = Command::PurchaseNaturalist { city };
        let command =
            c6_sim::Command::System(c6_sim::systems::SystemCommand::Culture(purchase.clone()));
        sim.game.players.get_mut(actor).unwrap().faith = prices[0].into();
        assert!(sim.execute(actor, command.clone()).is_err());
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("conservation".into());
        configuration_fixture::repair(&mut sim, actor);
        for (n, price) in prices.into_iter().enumerate() {
            assert_eq!(
                culture::naturalist_cost(&sim.rules, &sim.game, actor),
                price
            );
            assert_eq!(
                c6_sim::query::purchase_cost(
                    &sim.rules,
                    &sim.game,
                    actor,
                    city,
                    &Production::Unit("naturalist".into()),
                    true,
                ),
                Some(price),
            );
            sim.game.players.get_mut(actor).unwrap().faith = (price - 1).into();
            assert!(
                sim.player_view()
                    .unwrap()
                    .culture_availability(&purchase)
                    .is_none()
            );
            let before = sim.snapshot_json().unwrap();
            let error = culture::validate(&sim.rules, &sim.game, actor, &purchase).unwrap_err();
            assert_eq!(
                culture::apply(&sim.rules, &mut sim.game, actor, purchase.clone()),
                [error]
            );
            assert_eq!(sim.snapshot_json().unwrap(), before);
            assert!(sim.execute(actor, command.clone()).is_err());
            assert_eq!(sim.snapshot_json().unwrap(), before);
            sim.game.players.get_mut(actor).unwrap().faith = price.into();
            assert!(
                sim.player_view()
                    .unwrap()
                    .culture_options(culture::DecisionScope::City(city))
                    .iter()
                    .any(|option| option.command == purchase)
            );
            let deployment =
                c6_sim::query::deployment_plot(&sim.rules, &sim.game, city, "naturalist").unwrap();
            let rng = sim.game.rng.clone();
            let report = sim.execute(actor, command.clone()).unwrap();
            assert_eq!(report.events[0], "culture action completed");
            assert_eq!(sim.game.rng, rng);
            assert_eq!(sim.game.players.get(actor).unwrap().faith.hundredths(), 0);
            assert_eq!(
                sim.game
                    .players
                    .get(actor)
                    .unwrap()
                    .unit_construction_counts[&"naturalist".into()],
                n as u32 + 1
            );
            let (unit_id, unit) = sim
                .game
                .units
                .iter()
                .find(|(_, u)| u.kind == "naturalist")
                .unwrap();
            assert_eq!(
                (unit.owner, unit.plot, unit.charges),
                (actor, deployment, 1)
            );
            assert_eq!(
                unit.movement,
                c6_sim::MovementPoints::from_whole(sim.rules.units["naturalist"].movement)
            );
            assert!(
                sim.game
                    .players
                    .get(actor)
                    .unwrap()
                    .units
                    .contains(&unit_id)
            );
            // Clear the deployment tile so the next purchase has the same eligibility.
            sim.execute(actor, c6_sim::Command::DisbandUnit { unit: unit_id })
                .unwrap();
        }
        assert!(!culture::unit_available(&sim.game, city, "naturalist"));
    }
}

#[test]
fn naturalist_speed_price_retains_modifiers_and_clamps_large_costs() {
    let (r, mut g, _) = fixture();
    let actor = PlayerId(0);
    g.players.get_mut(actor).unwrap().government = "theocracy".into();
    assert_eq!(culture::naturalist_cost(&r, &g, actor), 51000);
    g.systems.environment.speed_percent = 150;
    assert_eq!(culture::naturalist_cost(&r, &g, actor), 76500);
    g.systems
        .culture
        .naturalists_purchased
        .insert(actor, 100000);
    // This product exceeds i32 before division, but the final cost fits.
    g.players.get_mut(actor).unwrap().government = "chiefdom".into();
    assert_eq!(culture::naturalist_cost(&r, &g, actor), 1500090000);
    g.systems.environment.speed_percent = 300;
    assert_eq!(
        culture::naturalist_cost(&r, &g, actor),
        i32::MAX / 500 * 500
    );
}

#[test]
fn naturalists_cost_faith_and_parks_require_an_owned_diamond() {
    let (r, mut g, city) = fixture();
    let actor = PlayerId(0);
    g.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("conservation".into());
    g.players.get_mut(actor).unwrap().faith = 200000.into();
    let cost = culture::naturalist_cost(&r, &g, actor);
    execute(&r, &mut g, Command::PurchaseNaturalist { city });
    assert_eq!(
        g.players.get(actor).unwrap().faith.hundredths(),
        200000 - cost
    );
    assert!(culture::naturalist_cost(&r, &g, actor) > cost);
    let unit = g
        .units
        .iter()
        .find(|(_, u)| u.kind == "naturalist")
        .unwrap()
        .0;
    let h = c6_sim::hex::Hex { q: 5, r: 5 };
    let coords = [h, h.neighbor(0), h.neighbor(1), h.neighbor(5)];
    let plots = coords.map(|h| g.board.id_at(h).unwrap());
    let slanted = [h, h.neighbor(0), h.neighbor(1), h.neighbor(0).neighbor(1)]
        .map(|h| g.board.id_at(h).unwrap());
    for plot in plots.into_iter().chain(slanted) {
        let t = g.board.get_mut(plot).unwrap();
        *t = Plot {
            owner: Some(actor),
            appeal: 3,
            ..Plot::default()
        };
        g.cities.get_mut(city).unwrap().territory.insert(plot);
    }
    g.units.get_mut(unit).unwrap().plot = plots[0];
    let invalid = Command::FoundPark {
        unit,
        city,
        plots: slanted,
    };
    let error = culture::validate(&r, &g, actor, &invalid).unwrap_err();
    let before = serde_json::to_vec(&g).unwrap();
    assert_eq!(culture::apply(&r, &mut g, actor, invalid), [error]);
    assert_eq!(serde_json::to_vec(&g).unwrap(), before);

    let order = [plots[2], plots[0], plots[3], plots[1]];
    let designate = Command::FoundPark {
        unit,
        city,
        plots: order,
    };
    let mut mountie_game = g.clone();
    let mountie = mountie_game.units.get_mut(unit).unwrap();
    mountie.kind = "mountie".into();
    mountie.standing_order = StandingOrder::Sleep;
    assert_eq!(
        culture::apply(&r, &mut mountie_game, actor, designate.clone()),
        ["culture action completed"]
    );
    let mountie = mountie_game.units.get(unit).unwrap();
    assert_eq!(mountie.charges, 0);
    assert_eq!(mountie.activity, UnitActivity::Active);
    assert_eq!(mountie.standing_order, StandingOrder::None);
    assert_eq!(mountie.movement, c6_sim::MovementPoints::ZERO);
    assert!(
        mountie_game
            .players
            .get(actor)
            .unwrap()
            .units
            .contains(&unit)
    );

    use c6_sim::environment::{Event, HistoricMoment};
    let events = g.systems.environment.events.len();
    let rng = g.rng.clone();
    assert_eq!(
        culture::apply(&r, &mut g, actor, designate.clone()),
        ["culture action completed"]
    );
    assert_eq!(g.rng, rng);
    assert!(g.units.get(unit).is_none());
    assert!(!g.players.get(actor).unwrap().units.contains(&unit));
    assert_eq!(g.systems.culture.parks.len(), 1);
    assert_eq!(g.systems.culture.parks[0].city, city);
    assert_eq!(g.systems.culture.parks[0].plots, order);
    assert_eq!(
        &g.systems.environment.events[events..],
        &[
            Event::EraScore {
                player: actor,
                points: 4,
                reason: format!("national-park:{}", order[0].0),
            },
            Event::HistoricMoment {
                player: actor,
                moment: HistoricMoment::NationalPark { plot: order[0] },
                points: 4,
            },
        ]
    );
    let error = culture::validate(&r, &g, actor, &designate).unwrap_err();
    let before = serde_json::to_vec(&g).unwrap();
    assert_eq!(culture::apply(&r, &mut g, actor, designate), [error]);
    assert_eq!(serde_json::to_vec(&g).unwrap(), before);
    // Current Appeal includes neighbor terrain and the owner's park bonus.
    assert_eq!(culture::tourism(&r, &g, actor), 2000);
    assert!(culture::protected_plot(&g, plots[0]));
}

#[test]
fn parks_offer_water_natural_wonders_but_reject_ordinary_water() {
    use c6_sim::{
        Simulator,
        geography::{self, NaturalWonder},
        hex::Hex,
        systems::SystemCommand,
        visibility::refresh_visibility,
    };
    use std::sync::Arc;

    let (mut rules, mut game, city) = fixture_in(GameConfig {
        natural_wonder_pool: Some(Vec::new()),
        tribal_villages: false,
        ..GameConfig::default()
    });
    let actor = PlayerId(0);
    game.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("conservation".into());
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    let rules = Arc::new(rules);
    let left = Hex { q: 6, r: 5 };
    let plots = [left, left.neighbor(0), left.neighbor(1), left.neighbor(5)]
        .map(|hex| game.board.id_at(hex).unwrap());
    for (plot, terrain, appeal) in [
        (plots[0], Terrain::Grassland, 3),
        (plots[1], Terrain::Coast, 3),
        (plots[2], Terrain::Coast, 3),
        (plots[3], Terrain::Mountain, -5),
    ] {
        *game.board.get_mut(plot).unwrap() = Plot {
            terrain,
            appeal,
            ..Plot::default()
        };
    }
    let mut ordinary_water = game.clone();
    geography::place_wonder(
        &mut game,
        NaturalWonder::GreatBarrierReef,
        [plots[1], plots[2]].into(),
    )
    .unwrap();

    let establish = |game: &mut Game| {
        let unit = game.units.insert(Unit {
            owner: actor,
            kind: "naturalist".into(),
            plot: plots[0],
            hp: 100,
            movement: c6_sim::MovementPoints::from_whole(2),
            charges: 1,
            ..Unit::default()
        });
        game.players.get_mut(actor).unwrap().units.push(unit);
        for plot in plots {
            game.board.get_mut(plot).unwrap().owner = Some(actor);
            game.cities.get_mut(city).unwrap().territory.insert(plot);
        }
        refresh_visibility(&rules, game);
        c6_sim::Command::System(SystemCommand::Culture(Command::FoundPark {
            unit,
            city,
            plots,
        }))
    };

    let command = establish(&mut ordinary_water);
    for &plot in &plots[1..3] {
        assert!(geography::appeal(&rules, &ordinary_water, plot) >= 2);
    }
    let ordinary = Simulator {
        rules: rules.clone(),
        game: ordinary_water,
    };
    assert!(!ordinary.player_view().unwrap().allows(&command).unwrap());
    assert!(ordinary.validate(actor, &command).is_err());

    let command = establish(&mut game);
    assert!(geography::appeal(&rules, &game, plots[3]) < 2);
    let mut undiscovered = Simulator {
        rules: rules.clone(),
        game: game.clone(),
    };
    undiscovered
        .game
        .systems
        .geography
        .knowledge
        .get_mut(&actor)
        .unwrap()
        .wonders
        .clear();
    assert!(
        !undiscovered
            .player_view()
            .unwrap()
            .allows(&command)
            .unwrap()
    );

    let mut sim = Simulator { rules, game };
    let c6_sim::Command::System(SystemCommand::Culture(Command::FoundPark { unit, .. })) = command
    else {
        unreachable!();
    };
    let reversed = Command::FoundPark {
        unit,
        city,
        plots: [plots[3], plots[2], plots[1], plots[0]],
    };
    let player = sim.player_view().unwrap();
    assert!(
        player
            .culture_options(culture::DecisionScope::Unit(unit))
            .iter()
            .any(
                |option| c6_sim::Command::System(SystemCommand::Culture(option.command.clone()))
                    == command
            )
    );
    assert_eq!(
        player.culture_availability(&reversed),
        Some(c6_sim::action_space::Availability::Known)
    );
    assert!(
        player
            .allows(&c6_sim::Command::System(SystemCommand::Culture(reversed)))
            .unwrap()
    );
    sim.execute(actor, command).unwrap();
    assert_eq!(sim.game.systems.culture.parks[0].plots, plots);
}

fn park_appeal_fixture() -> (Simulator, Command, PlotId) {
    use c6_sim::{
        MovementPoints,
        hex::{Board, Hex},
    };

    let (mut rules, mut game, city) = fixture_in(GameConfig {
        natural_wonder_pool: Some(Vec::new()),
        tribal_villages: false,
        ..GameConfig::default()
    });
    let actor = game.active_player;
    game.board = Board::new(game.board.width, game.board.height, false, Plot::default());
    let plot = |q, r| game.board.id_at(Hex { q, r }).unwrap();
    let center = plot(3, 3);
    let border = plot(4, 3);
    let plots = [plot(4, 4), plot(5, 4), plot(5, 3), plot(4, 5)];
    let source = plot(4, 6);
    let state = game.cities.get_mut(city).unwrap();
    state.plot = center;
    state.territory = [center, border].into_iter().chain(plots).collect();
    for &district in &state.districts {
        game.districts.get_mut(district).unwrap().plot = center;
    }
    for plot in state.territory.iter().copied() {
        game.board.get_mut(plot).unwrap().owner = Some(actor);
    }
    game.board.get_mut(center).unwrap().city = Some(city);
    for (_, unit) in game.units.iter_mut() {
        if unit.owner == actor {
            unit.plot = center;
        }
    }
    for plot in &plots[..2] {
        game.board.get_mut(*plot).unwrap().terrain = Terrain::Mountain;
    }
    game.board.get_mut(plots[3]).unwrap().appeal = -1;
    game.board.get_mut(source).unwrap().feature = Some(Feature::Woods);
    let unit = game.units.insert(Unit {
        owner: actor,
        kind: "naturalist".into(),
        plot: plots[2],
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 1,
        ..Unit::default()
    });
    let player = game.players.get_mut(actor).unwrap();
    player.units.push(unit);
    player.civics.insert("conservation".into());
    player.discovered.clear();
    player.known_plots.clear();
    configuration_fixture::repair_state(&mut rules, &mut game, actor);
    (
        Simulator {
            rules: Arc::new(rules),
            game,
        },
        Command::FoundPark { unit, city, plots },
        source,
    )
}

fn refreshed_park_pair(sim: Simulator, change: impl FnOnce(&mut Game)) -> [Simulator; 2] {
    let mut changed = sim.game.clone();
    change(&mut changed);
    [sim.game, changed].map(|mut game| {
        c6_sim::visibility::refresh_visibility(&sim.rules, &mut game);
        Simulator {
            rules: Arc::clone(&sim.rules),
            game,
        }
    })
}

#[test]
fn national_park_choices_do_not_disclose_appeal_from_fogged_tiles() {
    let (sim, command, source) = park_appeal_fixture();
    let [wooded, cleared] = refreshed_park_pair(sim, |game| {
        game.board.get_mut(source).unwrap().feature = None;
    });
    for sim in [&wooded, &cleared] {
        let view = sim.player_view().unwrap();
        assert!(!view.is_visible(source));
        assert!(view.known_plot(source).is_none());
    }
    assert_conditional_park(&wooded, &cleared, &command);
}

#[test]
fn national_park_choices_do_not_disclose_foreign_forestry_management() {
    let (mut sim, command, source) = park_appeal_fixture();
    let Command::FoundPark { plots, .. } = command else {
        unreachable!();
    };
    let actor = sim.game.active_player;
    let rival = PlayerId(1);
    let center = sim
        .game
        .board
        .id_at(c6_sim::hex::Hex { q: 5, r: 7 })
        .unwrap();
    let border = sim
        .game
        .board
        .id_at(c6_sim::hex::Hex { q: 5, r: 6 })
        .unwrap();
    let city = sim.game.cities.insert(City {
        owner: rival,
        founder: rival,
        plot: center,
        territory: [center, border, source].into(),
        ..Default::default()
    });
    sim.game.board.get_mut(center).unwrap().city = Some(city);
    for plot in [center, border, source] {
        sim.game.board.get_mut(plot).unwrap().owner = Some(rival);
    }
    let rival_state = sim.game.players.get_mut(rival).unwrap();
    rival_state.cities.push(city);
    rival_state.governors.push(Governor {
        kind: "reyna".into(),
        promotions: ["forestry_management".into()].into(),
        city: Some(city),
        established_turn: sim.game.turn,
        ..Default::default()
    });
    let lower = plots[3];
    sim.game.board.get_mut(lower).unwrap().appeal = -2;
    let lookout = sim.game.units.insert(Unit {
        owner: actor,
        kind: "warrior".into(),
        plot: lower,
        hp: 100,
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(lookout);
    let [promoted, unpromoted] = refreshed_park_pair(sim, |game| {
        game.players.get_mut(rival).unwrap().governors[0]
            .promotions
            .clear();
    });
    for sim in [&promoted, &unpromoted] {
        let view = sim.player_view().unwrap();
        assert!(view.is_visible(source));
        for plot in plots
            .into_iter()
            .flat_map(|plot| sim.game.board.neighbors(plot))
        {
            assert!(view.is_visible(plot), "neighbor {plot:?}");
        }
    }
    assert_conditional_park(&promoted, &unpromoted, &command);
}

fn assert_conditional_park(allowed: &Simulator, blocked: &Simulator, command: &Command) {
    use c6_sim::{action_space::Availability, systems::SystemCommand};

    let Command::FoundPark { unit, plots, .. } = *command else {
        unreachable!();
    };
    let order = c6_sim::Command::System(SystemCommand::Culture(command.clone()));
    let a = allowed.player_view().unwrap();
    let b = blocked.player_view().unwrap();
    assert!(allowed.validate(a.player(), &order).is_ok());
    assert!(blocked.validate(b.player(), &order).is_err());
    assert_eq!(
        a.known_plots().collect::<Vec<_>>(),
        b.known_plots().collect::<Vec<_>>()
    );
    assert_eq!(a.entity_knowledge(), b.entity_knowledge());
    assert_eq!(
        a.culture_options(DecisionScope::Unit(unit)),
        b.culture_options(DecisionScope::Unit(unit)),
    );
    for view in [a, b] {
        assert!(plots.iter().all(|&plot| view.is_visible(plot)));
        let Some(availability @ Availability::Conditional { .. }) =
            view.culture_availability(command)
        else {
            panic!("undisclosed Appeal should make park placement conditional");
        };
        assert!(view.allows(&order).unwrap());
        assert_eq!(
            view.action_space().unwrap().availability(&order),
            Some(&availability)
        );
    }
}
