use c6_sim::model::DistrictKind;
#[path = "support/policy_configuration.rs"]
mod configuration_fixture;
use c6_sim::{
    content::stock_ruleset,
    culture::{self, Ability, Class, Command, Person, PersonEffect, Slot, Target, WorkKind},
    hex::Board,
    ids::*,
    model::*,
    rules::{Domain, Ruleset},
    setup::{GameConfig, new_game},
    store::Store,
};
fn fixture() -> (Ruleset, Game, CityId) {
    let r = stock_ruleset();
    let mut g = new_game(
        &r,
        GameConfig {
            major_players: 3,
            city_states: 1,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    for (_, player) in g.players.iter_mut() {
        player.known_cliff_edges.clear();
    }
    g.board = Board::new(12, 12, false, Plot::default());
    g.cities = Store::new();
    g.districts = Store::new();
    g.units = Default::default();
    g.systems.culture = Default::default();
    let plots: std::collections::BTreeSet<_> = g.board.ids().collect();
    for (_, p) in g.players.iter_mut() {
        p.units.clear();
        p.cities.clear();
        p.capital = None;
        p.visible = plots.clone().into();
        p.gold.set_cents(1_000_000);
        p.faith = 1_000_000.into();
        p.civilization = "rome".into();
        p.leader = "trajan".into();
    }
    let c = g.cities.insert(City {
        owner: PlayerId(0),
        founder: PlayerId(0),
        plot: PlotId(65),
        population: 15,
        territory: [PlotId(65)].into(),
        ..City::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().cities.push(c);
    g.players.get_mut(PlayerId(0)).unwrap().capital = Some(c);
    g.board.get_mut(PlotId(65)).unwrap().owner = Some(PlayerId(0));
    g.board.get_mut(PlotId(65)).unwrap().city = Some(c);
    for kind in [
        DistrictKind::CityCenter,
        DistrictKind::Campus,
        DistrictKind::CommercialHub,
        DistrictKind::IndustrialZone,
        DistrictKind::HolySite,
        DistrictKind::TheaterSquare,
        DistrictKind::Harbor,
        DistrictKind::Spaceport,
        DistrictKind::EntertainmentComplex,
        DistrictKind::Aerodrome,
    ] {
        let d = g.districts.insert(District {
            city: c,
            kind: kind.into(),
            plot: PlotId(65),
            ..District::default()
        });
        g.cities.get_mut(c).unwrap().districts.push(d);
    }
    (r, g, c)
}
fn person(g: &mut Game, key: &str, plot: PlotId) -> u32 {
    let d = culture::roster().iter().find(|d| d.id == key).unwrap();
    let id = g.systems.culture.people.len() as u32;
    g.systems.culture.people.push(Person {
        definition: key.into(),
        owner: PlayerId(0),
        charges: culture::definition_charges(d),
        location: culture::PersonLocation::OnMap {
            embarked: false,
            plot,
            movement: c6_sim::MovementPoints::from_whole(4),
        },
        activations: 0,
        charge_grants: Default::default(),
    });
    id
}
fn activate(r: &Ruleset, g: &mut Game, id: u32, target: Target) {
    let cmd = Command::Activate { person: id, target };
    culture::validate(r, g, PlayerId(0), &cmd).unwrap();
    culture::apply(r, g, PlayerId(0), cmd);
}
fn district(g: &Game, c: CityId, kind: DistrictKind) -> DistrictId {
    *g.cities
        .get(c)
        .unwrap()
        .districts
        .iter()
        .find(|id| g.districts.get(**id).unwrap().kind == kind)
        .unwrap()
}

fn stacking_unit(game: &mut Game, owner: PlayerId, kind: &str, plot: PlotId) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot,
        hp: 100,
        charges: 1,
        movement: c6_sim::MovementPoints::from_whole(4),
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

fn remember_stacking_map(game: &mut Game, actor: PlayerId) {
    game.players.get_mut(actor).unwrap().known_plots = game
        .board
        .ids()
        .map(|plot| (plot, game.board.get(plot).unwrap().clone()))
        .collect();
}

fn stacking_command(command: Command) -> c6_sim::engine::Command {
    c6_sim::engine::Command::System(c6_sim::systems::SystemCommand::Culture(command))
}

#[test]
fn stock_great_person_city_center_steps_use_city_edge_prices() {
    use c6_sim::{MovementPoints, RouteTier, engine::Simulator};

    let actor = PlayerId(0);
    let (city, bank, field) = (PlotId(65), PlotId(66), PlotId(67));
    let start = MovementPoints::from_quarters(14);
    let (rules, game, _) = fixture();
    for (stock, from, to, road, price_quarters) in [
        (true, bank, city, RouteTier::None, 4),
        (true, city, bank, RouteTier::None, 12),
        (true, bank, field, RouteTier::None, 20),
        (true, city, bank, RouteTier::Ancient, 4),
        (true, bank, city, RouteTier::Railroad, 1),
        (false, bank, city, RouteTier::None, 16),
        (false, city, bank, RouteTier::None, 20),
    ] {
        let (mut rules, mut game) = (rules.clone(), game.clone());
        if !stock {
            rules.id = "authored_great_person_movement".into();
            game.ruleset_id.clone_from(&rules.id);
        }
        assert!(game.board.set_river(from, to, true));
        game.board.get_mut(from).unwrap().road = road;
        let destination = game.board.get_mut(to).unwrap();
        destination.road = road;
        destination.hills = true;
        destination.feature = destination.city.is_none().then_some(Feature::Woods);
        let scientist = person(&mut game, "euclid", from);
        game.systems.culture.people[scientist as usize].location = culture::PersonLocation::OnMap {
            plot: from,
            movement: start,
            embarked: false,
        };
        remember_stacking_map(&mut game, actor);
        let mut sim = Simulator {
            rules: rules.into(),
            game,
        };
        let step = Command::MovePerson {
            person: scientist,
            to,
        };
        let command = stacking_command(step.clone());
        let cost = MovementPoints::from_quarters(price_quarters);
        assert_eq!(
            culture::person_move_cost(&sim.rules, &sim.game, scientist, to),
            cost,
            "stock {stock}, {from:?} to {to:?}, {road:?}"
        );
        let allowed = cost <= start;
        let view = sim.player_view().unwrap();
        assert_eq!(
            view.culture_options(culture::DecisionScope::Person(scientist))
                .iter()
                .any(|option| option.command == step),
            allowed
        );
        assert_eq!(view.allows(&command).unwrap(), allowed);
        assert_eq!(sim.validate(actor, &command).is_ok(), allowed);
        assert_eq!(sim.execute(actor, command).is_ok(), allowed);
        let expected = if allowed {
            (to, start.spend(cost))
        } else {
            (from, start)
        };
        assert_eq!(
            culture::person_position(&sim.game, scientist),
            Some(expected)
        );
    }
}

#[test]
fn stock_great_person_shore_steps_at_a_city_center_cost_one() {
    use c6_sim::{MovementPoints, engine::Simulator};

    let (rules, mut game, _) = fixture();
    let actor = PlayerId(0);
    let (city, coast) = (PlotId(65), PlotId(66));
    game.board.get_mut(city).unwrap().hills = true;
    game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    game.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .insert("shipbuilding".into());
    let scientist = person(&mut game, "euclid", city);
    remember_stacking_map(&mut game, actor);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    for (to, left, embarked) in [(coast, 3, true), (city, 2, false)] {
        let command = stacking_command(Command::MovePerson {
            person: scientist,
            to,
        });
        assert!(sim.player_view().unwrap().allows(&command).unwrap());
        assert_eq!(
            culture::person_move_cost(&sim.rules, &sim.game, scientist, to),
            MovementPoints::ONE
        );
        sim.execute(actor, command).unwrap();
        let person = &sim.game.systems.culture.people[scientist as usize];
        assert_eq!(
            person.on_map(),
            Some((to, MovementPoints::from_whole(left)))
        );
        assert_eq!(person.embarked(&sim.game), embarked);
    }
}

#[test]
fn civilian_endpoint_is_shared_by_unit_and_person_movement() {
    use c6_sim::engine::{Command as EngineCommand, Simulator};
    let (rules, mut game, _) = fixture();
    let actor = game.active_player;
    assert_eq!(actor, PlayerId(0));
    let source = PlotId(65);
    let target = PlotId(66);
    let scientist = person(&mut game, "euclid", source);
    let builder = stacking_unit(&mut game, actor, "builder", target);
    let warrior = stacking_unit(&mut game, actor, "warrior", target);
    game.units.get_mut(warrior).unwrap().attacks_remaining = 1;
    remember_stacking_map(&mut game, actor);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let person_move = stacking_command(Command::MovePerson {
        person: scientist,
        to: target,
    });
    let builder_move = EngineCommand::MoveUnit {
        unit: builder,
        to: source,
    };
    let warrior_move = EngineCommand::MoveUnit {
        unit: warrior,
        to: source,
    };
    let view = sim.player_view().unwrap();
    assert!(!view.allows(&person_move).unwrap());
    assert!(!view.allows(&builder_move).unwrap());
    assert!(view.allows(&warrior_move).unwrap());
    assert!(sim.execute(actor, person_move.clone()).is_err());
    assert!(sim.execute(actor, builder_move).is_err());
    sim.execute(actor, warrior_move).unwrap();
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, source);

    sim.game.units.get_mut(builder).unwrap().plot = PlotId(67);
    let writer = person(&mut sim.game, "homer", target);
    assert!(sim.execute(actor, person_move.clone()).is_err());
    sim.game.systems.culture.people[writer as usize].location = culture::PersonLocation::Retired;
    sim.game.systems.culture.people[writer as usize].charges = 0;
    let prophet = stacking_unit(&mut sim.game, actor, "great_prophet", target);
    let prophet_record = person(&mut sim.game, "confucius", target);
    let p = &mut sim.game.systems.culture.people[prophet_record as usize];
    p.charges = 0;
    p.location = culture::PersonLocation::Unit(prophet);
    let view = sim.player_view().unwrap();
    assert!(view.owned_unit(prophet).is_some());
    assert!(!view.allows(&person_move).unwrap());
    assert!(sim.execute(actor, person_move.clone()).is_err());
    sim.execute(
        actor,
        EngineCommand::MoveUnit {
            unit: prophet,
            to: PlotId(54),
        },
    )
    .unwrap();
    sim.execute(actor, person_move).unwrap();
    assert_eq!(
        culture::person_position(&sim.game, scientist).unwrap().0,
        target
    );
}

#[test]
fn routed_civilian_can_pass_through_a_great_person_without_stacking() {
    use c6_sim::engine::{Command as EngineCommand, Simulator};
    let (rules, mut game, _) = fixture();
    let actor = game.active_player;
    let [source, occupied, destination] = [PlotId(68), PlotId(69), PlotId(70)];
    let lane = [source, occupied, destination];
    for plot in lane {
        for next in game.board.neighbors(plot) {
            if !lane.contains(&next) {
                game.board.get_mut(next).unwrap().terrain = Terrain::Mountain;
            }
        }
    }
    game.systems.geography = Default::default();
    let builder = stacking_unit(&mut game, actor, "builder", source);
    let scientist = person(&mut game, "euclid", occupied);
    remember_stacking_map(&mut game, actor);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    assert!(
        sim.execute(
            actor,
            EngineCommand::MoveUnit {
                unit: builder,
                to: occupied
            }
        )
        .is_err()
    );
    assert_eq!(
        sim.player_view()
            .unwrap()
            .plan_move_to(builder, destination),
        Some(vec![occupied, destination]),
    );
    sim.execute(
        actor,
        EngineCommand::MoveTo {
            unit: builder,
            destination,
        },
    )
    .unwrap();
    assert_eq!(sim.game.units.get(builder).unwrap().plot, destination);
    assert_eq!(
        culture::person_position(&sim.game, scientist).unwrap().0,
        occupied
    );
}

#[test]
fn recruitment_keeps_the_candidate_and_payment_until_a_slot_opens() {
    use c6_sim::{action_space::Availability, engine::Simulator};
    let (rules, mut game, city) = fixture();
    let actor = PlayerId(0);
    let center = game.cities.get(city).unwrap().plot;
    let candidate = culture::candidate(&game, Class::Writer).unwrap().id.clone();
    let occupying_person = person(&mut game, "euclid", center);
    let neighbors = game.board.neighbors(center);
    let fallback = *neighbors.iter().min().unwrap();
    for plot in neighbors {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    }
    remember_stacking_map(&mut game, actor);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let command = stacking_command(Command::Recruit {
        class: Class::Writer,
        payment: culture::Payment::Gold,
    });
    assert!(!sim.player_view().unwrap().allows(&command).unwrap());
    let order = Command::Recruit {
        class: Class::Writer,
        payment: culture::Payment::Gold,
    };
    let check_view = |sim: &Simulator| {
        let view = sim.player_view().unwrap();
        let named = view.action_space().unwrap();
        assert_eq!(
            view.culture_availability(&order).as_ref(),
            named.availability(&command)
        );
        assert_eq!(view.allows(&command).unwrap(), named.contains(&command));
        let scope = view.culture_options(culture::DecisionScope::Recruitment(Class::Writer));
        assert_eq!(
            scope
                .iter()
                .find(|choice| choice.command == order)
                .map(|choice| &choice.availability),
            named.availability(&command),
        );
    };
    check_view(&sim);
    let before = serde_json::to_value(&sim.game).unwrap();
    assert!(sim.execute(actor, command.clone()).is_err());
    assert!(culture::grant_person(&sim.rules, &mut sim.game, actor, Class::Writer).is_err());
    assert_eq!(serde_json::to_value(&sim.game).unwrap(), before);
    assert!(c6_sim::query::deployment_plot(&sim.rules, &sim.game, city, "builder").is_none());

    let player = sim.game.players.get_mut(actor).unwrap();
    player.visible.remove(&fallback);
    assert!(matches!(
        sim.player_view().unwrap().culture_availability(&order),
        Some(Availability::Conditional { .. })
    ));
    check_view(&sim);
    let before = serde_json::to_value(&sim.game).unwrap();
    assert!(sim.execute(actor, command.clone()).is_err());
    assert_eq!(serde_json::to_value(&sim.game).unwrap(), before);

    sim.game.board.get_mut(fallback).unwrap().terrain = Terrain::Grassland;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(fallback);
    remember_stacking_map(&mut sim.game, actor);
    assert_eq!(
        c6_sim::query::deployment_plot(&sim.rules, &sim.game, city, "builder"),
        Some(fallback)
    );
    assert!(sim.player_view().unwrap().allows(&command).unwrap());
    check_view(&sim);
    sim.execute(actor, command).unwrap();
    assert!(sim.game.systems.culture.claimed.contains(&candidate));
    assert_eq!(
        culture::person_position(&sim.game, occupying_person)
            .unwrap()
            .0,
        center
    );
    assert_eq!(
        culture::person_position(&sim.game, occupying_person + 1)
            .unwrap()
            .0,
        fallback
    );
}

#[test]
fn free_great_person_grant_preserves_points_and_reports_frozen_cost() {
    use c6_sim::engine::GameEvent;

    let (rules, mut game, _) = fixture();
    let actor = PlayerId(0);
    let class = Class::Scientist;
    game.world.era = Era::Industrial;
    game.systems.culture.skipped.extend(
        culture::roster()
            .iter()
            .filter(|d| d.class == class && d.era <= Era::Industrial)
            .map(|d| d.id.clone()),
    );
    culture::initialize_people_races(&mut game);
    let candidate = culture::candidate(&game, class).unwrap();
    assert_eq!(candidate.era, Era::Modern);
    game.world.era = Era::Modern;
    let points_cost = culture::recruitment_cost(&game, actor, candidate);
    let banked = 137;
    assert!(banked < points_cost);
    game.players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert(class.key().into(), banked);

    culture::grant_person(&rules, &mut game, actor, class).unwrap();

    assert!(game.systems.culture.claimed.contains(&candidate.id));
    assert_eq!(
        game.players.get(actor).unwrap().great_people_points[class.key()],
        banked
    );
    assert!(game.flow.pending_events.iter().any(|event| matches!(
        event,
        GameEvent::GreatPersonRecruited { actor: owner, person, class: Class::Scientist, points_cost: price, .. }
            if *owner == actor && person == &candidate.id && *price == points_cost
    )));
}

fn add_stacking_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        territory: [plot].into(),
        ..City::default()
    });
    let tile = game.board.get_mut(plot).unwrap();
    tile.city = Some(city);
    tile.owner = Some(owner);
    game.players.get_mut(owner).unwrap().cities.push(city);
    city
}

fn add_retreat_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let city = add_stacking_city(game, owner, plot);
    let center = game.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot,
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(center);
    game.board.get_mut(plot).unwrap().district = Some(center);
    city
}

#[test]
fn admiral_transfer_requires_a_free_maritime_slot_and_city_center_origin() {
    use c6_sim::engine::Simulator;
    let (rules, mut game, origin) = fixture();
    let actor = PlayerId(0);
    let origin_plot = game.cities.get(origin).unwrap().plot;
    game.board.get_mut(PlotId(64)).unwrap().terrain = Terrain::Coast;
    let destination_plot = PlotId(91);
    let destination = add_stacking_city(&mut game, actor, destination_plot);
    let harbor_plot = PlotId(90);
    let harbor = game.districts.insert(District {
        city: destination,
        kind: DistrictKind::Harbor,
        plot: harbor_plot,
        ..District::default()
    });
    game.cities
        .get_mut(destination)
        .unwrap()
        .districts
        .push(harbor);
    let harbor_tile = game.board.get_mut(harbor_plot).unwrap();
    harbor_tile.terrain = Terrain::Coast;
    harbor_tile.owner = Some(actor);
    harbor_tile.district = Some(harbor);
    let admiral = person(&mut game, "themistocles", origin_plot);
    let builder = stacking_unit(&mut game, actor, "builder", harbor_plot);
    game.units.get_mut(builder).unwrap().embarked = true;
    stacking_unit(&mut game, actor, "settler", destination_plot);
    stacking_unit(&mut game, actor, "galley", harbor_plot);
    remember_stacking_map(&mut game, actor);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let transfer = stacking_command(Command::TransferPerson {
        person: admiral,
        city: destination,
    });
    assert!(!sim.player_view().unwrap().allows(&transfer).unwrap());
    assert!(sim.execute(actor, transfer.clone()).is_err());
    sim.game.units.get_mut(builder).unwrap().plot = PlotId(64);
    assert!(sim.player_view().unwrap().allows(&transfer).unwrap());
    sim.execute(actor, transfer).unwrap();
    assert_eq!(
        culture::person_position(&sim.game, admiral).unwrap().0,
        harbor_plot
    );
    assert!(!sim.game.systems.culture.people[admiral as usize].embarked(&sim.game));
    sim.game.systems.culture.people[admiral as usize].location = culture::PersonLocation::OnMap {
        plot: harbor_plot,
        movement: c6_sim::MovementPoints::from_whole(4),
        embarked: false,
    };
    assert!(
        sim.execute(
            actor,
            stacking_command(Command::TransferPerson {
                person: admiral,
                city: origin,
            })
        )
        .is_err()
    );
}

#[test]
fn concealed_naval_occupant_stops_an_admiral_after_commitment() {
    use c6_sim::{MovementPoints, engine::Simulator};
    let (rules, mut game, _) = fixture();
    let actor = PlayerId(0);
    let (source, target) = (PlotId(66), PlotId(67));
    for plot in [source, target] {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    let admiral = person(&mut game, "themistocles", source);
    let raider = stacking_unit(&mut game, PlayerId(1), "privateer", target);
    game.units.get_mut(raider).unwrap().attacks_remaining = 1;
    remember_stacking_map(&mut game, actor);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let command = stacking_command(Command::MovePerson {
        person: admiral,
        to: target,
    });
    let player = sim.player_view().unwrap();
    assert!(player.is_visible(target));
    assert!(!c6_sim::visibility::unit_visible(
        &sim.rules, &sim.game, actor, raider
    ));
    assert!(player.allows(&command).unwrap());
    assert!(
        player
            .culture_options(culture::DecisionScope::Person(admiral))
            .iter()
            .any(|option| stacking_command(option.command.clone()) == command)
    );
    sim.validate(actor, &command).unwrap();
    let rng = serde_json::to_value(&sim.game.rng).unwrap();
    let report = sim.execute(actor, command.clone()).unwrap();
    let movement_events: Vec<_> = report
        .events
        .iter()
        .map(String::as_str)
        .filter(|event| event.starts_with("great person"))
        .collect();
    assert_eq!(movement_events, ["great person movement blocked"]);
    assert_eq!(
        culture::person_position(&sim.game, admiral),
        Some((source, MovementPoints::ZERO))
    );
    assert_eq!(sim.game.units.get(raider).unwrap().plot, target);
    assert_eq!(serde_json::to_value(&sim.game.rng).unwrap(), rng);

    sim.game.units.get_mut(raider).unwrap().attacks_remaining = 0;
    sim.game.systems.culture.people[admiral as usize].location = culture::PersonLocation::OnMap {
        plot: source,
        movement: MovementPoints::from_whole(4),
        embarked: false,
    };
    let player = sim.player_view().unwrap();
    assert!(c6_sim::visibility::unit_visible(
        &sim.rules, &sim.game, actor, raider
    ));
    assert!(!player.allows(&command).unwrap());
    assert!(
        !player
            .culture_options(culture::DecisionScope::Person(admiral))
            .iter()
            .any(|option| stacking_command(option.command.clone()) == command)
    );
    assert!(sim.validate(actor, &command).is_err());
}

#[test]
fn invalid_direct_great_person_decisions_leave_state_unchanged() {
    use c6_sim::systems::{self, SystemCommand};

    let (rules, mut game, origin) = fixture();
    let actor = PlayerId(0);
    let other = PlayerId(1);
    let source = game.cities.get(origin).unwrap().plot;
    let target = game.board.neighbors(source)[0];
    let destination = add_stacking_city(&mut game, actor, PlotId(91));
    let scientist = person(&mut game, "euclid", source);
    stacking_unit(&mut game, actor, "builder", target);
    let movement = Command::MovePerson {
        person: scientist,
        to: target,
    };
    let transfer = Command::TransferPerson {
        person: scientist,
        city: destination,
    };
    let pass = Command::Pass {
        class: Class::Scientist,
    };
    culture::validate(&rules, &game, actor, &transfer).unwrap();

    let assert_rejected = |game: &mut Game, actor: PlayerId, cmd: Command| {
        let before = serde_json::to_string(game).unwrap();
        let error = culture::validate(&rules, game, actor, &cmd).unwrap_err();
        assert_eq!(
            culture::apply(&rules, game, actor, cmd.clone()),
            [error.as_str()]
        );
        assert_eq!(serde_json::to_string(game).unwrap(), before);
        assert_eq!(
            systems::apply(&rules, game, actor, SystemCommand::Culture(cmd)),
            [error]
        );
        assert_eq!(serde_json::to_string(game).unwrap(), before);
    };
    assert_rejected(&mut game, actor, movement);
    assert_rejected(&mut game, other, transfer);
    assert_rejected(&mut game, actor, pass.clone());

    let candidate = culture::candidate(&game, Class::Scientist).unwrap();
    let cost = culture::recruitment_cost(&game, actor, candidate);
    game.players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert("scientist".into(), cost);
    assert_eq!(
        culture::apply(&rules, &mut game, actor, pass.clone()),
        ["culture action completed"]
    );
    assert_rejected(&mut game, actor, pass);
}

#[test]
fn only_charged_people_on_the_map_contribute_sight_to_their_owners() {
    let (rules, mut game, _) = fixture();
    let actor = PlayerId(0);
    let other = PlayerId(1);
    let own_plot = PlotId(0);
    let other_plot = PlotId(143);
    let uncharged_plot = PlotId(11);
    let retired_plot = PlotId(132);
    person(&mut game, "homer", own_plot);
    let other_person = person(&mut game, "homer", other_plot);
    game.systems.culture.people[other_person as usize].owner = other;
    let uncharged = person(&mut game, "homer", uncharged_plot);
    game.systems.culture.people[uncharged as usize].charges = 0;
    let retired = person(&mut game, "homer", retired_plot);
    game.systems.culture.people[retired as usize].location = culture::PersonLocation::Retired;
    person(&mut game, "homer", own_plot);

    assert_eq!(culture::people_sight_sources(&game, actor), [own_plot; 2]);
    assert_eq!(culture::people_sight_sources(&game, other), [other_plot]);
    c6_sim::visibility::refresh_visibility(&rules, &mut game);

    let own_sight = &game.players.get(actor).unwrap().visible;
    assert!(own_sight.contains(&own_plot));
    for hidden in [other_plot, uncharged_plot, retired_plot] {
        assert!(!own_sight.contains(&hidden), "{hidden:?}");
    }
    let other_sight = &game.players.get(other).unwrap().visible;
    assert!(other_sight.contains(&other_plot));
    assert!(!other_sight.contains(&own_plot));
}

#[test]
fn foreign_people_are_visible_only_in_sight_and_retreat_on_hostile_entry() {
    use c6_sim::engine::{Command as EngineCommand, Simulator};
    let (rules, mut game, capital) = fixture();
    let owner = PlayerId(0);
    let actor = PlayerId(1);
    game.active_player = actor;
    let home = game.cities.get(capital).unwrap().plot;
    let fallback_plot = PlotId(90);
    add_retreat_city(&mut game, owner, fallback_plot);
    stacking_unit(&mut game, actor, "warrior", home);
    let target = PlotId(66);
    let writer = person(&mut game, "homer", target);
    let warrior = stacking_unit(&mut game, actor, "warrior", PlotId(67));
    game.units.get_mut(warrior).unwrap().attacks_remaining = 1;
    remember_stacking_map(&mut game, actor);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    let command = EngineCommand::MoveUnit {
        unit: warrior,
        to: target,
    };
    let view = sim.player_view().unwrap();
    assert!(view.is_visible(target));
    assert!(!view.allows(&command).unwrap());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .remove(&target);
    let view = sim.player_view().unwrap();
    assert!(!view.is_visible(target));
    assert!(view.allows(&command).unwrap());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .visible
        .insert(target);
    sim.game.diplomacy.relation_mut(owner, actor).at_war = true;
    assert!(sim.player_view().unwrap().allows(&command).unwrap());
    sim.execute(actor, command).unwrap();
    assert_eq!(sim.game.units.get(warrior).unwrap().plot, target);
    assert_eq!(
        culture::person_position(&sim.game, writer).unwrap().0,
        fallback_plot
    );
    assert_eq!(
        sim.game.systems.culture.people[writer as usize].owner,
        owner
    );
}
#[test]
fn every_official_roster_entry_has_nonempty_executable_ability() {
    assert_eq!(culture::roster().len(), 202);
    let mut classes = std::collections::BTreeMap::new();
    for d in culture::roster() {
        *classes.entry(d.class).or_insert(0) += 1;
        assert!(d.limitations.is_empty(), "{} {:?}", d.id, d.limitations);
        assert!(culture::definition_charges(d) > 0);
        match &d.ability {
            Ability::Effects(e) => assert!(!e.is_empty(), "{}", d.id),
            Ability::Works(w) => {
                assert!(!w.is_empty());
                assert!(w.iter().all(|(n, k)| !n.is_empty()
                    && !matches!(k, WorkKind::Art(culture::ArtKind::Unclassified))));
            }
            Ability::FoundReligion => assert_eq!(d.class, Class::Prophet),
        }
    }
    assert_eq!(classes[&Class::General], 24);
    assert_eq!(classes[&Class::Admiral], 23);
    assert_eq!(classes[&Class::Engineer], 21);
    assert_eq!(classes[&Class::Merchant], 24);
    assert_eq!(classes[&Class::Scientist], 24);
}
#[test]
fn every_noncreator_can_activate_its_real_effect_family() {
    for d in culture::roster()
        .iter()
        .filter(|d| matches!(d.ability, Ability::Effects(_)))
    {
        let (r, mut g, c) = fixture();
        let mut target = Target::City(c);
        let mut plot = PlotId(65);
        let Ability::Effects(effects) = &d.ability else {
            unreachable!()
        };
        if effects.iter().any(|e|matches!(e,PersonEffect::Spawn{unit,..} if r.units.get(unit).is_some_and(|u|u.domain==Domain::Sea))||matches!(e,PersonEffect::NavalMelee)) {g.board.get_mut(plot).unwrap().terrain=Terrain::Coast;target=Target::Plot(plot);}
        if effects.iter().any(|e| {
            matches!(
                e,
                PersonEffect::Promotion { .. } | PersonEffect::Formation(_)
            )
        }) {
            let key = if d.class == Class::Admiral {
                "galley"
            } else {
                "warrior"
            };
            let u = g.units.insert(Unit {
                owner: PlayerId(0),
                kind: key.into(),
                plot,
                hp: 100,
                ..Unit::default()
            });
            g.players.get_mut(PlayerId(0)).unwrap().units.push(u);
            target = Target::Unit(u);
        }
        if effects.iter().any(|e| {
            matches!(
                e,
                PersonEffect::WonderProduction { .. } | PersonEffect::TreasuryWonder
            )
        }) {
            let key = r.wonders.keys().next().unwrap().clone();
            g.cities.get_mut(c).unwrap().production = Some(Production::Wonder {
                kind: key.into(),
                plot: PlotId(66),
                layout: Default::default(),
            });
        }
        if effects
            .iter()
            .any(|e| matches!(e, PersonEffect::ProjectProduction(_)))
        {
            g.cities.get_mut(c).unwrap().production =
                Some(Production::Project("launch_earth_satellite".into()));
        }
        let city = g.cities.get_mut(c).unwrap();
        if let Some(item) = city.production.clone() {
            city.production_bank
                .investments
                .push(c6_sim::production::ProductionInvestment {
                    item,
                    invested: 0.into(),
                    completion_overflow: None,
                    upfront_resources: Default::default(),
                    pending_unit_carbon_payer: None,
                    started_turn: g.turn,
                });
        }
        if effects.iter().any(|e| matches!(e, PersonEffect::AnnexTile)) {
            plot = PlotId(66);
            target = Target::Plot(plot);
        }
        if effects
            .iter()
            .any(|e| matches!(e, PersonEffect::TileLuxury))
        {
            g.board.get_mut(plot).unwrap().resource = Some(
                r.resources
                    .iter()
                    .find(|(_, r)| r.class == c6_sim::rules::ResourceClass::Luxury)
                    .unwrap()
                    .0
                    .into(),
            );
            target = Target::Plot(plot);
        }
        if effects.iter().any(|e| {
            matches!(
                e,
                PersonEffect::CityStateEnvoys(_)
                    | PersonEffect::CityStateSuzerain
                    | PersonEffect::AbsorbCityState
            )
        }) {
            let cs = g
                .players
                .iter()
                .find(|(_, p)| p.kind == PlayerKind::CityState)
                .unwrap()
                .0;
            let c2 = g.cities.insert(City {
                owner: cs,
                founder: cs,
                plot,
                ..City::default()
            });
            g.players.get_mut(cs).unwrap().cities.push(c2);
            target = Target::City(c2);
        }
        if effects
            .iter()
            .any(|e| matches!(e,PersonEffect::Building(k) if k=="lighthouse"))
        {
            target = Target::District(district(&g, c, DistrictKind::Harbor));
        }
        if effects
            .iter()
            .any(|e| matches!(e, PersonEffect::DistrictBonus { .. }))
        {
            target = Target::District(district(
                &g,
                c,
                if d.id == "joseph_paxton" {
                    DistrictKind::EntertainmentComplex
                } else if d.id == "hildegard_of_bingen" {
                    DistrictKind::HolySite
                } else if d.id == "marina_raskova" {
                    DistrictKind::Aerodrome
                } else {
                    DistrictKind::IndustrialZone
                },
            ));
        }
        if effects.iter().any(|e| matches!(e, PersonEffect::Relic)) {
            let id = district(&g, c, DistrictKind::HolySite);
            g.districts
                .get_mut(id)
                .unwrap()
                .buildings
                .install("temple".into());
            target = Target::Slot(Slot {
                city: c,
                building: "temple".into(),
                index: 0,
            });
        }
        match d.activation_site {
            culture::ActivationSite::FriendlyForeignCampus => {
                let host = PlayerId(1);
                let foreign = g.cities.insert(City {
                    owner: host,
                    founder: host,
                    plot: PlotId(66),
                    territory: [plot, PlotId(66)].into(),
                    ..City::default()
                });
                g.players.get_mut(host).unwrap().cities.push(foreign);
                let site = g.districts.insert(District {
                    city: foreign,
                    kind: DistrictKind::Campus,
                    plot,
                    ..District::default()
                });
                g.cities.get_mut(foreign).unwrap().districts.push(site);
                g.board.get_mut(plot).unwrap().district = Some(site);
                g.systems
                    .diplomacy
                    .treaties
                    .push(c6_sim::diplomacy::Treaty {
                        agreement: 0,
                        from: host,
                        to: PlayerId(0),
                        until: g.turn + 30,
                        terms: c6_sim::diplomacy::Terms {
                            open_borders: true,
                            ..Default::default()
                        },
                    });
                target = Target::District(site);
            }
            culture::ActivationSite::OwnedTheaterWithArtifacts => {
                let site = district(&g, c, DistrictKind::TheaterSquare);
                g.board.get_mut(plot).unwrap().district = Some(site);
                g.systems.culture.works.push(culture::Work {
                    name: "Current city artifact".into(),
                    creator: "fixture_other".into(),
                    kind: WorkKind::Artifact,
                    era: Era::Ancient,
                    origin: PlayerId(1),
                    location: Slot {
                        city: c,
                        building: "palace".into(),
                        index: 0,
                    }
                    .into(),
                });
                target = Target::District(site);
            }
            culture::ActivationSite::OwnedHarbor | culture::ActivationSite::OwnedCityCenter => {
                let kind = if d.activation_site == culture::ActivationSite::OwnedHarbor {
                    DistrictKind::Harbor
                } else {
                    DistrictKind::CityCenter
                };
                let site = district(&g, c, kind);
                g.board.get_mut(plot).unwrap().district = Some(site);
                target = Target::District(site);
            }
            culture::ActivationSite::Ordinary => {}
        }
        let id = person(&mut g, &d.id, plot);
        let before = g.systems.culture.people[id as usize].charges;
        let cmd = Command::Activate { person: id, target };
        assert!(
            culture::validate(&r, &g, PlayerId(0), &cmd).is_ok(),
            "{} {:?}",
            d.id,
            cmd
        );
        culture::apply(&r, &mut g, PlayerId(0), cmd);
        assert_eq!(
            g.systems.culture.people[id as usize].charges,
            before - 1,
            "{}",
            d.id
        );
    }
}
fn loyalty_retirement_site(
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
) -> DistrictId {
    let district = game.districts.insert(District {
        city,
        plot,
        kind,
        ..District::default()
    });
    let city = game.cities.get_mut(city).unwrap();
    city.districts.push(district);
    city.territory.insert(plot);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(city.owner);
    tile.district = Some(district);
    if kind != DistrictKind::CityCenter {
        tile.terrain = Terrain::Coast;
    }
    district
}

#[test]
fn loyalty_retirements_require_the_owned_district_under_the_person() {
    use c6_sim::{MovementPoints, engine::Simulator, production::ConstructionStatus};

    for (key, kind) in [
        ("togo_heihachiro", DistrictKind::Harbor),
        ("sudirman", DistrictKind::CityCenter),
        ("aethelflaed", DistrictKind::CityCenter),
    ] {
        let (rules, mut game, city) = fixture();
        game.districts = Store::new();
        game.cities.get_mut(city).unwrap().districts.clear();
        let actor = game.active_player;
        let naval = kind == DistrictKind::Harbor;
        let center = game.cities.get(city).unwrap().plot;
        let (correct, start) = if naval {
            (PlotId(66), center)
        } else {
            (center, PlotId(64))
        };
        let site = loyalty_retirement_site(&mut game, city, correct, kind);
        let (wrong, wrong_kind) = if naval {
            (center, DistrictKind::CityCenter)
        } else {
            (PlotId(66), DistrictKind::Harbor)
        };
        let wrong_site = loyalty_retirement_site(&mut game, city, wrong, wrong_kind);
        let foreign = add_stacking_city(&mut game, PlayerId(1), PlotId(88));
        let foreign_plot = if naval { PlotId(89) } else { PlotId(88) };
        let foreign_site = loyalty_retirement_site(&mut game, foreign, foreign_plot, kind);
        let target_unit = stacking_unit(
            &mut game,
            actor,
            if naval { "galley" } else { "warrior" },
            correct,
        );
        let id = person(&mut game, key, wrong);
        remember_stacking_map(&mut game, actor);
        let mut sim = Simulator {
            rules: rules.into(),
            game,
        };

        let at = |sim: &mut Simulator, plot, movement| {
            sim.game.systems.culture.people[id as usize].location =
                culture::PersonLocation::OnMap {
                    plot,
                    movement: MovementPoints::from_whole(movement),
                    embarked: false,
                };
        };
        let check = |sim: &Simulator, targets: &[Target], expected| {
            let view = sim.player_view().unwrap();
            let advertised = view.culture_options(culture::DecisionScope::Person(id));
            for choice in &advertised {
                assert_eq!(
                    view.culture_availability(&choice.command),
                    Some(choice.availability.clone())
                );
            }
            for target in targets {
                let command = stacking_command(Command::Activate {
                    person: id,
                    target: target.clone(),
                });
                assert_eq!(
                    sim.validate(actor, &command).is_ok(),
                    expected,
                    "{key}: {command:?}"
                );
                assert_eq!(view.allows(&command).unwrap(), expected);
                assert_eq!(
                    advertised
                        .iter()
                        .any(|choice| stacking_command(choice.command.clone()) == command),
                    expected,
                    "{key}: {command:?}",
                );
            }
        };
        let aliases = [
            Target::City(city),
            Target::District(site),
            Target::Plot(correct),
        ];
        check(&sim, &aliases, false);
        check(
            &sim,
            &[
                Target::District(wrong_site),
                Target::Plot(wrong),
                Target::Unit(target_unit),
            ],
            false,
        );
        at(&mut sim, foreign_plot, 4);
        check(
            &sim,
            &[
                Target::City(foreign),
                Target::District(foreign_site),
                Target::Plot(foreign_plot),
            ],
            false,
        );

        at(&mut sim, start, 1);
        let travel = stacking_command(Command::MovePerson {
            person: id,
            to: correct,
        });
        assert!(sim.player_view().unwrap().allows(&travel).unwrap());
        sim.execute(actor, travel).unwrap();
        assert_eq!(
            culture::person_position(&sim.game, id),
            Some((correct, MovementPoints::ZERO))
        );
        check(&sim, &aliases, false);
        at(&mut sim, correct, 4);
        check(&sim, &aliases, true);
        check(
            &sim,
            &[
                Target::City(foreign),
                Target::District(wrong_site),
                Target::Plot(wrong),
            ],
            false,
        );

        sim.game.districts.get_mut(site).unwrap().construction = ConstructionStatus::Placed;
        check(&sim, &aliases, false);
        sim.game.districts.get_mut(site).unwrap().construction = ConstructionStatus::Complete;
        sim.game.districts.get_mut(site).unwrap().pillaged = true;
        check(&sim, &aliases, false);
        sim.game.districts.get_mut(site).unwrap().pillaged = false;
        sim.game.board.get_mut(correct).unwrap().owner = Some(PlayerId(1));
        check(&sim, &aliases, false);
        sim.game.board.get_mut(correct).unwrap().owner = Some(actor);

        if naval {
            let player = sim.game.players.get_mut(actor).unwrap();
            player.civilization = "england".into();
            player.leader = "victoria".into();
            check(&sim, &aliases, true);
            sim.game.districts.get_mut(site).unwrap().kind = DistrictKind::RoyalNavyDockyard;
            check(&sim, &aliases, true);
            sim.game.districts.get_mut(site).unwrap().kind = DistrictKind::Cothon;
            check(&sim, &aliases, false);
        }
    }
}

#[test]
fn loyalty_retirements_grant_recurring_loyalty_through_all_site_aliases() {
    use c6_sim::{diplomacy, engine::Simulator};

    for (key, kind, amount) in [
        ("togo_heihachiro", DistrictKind::Harbor, 6),
        ("sudirman", DistrictKind::CityCenter, 6),
        ("aethelflaed", DistrictKind::CityCenter, 2),
    ] {
        let (rules, mut game, city) = fixture();
        game.districts = Store::new();
        game.cities.get_mut(city).unwrap().districts.clear();
        let actor = game.active_player;
        let center = game.cities.get(city).unwrap().plot;
        let other_city = add_stacking_city(&mut game, actor, PlotId(88));
        let plot = if kind == DistrictKind::Harbor {
            loyalty_retirement_site(&mut game, city, center, DistrictKind::CityCenter);
            PlotId(66)
        } else {
            center
        };
        let site = loyalty_retirement_site(&mut game, city, plot, kind);
        game.cities.get_mut(city).unwrap().set_loyalty(25);
        let id = person(&mut game, key, plot);
        remember_stacking_map(&mut game, actor);
        let baseline = diplomacy::loyalty_breakdown(&rules, &game, city).total_units();
        let sim = Simulator {
            rules: rules.into(),
            game,
        };

        for target in [
            Target::Plot(plot),
            Target::District(site),
            Target::City(city),
        ] {
            let mut sim = Simulator {
                rules: sim.rules.clone(),
                game: sim.game.clone(),
            };
            let command = stacking_command(Command::Activate { person: id, target });
            sim.execute(actor, command.clone()).unwrap();
            let p = &sim.game.systems.culture.people[id as usize];
            assert_eq!(p.location, culture::PersonLocation::Retired);
            assert_eq!(p.charges, 0);
            assert_eq!(p.activations, 1);
            assert!(sim.validate(actor, &command).is_err());
            assert!(!sim.player_view().unwrap().allows(&command).unwrap());
            assert_eq!(sim.game.cities.get(city).unwrap().loyalty, 25);
            assert_eq!(
                culture::city_bonus(&sim.game, other_city, culture::CityBonusKind::Loyalty),
                0
            );
            let forecast = diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city);
            assert_eq!(forecast.great_people, amount);
            assert_eq!(
                forecast.total_units(),
                baseline + amount * City::LOYALTY_SCALE
            );
            let owner_view = sim.player_view().unwrap();
            assert_eq!(owner_view.city_loyalty(city).as_ref(), Some(&forecast));
            for _ in 0..2 {
                let before = sim.game.cities.get(city).unwrap().loyalty_units();
                diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
                assert_eq!(
                    sim.game.cities.get(city).unwrap().loyalty_units(),
                    (before + forecast.total_units()).min(City::MAX_LOYALTY_UNITS)
                );
            }
        }
    }
}

#[test]
fn aethelflaed_retires_without_granting_a_knight_and_city_transfer_clears_her_loyalty() {
    use c6_sim::{diplomacy, engine};

    let (rules, mut game, city) = fixture();
    let actor = game.active_player;
    let recipient = PlayerId(1);
    let center = game.cities.get(city).unwrap().plot;
    game.districts = Store::new();
    game.cities.get_mut(city).unwrap().districts.clear();
    loyalty_retirement_site(&mut game, city, center, DistrictKind::CityCenter);
    add_retreat_city(&mut game, actor, PlotId(88));
    let warrior = stacking_unit(&mut game, actor, "warrior", center);
    let rest_of_loyalty = 6;
    let other_retirement = person(&mut game, "sudirman", center);
    activate(&rules, &mut game, other_retirement, Target::City(city));
    let id = person(&mut game, "aethelflaed", center);
    remember_stacking_map(&mut game, actor);
    let mut sim = engine::Simulator {
        rules: rules.into(),
        game,
    };
    let command = stacking_command(Command::Activate {
        person: id,
        target: Target::City(city),
    });
    assert!(sim.player_view().unwrap().allows(&command).unwrap());
    sim.execute(actor, command).unwrap();
    assert_eq!(
        sim.game.systems.culture.people[id as usize].location,
        culture::PersonLocation::Retired
    );
    assert_eq!(sim.game.players.get(actor).unwrap().units, [warrior]);
    let loyalty = |sim: &engine::Simulator| {
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).great_people
    };
    assert_eq!(loyalty(&sim), rest_of_loyalty + 2);
    let saved = serde_json::to_string(&sim.game.systems.culture.people_effects).unwrap();
    sim.game.systems.culture.people_effects = serde_json::from_str(&saved).unwrap();
    assert_eq!(loyalty(&sim), rest_of_loyalty + 2);

    engine::transfer_city(&sim.rules, &mut sim.game, city, recipient).unwrap();
    assert_eq!(loyalty(&sim), rest_of_loyalty);
    engine::transfer_city(&sim.rules, &mut sim.game, city, actor).unwrap();
    assert_eq!(loyalty(&sim), rest_of_loyalty);
}

#[test]
fn stock_great_person_unit_grants_record_trained_combat_strength_after_disbanding() {
    use c6_sim::{engine, tactics};

    for (key, kind) in [
        ("ahmad_shah_massoud", "modern_at"),
        ("chester_nimitz", "submarine"),
        ("douglas_macarthur", "tank"),
        ("francis_drake", "privateer"),
        ("franz_von_hipper", "battleship"),
        ("gustavus_adolphus", "bombard"),
        ("rani_lakshmibai", "cavalry"),
        ("samori_ture", "spec_ops"),
        ("themistocles", "quadrireme"),
        ("yi_sun_sin", "ironclad"),
        ("dandara", "warrior_monk"),
        ("hanno_the_navigator", "galley"),
    ] {
        let (rules, mut game, city) = fixture();
        let actor = game.active_player;
        let plot = PlotId(66);
        game.cities.get_mut(city).unwrap().hp = 200;
        let unit = &rules.units[kind];
        let (melee, ranged) = (unit.melee, unit.ranged);
        if unit.domain == Domain::Sea {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        game.systems.tactics.strongest_melee.remove(&actor);
        game.systems.tactics.strongest_ranged.remove(&actor);
        let id = person(&mut game, key, plot);
        remember_stacking_map(&mut game, actor);
        let mut sim = engine::Simulator {
            rules: rules.into(),
            game,
        };
        let command = stacking_command(Command::Activate {
            person: id,
            target: Target::Plot(plot),
        });
        assert!(
            sim.player_view().unwrap().allows(&command).unwrap(),
            "{key}"
        );
        sim.execute(actor, command).unwrap();
        let units = &sim.game.players.get(actor).unwrap().units;
        assert_eq!(units.len(), 1, "{key}");
        let granted = units[0];
        let unit = sim.game.units.get(granted).unwrap();
        assert_eq!(unit.kind, kind, "{key}");
        if key == "samori_ture" {
            assert_eq!(unit.experience, tactics::experience_required(0));
            assert_eq!(tactics::free_promotion_count(&sim.game, granted), 0);
            let promotion = tactics::promotion_choices(&sim.rules, unit)[0];
            sim.validate(
                actor,
                &engine::Command::System(c6_sim::systems::SystemCommand::Tactics(
                    tactics::Command::Promote {
                        unit: granted,
                        promotion: promotion.into(),
                    },
                )),
            )
            .unwrap();
        }
        let check_strength = |sim: &engine::Simulator| {
            let history = &sim.game.systems.tactics;
            assert_eq!(history.strongest_melee[&actor], melee, "{key}");
            assert_eq!(
                history.strongest_ranged.get(&actor).copied(),
                (ranged > 0).then_some(ranged),
                "{key}"
            );
            assert_eq!(
                tactics::city_ranged_strength(&sim.rules, &sim.game, city),
                ranged.max(3),
                "{key}"
            );
        };
        check_strength(&sim);
        sim.execute(actor, engine::Command::DisbandUnit { unit: granted })
            .unwrap();
        assert!(!sim.game.units.contains(granted));
        check_strength(&sim);
    }
}

#[test]
fn samori_uses_the_civilizations_stock_unit_replacement_and_preserves_authored_grant() {
    use c6_sim::{
        civilization::{ContentKind, UniqueContent},
        engine::Simulator,
        tactics,
    };

    for stock in [true, false] {
        let (mut rules, mut game, _) = fixture();
        let actor = game.active_player;
        if stock {
            rules.unique_content.insert(
                "ranger".into(),
                UniqueContent {
                    constructible: true,
                    kind: ContentKind::Unit,
                    civilization: Some("rome".into()),
                    leader: None,
                    replaces: Some("spec_ops".into()),
                },
            );
        } else {
            rules.id = "authored_great_person_test".into();
            game.ruleset_id.clone_from(&rules.id);
        }
        game.systems.tactics.strongest_melee.remove(&actor);
        game.systems.tactics.strongest_ranged.remove(&actor);
        let plot = PlotId(66);
        let id = person(&mut game, "samori_ture", plot);
        remember_stacking_map(&mut game, actor);
        let mut sim = Simulator {
            rules: rules.into(),
            game,
        };
        let command = stacking_command(Command::Activate {
            person: id,
            target: Target::Plot(plot),
        });
        assert!(sim.player_view().unwrap().allows(&command).unwrap());
        sim.execute(actor, command).unwrap();
        let (granted, unit) = sim.game.units.iter().next().unwrap();
        if stock {
            assert_eq!(unit.kind, "ranger");
            assert_eq!(unit.experience, tactics::experience_required(0));
            assert_eq!(tactics::free_promotion_count(&sim.game, granted), 0);
            assert_eq!(
                sim.game.systems.tactics.strongest_ranged[&actor],
                sim.rules.units["ranger"].ranged
            );
        } else {
            assert_eq!(unit.kind, "infantry");
            assert_eq!(unit.experience, 0);
            assert_eq!(tactics::free_promotion_count(&sim.game, granted), 1);
            assert!(
                !sim.game
                    .systems
                    .tactics
                    .strongest_melee
                    .contains_key(&actor)
            );
            assert!(
                !sim.game
                    .systems
                    .tactics
                    .strongest_ranged
                    .contains_key(&actor)
            );
        }
    }
}

#[test]
fn tupac_records_musketman_replacements_and_trader_grants_leave_strengths_unchanged() {
    use c6_sim::engine::Simulator;

    let (rules, mut game, city) = fixture();
    let actor = game.active_player;
    let player = game.players.get_mut(actor).unwrap();
    player.civilization = "spain".into();
    player.leader = "philip_ii".into();
    let center = game.cities.get(city).unwrap().plot;
    let city_center = district(&game, city, DistrictKind::CityCenter);
    let campus = district(&game, city, DistrictKind::Campus);
    let commercial_hub = district(&game, city, DistrictKind::CommercialHub);
    let city_state = game.cities.get_mut(city).unwrap();
    city_state.districts = vec![city_center, campus, commercial_hub];
    for (site, plot) in [(campus, PlotId(66)), (commercial_hub, PlotId(67))] {
        game.districts.get_mut(site).unwrap().plot = plot;
        city_state.territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.district = Some(site);
        tile.owner = Some(actor);
    }
    game.board.get_mut(center).unwrap().district = Some(city_center);
    game.systems.tactics.strongest_melee.remove(&actor);
    game.systems.tactics.strongest_ranged.remove(&actor);
    let tupac = person(&mut game, "tupac_amaru", center);
    remember_stacking_map(&mut game, actor);
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.execute(
        actor,
        stacking_command(Command::Activate {
            person: tupac,
            target: Target::City(city),
        }),
    )
    .unwrap();
    let granted: Vec<_> = sim
        .game
        .units
        .iter()
        .map(|(_, unit)| (unit.kind.as_str(), unit.plot))
        .collect();
    assert_eq!(
        granted,
        [("conquistador", PlotId(66)), ("conquistador", PlotId(67))]
    );
    let expected = sim.rules.units["conquistador"].melee;
    assert_eq!(sim.game.systems.tactics.strongest_melee[&actor], expected);
    assert!(
        !sim.game
            .systems
            .tactics
            .strongest_ranged
            .contains_key(&actor)
    );

    for key in ["marco_polo", "zheng_he"] {
        let merchant = person(&mut sim.game, key, PlotId(67));
        sim.execute(
            actor,
            stacking_command(Command::Activate {
                person: merchant,
                target: Target::District(commercial_hub),
            }),
        )
        .unwrap();
        assert_eq!(sim.game.systems.tactics.strongest_melee[&actor], expected);
        assert!(
            !sim.game
                .systems
                .tactics
                .strongest_ranged
                .contains_key(&actor)
        );
    }
    assert_eq!(
        sim.game
            .units
            .iter()
            .filter(|(_, unit)| unit.kind == "trader")
            .count(),
        2
    );
}

#[test]
fn physical_travel_and_activation_reject_remote_city_and_replenish_on_turn() {
    let (r, mut g, c) = fixture();
    let id = person(&mut g, "euclid", PlotId(0));
    let cmd = Command::Activate {
        person: id,
        target: Target::City(c),
    };
    assert!(culture::validate(&r, &g, PlayerId(0), &cmd).is_err());
    let to = g.board.neighbors(PlotId(0))[0];
    let cmd = Command::MovePerson { person: id, to };
    culture::validate(&r, &g, PlayerId(0), &cmd).unwrap();
    culture::apply(&r, &mut g, PlayerId(0), cmd);
    assert_eq!(
        culture::person_position(&g, id).unwrap().1,
        c6_sim::MovementPoints::from_whole(3)
    );
    g.systems.culture.people[id as usize].location = culture::PersonLocation::OnMap {
        embarked: false,
        plot: PlotId(65),
        movement: c6_sim::MovementPoints::from_whole(4),
    };
    activate(&r, &mut g, id, Target::City(c));
    assert!(
        g.players
            .get(PlayerId(0))
            .unwrap()
            .boosted_techs
            .contains("mathematics")
    );
    assert_eq!(g.systems.culture.people[id as usize].charges, 0);
}
#[test]
fn tupac_amaru_requires_a_city_and_an_installed_musketman() {
    use c6_sim::engine::{Error, Simulator};
    use std::sync::Arc;

    let (rules, mut game, _) = fixture();
    let actor = game.active_player;
    let host = PlayerId(1);
    let center = PlotId(104);
    let neighbors = game.board.neighbors(center);
    let district_plot = neighbors[0];
    let city = add_stacking_city(&mut game, host, center);
    let campus = game.districts.insert(District {
        city,
        kind: DistrictKind::Campus,
        plot: district_plot,
        ..District::default()
    });
    let host_city = game.cities.get_mut(city).unwrap();
    host_city.territory.insert(district_plot);
    host_city.districts.push(campus);
    let tile = game.board.get_mut(district_plot).unwrap();
    tile.district = Some(campus);
    tile.owner = Some(host);
    let warrior = stacking_unit(&mut game, actor, "warrior", neighbors[1]);
    let person = person(&mut game, "tupac_amaru", center);
    remember_stacking_map(&mut game, actor);

    let rules = Arc::new(rules);
    let mut sim = Simulator {
        rules: rules.clone(),
        game,
    };
    let activation = |target| stacking_command(Command::Activate { person, target });
    let reject = |sim: &mut Simulator, target| {
        let command = activation(target);
        let before = sim.snapshot_json().unwrap();
        let error =
            Error::Invalid("culture command prerequisites unmet or ability unsupported".into());
        assert_eq!(sim.validate(actor, &command), Err(error.clone()));
        assert_eq!(sim.execute(actor, command).unwrap_err(), error);
        assert_eq!(sim.snapshot_json().unwrap(), before);
    };
    assert!(
        !sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&activation(Target::Unit(warrior)))
    );
    reject(&mut sim, Target::Unit(warrior));
    Arc::make_mut(&mut sim.rules).units.remove("musketman");
    reject(&mut sim, Target::City(city));
    sim.rules = rules;

    let activate_city = activation(Target::City(city));
    assert!(
        sim.player_view()
            .unwrap()
            .action_space()
            .unwrap()
            .contains(&activate_city)
    );
    sim.execute(actor, activate_city).unwrap();
    assert!(sim.game.units.iter().any(|(_, unit)| unit.owner == actor
        && unit.plot == district_plot
        && unit.kind == "musketman"));
    assert_eq!(sim.game.systems.culture.people[person as usize].charges, 0);
    assert_eq!(
        sim.game.systems.culture.people[person as usize].activations,
        1
    );
}

#[test]
fn engineers_housing_buildings_wonders_and_two_charges_have_consumers() {
    let (mut r, mut g, c) = fixture();
    r.wonders.get_mut("pyramids").unwrap().cost = 80_000;
    let id = person(&mut g, "imhotep", PlotId(65));
    let item = Production::Wonder {
        kind: "pyramids".into(),
        plot: PlotId(66),
        layout: Default::default(),
    };
    let city = g.cities.get_mut(c).unwrap();
    city.production = Some(item.clone());
    city.production_bank
        .investments
        .push(c6_sim::production::ProductionInvestment {
            item,
            invested: 0.into(),
            completion_overflow: None,
            upfront_resources: Default::default(),
            pending_unit_carbon_payer: None,
            started_turn: g.turn,
        });
    activate(&r, &mut g, id, Target::City(c));
    assert_eq!(c6_sim::production::progress(&g, c), 35000);
    assert_eq!(g.systems.culture.people[id as usize].charges, 1);
    assert!(
        culture::validate(
            &r,
            &g,
            PlayerId(0),
            &Command::Activate {
                person: id,
                target: Target::City(c)
            }
        )
        .is_err()
    );
    culture::refresh_people_movement(&r, &mut g, PlayerId(0));
    activate(&r, &mut g, id, Target::City(c));
    assert_eq!(c6_sim::production::progress(&g, c), 70000);
    let id = person(&mut g, "hypatia", PlotId(65));
    activate(&r, &mut g, id, Target::City(c));
    assert!(
        g.districts
            .get(district(&g, c, DistrictKind::Campus))
            .unwrap()
            .buildings
            .is_installed("library")
    );
    assert_eq!(culture::person_city_yields(&r, &g, c).science, 100);
    let id = person(&mut g, "jane_drew", PlotId(65));
    activate(&r, &mut g, id, Target::City(c));
    assert_eq!(g.cities.get(c).unwrap().housing_bonus, 4);
    assert_eq!(g.cities.get(c).unwrap().amenities_bonus, 3);
    let id = person(&mut g, "bi_sheng", PlotId(65));
    activate(&r, &mut g, id, Target::City(c));
    assert_eq!(
        culture::city_bonus(&g, c, culture::CityBonusKind::ExtraDistricts),
        1
    );
    assert!(
        g.players
            .get(PlayerId(0))
            .unwrap()
            .boosted_techs
            .contains("printing")
    );
}
#[test]
fn great_engineer_uses_banked_production_and_wonder_bonus_without_generating_carry() {
    let (mut rules, mut game, city) = fixture();
    rules.wonders.get_mut("pyramids").unwrap().cost = 50_000;
    let actor = PlayerId(0);
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.insert("masonry".into());
    player
        .civics
        .extend(["code_of_laws".into(), "state_workforce".into()]);
    player.policies.insert("corvee".into());
    let plot = PlotId(66);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(actor);
    tile.terrain = Terrain::Desert;
    game.cities.get_mut(city).unwrap().territory.insert(plot);
    let order = Production::Wonder {
        kind: "pyramids".into(),
        plot,
        layout: Default::default(),
    };
    c6_sim::production::select(&rules, &mut game, city, order.clone()).unwrap();
    let cost = c6_sim::query::production_cost_in_city(&rules, &game, city, &order).unwrap();
    c6_sim::production::add(&rules, &mut game, city, cost - 42_000).unwrap();
    let carry = 2_500;
    game.cities.get_mut(city).unwrap().production_bank.overflow = carry.into();
    // Corvée applies its 15% bonus to Imhotep's 350 Production and the banked
    // carry in Q8. The quote projects the resulting work back to hundredths.
    let combined = 35_000 + carry;
    let combined_q8 = combined * 256 / 100;
    let corvee_factor_q8 = 256 + 15 * 256 / 100;
    let expected_q8 = combined_q8 * corvee_factor_q8 / 256;
    assert_eq!(
        c6_sim::query::production_yield(&rules, &game, city, combined),
        expected_q8 * 100 / 256
    );
    let id = person(&mut game, "imhotep", PlotId(65));
    activate(&rules, &mut game, id, Target::City(city));
    assert_eq!(game.world.wonders.get("pyramids"), Some(&city));
    assert_eq!(game.cities.get(city).unwrap().production_bank.overflow, 0);
}

#[test]
fn commander_aura_era_range_retirement_and_external_promotion() {
    let (r, mut g, _) = fixture();
    let p = person(&mut g, "hannibal_barca", PlotId(65));
    let id = g.units.insert(Unit {
        owner: PlayerId(0),
        kind: "swordsman".into(),
        hp: 100,
        plot: PlotId(65),
        ..Unit::default()
    });
    g.players.get_mut(PlayerId(0)).unwrap().units.push(id);
    assert_eq!(culture::military_aura(&r, &g, id), (5, 1));
    activate(&r, &mut g, p, Target::Unit(id));
    assert!(g.units.get(id).unwrap().promotions.is_empty());
    assert_eq!(g.units.get(id).unwrap().experience, 0);
    assert_eq!(c6_sim::tactics::free_promotion_count(&g, id), 1);
    assert_eq!(culture::military_aura(&r, &g, id), (0, 0));
    let p = person(&mut g, "el_cid", PlotId(65));
    activate(&r, &mut g, p, Target::Unit(id));
    assert_eq!(c6_sim::tactics::formation(&g, id), 2);
    assert_eq!(culture::unit_retirement_bonuses(&r, &g, id).0, 0);
    assert_eq!(
        c6_sim::query::unit_stats(&r, &g, id).unwrap().melee,
        r.units["swordsman"].melee + 10
    );
    let p = person(&mut g, "hanno_the_navigator", PlotId(66));
    g.board.get_mut(PlotId(66)).unwrap().terrain = Terrain::Coast;
    activate(&r, &mut g, p, Target::Plot(PlotId(66)));
    let (new, u) = g.units.iter().find(|(new, _)| *new != id).unwrap();
    assert_eq!(u.kind, "galley");
    assert_eq!(
        r.units[u.kind.as_str()].class,
        c6_sim::rules::UnitClass::NavalMelee
    );
    assert_eq!(culture::unit_retirement_bonuses(&r, &g, new).1, 2);
    assert_eq!(
        u.movement,
        c6_sim::MovementPoints::from_whole(r.units[u.kind.as_str()].movement + 2)
    );
}

#[test]
fn commander_auras_follow_owner_domain_era_and_live_position() {
    let (rules, mut game, _) = fixture();
    let owner = PlayerId(0);
    let coast = PlotId(66);
    game.board.get_mut(coast).unwrap().terrain = Terrain::Coast;
    let land = stacking_unit(&mut game, owner, "swordsman", PlotId(65));
    let sea = stacking_unit(&mut game, owner, "quadrireme", coast);
    let foreign = stacking_unit(&mut game, PlayerId(1), "swordsman", PlotId(68));
    let general = person(&mut game, "hannibal_barca", PlotId(67));
    assert_eq!(game.board.distance(PlotId(65), PlotId(67)), Some(2));
    assert_eq!(culture::military_aura(&rules, &game, land), (5, 1));
    assert_eq!(culture::military_aura(&rules, &game, sea), (0, 0));
    assert_eq!(culture::military_aura(&rules, &game, foreign), (0, 0));

    for (kind, bonus) in [
        ("knight", (5, 1)),
        ("warrior", (0, 0)),
        ("musketman", (0, 0)),
        ("builder", (0, 0)),
    ] {
        game.units.get_mut(land).unwrap().kind = kind.into();
        assert_eq!(culture::military_aura(&rules, &game, land), bonus, "{kind}");
    }
    game.units.get_mut(land).unwrap().kind = "swordsman".into();
    let second_general = person(&mut game, "boudica", PlotId(64));
    assert_eq!(culture::military_aura(&rules, &game, land), (5, 1));
    game.systems.culture.people[second_general as usize].charges = 0;
    culture::move_person_to(&mut game, general, PlotId(68), c6_sim::MovementPoints::ZERO);
    assert_eq!(game.board.distance(PlotId(65), PlotId(68)), Some(3));
    assert_eq!(culture::military_aura(&rules, &game, land), (0, 0));

    let admiral = person(&mut game, "gaius_duilius", coast);
    assert_eq!(culture::military_aura(&rules, &game, land), (0, 0));
    assert_eq!(culture::military_aura(&rules, &game, sea), (5, 1));
    game.systems.culture.people[admiral as usize].location = culture::PersonLocation::Unit(sea);
    assert_eq!(culture::military_aura(&rules, &game, sea), (0, 0));
}

#[test]
fn commander_strength_stacks_with_drone_and_tagma_in_bombardment() {
    use c6_sim::{
        engine::{AttackMode, AttackTarget, Command as EngineCommand, Simulator},
        query::unit_stats,
        tactics::combat_damage,
    };

    let (rules, mut game, _) = fixture();
    let owner = PlayerId(0);
    let opponent = PlayerId(1);
    game.diplomacy.relation_mut(owner, opponent).at_war = true;
    let attacker = stacking_unit(&mut game, owner, "catapult", PlotId(70));
    let defender = stacking_unit(&mut game, opponent, "warrior", PlotId(71));
    let baseline = unit_stats(&rules, &game, attacker).unwrap();
    let defense = unit_stats(&rules, &game, defender).unwrap().melee;
    person(&mut game, "hannibal_barca", PlotId(69));
    stacking_unit(&mut game, owner, "tagma", PlotId(69));
    stacking_unit(&mut game, owner, "drone", PlotId(70));

    let supported = unit_stats(&rules, &game, attacker).unwrap();
    assert_eq!(supported.range, baseline.range + 1);
    assert_eq!(supported.bombard, baseline.bombard + 5 + 5);
    assert_eq!(supported.movement, baseline.movement.with_whole_bonus(1));
    let catapult = game.units.get_mut(attacker).unwrap();
    catapult.movement = supported.movement;
    catapult.movement_start = Some(supported.movement);
    catapult.attacks_remaining = 1;
    let mut rng = game.rng.clone();
    let roll = 24 + rng.gameplay.below(12).unwrap();
    let mut sim = Simulator {
        rules: rules.into(),
        game,
    };
    sim.execute(
        owner,
        EngineCommand::Attack {
            mode: AttackMode::Bombard,
            attacker,
            target: AttackTarget::Unit(defender),
        },
    )
    .unwrap();
    assert_eq!(
        sim.game.units.get(defender).unwrap().hp,
        100 - combat_damage(supported.bombard + 4 - 17 - defense, roll),
    );
    assert_eq!(sim.game.rng, rng);
}

#[test]
fn merchant_city_and_empire_bonuses_resources_and_governor_are_real() {
    let (r, mut g, c) = fixture();
    let p = person(&mut g, "marco_polo", PlotId(65));
    activate(&r, &mut g, p, Target::City(c));
    assert_eq!(g.systems.culture.trade_capacity[&PlayerId(0)], 1);
    assert!(g.units.iter().any(|(_, u)| u.kind == "trader"));
    assert_eq!(
        culture::city_bonus(&g, c, culture::CityBonusKind::ForeignTradeGold),
        200
    );
    let p = person(&mut g, "john_spilsbury", PlotId(65));
    activate(&r, &mut g, p, Target::City(c));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().resources["toys"], 1);
    assert_eq!(c6_sim::query::luxury_amenities(&r, &g, c), 1);
    let p = person(&mut g, "adam_smith", PlotId(65));
    let gold = g.players.get(PlayerId(0)).unwrap().gold.cents();
    activate(&r, &mut g, p, Target::City(c));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().governor_titles, 1);
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().gold.cents(),
        gold + 50000
    );
}
#[test]
fn boosts_randomness_uses_gameplay_only_and_science_adjacency_counts_actual_tiles() {
    let (r, mut g, c) = fixture();
    let p = person(&mut g, "aryabhata", PlotId(65));
    let before = g.rng.clone();
    activate(&r, &mut g, p, Target::City(c));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().boosted_techs.len(), 3);
    assert_ne!(g.rng.gameplay, before.gameplay);
    assert_eq!(g.rng.map, before.map);
    assert_eq!(g.rng.policy, before.policy);
    let p = person(&mut g, "galileo_galilei", PlotId(65));
    let neighbors = g.board.neighbors(PlotId(65));
    for tile in neighbors.iter().take(2) {
        g.board.get_mut(*tile).unwrap().terrain = Terrain::Mountain;
    }
    activate(&r, &mut g, p, Target::Plot(PlotId(65)));
    assert_eq!(g.players.get(PlayerId(0)).unwrap().research.overflow, 50000);
}
#[test]
fn alfred_nobel_scales_lifetime_recruitment_credit_at_activation() {
    use c6_sim::{
        Simulator,
        culture::{EmpireBonusKind, Payment},
        setup::{GameSpeed, StartEra},
    };

    let rules: std::sync::Arc<_> = stock_ruleset().into();
    for (speed, credit) in [
        (GameSpeed::Online, 5_000),
        (GameSpeed::Quick, 6_700),
        (GameSpeed::Standard, 10_000),
        (GameSpeed::Epic, 15_000),
        (GameSpeed::Marathon, 30_000),
    ] {
        let game = new_game(
            &rules,
            GameConfig {
                start_era: StartEra::Modern,
                game_speed: speed,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let mut sim = Simulator::new(rules.clone(), game).unwrap();
        let actor = sim.game.active_player;
        assert_eq!(actor, PlayerId(0));
        sim.execute(
            actor,
            c6_sim::Command::SetPolicies {
                policies: vec!["native_conquest".into(), "rationalism".into()],
            },
        )
        .unwrap();
        let settler = sim
            .game
            .units
            .iter()
            .find_map(|(id, unit)| (unit.opening_settler_for == Some(actor)).then_some(id))
            .unwrap();
        sim.execute(
            actor,
            c6_sim::Command::FoundCity {
                settler,
                name: "Nobel's city".into(),
            },
        )
        .unwrap();
        let city = sim.game.players.get(actor).unwrap().capital.unwrap();
        let plot = sim
            .game
            .cities
            .get(city)
            .unwrap()
            .territory
            .iter()
            .copied()
            .find(|&plot| {
                let tile = sim.game.board.get(plot).unwrap();
                c6_sim::query::is_passable_land(tile)
                    && tile.district.is_none()
                    && sim.game.units.iter().all(|(_, unit)| unit.plot != plot)
            })
            .unwrap();
        let campus = sim.game.districts.insert(District {
            city,
            kind: DistrictKind::Campus,
            plot,
            ..District::default()
        });
        sim.game.board.get_mut(plot).unwrap().district = Some(campus);
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .push(campus);
        let index = person(&mut sim.game, "alfred_nobel", plot);
        sim.game
            .systems
            .culture
            .claimed
            .insert("alfred_nobel".into());
        let activate = stacking_command(Command::Activate {
            person: index,
            target: Target::District(campus),
        });
        let class = Class::Merchant;
        let current = culture::candidate(&sim.game, class).unwrap();
        let original_cost = culture::recruitment_cost(&sim.game, actor, current);
        let boosted_before = sim.game.players.get(actor).unwrap().boosted_techs.clone();
        let snapshot = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();

        sim.execute(actor, activate.clone()).unwrap();
        let boosted = &sim.game.players.get(actor).unwrap().boosted_techs;
        let new_boosts: Vec<_> = boosted.difference(&boosted_before).collect();
        assert_eq!(new_boosts.len(), 1);
        assert!(matches!(
            rules.technologies[new_boosts[0]].era,
            Era::Modern | Era::Atomic
        ));
        assert!(sim.execute(actor, activate.clone()).is_err());
        assert_eq!(
            culture::empire_bonus(&sim.game, actor, EmpireBonusKind::FreePeoplePoints),
            credit
        );
        assert_eq!(culture::candidate(&sim.game, class).unwrap().id, current.id);
        let point_cost = original_cost - credit;
        assert_eq!(
            culture::recruitment_cost(&sim.game, actor, current),
            point_cost
        );
        sim.game.systems.culture.skipped.extend(
            culture::roster()
                .iter()
                .filter(|person| {
                    person.class == class && person.era == Era::Modern && person.id != current.id
                })
                .map(|person| person.id.clone()),
        );
        let player = sim.game.players.get_mut(actor).unwrap();
        player
            .great_people_points
            .insert(class.key().into(), point_cost);
        sim.execute(
            actor,
            stacking_command(Command::Recruit {
                class,
                payment: Payment::Points,
            }),
        )
        .unwrap();

        let next = culture::candidate(&sim.game, class).unwrap();
        assert_eq!(next.era, Era::Atomic);
        let appearance_cost = culture::recruitment_cost(&sim.game, PlayerId(1), next);
        // The Atomic candidate appeared early and keeps its Modern-era surcharge.
        sim.game.world.era = Era::Atomic;
        let snapshot = sim.snapshot_json().unwrap();
        let mut restored = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
        assert!(restored.execute(actor, activate).is_err());
        assert_eq!(
            culture::candidate(&restored.game, class).unwrap().id,
            next.id
        );
        let shortfall = appearance_cost - credit;
        assert_eq!(
            culture::recruitment_cost(&restored.game, actor, next),
            shortfall
        );
        let (gold, faith) = (20_000 + 15 * shortfall, 15_000 + 10 * shortfall);
        assert_eq!(culture::patronage_cost(&restored.game, actor, next), gold);
        assert_eq!(
            culture::faith_patronage_cost(&rules, &restored.game, actor, next),
            faith
        );
        for (payment, funds, remaining) in [
            (Payment::Gold, (gold, faith - 1), (0, faith - 1)),
            (Payment::Faith, (gold - 1, faith), (gold - 1, 0)),
        ] {
            let mut sim = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
            let player = sim.game.players.get_mut(actor).unwrap();
            player.gold.set_cents(gold - 1);
            player.faith = (faith - 1).into();
            let command = stacking_command(Command::Recruit { class, payment });
            assert!(sim.execute(actor, command.clone()).is_err());
            let player = sim.game.players.get_mut(actor).unwrap();
            player.gold.set_cents(funds.0);
            player.faith = funds.1.into();
            sim.execute(actor, command).unwrap();
            let player = sim.game.players.get(actor).unwrap();
            assert_eq!((player.gold.cents(), player.faith.hundredths()), remaining);
            assert!(sim.game.systems.culture.claimed.contains(&next.id));
        }
    }
}

fn stock_patronage_game() -> c6_sim::Simulator {
    let rules = std::sync::Arc::new(stock_ruleset());
    let game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    c6_sim::Simulator::new(rules, game).unwrap()
}

#[test]
fn race_candidate_and_pass_discounts_read_legacy_string_keys() {
    use c6_sim::culture::Payment;

    let sim = stock_patronage_game();
    let actor = sim.game.active_player;
    let class = Class::Scientist;
    let mut authored = culture::candidate(&sim.game, class).unwrap().clone();
    authored.id = "authored_scientist".into();
    let mut old_save: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    let people = &mut old_save["game"]["systems"]["culture"]["people_effects"];
    people["races"]["Scientist"]["definition"] = serde_json::json!(authored.id);
    people["races"]["Scientist"]["cost"] = serde_json::json!(8_000);
    people["pass_discounts"] = serde_json::json!({
        "hypatia": 200,
        "authored_scientist": 1250,
        "artemisia": 100,
    });
    let mut restored =
        c6_sim::Simulator::from_snapshot_json(sim.rules, &old_save.to_string()).unwrap();
    assert!(culture::candidate(&restored.game, class).is_none());
    for command in [
        Command::Pass { class },
        Command::Recruit {
            class,
            payment: Payment::Points,
        },
    ] {
        assert!(
            restored
                .validate(actor, &stacking_command(command))
                .is_err()
        );
    }

    let people = &restored.game.systems.culture.people_effects;
    assert_eq!(people.races[&class].definition.id(), None);
    assert_eq!(people.pass_discounts.get("hypatia"), Some(&200));
    assert_eq!(
        people.pass_discounts.get("authored_scientist"),
        Some(&1_250)
    );
    assert_eq!(
        culture::recruitment_cost(&restored.game, actor, &authored),
        6_750
    );
    assert_eq!(
        culture::patronage_cost(&restored.game, actor, &authored),
        120_500
    );
    let saved = restored.snapshot_json().unwrap();
    assert!(saved.contains(r#""definition":"authored_scientist""#));
    assert!(
        saved.contains(
            r#""pass_discounts":{"artemisia":100,"authored_scientist":1250,"hypatia":200}"#
        )
    );

    let people = &mut restored.game.systems.culture.people_effects;
    people.stock_timeline_initialized = false;
    assert_ne!(
        culture::candidate(&restored.game, class).unwrap().id,
        authored.id
    );
    assert_eq!(
        culture::patronage_cost(&restored.game, actor, &authored),
        121_250
    );
}

#[test]
fn stock_patronage_quotes_and_debits_the_same_whole_currency() {
    use c6_sim::culture::{EmpireBonusKind, Payment};

    let mut sim = stock_patronage_game();
    let actor = sim.game.active_player;
    let class = Class::Scientist;
    let candidate = culture::candidate(&sim.game, class).unwrap();
    assert_eq!(
        sim.game.systems.culture.people_effects.races[&class].cost,
        6_000
    );
    sim.game
        .systems
        .culture
        .people_effects
        .empire
        .entry(actor)
        .or_default()
        .insert(EmpireBonusKind::FreePeoplePoints, 2_500);
    sim.game
        .systems
        .congress
        .bonuses
        .entry(actor)
        .or_default()
        .free_great_person_points = 25;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert_class(class, 550);
    assert_eq!(culture::patronage_cost(&sim.game, actor, candidate), 27_500);
    assert_eq!(
        culture::faith_patronage_cost(&sim.rules, &sim.game, actor, candidate),
        20_000
    );
    let snapshot = sim.snapshot_json().unwrap();

    for (payment, gold, faith) in [
        (Payment::Gold, 27_500_i32, 0),
        (Payment::Faith, 0, 20_000_i32),
    ] {
        let mut sim = c6_sim::Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        let command = stacking_command(Command::Recruit { class, payment });
        let player = sim.game.players.get_mut(actor).unwrap();
        player.gold.set_cents(gold.saturating_sub(1));
        player.faith = faith.saturating_sub(1).into();
        let before = sim.snapshot_json().unwrap();
        assert!(
            !sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&command)
        );
        assert!(sim.execute(actor, command.clone()).is_err());
        assert_eq!(sim.snapshot_json().unwrap(), before);

        let player = sim.game.players.get_mut(actor).unwrap();
        player.gold.set_cents(gold);
        player.faith = faith.into();
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&command)
        );
        sim.execute(actor, command).unwrap();
        let player = sim.game.players.get(actor).unwrap();
        assert_eq!((player.gold.cents(), player.faith.hundredths()), (0, 0));
        assert_eq!(player.great_people_points.get_class(class), Some(&50));
        assert!(sim.game.systems.culture.claimed.contains(&candidate.id));
        assert_eq!(
            culture::empire_bonus(&sim.game, actor, EmpireBonusKind::FreePeoplePoints),
            2_500
        );
        assert_eq!(
            sim.game.systems.congress.bonuses[&actor].free_great_person_points,
            25
        );
    }
}

#[test]
fn stock_points_recruitment_uses_free_points_for_eligibility_and_keeps_overflow() {
    use c6_sim::culture::Payment;

    for (stored, free, expected) in [(1_050, 50, 0), (6_175, 0, 175)] {
        let mut sim = stock_patronage_game();
        let actor = sim.game.active_player;
        let class = Class::Scientist;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .great_people_points
            .insert_class(class, stored);
        sim.game
            .systems
            .congress
            .bonuses
            .entry(actor)
            .or_default()
            .free_great_person_points = free;
        let command = stacking_command(Command::Recruit {
            class,
            payment: Payment::Points,
        });
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&command)
        );
        sim.execute(actor, command).unwrap();
        assert_eq!(
            sim.game
                .players
                .get(actor)
                .unwrap()
                .great_people_points
                .get_class(class),
            Some(&expected)
        );
        assert_eq!(
            sim.game.systems.congress.bonuses[&actor].free_great_person_points,
            free
        );
    }
}

#[test]
fn stock_patronage_discounts_apply_in_native_currency_units() {
    use c6_sim::culture::Payment;

    let mut sim = stock_patronage_game();
    let actor = sim.game.active_player;
    let class = Class::Scientist;
    let candidate = culture::candidate(&sim.game, class).unwrap();
    let settler = sim
        .game
        .units
        .iter()
        .find_map(|(id, unit)| (unit.owner == actor && unit.kind == "settler").then_some(id))
        .unwrap();
    sim.execute(
        actor,
        c6_sim::Command::FoundCity {
            settler,
            name: "Patronage".into(),
        },
    )
    .unwrap();
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civilization = "mali".into();
    player.leader = "sundiata_keita".into();
    player.great_people_points.insert_class(class, 5_550);
    let city = player.capital.unwrap();
    let plot = sim.game.cities.get(city).unwrap().plot;
    sim.game.world.wonders.insert("oracle".into(), city);
    sim.game.board.get_mut(plot).unwrap().wonder = Some("oracle".into());
    assert_eq!(culture::patronage_cost(&sim.game, actor, candidate), 22_100);
    assert_eq!(
        culture::faith_patronage_cost(&sim.rules, &sim.game, actor, candidate),
        15_000
    );

    let player = sim.game.players.get_mut(actor).unwrap();
    player.great_people_points.insert_class(class, 6_050);
    player.faith = 11_300.into();
    assert_eq!(
        culture::faith_patronage_cost(&sim.rules, &sim.game, actor, candidate),
        11_300
    );
    sim.execute(
        actor,
        stacking_command(Command::Recruit {
            class,
            payment: Payment::Faith,
        }),
    )
    .unwrap();
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(player.faith.hundredths(), 0);
    assert_eq!(player.great_people_points.get_class(class), Some(&50));
}

#[test]
fn stock_pedro_refund_settles_once_before_clamping_and_preserves_q8_on_save() {
    use c6_sim::culture::Payment;

    let class = Class::Scientist;
    let mut sim = stock_patronage_game();
    let actor = sim.game.active_player;
    let player = sim.game.players.get_mut(actor).unwrap();
    player.civilization = "brazil".into();
    player.leader = "pedro_ii".into();
    player.great_people_points.insert_class(class, 5_050);
    sim.game
        .systems
        .congress
        .bonuses
        .entry(actor)
        .or_default()
        .free_great_person_points = 10;
    let snapshot = sim.snapshot_json().unwrap();
    sim.execute(
        actor,
        stacking_command(Command::Recruit {
            class,
            payment: Payment::Points,
        }),
    )
    .unwrap();
    assert_eq!(
        sim.game
            .players
            .get(actor)
            .unwrap()
            .great_people_points
            .get_class(class),
        Some(&250)
    );

    let mut sim = c6_sim::Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    let candidate = culture::candidate(&sim.game, class).unwrap();
    sim.game
        .systems
        .culture
        .people_effects
        .pass_discounts
        .insert(candidate.id.clone(), 1_200);
    let player = sim.game.players.get_mut(actor).unwrap();
    player.great_people_points.insert_class(class, 550);
    player.gold.set_cents(69_500);
    assert_eq!(culture::patronage_cost(&sim.game, actor, candidate), 69_500);
    sim.execute(
        actor,
        stacking_command(Command::Recruit {
            class,
            payment: Payment::Gold,
        }),
    )
    .unwrap();
    let points = &sim.game.players.get(actor).unwrap().great_people_points;
    assert_eq!(points.get_class(class), Some(&1_009));
    assert_eq!(
        serde_json::to_value(points).unwrap()[class.key()],
        serde_json::json!({ "hundredths": 1009, "remainder": 49 })
    );
    let snapshot = sim.snapshot_json().unwrap();
    let mut restored = c6_sim::Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(
        &restored
            .game
            .players
            .get(actor)
            .unwrap()
            .great_people_points,
        points
    );
    culture::grant_person(&restored.rules, &mut restored.game, actor, class).unwrap();
    restored
        .execute(
            actor,
            c6_sim::Command::ChooseResearch {
                technology: "pottery".into(),
            },
        )
        .unwrap();
    assert!(restored.game.flow.pending_events.is_empty());
    assert_eq!(
        &restored
            .game
            .players
            .get(actor)
            .unwrap()
            .great_people_points,
        points
    );
    let amended = &mut restored
        .game
        .players
        .get_mut(actor)
        .unwrap()
        .great_people_points;
    amended.insert_class(class, 1_009);
    assert_eq!(serde_json::to_value(amended).unwrap()[class.key()], 1_009);
}

#[test]
fn stock_patronage_respects_a_pending_claim() {
    use c6_sim::culture::Payment;

    let mut sim = stock_patronage_game();
    let actor = sim.game.active_player;
    let rival = PlayerId(1);
    let class = Class::Scientist;
    let candidate = culture::candidate(&sim.game, class).unwrap();
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .gold
        .set_cents(200_000);
    let quote = culture::patronage_cost(&sim.game, actor, candidate);
    let command = stacking_command(Command::Recruit {
        class,
        payment: Payment::Gold,
    });
    for (claimant, expected) in [(actor, quote), (rival, i32::MAX)] {
        sim.game
            .systems
            .culture
            .people_effects
            .races
            .get_mut(&class)
            .unwrap()
            .reservation = Some(claimant);
        assert_eq!(
            culture::patronage_cost(&sim.game, actor, candidate),
            expected
        );
        assert!(
            !sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&command)
        );
        assert!(sim.execute(actor, command.clone()).is_err());
    }
}

#[test]
fn stock_standing_points_price_rounds_down_at_the_draw_and_survives_world_era_changes() {
    use c6_sim::culture::Payment;

    let mut sim = stock_patronage_game();
    let actor = sim.game.active_player;
    let class = Class::Scientist;
    let candidate = culture::candidate(&sim.game, class).unwrap();
    assert_eq!(
        sim.game.systems.culture.people_effects.races[&Class::Artist].cost,
        24_000
    );
    sim.game.world.era = Era::Classical;
    sim.game.systems.culture.skipped.extend(
        culture::roster()
            .iter()
            .filter(|d| d.class == class && d.era == Era::Classical && d.id != candidate.id)
            .map(|d| d.id.clone()),
    );
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert_class(class, 6_000);
    sim.execute(
        actor,
        stacking_command(Command::Recruit {
            class,
            payment: Payment::Points,
        }),
    )
    .unwrap();
    let next = culture::candidate(&sim.game, class).unwrap();
    assert_eq!(next.era, Era::Medieval);
    assert_eq!(
        sim.game.systems.culture.people_effects.races[&class].cost,
        15_500
    );
    assert_eq!(culture::patronage_cost(&sim.game, actor, next), 252_500);

    sim.game.world.era = Era::Medieval;
    let snapshot = sim.snapshot_json().unwrap();
    let restored = c6_sim::Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(
        culture::patronage_cost(&restored.game, actor, next),
        252_500
    );
}

#[test]
fn race_rng_cost_snapshot_pass_discount_and_patronage_consumption() {
    let (r, mut g, _) = fixture();
    culture::initialize_people_races(&mut g);
    let d = culture::candidate(&g, Class::Scientist).unwrap().clone();
    let price = culture::recruitment_cost(&g, PlayerId(0), &d);
    assert_eq!(price, 6000);
    assert_eq!(culture::patronage_cost(&g, PlayerId(0), &d), 110000);
    assert_eq!(
        culture::faith_patronage_cost(&r, &g, PlayerId(0), &d),
        75000
    );
    let before = serde_json::to_string(&g).unwrap();
    assert_eq!(culture::candidate(&g, Class::Scientist).unwrap().id, d.id);
    assert_eq!(before, serde_json::to_string(&g).unwrap());
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .great_people_points
        .insert("scientist".into(), 6000);
    let cmd = Command::Pass {
        class: Class::Scientist,
    };
    culture::validate(&r, &g, PlayerId(0), &cmd).unwrap();
    culture::apply(&r, &mut g, PlayerId(0), cmd);
    assert_eq!(
        g.players.get(PlayerId(0)).unwrap().great_people_points["scientist"],
        4800
    );
    assert_eq!(culture::recruitment_cost(&g, PlayerId(1), &d), 4800);
    g.players
        .get_mut(PlayerId(1))
        .unwrap()
        .great_people_points
        .insert("scientist".into(), 1000);
    let c = add_stacking_city(&mut g, PlayerId(1), PlotId(90));
    g.players.get_mut(PlayerId(1)).unwrap().capital = Some(c);
    let cmd = Command::Recruit {
        class: Class::Scientist,
        payment: culture::Payment::Faith,
    };
    culture::validate(&r, &g, PlayerId(1), &cmd).unwrap();
    let faith = g.players.get(PlayerId(1)).unwrap().faith.hundredths();
    culture::apply(&r, &mut g, PlayerId(1), cmd);
    assert_eq!(
        g.players.get(PlayerId(1)).unwrap().faith.hundredths(),
        faith - (15000 + 3800 * 10)
    );
    assert_eq!(
        g.players.get(PlayerId(1)).unwrap().great_people_points["scientist"],
        0
    );
}
#[test]
fn culture_view_hides_other_players_great_people_and_preserves_rng() {
    let (rules, mut g, _) = fixture();
    let ours = person(&mut g, "euclid", PlotId(65));
    let enemy = person(&mut g, "hypatia", PlotId(66));
    g.systems.culture.people[enemy as usize].owner = PlayerId(1);
    let before = serde_json::to_string(&g).unwrap();
    let sim = c6_sim::Simulator {
        rules: rules.into(),
        game: g,
    };
    let view = sim.player_view().unwrap();
    assert_eq!(view.culture_person_ids().collect::<Vec<_>>(), [ours]);
    assert!(
        view.culture_options(culture::DecisionScope::Person(enemy))
            .is_empty()
    );
    assert_eq!(before, serde_json::to_string(&sim.game).unwrap());
}
#[test]
fn optional_corporation_consumes_unused_merchant_and_products_require_external_placement() {
    let (r, mut g, c) = fixture();
    let actor = PlayerId(0);
    g.systems.culture.corporations.enabled = true;
    g.players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(["currency".into(), "economics".into()]);
    for plot in [PlotId(66), PlotId(67), PlotId(68)] {
        let t = g.board.get_mut(plot).unwrap();
        t.owner = Some(actor);
        t.resource = Some("tea".into());
        t.improvement = Some(Improvement {
            kind: "plantation".into(),
            pillaged: false,
        });
        g.cities.get_mut(c).unwrap().territory.insert(plot);
    }
    let u = g.units.insert(Unit {
        owner: actor,
        kind: "builder".into(),
        plot: PlotId(66),
        charges: 1,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Unit::default()
    });
    g.players.get_mut(actor).unwrap().units.push(u);
    let cmd = Command::BuildIndustry {
        unit: u,
        plot: PlotId(66),
    };
    culture::validate(&r, &g, actor, &cmd).unwrap();
    culture::apply(&r, &mut g, actor, cmd);
    assert!(g.units.get(u).is_none());
    assert_eq!(
        culture::corporation_city_bonus(&g, c, culture::IndustryBonus::Science),
        15
    );
    let p = person(&mut g, "marcus_licinius_crassus", PlotId(66));
    let cmd = Command::CreateCorporation {
        person: p,
        plot: PlotId(66),
    };
    culture::validate(&r, &g, actor, &cmd).unwrap();
    culture::apply(&r, &mut g, actor, cmd);
    assert_eq!(g.systems.culture.people[p as usize].charges, 0);
    assert_eq!(
        culture::corporation_city_bonus(&g, c, culture::IndustryBonus::Science),
        30
    );
    let hub = district(&g, c, DistrictKind::CommercialHub);
    g.districts
        .get_mut(hub)
        .unwrap()
        .buildings
        .install("stock_exchange".into());
    let item = Production::Project("create_product".into());
    let city = g.cities.get_mut(c).unwrap();
    city.production = Some(item.clone());
    city.production_bank
        .investments
        .push(c6_sim::production::ProductionInvestment {
            item,
            invested: 50000.into(),
            completion_overflow: None,
            upfront_resources: Default::default(),
            pending_unit_carbon_payer: None,
            started_turn: g.turn,
        });
    let mut trace = vec![];
    assert!(c6_sim::engine::complete_city_production(
        &r, &mut g, c, &mut trace
    ));
    assert!(g.systems.culture.works.is_empty());
    assert_eq!(g.systems.culture.corporations.pending_products[&c], 1);
    let cmd = Command::PlaceProduct {
        city: c,
        to: Slot {
            city: c,
            building: "stock_exchange".into(),
            index: 0,
        },
    };
    culture::validate(&r, &g, actor, &cmd).unwrap();
    culture::apply(&r, &mut g, actor, cmd);
    assert_eq!(g.systems.culture.works[0].kind, WorkKind::Product);
    assert_eq!(culture::product_yields(&g, 0).science, 300);
    assert_eq!(
        culture::corporation_city_bonus(&g, c, culture::IndustryBonus::Science),
        45
    );
    assert_eq!(culture::monopoly_gold(&r, &g, actor), 2500);
}
#[test]
fn charge_used_merchant_cannot_be_turned_into_a_corporation() {
    let (r, mut g, c) = fixture();
    g.systems.culture.corporations.enabled = true;
    g.players
        .get_mut(PlayerId(0))
        .unwrap()
        .technologies
        .insert("economics".into());
    let tile = g.board.get_mut(PlotId(65)).unwrap();
    tile.resource = Some("tea".into());
    tile.improvement = Some(Improvement {
        kind: "industry".into(),
        pillaged: false,
    });
    let p = person(&mut g, "marcus_licinius_crassus", PlotId(65));
    g.systems.culture.people[p as usize].activations = 1;
    g.systems.culture.people[p as usize].charges = 2;
    assert!(!culture::can_create_corporation(
        &r,
        &g,
        PlayerId(0),
        p,
        PlotId(65)
    ));
    assert_eq!(
        culture::corporation_city_bonus(&g, c, culture::IndustryBonus::Science),
        15
    );
}
#[test]
fn engine_claim_resolves_one_semantic_fact_and_queries_never_replay_it() {
    use c6_sim::engine::{Command as EngineCommand, Simulator};
    use c6_sim::systems::SystemCommand;
    let rules = std::sync::Arc::new(stock_ruleset());
    let g = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, g).unwrap();
    let actor = sim.game.active_player;
    let settler = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == "settler")
        .unwrap();
    sim.execute(
        actor,
        EngineCommand::FoundCity {
            settler,
            name: "Recruitment city".into(),
        },
    )
    .unwrap();
    let candidate = culture::candidate(&sim.game, Class::Merchant).unwrap();
    let cost = culture::recruitment_cost(&sim.game, actor, candidate);
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert("merchant".into(), cost);
    sim.execute(
        actor,
        EngineCommand::System(SystemCommand::Culture(Command::Recruit {
            class: Class::Merchant,
            payment: culture::Payment::Points,
        })),
    )
    .unwrap();
    let recruited = &sim.game.systems.culture.people[0];
    assert!(std::ptr::eq(recruited.definition().unwrap(), candidate));
    assert!(sim.game.flow.pending_events.is_empty());
    let historical = c6_sim::research_boosts::Historical::GreatMerchantRecruited;
    assert_eq!(
        sim.game.systems.research_boosts.players[&actor].counters[&historical],
        1
    );
    let state = sim.snapshot_json().unwrap();
    let _ = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    let _ = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands();
    assert_eq!(sim.snapshot_json().unwrap(), state);
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &state).unwrap();
    assert_eq!(
        restored.game.systems.research_boosts.players[&actor].counters[&historical],
        1
    );
}

#[test]
fn great_person_definition_keys_preserve_snapshot_behavior() {
    use c6_sim::engine::{Error, Simulator};
    use std::sync::Arc;

    let rules = Arc::new(stock_ruleset());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    game.systems.culture.people.push(Person {
        definition: "homer".into(),
        owner: game.active_player,
        charges: 0,
        location: culture::PersonLocation::Retired,
        activations: 2,
        charge_grants: Default::default(),
    });
    let sim = Simulator::new(Arc::clone(&rules), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    assert!(snapshot.contains(r#""definition":"homer""#));
    let restored = Simulator::from_snapshot_json(Arc::clone(&rules), &snapshot).unwrap();
    let restored_person = &restored.game.systems.culture.people[0];
    assert_eq!(restored_person.definition().unwrap().class, Class::Writer);
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);

    let unknown = snapshot.replace(
        r#""definition":"homer""#,
        r#""definition":"missing_great_person""#,
    );
    let raw: serde_json::Value = serde_json::from_str(&unknown).unwrap();
    let raw_game: Game = serde_json::from_value(raw["game"].clone()).unwrap();
    let unknown_person = &raw_game.systems.culture.people[0];
    assert!(unknown_person.definition().is_none());
    assert_eq!(
        serde_json::to_value(unknown_person).unwrap()["definition"],
        "missing_great_person"
    );
    assert!(matches!(
        Simulator::from_snapshot_json(rules, &unknown),
        Err(Error::Snapshot(reason)) if reason.contains("invalid great person identity or charges")
    ));
}

#[test]
fn standalone_great_person_recruitment_saves_a_shared_plot_entry() {
    use c6_sim::engine::{Command as EngineCommand, Error, Simulator};

    let mut sim = stock_patronage_game();
    let actor = sim.game.active_player;
    let settler = sim
        .game
        .units
        .iter()
        .find_map(|(id, unit)| (unit.owner == actor && unit.kind == "settler").then_some(id))
        .unwrap();
    sim.execute(
        actor,
        EngineCommand::FoundCity {
            settler,
            name: "Recruitment city".into(),
        },
    )
    .unwrap();
    let before = serde_json::to_value(&sim.game.units).unwrap();
    culture::grant_person(&sim.rules, &mut sim.game, actor, Class::Writer).unwrap();
    let plot = culture::person_position(&sim.game, 0).unwrap().0;
    let snapshot = sim.snapshot_json().unwrap();
    let wire: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let units = &wire["game"]["units"];
    let order = before["last_plot_entry"].as_u64().unwrap() + 1;
    assert_eq!(units["last_plot_entry"], order);
    assert_eq!(
        units["person_plot_entries"]["0"],
        serde_json::json!({"plot": plot, "order": order})
    );
    let restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), snapshot);

    let mut displaced = wire.clone();
    displaced["game"]["units"]["person_plot_entries"]["0"]["plot"] = (plot.0 + 1).into();
    assert!(matches!(
        Simulator::from_snapshot_json(sim.rules.clone(), &displaced.to_string()),
        Err(Error::Snapshot(reason)) if reason == "invalid Great Person plot entry"
    ));
    let mut legacy = wire;
    legacy["game"]["units"]
        .as_object_mut()
        .unwrap()
        .remove("person_plot_entries");
    let restored = Simulator::from_snapshot_json(sim.rules, &legacy.to_string()).unwrap();
    assert_eq!(culture::person_position(&restored.game, 0).unwrap().0, plot);
}

#[test]
fn immutable_gpp_metadata_and_city_modifiers_use_individual_building_rates() {
    let (mut r, mut g, c) = fixture();
    let actor = PlayerId(0);
    let campus = district(&g, c, DistrictKind::Campus);
    g.districts.get_mut(campus).unwrap().buildings.extend([
        "library".into(),
        "university".into(),
        "research_lab".into(),
    ]);
    let theater = district(&g, c, DistrictKind::TheaterSquare);
    g.districts.get_mut(theater).unwrap().buildings.extend([
        "amphitheater".into(),
        "art_museum".into(),
        "broadcast_center".into(),
    ]);
    let points = culture::great_people_points_per_turn(&r, &g, actor);
    assert_eq!(points[&Class::Scientist], 400);
    assert_eq!(points[&Class::Writer], 300);
    assert_eq!(points[&Class::Artist], 400);
    assert_eq!(points[&Class::Musician], 300);
    g.players.get_mut(actor).unwrap().governors.push(Governor {
        kind: "pingala".into(),
        city: Some(c),
        promotions: ["grants".into()].into(),
        established_turn: 0,
        ..Governor::default()
    });
    let points = culture::great_people_points_per_turn(&r, &g, actor);
    assert_eq!(points[&Class::Scientist], 800);
    assert_eq!(points[&Class::Artist], 800);
    g.players
        .get_mut(actor)
        .unwrap()
        .policies
        .insert("frescoes".into());
    g.players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert("humanism".into());
    configuration_fixture::neutral_government(&mut r, &mut g, actor, [0, 0, 0, 1]);
    let points = culture::great_people_points_per_turn(&r, &g, actor);
    assert_eq!(points[&Class::Artist], 1200);
    let before = g.rng.clone();
    let _ = culture::great_people_points_per_turn(&r, &g, actor);
    assert_eq!(g.rng, before);
}

#[test]
fn building_policy_points_stack_for_operating_ancestors_and_follow_city_transfer() {
    use c6_sim::{
        civilization::{ContentKind, UniqueContent},
        modifier::{GreatPersonPointModifier, GreatPersonPointRecipient, Operation, Value},
        ordinary_content::PolicyEffect,
        rules::PolicyDef,
    };

    let (mut rules, mut game, capital) = fixture();
    let actor = PlayerId(0);
    let recipient = PlayerId(1);
    let player = game.players.get_mut(recipient).unwrap();
    player.civilization = "greece".into();
    player.leader = (&rules.civilizations["greece"].default_leader).into();

    let mut university = rules.buildings["university"].clone();
    university.great_people_points.clear();
    for (key, parent, civilization) in [
        ("university_parent", "university", "rome"),
        ("university_child", "university_parent", "rome"),
        ("university_sibling", "university", "greece"),
    ] {
        rules.buildings.insert(key.into(), university.clone());
        rules.unique_content.insert(
            key.into(),
            UniqueContent {
                kind: ContentKind::Building,
                civilization: Some(civilization.into()),
                leader: None,
                replaces: Some(parent.into()),
                constructible: true,
            },
        );
    }

    let [center, campus_plot] = [PlotId(90), PlotId(91)];
    let city = game.cities.insert(City {
        owner: actor,
        founder: actor,
        plot: center,
        population: 4,
        territory: [center, campus_plot].into(),
        ..City::default()
    });
    game.players.get_mut(actor).unwrap().cities.push(city);
    for (kind, plot) in [
        (DistrictKind::CityCenter, center),
        (DistrictKind::Campus, campus_plot),
    ] {
        let district = game.districts.insert(District {
            city,
            kind: kind.into(),
            plot,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(actor);
        tile.district = Some(district);
    }
    game.board.get_mut(center).unwrap().city = Some(city);
    let capital_campus = district(&game, capital, DistrictKind::Campus);
    let second_campus = district(&game, city, DistrictKind::Campus);
    for campus in [capital_campus, second_campus] {
        game.districts
            .get_mut(campus)
            .unwrap()
            .buildings
            .install("university_child".into());
    }

    let legacy = serde_json::json!([
        {"GreatPeople": {"class": "Scientist", "flat": 100, "building": "university"}},
        {"GreatPeople": {"class": "Scientist", "flat": 60, "building": null}}
    ]);
    let legacy_effects: Vec<PolicyEffect> = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(serde_json::to_value(&legacy_effects).unwrap(), legacy);
    let points = |amount, building: &str| {
        PolicyEffect::GreatPersonPointModifier(GreatPersonPointModifier {
            recipient: GreatPersonPointRecipient::PlayerPerOperatingBuildingFamily(building.into()),
            operation: Operation::Add(Value::GreatPersonPoints {
                class: Class::Scientist,
                amount,
            }),
        })
    };
    let cards = [
        ("base_points", legacy_effects),
        (
            "replacement_points",
            vec![
                points(200, "university_parent"),
                points(400, "university_sibling"),
                PolicyEffect::GreatPeoplePercent(50),
            ],
        ),
    ];
    for (key, effects) in cards {
        rules.policies.insert(
            key.into(),
            PolicyDef {
                effects,
                ..PolicyDef::default()
            },
        );
        for owner in [actor, recipient] {
            game.players
                .get_mut(owner)
                .unwrap()
                .policies
                .insert(key.into());
        }
    }
    for owner in [actor, recipient] {
        configuration_fixture::neutral_government(&mut rules, &mut game, owner, [0, 2, 0, 0]);
    }
    let scientist_points = |game: &Game, owner| {
        culture::great_people_points_per_turn(&rules, game, owner)[&Class::Scientist]
    };
    assert_eq!(scientist_points(&game, actor), 1290);
    assert_eq!(scientist_points(&game, recipient), 90);

    let campus = game.districts.get_mut(capital_campus).unwrap();
    campus.buildings.set_pillaged("university_child", true);
    assert_eq!(scientist_points(&game, actor), 840);
    let campus = game.districts.get_mut(capital_campus).unwrap();
    campus.buildings.set_pillaged("university_child", false);
    campus.pillaged = true;
    assert_eq!(scientist_points(&game, actor), 690);
    game.districts.get_mut(capital_campus).unwrap().pillaged = false;

    c6_sim::engine::transfer_city(&rules, &mut game, city, recipient).unwrap();
    assert_eq!(scientist_points(&game, actor), 690);
    assert_eq!(scientist_points(&game, recipient), 990);
}

#[test]
fn stock_building_policies_award_only_their_class_for_operating_families() {
    let (mut rules, mut game, city) = fixture();
    let actor = PlayerId(0);
    configuration_fixture::neutral_government(&mut rules, &mut game, actor, [0, 0, 0, 1]);
    let cases = [
        (
            "invention",
            DistrictKind::IndustrialZone,
            Class::Engineer,
            400,
            &[("workshop", 200)][..],
        ),
        (
            "frescoes",
            DistrictKind::TheaterSquare,
            Class::Artist,
            200,
            &[("art_museum", 200), ("archaeological_museum", 0)],
        ),
        (
            "nobel_prize",
            DistrictKind::Campus,
            Class::Scientist,
            0,
            &[
                ("madrasa", 200),
                ("navigation_school", 200),
                ("research_lab", 400),
            ],
        ),
        (
            "nobel_prize",
            DistrictKind::IndustrialZone,
            Class::Engineer,
            0,
            &[
                ("electronics_factory", 200),
                ("coal_power_plant", 400),
                ("oil_power_plant", 400),
                ("nuclear_power_plant", 400),
            ],
        ),
        (
            "symphonies",
            DistrictKind::TheaterSquare,
            Class::Musician,
            400,
            &[("film_studio", 400)],
        ),
    ];
    for (policy, district_kind, class, flat, buildings) in cases {
        for &(building, per_building) in buildings {
            let mut game = game.clone();
            let district = district(&game, city, district_kind);
            game.districts
                .get_mut(district)
                .unwrap()
                .buildings
                .install(building.into());
            let baseline = culture::great_people_points_per_turn(&rules, &game, actor);
            let owner = game.players.get_mut(actor).unwrap();
            owner
                .civics
                .extend(rules.policies[policy].requirements.civic.clone());
            owner.policies.insert(policy.into());
            let with_policy = culture::great_people_points_per_turn(&rules, &game, actor);
            for kind in Class::ALL {
                let expected = if kind == class {
                    flat + per_building
                } else {
                    0
                };
                assert_eq!(
                    with_policy[&kind] - baseline[&kind],
                    expected,
                    "{policy}, {building}, {kind:?}"
                );
            }

            game.districts
                .get_mut(district)
                .unwrap()
                .buildings
                .set_pillaged(building, true);
            let with_policy = culture::great_people_points_per_turn(&rules, &game, actor);
            game.players.get_mut(actor).unwrap().policies.clear();
            let baseline = culture::great_people_points_per_turn(&rules, &game, actor);
            assert_eq!(
                with_policy[&class] - baseline[&class],
                flat,
                "{policy}, {building}"
            );
        }
    }
}

#[test]
fn flat_policy_points_are_settled_to_their_class() {
    let (mut rules, mut game, _) = fixture();
    let actor = PlayerId(0);
    configuration_fixture::neutral_government(&mut rules, &mut game, actor, [0, 0, 0, 1]);
    culture::initialize_people_races(&mut game);
    let baseline = culture::great_people_points_per_turn(&rules, &game, actor);
    let player = game.players.get_mut(actor).unwrap();
    player.civics.insert("mysticism".into());
    player.policies.insert("revelation".into());

    let forecast = culture::great_people_points_per_turn(&rules, &game, actor);
    culture::on_player_turn(&rules, &mut game, actor);
    let player = game.players.get(actor).unwrap();
    for class in Class::ALL {
        let delta = if class == Class::Prophet { 200 } else { 0 };
        assert_eq!(forecast[&class], baseline[&class] + delta);
        assert_eq!(
            player
                .great_people_points
                .get(class.key())
                .copied()
                .unwrap_or_default(),
            forecast[&class]
        );
    }
}

#[test]
fn mausoleum_charge_grant_and_revocation_are_explicit_and_idempotent() {
    let (r, mut g, c) = fixture();
    let p = person(&mut g, "isidore_of_miletus", PlotId(65));
    g.world
        .wonders
        .insert("mausoleum_at_halicarnassus".into(), c);
    culture::refresh_people_charge_grants(&r, &mut g, PlayerId(0));
    assert_eq!(g.systems.culture.people[p as usize].charges, 3);
    assert_eq!(
        g.systems.culture.people[p as usize].charge_grants[&culture::ChargeGrantSource::Mausoleum],
        culture::ChargeGrantState::Active
    );
    culture::refresh_people_charge_grants(&r, &mut g, PlayerId(0));
    assert_eq!(g.systems.culture.people[p as usize].charges, 3);
    g.world.wonders.remove("mausoleum_at_halicarnassus");
    culture::reconcile_people(&r, &mut g);
    assert_eq!(g.systems.culture.people[p as usize].charges, 2);
    assert_eq!(
        g.systems.culture.people[p as usize].charge_grants[&culture::ChargeGrantSource::Mausoleum],
        culture::ChargeGrantState::Revoked
    );
    assert!(culture::validate_state(&g).is_empty());
    let _ = r;
}

#[test]
fn culture_options_use_observed_local_targets_and_work_locks() {
    use c6_sim::{action_space::Availability, engine};
    let (rules, mut game, city) = fixture();
    let theater = district(&game, city, DistrictKind::TheaterSquare);
    game.districts
        .get_mut(theater)
        .unwrap()
        .buildings
        .extend(["amphitheater".into(), "art_museum".into()]);
    let homer = person(&mut game, "homer", PlotId(65));
    let galileo = person(&mut game, "galileo_galilei", PlotId(65));
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .great_people_points
        .insert("writer".into(), 1_000_000);
    game.systems.culture.works.push(culture::Work {
        name: "Locked sculpture".into(),
        creator: "donatello".into(),
        kind: WorkKind::Art(culture::ArtKind::Sculpture),
        era: Era::Renaissance,
        origin: PlayerId(0),
        location: Slot {
            city,
            building: "art_museum".into(),
            index: 0,
        }
        .into(),
    });
    game.systems.culture.work_created_turn.insert(0, game.turn);
    let known = game
        .board
        .ids()
        .map(|id| (id, game.board.get(id).unwrap().clone()))
        .collect();
    game.players.get_mut(PlayerId(0)).unwrap().known_plots = known;
    let before = serde_json::to_value(&game).unwrap();
    let mut sim = engine::Simulator {
        rules: rules.into(),
        game,
    };
    let view = sim.player_view().unwrap();
    let allows = |order| view.allows(&stacking_command(order)).unwrap();
    for scope in view.culture_scopes() {
        for choice in view.culture_options(scope) {
            assert_eq!(
                view.culture_availability(&choice.command),
                Some(choice.availability.clone())
            );
            assert!(allows(choice.command.clone()));
            if choice.availability == Availability::Known {
                culture::validate(&sim.rules, &sim.game, PlayerId(0), &choice.command)
                    .unwrap_or_else(|e| panic!("{:?}: {e}", choice.command));
            }
        }
    }

    assert!(allows(Command::Recruit {
        class: Class::Writer,
        payment: culture::Payment::Points
    }));
    assert!(allows(Command::Pass {
        class: Class::Writer
    }));
    assert!(allows(Command::Activate {
        person: homer,
        target: Target::Slot(Slot {
            city,
            building: "amphitheater".into(),
            index: 0
        })
    }));
    assert!(allows(Command::Activate {
        person: galileo,
        target: Target::Plot(PlotId(65))
    }));
    assert!(!allows(Command::Activate {
        person: galileo,
        target: Target::Plot(PlotId(64))
    }));
    let move_work = Command::MoveWork {
        work: 0,
        to: Slot {
            city,
            building: "palace".into(),
            index: 0,
        },
    };
    assert!(!allows(move_work.clone()));
    assert_eq!(before, serde_json::to_value(&sim.game).unwrap());
    sim.game.turn += 10;
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&stacking_command(move_work))
            .unwrap()
    );
}

#[test]
fn culture_options_target_visible_city_state_district_without_private_buildings() {
    use c6_sim::action_space::Availability;
    let (rules, mut game, _) = fixture();
    let owner = PlayerId(3);
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot: PlotId(14),
        territory: [PlotId(14), PlotId(15)].into(),
        ..City::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(city);
    game.board.get_mut(PlotId(14)).unwrap().owner = Some(owner);
    game.board.get_mut(PlotId(14)).unwrap().city = Some(city);
    let harbor = game.districts.insert(District {
        city,
        kind: DistrictKind::Harbor,
        plot: PlotId(15),
        buildings: ["lighthouse".into()].into(),
        ..District::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(harbor);
    let plot = game.board.get_mut(PlotId(15)).unwrap();
    plot.owner = Some(owner);
    plot.terrain = Terrain::Coast;
    plot.district = Some(harbor);
    let perry = person(&mut game, "matthew_perry", PlotId(15));
    let known = game
        .board
        .ids()
        .map(|id| (id, game.board.get(id).unwrap().clone()))
        .collect();
    let player = game.players.get_mut(PlayerId(0)).unwrap();
    player.known_plots = known;
    player.met.insert(owner);
    let sim = c6_sim::Simulator {
        rules: rules.into(),
        game,
    };
    let view = sim.player_view().unwrap();
    assert!(view.known_player(owner).is_some());
    assert!(view.owned_district(harbor).is_none());
    let command = Command::Activate {
        person: perry,
        target: Target::District(harbor),
    };
    assert!(
        view.culture_options(culture::DecisionScope::Person(perry))
            .iter()
            .any(|choice| choice.availability == Availability::Known && choice.command == command)
    );
    culture::validate(&sim.rules, &sim.game, PlayerId(0), &command).unwrap();
}

#[test]
fn borrowed_transfer_uses_a_linked_prophets_unit_charge() {
    use c6_sim::engine::Simulator;

    let (rules, mut game, city) = fixture();
    let actor = game.active_player;
    let origin = game.cities.get(city).unwrap().plot;
    let city = add_stacking_city(&mut game, actor, PlotId(90));
    let unit = stacking_unit(&mut game, actor, "great_prophet", origin);
    let id = person(&mut game, "confucius", origin);
    let prophet = &mut game.systems.culture.people[id as usize];
    prophet.location = culture::PersonLocation::Unit(unit);
    prophet.charges = 0;
    remember_stacking_map(&mut game, actor);

    let sim = Simulator {
        rules: rules.into(),
        game,
    };
    let order = Command::TransferPerson { person: id, city };
    let command = stacking_command(order.clone());
    let view = sim.player_view().unwrap();
    assert!(view.action_space().unwrap().contains(&command));
    assert!(view.allows(&command).unwrap());
    assert!(
        view.culture_options(culture::DecisionScope::Person(id))
            .iter()
            .any(|choice| choice.command == order)
    );
    sim.validate(actor, &command).unwrap();
}

#[test]
fn hostile_entry_retreats_linked_prophet_and_mobile_person_without_capture() {
    let (rules, mut game, city) = fixture();
    let fallback_plot = PlotId(90);
    add_retreat_city(&mut game, PlayerId(0), fallback_plot);
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    let abstract_person = person(&mut game, "homer", PlotId(66));
    culture::move_person_to(
        &mut game,
        abstract_person,
        PlotId(66),
        c6_sim::MovementPoints::from_whole(4),
    );
    let prophet_person = person(&mut game, "confucius", PlotId(66));
    let prophet = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: "great_prophet".into(),
        plot: PlotId(66),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(400),
        charges: 1,
        ..Unit::default()
    });
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .push(prophet);
    let p = &mut game.systems.culture.people[prophet_person as usize];
    p.charges = 0;
    p.location = culture::PersonLocation::Unit(prophet);
    game.systems.culture.claimed.insert("confucius".into());
    let attacker = game.units.insert(Unit {
        owner: PlayerId(1),
        kind: "warrior".into(),
        plot: PlotId(67),
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(200),
        ..Unit::default()
    });
    game.players
        .get_mut(PlayerId(1))
        .unwrap()
        .units
        .push(attacker);
    assert!(
        c6_sim::tactics::validate(
            &rules,
            &game,
            PlayerId(1),
            &c6_sim::tactics::Command::CaptureCivilian {
                unit: attacker,
                target: prophet
            }
        )
        .is_err()
    );
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = false;
    assert!(
        culture::on_hostile_person_entry(&rules, &mut game, PlayerId(1), PlotId(66)).is_empty()
    );
    assert_eq!(
        culture::person_position(&game, abstract_person),
        Some((PlotId(66), c6_sim::MovementPoints::from_whole(4)))
    );
    game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
    let before = game.rng.clone();
    let events = culture::on_hostile_person_entry(&rules, &mut game, PlayerId(1), PlotId(66));
    assert_eq!(events.len(), 2);
    let destination = game.cities.get(city).unwrap().plot;
    assert_eq!(
        culture::person_position(&game, abstract_person),
        Some((destination, c6_sim::MovementPoints::ZERO))
    );
    assert_eq!(
        culture::person_position(&game, prophet_person),
        Some((destination, c6_sim::MovementPoints::ZERO))
    );
    assert_eq!(
        game.systems.culture.people[prophet_person as usize].location,
        culture::PersonLocation::Unit(prophet)
    );
    assert_eq!(game.units.get(prophet).unwrap().owner, PlayerId(0));
    assert_eq!(game.units.get(prophet).unwrap().charges, 1);
    assert!(game.systems.culture.claimed.contains("confucius"));
    let placements = serde_json::to_value(&game.units).unwrap();
    let standalone = &placements["person_plot_entries"][abstract_person.to_string()];
    let linked = &placements["plot_entries"][prophet.0.to_string()];
    assert_eq!(standalone["plot"], destination.0);
    assert_eq!(linked["plot"], destination.0);
    assert!(
        placements["person_plot_entries"]
            .get(prophet_person.to_string())
            .is_none()
    );
    assert_eq!(
        serde_json::to_value(before).unwrap(),
        serde_json::to_value(&game.rng).unwrap()
    );
    assert!(
        culture::on_hostile_person_entry(&rules, &mut game, PlayerId(1), PlotId(66)).is_empty()
    );
    game.players.get_mut(PlayerId(0)).unwrap().alive = false;
    culture::reconcile_people(&rules, &mut game);
    assert_eq!(
        game.systems.culture.people[abstract_person as usize].location,
        culture::PersonLocation::Retired
    );
    assert_eq!(
        game.systems.culture.people[prophet_person as usize].location,
        culture::PersonLocation::Retired
    );
    assert!(!game.units.contains(prophet));
    let placements = serde_json::to_value(&game.units).unwrap();
    assert!(placements.get("person_plot_entries").is_none());
}

#[test]
fn stock_land_move_retreats_naturalist_archaeologist_and_rock_band() {
    use c6_sim::{
        MovementPoints,
        engine::{Command as EngineCommand, Simulator},
    };

    let owner = PlayerId(0);
    let actor = PlayerId(1);
    let from = PlotId(67);
    let target = PlotId(66);
    let fallback = PlotId(90);
    for kind in ["naturalist", "archaeologist", "rock_band"] {
        let (rules, mut game, home) = fixture();
        game.active_player = actor;
        game.diplomacy.relation_mut(actor, owner).at_war = true;
        add_retreat_city(&mut game, owner, fallback);
        // A foreign resident blocks the nearer City Center.
        let center = game.cities.get(home).unwrap().plot;
        stacking_unit(&mut game, PlayerId(2), "builder", center);
        stacking_unit(&mut game, owner, "builder", fallback);
        let victim = stacking_unit(&mut game, owner, kind, target);
        if kind == "archaeologist" {
            let theater = district(&game, home, DistrictKind::TheaterSquare);
            game.districts
                .get_mut(theater)
                .unwrap()
                .buildings
                .install("archaeological_museum".into());
            game.systems
                .culture
                .archaeologist_museum
                .insert(victim, home);
            game.units.get_mut(victim).unwrap().charges = 3;
        }
        let attacker = stacking_unit(&mut game, actor, "warrior", from);
        game.units.get_mut(attacker).unwrap().attacks_remaining = 1;
        remember_stacking_map(&mut game, actor);
        let mut sim = Simulator {
            rules: rules.into(),
            game,
        };
        let before = sim.game.units.get(victim).unwrap().clone();
        let rng = sim.game.rng.clone();
        let command = EngineCommand::MoveUnit {
            unit: attacker,
            to: target,
        };
        assert!(
            sim.player_view().unwrap().allows(&command).unwrap(),
            "{kind}"
        );
        sim.execute(actor, command).unwrap();
        let retreated = sim.game.units.get(victim).unwrap();
        assert_eq!(
            (retreated.owner, retreated.plot, retreated.movement),
            (owner, fallback, MovementPoints::ZERO),
            "{kind}"
        );
        assert_eq!(retreated.charges, before.charges, "{kind}");
        assert_eq!(sim.game.units.get(attacker).unwrap().plot, target);
        assert_eq!(
            sim.game.systems.culture.archaeologist_museum.get(&victim),
            (kind == "archaeologist").then_some(&home)
        );
        assert_eq!(
            serde_json::to_value(rng).unwrap(),
            serde_json::to_value(&sim.game.rng).unwrap()
        );
    }
}

#[test]
fn stock_great_admiral_can_retreat_to_a_water_park() {
    let (rules, mut game, city) = fixture();
    let owner = PlayerId(0);
    let actor = PlayerId(1);
    let origin = PlotId(66);
    let park = PlotId(68);
    let center = game.cities.get(city).unwrap().plot;
    stacking_unit(&mut game, PlayerId(2), "scout", center);
    for plot in [origin, park] {
        game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
    }
    let id = game.districts.insert(District {
        city,
        kind: DistrictKind::WaterPark,
        plot: park,
        ..District::default()
    });
    let state = game.cities.get_mut(city).unwrap();
    state.districts.push(id);
    state.territory.insert(park);
    let tile = game.board.get_mut(park).unwrap();
    tile.owner = Some(owner);
    tile.district = Some(id);
    let admiral = person(&mut game, "artemisia", origin);
    game.diplomacy.relation_mut(owner, actor).at_war = true;

    assert_eq!(
        culture::on_hostile_person_entry(&rules, &mut game, actor, origin).len(),
        1
    );
    assert_eq!(
        culture::person_position(&game, admiral),
        Some((park, c6_sim::MovementPoints::ZERO))
    );
    assert!(!game.systems.culture.people[admiral as usize].embarked(&game));
}

#[test]
fn prophet_without_a_city_is_removed_and_recruited_history_survives() {
    for linked in [false, true] {
        let (rules, mut game, _) = fixture();
        game.cities = Store::new();
        game.districts = Store::new();
        game.board.cliff_edges.clear();
        for (_, player) in game.players.iter_mut() {
            player.known_cliff_edges.clear();
        }
        for plot in &mut game.board.plots {
            plot.city = None;
            plot.district = None;
            plot.owner = None;
        }
        for (_, p) in game.players.iter_mut() {
            p.cities.clear();
            p.capital = None;
        }
        game.diplomacy.relation_mut(PlayerId(0), PlayerId(1)).at_war = true;
        let prophet = game.units.insert(Unit {
            owner: PlayerId(0),
            kind: "great_prophet".into(),
            plot: PlotId(66),
            hp: 100,
            charges: 1,
            movement: c6_sim::MovementPoints::from_whole(400),
            ..Unit::default()
        });
        let settler = game.units.insert(Unit {
            owner: PlayerId(0),
            kind: "settler".into(),
            plot: PlotId(67),
            hp: 100,
            ..Unit::default()
        });
        game.players
            .get_mut(PlayerId(0))
            .unwrap()
            .units
            .extend([prophet, settler]);
        let record = if linked {
            let index = person(&mut game, "confucius", PlotId(66));
            let p = &mut game.systems.culture.people[index as usize];
            p.location = culture::PersonLocation::Unit(prophet);
            p.charges = 0;
            game.systems.culture.claimed.insert("confucius".into());
            Some(index)
        } else {
            None
        };
        let before = game.rng.clone();
        assert_eq!(
            culture::on_hostile_person_entry(&rules, &mut game, PlayerId(1), PlotId(66)).len(),
            1
        );
        assert!(!game.units.contains(prophet));
        assert!(
            !game
                .players
                .get(PlayerId(0))
                .unwrap()
                .units
                .contains(&prophet)
        );
        assert!(game.units.contains(settler));
        if let Some(index) = record {
            assert_eq!(
                game.systems.culture.people[index as usize].location,
                culture::PersonLocation::Retired
            );
            assert!(game.systems.culture.claimed.contains("confucius"));
        }
        assert_eq!(
            serde_json::to_value(before).unwrap(),
            serde_json::to_value(&game.rng).unwrap()
        );
    }
}

#[test]
fn giant_death_robots_reject_commanders_and_unit_effect_merge_selects_whole_xp_source() {
    let (rules, mut game, _) = fixture();
    person(&mut game, "douglas_macarthur", PlotId(65));
    let robot = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: "giant_death_robot".into(),
        plot: PlotId(65),
        hp: 100,
        ..Unit::default()
    });
    let armor = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: "modern_armor".into(),
        plot: PlotId(65),
        hp: 100,
        ..Unit::default()
    });
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .extend([robot, armor]);
    assert_eq!(culture::military_aura(&rules, &game, armor), (5, 1));
    assert_eq!(culture::military_aura(&rules, &game, robot), (0, 0));
    let sudirman = person(&mut game, "sudirman", PlotId(65));
    assert!(
        culture::validate(
            &rules,
            &game,
            PlayerId(0),
            &Command::Activate {
                person: sudirman,
                target: Target::Unit(robot)
            }
        )
        .is_err()
    );
    let source = game.units.insert(Unit {
        owner: PlayerId(0),
        kind: "modern_armor".into(),
        plot: PlotId(66),
        hp: 100,
        ..Unit::default()
    });
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .push(source);
    let effects = &mut game.systems.culture.people_effects;
    effects.unit_movement.extend([(armor, 1), (source, 2)]);
    effects
        .unit_experience_percent
        .extend([(armor, 100), (source, 25)]);
    culture::merge_unit_effects(&mut game, armor, source, false);
    let effects = &game.systems.culture.people_effects;
    assert_eq!(effects.unit_movement.get(&armor), Some(&2));
    assert_eq!(effects.unit_experience_percent.get(&armor), Some(&100));
    assert!(!effects.unit_movement.contains_key(&source));
    assert!(!effects.unit_experience_percent.contains_key(&source));
    // A selected source with a stronger civilization bonus can have no GP XP bonus.
    culture::merge_unit_effects(&mut game, armor, source, true);
    assert!(
        !game
            .systems
            .culture
            .people_effects
            .unit_experience_percent
            .contains_key(&armor)
    );
    game.systems
        .culture
        .people_effects
        .unit_movement
        .insert(source, 1);
    game.systems
        .culture
        .people_effects
        .unit_experience_percent
        .insert(source, 50);
    game.units.remove(source);
    game.players
        .get_mut(PlayerId(0))
        .unwrap()
        .units
        .retain(|&id| id != source);
    culture::reconcile_people(&rules, &mut game);
    assert!(
        !game
            .systems
            .culture
            .people_effects
            .unit_movement
            .contains_key(&source)
    );
    assert!(
        !game
            .systems
            .culture
            .people_effects
            .unit_experience_percent
            .contains_key(&source)
    );
    assert_eq!(
        game.systems
            .culture
            .people_effects
            .unit_movement
            .get(&armor),
        Some(&2)
    );
}

fn complete_great_people_project(rules: &Ruleset, game: &mut Game, city: CityId, key: &str) {
    let order = Production::Project(key.into());
    let cost = c6_sim::query::production_cost_in_city(rules, game, city, &order).unwrap();
    c6_sim::production::select(rules, game, city, order).unwrap();
    c6_sim::production::add(rules, game, city, cost).unwrap();
    assert!(c6_sim::engine::complete_city_production(
        rules,
        game,
        city,
        &mut vec![],
    ));
}

#[test]
fn unneeded_prophet_earnings_convert_during_the_next_faith_settlement() {
    use c6_sim::{
        engine::{Command as EngineCommand, Simulator},
        environment::{self, Age, Dedication},
        government::GovernmentPhase,
        systems::SystemCommand,
    };

    let (rules, mut game, city) = fixture();
    let actor = PlayerId(0);
    let player = game.players.get_mut(actor).unwrap();
    player.civilization = "brazil".into();
    player.leader = "pedro_ii".into();
    player.technologies.insert("astrology".into());
    let start_faith = player.faith.hundredths();
    let key = "holy_site_prayers";
    let prayer_points = 1_000;
    let holy_site_points =
        culture::great_people_points_per_turn(&rules, &game, actor)[&Class::Prophet];
    let recruit = Command::Recruit {
        class: Class::Prophet,
        payment: culture::Payment::Points,
    };

    assert!(culture::validate(&rules, &game, actor, &recruit).is_err());
    culture::on_player_turn(&rules, &mut game, actor);
    complete_great_people_project(&rules, &mut game, city, key);
    let player = game.players.get_mut(actor).unwrap();
    assert_eq!(player.faith.hundredths(), start_faith);
    assert_eq!(
        player.great_people_points["prophet"],
        holy_site_points + prayer_points
    );

    let candidate = culture::candidate(&game, Class::Prophet).unwrap();
    let cost = culture::recruitment_cost(&game, actor, candidate);
    game.players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert("prophet".into(), cost + 137);
    let mut sim = Simulator {
        rules: std::sync::Arc::new(rules),
        game,
    };
    sim.execute(
        actor,
        EngineCommand::System(SystemCommand::Culture(recruit)),
    )
    .unwrap();
    assert!(culture::candidate(&sim.game, Class::Prophet).is_some());
    let player = sim.game.players.get(actor).unwrap();
    let banked = 137 + cost / 5;
    assert_eq!(player.great_people_points["prophet"], banked);
    assert_eq!(player.faith.hundredths(), start_faith);

    let era = sim.game.systems.environment.eras.entry(actor).or_default();
    era.age = Age::Golden;
    era.dedications.insert(Dedication::Exodus);
    sim.game = serde_json::from_str(&serde_json::to_string(&sim.game).unwrap()).unwrap();
    culture::on_player_turn(&sim.rules, &mut sim.game, actor);
    assert_eq!(
        sim.game.players.get(actor).unwrap().faith.hundredths(),
        start_faith + holy_site_points + prayer_points
    );
    environment::on_player_turn(&sim.rules, &mut sim.game, actor);
    complete_great_people_project(&sim.rules, &mut sim.game, city, key);
    let player = sim.game.players.get_mut(actor).unwrap();
    let first_conversion = start_faith + holy_site_points + prayer_points + 400;
    let new_earnings = holy_site_points + prayer_points;
    assert_eq!(player.faith.hundredths(), first_conversion);
    assert_eq!(player.great_people_points["prophet"], banked + new_earnings);

    player.government_phase = GovernmentPhase::Anarchy {
        remaining_owner_settlements: 1,
    };
    culture::on_player_turn(&sim.rules, &mut sim.game, actor);
    complete_great_people_project(&sim.rules, &mut sim.game, city, key);
    let player = sim.game.players.get_mut(actor).unwrap();
    let anarchy_earnings = holy_site_points + prayer_points;
    assert_eq!(player.faith.hundredths(), first_conversion);
    assert_eq!(
        player.great_people_points["prophet"],
        banked + new_earnings + anarchy_earnings
    );

    player.government_phase = GovernmentPhase::Stable;
    culture::on_player_turn(&sim.rules, &mut sim.game, actor);
    assert_eq!(
        sim.game.players.get(actor).unwrap().faith.hundredths(),
        first_conversion + anarchy_earnings
    );
}

#[test]
fn great_person_awards_score_actual_points_even_after_the_race_is_exhausted() {
    use c6_sim::congress::{ScoredCompetition, ScoredKind};

    let (rules, mut game, city) = fixture();
    let actor = PlayerId(0);
    let key = "campus_research_grants";
    for (_, district) in game.districts.iter_mut() {
        district.pillaged = !matches!(
            district.kind,
            DistrictKind::CityCenter | DistrictKind::Campus
        );
    }
    culture::initialize_people_races(&mut game);
    let candidate = culture::candidate(&game, Class::Scientist).unwrap();
    let cost = culture::recruitment_cost(&game, actor, candidate);
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.insert("writing".into());
    player.great_people_points.insert("scientist".into(), cost);
    let pass = Command::Pass {
        class: Class::Scientist,
    };
    culture::validate(&rules, &game, actor, &pass).unwrap();
    culture::apply(&rules, &mut game, actor, pass);
    game.world.era = Era::Future;
    assert_eq!(
        culture::candidate(&game, Class::Scientist).unwrap().id,
        candidate.id
    );

    let player = game.players.get_mut(actor).unwrap();
    player
        .great_people_points
        .insert("scientist".into(), i32::MAX - 37);
    let start_faith = player.faith.hundredths();
    game.systems.congress.scored.push(ScoredCompetition {
        kind: ScoredKind::WorldsFair,
        opened: game.turn,
        deadline: game.turn + 30,
        members: vec![actor],
        scores: [(actor, 0)].into(),
        last_scored_turn: game.turn,
        resolved: false,
    });
    complete_great_people_project(&rules, &mut game, city, key);
    let player = game.players.get(actor).unwrap();
    assert_eq!(player.great_people_points["scientist"], i32::MAX);
    assert_eq!(player.faith.hundredths(), start_faith);
    assert_eq!(game.systems.congress.scored[0].scores[&actor], 370);

    game.systems.culture.claimed.insert(candidate.id.clone());
    assert!(culture::candidate(&game, Class::Scientist).is_none());
    game.players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert("scientist".into(), 0);
    let converted_income =
        culture::great_people_points_per_turn(&rules, &game, actor)[&Class::Scientist];
    culture::on_player_turn(&rules, &mut game, actor);
    complete_great_people_project(&rules, &mut game, city, key);
    let player = game.players.get(actor).unwrap();
    assert_eq!(
        player.great_people_points["scientist"],
        converted_income + 1_000
    );
    assert_eq!(player.faith.hundredths(), start_faith + 1_000);
    assert_eq!(
        game.systems.congress.scored[0].scores[&actor],
        370 + i64::from(converted_income + 1_000) * 10
    );

    culture::on_player_turn(&rules, &mut game, actor);
    let player = game.players.get(actor).unwrap();
    assert_eq!(
        player.faith.hundredths(),
        start_faith + 2_000 + converted_income
    );
}

#[test]
fn congress_can_block_recurring_and_project_points_for_a_class() {
    use c6_sim::congress::{Enactment, Resolution, Side, Target};

    let (mut rules, mut game, city) = fixture();
    let actor = PlayerId(0);
    let class = Class::Scientist;
    let key = "campus_research_grants";
    let player = game.players.get_mut(actor).unwrap();
    player.technologies.insert("writing".into());
    let government = rules
        .governments
        .get_mut(player.government.as_str())
        .unwrap();
    government.abilities.great_people_percent = 15;
    let faith = player.faith.hundredths();
    assert!(culture::great_people_points_per_turn(&rules, &game, actor)[&class] > 0);
    game.systems.congress.active.push(Enactment {
        resolution: Resolution::Patronage,
        side: Side::B,
        target: Target::GreatPersonClass(class.key().into()),
        expires: game.turn + 1,
    });

    assert_eq!(
        culture::great_people_points_per_turn(&rules, &game, actor)[&class],
        0
    );
    culture::on_player_turn(&rules, &mut game, actor);
    complete_great_people_project(&rules, &mut game, city, key);
    let player = game.players.get(actor).unwrap();
    assert_eq!(player.great_people_points.get(class.key()), None);
    assert_eq!(player.faith.hundredths(), faith);
}

#[test]
fn temporary_prophet_deployment_block_still_earns_points() {
    let (rules, mut game, city) = fixture();
    let actor = PlayerId(0);
    let center = game.cities.get(city).unwrap().plot;
    for plot in game.board.neighbors(center) {
        game.board.get_mut(plot).unwrap().owner = Some(PlayerId(1));
    }
    let unit = game.units.insert(Unit {
        owner: actor,
        plot: center,
        kind: "builder".into(),
        ..Unit::default()
    });
    let candidate = culture::candidate(&game, Class::Prophet).unwrap();
    let cost = culture::recruitment_cost(&game, actor, candidate);
    let player = game.players.get_mut(actor).unwrap();
    player.units.push(unit);
    player.great_people_points.insert("prophet".into(), cost);
    let starting_faith = player.faith.hundredths();
    let recurring = culture::great_people_points_per_turn(&rules, &game, actor)[&Class::Prophet];
    let recruit = Command::Recruit {
        class: Class::Prophet,
        payment: culture::Payment::Points,
    };
    assert!(culture::validate(&rules, &game, actor, &recruit).is_err());
    assert!(c6_sim::query::deployment_plot(&rules, &game, city, "great_prophet").is_none());
    culture::on_player_turn(&rules, &mut game, actor);
    let player = game.players.get(actor).unwrap();
    assert_eq!(player.faith.hundredths(), starting_faith);
    assert_eq!(player.great_people_points["prophet"], cost + recurring);
}
