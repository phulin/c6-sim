use c6_sim::diplomacy::{GovernorKind, Promotion};
use c6_sim::model::BuildingKind;
use c6_sim::model::DistrictKind;
use c6_sim::research::membership::CivicId;
use c6_sim::{
    Simulator,
    content::stock_ruleset,
    culture::{
        self, ArtKind, Class, Command, DecisionScope, Payment, Slot, Target, Work, WorkKind,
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
            vec![
                BuildingKind::Amphitheater,
                BuildingKind::ArtMuseum,
                BuildingKind::BroadcastCenter,
            ],
        ),
        (DistrictKind::Campus, vec![BuildingKind::Library]),
    ] {
        let d = g.districts.insert(District {
            city,
            kind: kind.into(),
            plot,
            buildings: buildings.into_iter().collect(),
            ..District::default()
        });
        g.cities.get_mut(city).unwrap().districts.push(d);
    }
    (rules, g, city)
}
fn select(g: &mut Game, class: Class, id: &str) {
    let id = culture::PersonDefId::from_key(id).unwrap();
    g.systems
        .culture
        .people_effects
        .races
        .get_mut(&class)
        .unwrap()
        .definition = id;
    for d in culture::roster()
        .iter()
        .filter(|d| d.class == class && d.id != id)
    {
        g.systems.culture.claimed.insert_id(d.id);
    }
}
fn execute(r: &c6_sim::rules::Ruleset, g: &mut Game, c: Command) {
    culture::validate(r, g, PlayerId(0), &c).unwrap();
    culture::apply(r, g, PlayerId(0), c);
}
fn remove_founding_settler(g: &mut Game, city: CityId) {
    let center = g.cities.get(city).unwrap().plot;
    let founding_settler = g.units.iter().find_map(|(id, unit)| {
        (unit.owner == PlayerId(0) && unit.kind == UnitKind::Settler && unit.plot == center)
            .then_some(id)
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
        .insert_class(c6_sim::culture::Class::Scientist, 6000);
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
        .insert_class(c6_sim::culture::Class::Writer, 6000);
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
        owner: BuildingKind::Amphitheater.into(),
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
        g.players.get(PlayerId(0)).unwrap().great_people_points[c6_sim::culture::Class::Scientist],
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
                owner: BuildingKind::ArtMuseum.into(),
                index: i as u8,
            }
            .into(),
        });
    }
    assert!(culture::themed(&g, city, BuildingKind::ArtMuseum.into()));
    assert_eq!(culture::city_yields(&r, &g, city).culture, 1800);
    assert_eq!(culture::tourism(&r, &g, PlayerId(0)), 1200);
    let wrong = Command::MoveWork {
        work: 0,
        to: Slot {
            city,
            owner: BuildingKind::Amphitheater.into(),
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
            owner: BuildingKind::Palace.into(),
            index: 0,
        },
    };
    assert!(culture::validate(&r, &g, PlayerId(0), &move_to_palace).is_err());
    g.turn += 10;
    execute(&r, &mut g, move_to_palace);
    assert!(!culture::themed(&g, city, BuildingKind::ArtMuseum.into()));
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
        owner: BuildingKind::ArtMuseum.into(),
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
        owner: BuildingKind::Palace.into(),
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
        .set_pillaged(BuildingKind::ArtMuseum, true);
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
    district
        .buildings
        .set_pillaged(BuildingKind::Amphitheater, true);
    game.systems.culture.people.push(culture::Person {
        definition: c6_sim::culture::PersonDefId::Homer,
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
        owner: BuildingKind::Amphitheater.into(),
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
        .insert_class(c6_sim::culture::Class::Prophet, 10000);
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
            .any(|id| g.units.get(*id).unwrap().kind == UnitKind::GreatProphet)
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
            .insert_class(class, cost);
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
        kind: UnitKind::Naturalist,
        plot: plots[2],
        hp: 100,
        movement: MovementPoints::from_whole(2),
        charges: 1,
        ..Unit::default()
    });
    let player = game.players.get_mut(actor).unwrap();
    player.units.push(unit);
    player.civics.insert(CivicId::Conservation);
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
        promotions: [Promotion::ForestryManagement].into(),
        city: Some(city),
        established_turn: sim.game.turn,
        ..Governor::new(GovernorKind::Reyna)
    });
    let lower = plots[3];
    sim.game.board.get_mut(lower).unwrap().appeal = -2;
    let lookout = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Warrior,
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
