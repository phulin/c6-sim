use c6_sim::model::DistrictKind;
use c6_sim::{
    content::stock_ruleset,
    culture::{self, Class, Command as CultureCommand, Payment, Slot, Target},
    diplomacy::{self as d, Command, DefectionKind},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
const E: PlayerId = PlayerId(0);
const FOREIGN: PlayerId = PlayerId(1);
const RIVAL: PlayerId = PlayerId(2);
fn fixture(civilization: &str) -> (Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    // Fixed public-rule synthetic cities; retain generated units for live actors.
    for (id, p) in game.players.iter_mut() {
        if p.kind != PlayerKind::Major {
            continue;
        }
        p.civilization = "rome".into();
        p.leader = "trajan".into();
        p.met
            .extend([E, FOREIGN, RIVAL].into_iter().filter(|&other| other != id));
    }
    let p = game.players.get_mut(E).unwrap();
    p.civilization = civilization.into();
    p.leader = "eleanor".into();
    (rules, game)
}
fn free_cities(game: &Game) -> PlayerId {
    game.players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0
}

fn assert_empty_free_cities(game: &Game, free: PlayerId) {
    let mut factions = game
        .players
        .iter()
        .filter(|(_, player)| player.kind == PlayerKind::FreeCities);
    let (id, faction) = factions.next().unwrap();
    assert_eq!(id, free);
    assert!(faction.alive);
    assert!(faction.cities.is_empty());
    assert!(faction.units.is_empty());
    assert!(factions.next().is_none());
}

fn city(game: &mut Game, owner: PlayerId, plot: u32, population: u32) -> CityId {
    let plot = PlotId(plot);
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population,
        loyalty: 100,
        territory: [plot].into(),
        hp: 200,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().cities.push(city);
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.city = Some(city);
    let district = game.districts.insert(District {
        city,
        kind: DistrictKind::TheaterSquare,
        plot,
        buildings: ["amphitheater".into()].into(),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(district);
    city
}
fn create_work(rules: &Ruleset, game: &mut Game, city: CityId) {
    game.players.get_mut(E).unwrap().capital = Some(city);
    let writer = culture::candidate(game, Class::Writer).expect("an active Great Writer race");
    let cost = culture::recruitment_cost(game, E, writer);
    game.players
        .get_mut(E)
        .unwrap()
        .great_people_points
        .insert_class(Class::Writer, cost);
    for command in [
        CultureCommand::Recruit {
            class: Class::Writer,
            payment: Payment::Points,
        },
        CultureCommand::Activate {
            person: 0,
            target: Target::Slot(Slot {
                city,
                building: "amphitheater".into(),
                index: 0,
            }),
        },
    ] {
        culture::validate(rules, game, E, &command)
            .unwrap_or_else(|error| panic!("{command:?}: {error}"));
        culture::apply(rules, game, E, command);
    }
}
fn respond(rules: &Ruleset, game: &mut Game, accept: bool, city: CityId) {
    let command = Command::RespondDefection { city, accept };
    d::validate(rules, game, E, &command).unwrap();
    d::apply(rules, game, E, command);
}
fn accession_fixture() -> (Ruleset, Game, CityId, CityId) {
    let (rules, mut game) = fixture("france");
    let source = city(&mut game, E, 0, 30);
    let target = city(&mut game, FOREIGN, 1, 1);
    game.cities.get_mut(target).unwrap().loyalty = 1;
    (rules, game, source, target)
}

fn placement_fixture(extra_territory: &[u32]) -> (Ruleset, Game, CityId) {
    let (rules, mut game) = fixture("france");
    game.board = c6_sim::hex::Board::new(16, 5, false, Plot::default());
    game.world = Default::default();
    game.units = Default::default();
    for (_, player) in game.players.iter_mut() {
        player.units.clear();
    }
    game.players
        .get_mut(E)
        .unwrap()
        .civics
        .insert("early_empire".into());
    city(&mut game, E, 1, 30);
    let target = city(&mut game, FOREIGN, 5, 1);
    let state = game.cities.get_mut(target).unwrap();
    state.loyalty = 1;
    for &index in extra_territory {
        let plot = PlotId(index);
        state.territory.insert(plot);
        game.board.get_mut(plot).unwrap().owner = Some(FOREIGN);
    }
    (rules, game, target)
}

fn placement_unit(game: &mut Game, owner: PlayerId, plot: u32, kind: &str) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        kind: kind.into(),
        plot: PlotId(plot),
        hp: 100,
        movement: c6_sim::MovementPoints::from_quarters(5),
        attacks_remaining: 1,
        ..Unit::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}

#[test]
fn free_city_flip_uses_the_new_owners_borders_and_preserves_ordinary_exemptions() {
    let (rules, mut game, target) = placement_fixture(&[6, 7, 8, 9, 10]);
    game.systems.npc.villages.clear();
    game.players.get_mut(E).unwrap().leader = "trajan".into();
    let other_city = city(&mut game, E, 13, 1);
    game.cities
        .get_mut(other_city)
        .unwrap()
        .territory
        .insert(PlotId(14));
    game.board.get_mut(PlotId(14)).unwrap().owner = Some(E);
    d::settle_city_loyalty(&rules, &mut game, target);
    let free = game.cities.get(target).unwrap().owner;
    assert_eq!(game.players.get(free).unwrap().kind, PlayerKind::FreeCities);
    let defenders = game.players.get(free).unwrap().units.clone();
    assert_eq!(defenders.len(), 2);
    // The rebels have moved into the City Center and its territory before accession.
    game.units.get_mut(defenders[0]).unwrap().plot = PlotId(5);
    game.units.get_mut(defenders[1]).unwrap().plot = PlotId(6);
    let missionary = placement_unit(&mut game, RIVAL, 7, "missionary");
    let visitor = placement_unit(&mut game, RIVAL, 8, "warrior");
    let visitor_before = game.units.get(visitor).unwrap().clone();
    let mut rng = game.rng.clone();
    // The receiving major has four eligible adjacent plots on the edge.
    for _ in 0..2 {
        rng.gameplay.next_u64();
    }
    let recipient = placement_unit(&mut game, E, 9, "warrior");
    let trader = placement_unit(&mut game, RIVAL, 10, "trader");
    let outside = placement_unit(&mut game, RIVAL, 14, "warrior");
    game.cities.get_mut(target).unwrap().loyalty = 0;
    let events = d::settle_city_loyalty(&rules, &mut game, target);
    assert_eq!(
        game.systems.diplomacy.defections[&target].kind,
        DefectionKind::FreeCity
    );
    assert_eq!(game.cities.get(target).unwrap().owner, E);
    d::apply_checked(
        &rules,
        &mut game,
        E,
        Command::RespondDefection {
            city: target,
            accept: true,
        },
    )
    .unwrap();

    assert_eq!(game.cities.get(target).unwrap().owner, E);
    assert!(defenders.iter().all(|&unit| !game.units.contains(unit)));
    assert_eq!(game.units.get(missionary).unwrap().plot, PlotId(7));
    assert_eq!(game.units.get(recipient).unwrap().plot, PlotId(9));
    assert_eq!(game.units.get(outside).unwrap().plot, PlotId(14));
    assert_eq!(game.units.get(trader).unwrap().plot, PlotId(10));
    let relocated = game.units.get(visitor).unwrap();
    assert!(game.board.get(relocated.plot).unwrap().owner.is_none());
    assert_eq!(game.board.distance(relocated.plot, PlotId(8)), Some(1));
    assert_eq!(relocated.movement, visitor_before.movement);
    assert_eq!(
        relocated.attacks_remaining,
        visitor_before.attacks_remaining
    );
    assert_eq!(relocated.hp, visitor_before.hp);
    assert_eq!(
        events
            .iter()
            .filter(|&event| event == "A unit was expelled after a Loyalty flip")
            .count(),
        1
    );
    assert_eq!(game.rng, rng);
}

#[test]
fn court_of_love_flip_clears_foreign_fortifications_and_keeps_legal_visitors() {
    let (rules, mut game, target) = placement_fixture(&[6, 7, 8]);
    let encampment = game.districts.insert(District {
        city: target,
        kind: DistrictKind::Encampment,
        plot: PlotId(6),
        fortification: Some(Default::default()),
        ..Default::default()
    });
    game.cities
        .get_mut(target)
        .unwrap()
        .districts
        .push(encampment);
    game.board.get_mut(PlotId(6)).unwrap().district = Some(encampment);
    game.diplomacy.relation_mut(E, FOREIGN).at_war = true;
    game.systems.diplomacy.treaties.push(d::Treaty {
        agreement: 0,
        from: E,
        to: RIVAL,
        terms: d::Terms {
            open_borders: true,
            ..Default::default()
        },
        until: game.turn + 10,
    });
    let center = placement_unit(&mut game, FOREIGN, 5, "warrior");
    let garrison = placement_unit(&mut game, FOREIGN, 6, "warrior");
    let open_borders_visitor = placement_unit(&mut game, RIVAL, 7, "warrior");
    let wartime_visitor = placement_unit(&mut game, FOREIGN, 8, "warrior");
    d::settle_city_loyalty(&rules, &mut game, target);
    assert_eq!(
        game.systems.diplomacy.defections[&target].kind,
        DefectionKind::CourtOfLove
    );

    let mut declined = game.clone();
    respond(&rules, &mut declined, false, target);
    assert_eq!(declined.units.get(center).unwrap().plot, PlotId(4));
    assert_ne!(declined.units.get(garrison).unwrap().plot, PlotId(6));
    let free = declined.cities.get(target).unwrap().owner;
    assert_eq!(
        declined.players.get(free).unwrap().kind,
        PlayerKind::FreeCities
    );

    respond(&rules, &mut game, true, target);
    assert_eq!(game.cities.get(target).unwrap().owner, E);
    assert_eq!(game.units.get(center).unwrap().plot, PlotId(4));
    assert_ne!(game.units.get(garrison).unwrap().plot, PlotId(6));
    assert_eq!(
        game.units.get(open_borders_visitor).unwrap().plot,
        PlotId(7)
    );
    assert_eq!(game.units.get(wartime_visitor).unwrap().plot, PlotId(8));
    assert!(c6_sim::systems::is_at_war(&game, E, FOREIGN));
}

#[test]
fn actual_work_creation_move_distance_and_settlement_for_both_civilizations() {
    for civilization in ["england", "france"] {
        let (rules, mut game) = fixture(civilization);
        let near = city(&mut game, E, 9, 2);
        let far = city(&mut game, E, 10, 2);
        let target = city(&mut game, FOREIGN, 0, 30);
        assert_eq!(game.board.distance(PlotId(0), PlotId(9)), Some(9));
        create_work(&rules, &mut game, near);
        assert_eq!(d::loyalty_breakdown(&rules, &game, target).great_works, -1);
        game.cities.get_mut(target).unwrap().loyalty = 50;
        let delta = d::loyalty_change(&rules, &game, target)
            + c6_sim::civilization::traits::city_loyalty(&rules, &game, target);
        let rng = game.rng.clone();
        d::settle_city_loyalty(&rules, &mut game, target);
        assert_eq!(
            game.cities.get(target).unwrap().loyalty,
            (50 + delta).clamp(0, 100)
        );
        assert_eq!(game.rng, rng);
        let command = CultureCommand::MoveWork {
            work: 0,
            to: Slot {
                city: far,
                building: "amphitheater".into(),
                index: 0,
            },
        };
        culture::validate(&rules, &game, E, &command).unwrap();
        culture::apply(&rules, &mut game, E, command);
        assert_eq!(d::loyalty_breakdown(&rules, &game, target).great_works, 0);
        c6_sim::engine::transfer_city(&rules, &mut game, far, FOREIGN).unwrap();
        assert_eq!(d::loyalty_breakdown(&rules, &game, target).great_works, 0);
        c6_sim::engine::transfer_city(&rules, &mut game, far, E).unwrap();
        let command = CultureCommand::MoveWork {
            work: 0,
            to: Slot {
                city: near,
                building: "amphitheater".into(),
                index: 0,
            },
        };
        culture::validate(&rules, &game, E, &command).unwrap();
        culture::apply(&rules, &mut game, E, command);
        assert_eq!(d::loyalty_breakdown(&rules, &game, target).great_works, -1);
        c6_sim::engine::transfer_city(&rules, &mut game, near, FOREIGN).unwrap();
        assert_eq!(d::loyalty_breakdown(&rules, &game, target).great_works, 0);
        c6_sim::engine::transfer_city(&rules, &mut game, near, E).unwrap();
        assert_eq!(d::loyalty_breakdown(&rules, &game, target).great_works, -1);
        culture::on_city_removed(&mut game, near);
        // The authoritative lifecycle hook destroys hosted works on razing.
        assert!(game.systems.culture.destroyed_works.contains(&0));
        assert_eq!(d::loyalty_breakdown(&rules, &game, target).great_works, 0);
    }
}
#[test]
fn direct_accession_requires_external_response_and_survives_snapshot() {
    let (rules, mut game, _, target) = accession_fixture();
    let free = free_cities(&game);
    game.systems.npc.villages.clear();
    let mut rng = game.rng.clone();
    // The adjacent City Center blocks one of the four valid plots on the edge.
    for _ in 0..3 {
        rng.gameplay.next_u64();
    }
    let before = serde_json::to_string(&game).unwrap();
    d::settle_city_loyalty(&rules, &mut game, target);
    let mut replay: Game = serde_json::from_str(&before).unwrap();
    d::settle_city_loyalty(&rules, &mut replay, target);
    assert_eq!(
        serde_json::to_value(&game).unwrap(),
        serde_json::to_value(&replay).unwrap()
    );
    assert_eq!(game.cities.get(target).unwrap().owner, E);
    let intent = game.systems.diplomacy.defections[&target];
    assert_eq!(intent.previous_owner, FOREIGN);
    assert_eq!(intent.kind, DefectionKind::CourtOfLove);
    assert_empty_free_cities(&game, free);
    let mut game: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    d::validate_state(&rules, &game).unwrap();
    d::settle_city_loyalty(&rules, &mut game, target); // held at the decision boundary
    assert_eq!(game.cities.get(target).unwrap().loyalty, 100);
    let mut sim = c6_sim::Simulator {
        rules: std::sync::Arc::new(rules.clone()),
        game: game.clone(),
    };
    sim.game.active_player = E;
    let view = sim.player_view().unwrap();
    assert!(view.defection_options(target).is_some());
    assert!(
        view.obligations()
            .contains(&c6_sim::engine::Obligation::Defection(target))
    );
    sim.game.active_player = FOREIGN;
    assert!(
        sim.player_view()
            .unwrap()
            .defection_options(target)
            .is_none()
    );
    let old_gold = game.players.get(E).unwrap().gold.cents();
    let old_grievances = game.systems.diplomacy.grievances.len();
    respond(&rules, &mut game, true, target);
    assert_eq!(game.cities.get(target).unwrap().owner, E);
    assert_eq!(game.cities.get(target).unwrap().loyalty, 100);
    assert!(!game.cities.get(target).unwrap().occupied);
    assert_eq!(game.players.get(E).unwrap().gold.cents(), old_gold);
    assert_eq!(game.systems.diplomacy.grievances.len(), old_grievances);
    assert!(
        !game
            .systems
            .diplomacy
            .free_city_pressure_units
            .contains_key(&target)
    );
    assert_eq!(game.rng, rng);
    assert!(
        d::validate(
            &rules,
            &game,
            E,
            &Command::RespondDefection {
                city: target,
                accept: true
            }
        )
        .is_err()
    );
}
#[test]
fn decline_transfers_to_free_cities_and_blocks_repeat_offer() {
    let (rules, mut game, _, target) = accession_fixture();
    let free = free_cities(&game);
    d::settle_city_loyalty(&rules, &mut game, target);
    respond(&rules, &mut game, false, target);
    assert_eq!(game.cities.get(target).unwrap().owner, free);
    assert_eq!(game.cities.get(target).unwrap().loyalty, 100);
    assert!(game.systems.diplomacy.defection_rejections[&target].contains(&E));
    game.cities.get_mut(target).unwrap().loyalty = 0;
    d::settle_city_loyalty(&rules, &mut game, target);
    assert!(!game.systems.diplomacy.defections.contains_key(&target));
}
#[test]
fn free_city_disposition_preserves_other_pressure_when_refused() {
    let (rules, mut game, _, target) = accession_fixture();
    // Author a roster with several factions to exercise the living-faction preference.
    let inactive = free_cities(&game);
    game.players.get_mut(inactive).unwrap().alive = false;
    let mut add_faction = || {
        game.players.insert(Player {
            kind: PlayerKind::FreeCities,
            alive: true,
            ..Default::default()
        })
    };
    let first_living = add_faction();
    let previous_owner = add_faction();
    c6_sim::engine::transfer_city(&rules, &mut game, target, previous_owner).unwrap();
    game.cities.get_mut(target).unwrap().set_loyalty(0);
    game.systems
        .diplomacy
        .free_city_pressure_units
        .insert(target, [(E, 100), (RIVAL, 60)].into());
    game.systems
        .diplomacy
        .defection_rejections
        .insert(target, [FOREIGN].into());

    d::settle_city_loyalty(&rules, &mut game, target);
    assert_eq!(game.cities.get(target).unwrap().owner, E);
    assert_eq!(game.cities.get(target).unwrap().loyalty, 100);
    assert_eq!(
        game.systems.diplomacy.defections[&target],
        d::DefectionIntent {
            recipient: E,
            previous_owner,
            kind: DefectionKind::FreeCity,
        }
    );
    let pressure = &game.systems.diplomacy.free_city_pressure_units[&target];
    assert!(pressure[&E] > 100);
    assert_eq!(pressure[&RIVAL], 60);
    assert_eq!(
        game.systems.diplomacy.defection_rejections[&target],
        [FOREIGN].into()
    );
    d::validate_state(&rules, &game).unwrap();

    let mut kept = game.clone();
    respond(&rules, &mut kept, true, target);
    assert!(
        !kept
            .systems
            .diplomacy
            .free_city_pressure_units
            .contains_key(&target)
    );
    assert!(
        !kept
            .systems
            .diplomacy
            .defection_rejections
            .contains_key(&target)
    );
    assert!(!kept.systems.diplomacy.defections.contains_key(&target));
    assert_eq!(kept.cities.get(target).unwrap().owner, E);

    respond(&rules, &mut game, false, target);
    assert_eq!(game.cities.get(target).unwrap().owner, first_living);
    assert_eq!(game.cities.get(target).unwrap().loyalty, 100);
    assert!(!game.players.get(inactive).unwrap().alive);
    assert!(!game.systems.diplomacy.defections.contains_key(&target));
    assert_eq!(
        game.systems.diplomacy.free_city_pressure_units[&target],
        [(E, 0), (RIVAL, 60)].into()
    );
    assert_eq!(
        game.systems.diplomacy.defection_rejections[&target],
        [FOREIGN, E].into()
    );
    d::validate_state(&rules, &game).unwrap();
}
#[test]
fn rival_strongest_tie_and_city_state_profile() {
    for rival_population in [30, 40] {
        let (rules, mut game, _, target) = accession_fixture();
        city(&mut game, RIVAL, 2, rival_population);
        // Source0 and source2 are equidistant from target1.
        assert_eq!(
            game.board.distance(PlotId(0), PlotId(1)),
            game.board.distance(PlotId(2), PlotId(1))
        );
        d::settle_city_loyalty(&rules, &mut game, target);
        assert!(!game.systems.diplomacy.defections.contains_key(&target));
        assert_eq!(
            game.players
                .get(game.cities.get(target).unwrap().owner)
                .unwrap()
                .kind,
            PlayerKind::FreeCities
        );
    }
    let (rules, mut game, _, target) = accession_fixture();
    game.players.get_mut(FOREIGN).unwrap().kind = PlayerKind::CityState;
    // City-state +20 requires an additional negative source to reach zero.
    game.cities.get_mut(target).unwrap().loyalty = 0;
    // Direct helper is exercised by actual Foment Unrest below; settlement needs a negative total.
    game.cities.get_mut(target).unwrap().amenities_bonus = -4;
    d::settle_city_loyalty(&rules, &mut game, target);
    assert_eq!(
        game.systems.diplomacy.defections[&target].kind,
        DefectionKind::CourtOfLove
    );
    respond(&rules, &mut game, true, target);
}
#[test]
fn dead_recipient_and_captured_pending_city_invalidate_responses() {
    let (rules, mut game, _, target) = accession_fixture();
    d::settle_city_loyalty(&rules, &mut game, target);
    game.players.get_mut(E).unwrap().alive = false;
    assert!(
        d::validate(
            &rules,
            &game,
            E,
            &Command::RespondDefection {
                city: target,
                accept: true
            }
        )
        .is_err()
    );
    assert!(d::validate_state(&rules, &game).is_err());
    game.players.get_mut(E).unwrap().alive = true;
    c6_sim::engine::transfer_city(&rules, &mut game, target, RIVAL).unwrap();
    assert!(!game.systems.diplomacy.defections.contains_key(&target));
    assert!(
        d::validate(
            &rules,
            &game,
            E,
            &Command::RespondDefection {
                city: target,
                accept: true
            }
        )
        .is_err()
    );
}
#[test]
fn later_loyalty_settlement_uses_current_pressure_sources() {
    let (rules, mut game) = fixture("england");
    let source = city(&mut game, E, 10, 30);
    let target = city(&mut game, FOREIGN, 19, 1);
    city(&mut game, RIVAL, 1, 1000);
    for id in [source, target] {
        game.cities.get_mut(id).unwrap().loyalty = 1;
    }
    assert!(d::loyalty_change(&rules, &game, source) < 0);
    assert!(d::loyalty_change(&rules, &game, target) < 0);
    d::settle_city_loyalty(&rules, &mut game, source);
    assert_eq!(
        game.players
            .get(game.cities.get(source).unwrap().owner)
            .unwrap()
            .kind,
        PlayerKind::FreeCities
    );
    assert!(!d::citizen_pressure(&rules, &game, target).contains_key(&E));
    d::settle_city_loyalty(&rules, &mut game, target);
    assert_eq!(game.cities.get(target).unwrap().owner, FOREIGN);
    assert!(!game.systems.diplomacy.defections.contains_key(&target));
}
#[test]
fn cultural_alliance_blocks_citizens_but_work_term_is_separate_profile() {
    let (rules, mut game) = fixture("france");
    let source = city(&mut game, E, 0, 30);
    let target = city(&mut game, FOREIGN, 1, 1);
    create_work(&rules, &mut game, source);
    game.systems.diplomacy.alliances.insert(
        Diplomacy::key(E, FOREIGN),
        d::Alliance {
            a: E,
            b: FOREIGN,
            kind: d::AllianceKind::Cultural,
            experience: 0,
            until: game.turn + 10,
            boost_elapsed: 0,
        },
    );
    assert!(!d::citizen_pressure(&rules, &game, target).contains_key(&E));
    assert_eq!(d::loyalty_breakdown(&rules, &game, target).great_works, -1);
    game.cities.get_mut(target).unwrap().loyalty = 1;
    // No direct eligibility from Great Works alone when ordinary pressure is suppressed.
    d::settle_city_loyalty(&rules, &mut game, target);
    assert!(!game.systems.diplomacy.defections.contains_key(&target));
}
fn add_deployment_city_center(game: &mut Game, city: CityId) {
    let state = game.cities.get_mut(city).unwrap();
    let center = game.districts.insert(District {
        city,
        kind: DistrictKind::CityCenter,
        plot: state.plot,
        ..Default::default()
    });
    state.districts.push(center);
}

#[test]
fn foment_unrest_uses_same_direct_acquisition_boundary() {
    use c6_sim::espionage::{self, Command as SpyCommand, Mission};
    let (rules, mut game, source, target) = accession_fixture();
    let free = free_cities(&game);
    add_deployment_city_center(&mut game, target);
    game.cities.get_mut(target).unwrap().loyalty = 15;
    let p = game.players.get_mut(E).unwrap();
    p.civics.insert("diplomatic_service".into());
    p.met.insert(FOREIGN);
    p.known_plots
        .insert(PlotId(1), game.board.get(PlotId(1)).unwrap().clone());
    let spy = game.units.insert(Unit {
        owner: E,
        kind: "spy".into(),
        plot: game.cities.get(source).unwrap().plot,
        hp: 100,
        movement: c6_sim::MovementPoints::ONE,
        ..Default::default()
    });
    game.players.get_mut(E).unwrap().units.push(spy);
    for command in [
        SpyCommand::Travel { spy, city: target },
        SpyCommand::Start {
            spy,
            mission: Mission::FomentUnrest,
            district: None,
        },
    ] {
        espionage::validate(&rules, &game, E, &command).unwrap();
        espionage::apply(&rules, &mut game, E, command);
        if let espionage::MissionState::Traveling { due, .. } =
            game.systems.espionage.spies[&spy].status
        {
            game.turn = due;
        }
        espionage::on_player_turn(&rules, &mut game, E);
    }
    let seed = (0..1000)
        .find(|&seed| c6_sim::rng::Rng::new(seed).below(216).unwrap() == 215)
        .unwrap();
    game.rng.gameplay = c6_sim::rng::Rng::new(seed);
    game.turn += 8;
    espionage::on_player_turn(&rules, &mut game, E);
    let city = game.cities.get(target).unwrap();
    assert_eq!((city.owner, city.loyalty), (FOREIGN, 0));
    assert!(!game.systems.diplomacy.defections.contains_key(&target));
    assert!(d::loyalty_change(&rules, &game, target) < 0);

    game.turn += 1;
    d::settle_city_loyalty(&rules, &mut game, target);
    assert_eq!(game.cities.get(target).unwrap().owner, E);
    let intent = game.systems.diplomacy.defections[&target];
    assert_eq!(intent.previous_owner, FOREIGN);
    assert_eq!(intent.kind, DefectionKind::CourtOfLove);
    assert_empty_free_cities(&game, free);
    respond(&rules, &mut game, true, target);
    assert_eq!(game.cities.get(target).unwrap().owner, E);
}
#[test]
fn trade_and_heist_resolve_current_home_owner_without_work_counters() {
    use c6_sim::espionage::{self, Command as SpyCommand, Mission};
    let (rules, mut game) = fixture("england");
    let source = city(&mut game, E, 0, 30);
    let target = city(&mut game, FOREIGN, 1, 1);
    create_work(&rules, &mut game, source);
    for (a, b) in [(E, FOREIGN), (FOREIGN, E)] {
        game.players.get_mut(a).unwrap().met.insert(b);
    }
    let offer = Command::Propose {
        target: FOREIGN,
        give: d::Terms {
            great_works: vec![d::WorkTransfer {
                work: 0,
                destination: Slot {
                    city: target,
                    building: "amphitheater".into(),
                    index: 0,
                },
            }],
            ..Default::default()
        },
        receive: Default::default(),
        duration: 30,
    };
    d::validate(&rules, &game, E, &offer).unwrap();
    d::apply(&rules, &mut game, E, offer);
    let response = Command::Respond {
        offer: 0,
        accept: true,
    };
    d::validate(&rules, &game, FOREIGN, &response).unwrap();
    d::apply(&rules, &mut game, FOREIGN, response);
    assert_eq!(
        game.systems.culture.works[0].location.slot().unwrap().city,
        target
    );
    assert_eq!(d::loyalty_breakdown(&rules, &game, target).great_works, 0);
    game.players
        .get_mut(E)
        .unwrap()
        .civics
        .insert("diplomatic_service".into());
    game.players
        .get_mut(E)
        .unwrap()
        .known_plots
        .insert(PlotId(1), game.board.get(PlotId(1)).unwrap().clone());
    let spy = game.units.insert(Unit {
        owner: E,
        kind: "spy".into(),
        plot: PlotId(0),
        hp: 100,
        movement: c6_sim::MovementPoints::ONE,
        ..Default::default()
    });
    game.players.get_mut(E).unwrap().units.push(spy);
    let district = game.cities.get(target).unwrap().districts[0];
    add_deployment_city_center(&mut game, target);
    for command in [
        SpyCommand::Travel { spy, city: target },
        SpyCommand::Start {
            spy,
            mission: Mission::GreatWorkHeist,
            district: Some(district),
        },
    ] {
        espionage::validate(&rules, &game, E, &command).unwrap();
        espionage::apply(&rules, &mut game, E, command);
        if let espionage::MissionState::Traveling { due, .. } =
            game.systems.espionage.spies[&spy].status
        {
            game.turn = due;
        }
        espionage::on_player_turn(&rules, &mut game, E);
    }
    let seed = (0..1000)
        .find(|&seed| c6_sim::rng::Rng::new(seed).below(216).unwrap() == 215)
        .unwrap();
    game.rng.gameplay = c6_sim::rng::Rng::new(seed);
    game.turn += 8;
    espionage::on_player_turn(&rules, &mut game, E);
    assert_eq!(
        game.systems.culture.works[0].location.slot().unwrap().city,
        source
    );
    assert_eq!(d::loyalty_breakdown(&rules, &game, target).great_works, -1);
    let district = game.cities.get(source).unwrap().districts[0];
    game.districts
        .get_mut(district)
        .unwrap()
        .buildings
        .pillage_all();
    assert_eq!(d::loyalty_breakdown(&rules, &game, target).great_works, -1);
}
#[test]
fn loss_of_court_of_love_after_transfer_preserves_the_recipient_decision() {
    let (rules, mut game, _, target) = accession_fixture();
    d::settle_city_loyalty(&rules, &mut game, target);
    let intent = game.systems.diplomacy.defections[&target];
    game.players.get_mut(E).unwrap().leader = "catherine_de_medici".into();
    assert!(d::settle_city_loyalty(&rules, &mut game, target).is_empty());
    assert_eq!(game.cities.get(target).unwrap().owner, E);
    assert_eq!(game.systems.diplomacy.defections[&target], intent);
    respond(&rules, &mut game, true, target);
    assert_eq!(game.cities.get(target).unwrap().owner, E);
}
#[test]
fn resolved_or_replaced_pending_ownership_is_never_retampered_by_reconciliation() {
    for accepted in [true, false] {
        let (rules, mut game, source, target) = accession_fixture();
        let free = free_cities(&game);
        d::settle_city_loyalty(&rules, &mut game, target);
        let owner = if accepted {
            respond(&rules, &mut game, true, target);
            E
        } else {
            c6_sim::engine::transfer_city(&rules, &mut game, target, RIVAL).unwrap();
            RIVAL
        };
        assert!(!game.systems.diplomacy.defections.contains_key(&target));
        game.cities.get_mut(source).unwrap().population = 1;
        game.cities.get_mut(target).unwrap().population = 30;
        game.cities.get_mut(target).unwrap().loyalty = 0;
        // The former proposed recipient can lose its trait after actual transfer.
        game.players.get_mut(E).unwrap().leader = "catherine_de_medici".into();
        assert!(d::loyalty_change(&rules, &game, target) > 0);
        d::settle_city_loyalty(&rules, &mut game, target);
        assert_eq!(game.cities.get(target).unwrap().owner, owner);
        assert!(game.cities.get(target).unwrap().loyalty > 0);
        assert_empty_free_cities(&game, free);
    }
}
#[test]
fn court_decline_reuses_inactive_free_city_identity_across_cycles() {
    let (rules, mut game, source, target) = accession_fixture();
    // Older snapshots can carry a dormant faction under the same ID.
    let free = free_cities(&game);
    game.players.get_mut(free).unwrap().alive = false;
    for _ in 0..2 {
        d::settle_city_loyalty(&rules, &mut game, target);
        assert_eq!(
            game.systems.diplomacy.defections[&target].kind,
            DefectionKind::CourtOfLove
        );
        respond(&rules, &mut game, false, target);
        assert_eq!(game.cities.get(target).unwrap().owner, free);
        assert_eq!(game.cities.get(target).unwrap().loyalty, 100);
        assert!(game.players.get(free).unwrap().alive);
        assert_eq!(game.players.get(free).unwrap().cities, vec![target]);
        assert_eq!(
            game.players
                .iter()
                .filter(|(_, p)| p.kind == PlayerKind::FreeCities)
                .count(),
            1
        );
        // The revived ID joins the ordinary alive-player turn roster.
        let mut roster_game = game.clone();
        roster_game.active_player = RIVAL;
        let rival = roster_game.players.get_mut(RIVAL).unwrap();
        rival.research.selected = Some("pottery".into());
        rival.civic_research.selected = Some("code_of_laws".into());
        let mut sim = c6_sim::Simulator {
            rules: std::sync::Arc::new(rules.clone()),
            game: roster_game,
        };
        sim.execute(RIVAL, c6_sim::Command::EndTurn).unwrap();
        assert_eq!(sim.game.active_player, free);
        // Real ownership transfer empties the faction. Explicitly restore an
        // inactive-faction fixture; capture does not mark Free Cities dead.
        c6_sim::engine::transfer_city(&rules, &mut game, target, FOREIGN).unwrap();
        assert!(game.players.get(free).unwrap().cities.is_empty());
        game.players.get_mut(free).unwrap().alive = false;
        game.players.get_mut(E).unwrap().alive = true;
        game.cities.get_mut(source).unwrap().population = 30;
        game.cities.get_mut(target).unwrap().population = 1;
        game.cities.get_mut(target).unwrap().loyalty = 1;
    }
}

fn pending_accession_simulator() -> (c6_sim::Simulator, CityId) {
    let (rules, mut game, _, target) = accession_fixture();
    // The loyalty fixtures need no actual theater content. For a validated
    // snapshot, give each synthetic city its required linked city-center district.
    for (_, district) in game.districts.iter_mut() {
        district.kind = DistrictKind::CityCenter;
        district.buildings = Default::default();
    }
    for (id, district) in game.districts.iter() {
        game.board.get_mut(district.plot).unwrap().district = Some(id);
    }
    let mut sim = c6_sim::Simulator::new(std::sync::Arc::new(rules), game).unwrap();
    d::settle_city_loyalty(&sim.rules, &mut sim.game, target);
    assert_eq!(
        sim.game.systems.diplomacy.defections[&target].kind,
        DefectionKind::CourtOfLove
    );
    (sim, target)
}

#[test]
fn stock_free_city_joins_the_defeated_major_with_the_largest_total() {
    let (mut sim, target) = pending_accession_simulator();
    let game = &mut sim.game;
    let rival = game.players.get_mut(RIVAL).unwrap();
    rival.alive = false;
    for unit in std::mem::take(&mut rival.units) {
        game.units.remove(unit).unwrap();
        game.systems.geography.unit_gifts.remove(&unit);
        game.systems.geography.fjord_visits.remove(&unit);
    }
    let free = free_cities(game);
    c6_sim::engine::transfer_city(&sim.rules, game, target, free).unwrap();
    game.cities.get_mut(target).unwrap().set_loyalty(1);
    let state = &mut game.systems.diplomacy;
    state
        .free_city_pressure_units
        .insert(target, [(RIVAL, 50_000)].into());
    state.defection_rejections.insert(target, [FOREIGN].into());
    assert!(d::citizen_pressure(&sim.rules, game, target)[&E] > 0);

    let mut authored = sim.rules.as_ref().clone();
    authored.id = "authored".into();
    let mut authored_game = game.clone();
    d::settle_city_loyalty(&authored, &mut authored_game, target);
    assert_eq!(authored_game.cities.get(target).unwrap().owner, E);
    assert!(!authored_game.players.get(free).unwrap().alive);

    d::settle_city_loyalty(&sim.rules, game, target);
    assert_eq!(game.cities.get(target).unwrap().owner, RIVAL);
    assert_eq!(game.cities.get(target).unwrap().loyalty, 100);
    assert!(!game.players.get(RIVAL).unwrap().alive);
    assert_empty_free_cities(game, free);
    let state = &game.systems.diplomacy;
    assert!(!state.defections.contains_key(&target));
    assert!(!state.free_city_pressure_units.contains_key(&target));
    assert!(!state.defection_rejections.contains_key(&target));

    let snapshot = sim.snapshot_json().unwrap();
    let restored = c6_sim::Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(restored.game.cities.get(target).unwrap().owner, RIVAL);
    assert!(!restored.game.players.get(RIVAL).unwrap().alive);
    assert_empty_free_cities(&restored.game, free);
}

#[test]
fn self_play_resolves_a_pending_defection_as_the_only_mandatory_decision() {
    use c6_sim::{
        Command as EngineCommand, engine::Obligation, policy::run_self_play_with_action_budget,
    };

    let (mut sim, target) = pending_accession_simulator();
    let city = sim.game.players.get(E).unwrap().cities[0];
    for command in [
        EngineCommand::ChooseResearch {
            technology: "pottery".into(),
        },
        EngineCommand::SetProduction {
            city,
            production: Production::Unit("warrior".into()),
        },
        EngineCommand::SetProduction {
            city: target,
            production: Production::Unit("warrior".into()),
        },
    ] {
        sim.execute(E, command).unwrap();
    }
    assert_eq!(
        sim.player_view().unwrap().obligations(),
        &[Obligation::Defection(target)]
    );
    assert!(sim.validate(E, &EngineCommand::EndTurn).is_err());

    let summary = run_self_play_with_action_budget(&mut sim, 1).unwrap();
    assert_eq!(summary.actions, 1);
    assert!(!sim.game.systems.diplomacy.defections.contains_key(&target));
    assert!(
        !sim.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::Defection(target))
    );
}

#[test]
fn pending_court_snapshot_envelope_restores_obligation_and_command_continuation() {
    use c6_sim::{Command as EngineCommand, Simulator, engine::Obligation, systems::SystemCommand};
    for accept in [true, false] {
        let (mut original, target) = pending_accession_simulator();
        let free = free_cities(&original.game);
        let pending_rng = original.game.rng.clone();
        let envelope = original.snapshot_json().unwrap();
        let mut restored =
            Simulator::from_snapshot_json(original.rules.clone(), &envelope).unwrap();
        assert_eq!(restored.snapshot_json().unwrap(), envelope);
        assert_eq!(restored.game.rng, pending_rng);
        let view = restored.player_view().unwrap();
        assert!(view.obligations().contains(&Obligation::Defection(target)));
        let response = EngineCommand::System(SystemCommand::Diplomacy(Command::RespondDefection {
            city: target,
            accept,
        }));
        let responses = view.defection_options(target).unwrap();
        assert_eq!(responses.resolves, [Obligation::Defection(target)]);
        assert!(responses.choices.contains(&response));
        restored.validate(E, &response).unwrap();
        assert_eq!(restored.game.cities.get(target).unwrap().owner, E);
        assert_empty_free_cities(&restored.game, free);
        let unit = original.game.players.get(E).unwrap().units[0];
        for (command, expected_boost_reports) in
            [(response, 1), (EngineCommand::SkipUnit { unit }, 0)]
        {
            let left = original.execute(E, command.clone()).unwrap();
            let right = restored.execute(E, command).unwrap();
            assert_eq!(
                right
                    .events
                    .iter()
                    .filter(|event| event.as_str() == "Research boost: early_empire")
                    .count(),
                expected_boost_reports
            );
            assert_eq!(
                serde_json::to_value(left).unwrap(),
                serde_json::to_value(right).unwrap()
            );
            assert_eq!(
                original.snapshot_json().unwrap(),
                restored.snapshot_json().unwrap()
            );
            assert_eq!(restored.game.rng, pending_rng);
        }
        assert!(
            !restored
                .player_view()
                .unwrap()
                .obligations()
                .contains(&Obligation::Defection(target))
        );
        assert!(
            !restored
                .game
                .systems
                .diplomacy
                .defections
                .contains_key(&target)
        );
        if accept {
            assert_eq!(restored.game.cities.get(target).unwrap().owner, E);
        } else {
            assert_eq!(restored.game.cities.get(target).unwrap().owner, free);
        }
        // The command continuation remains a valid, restorable versioned state.
        Simulator::from_snapshot_json(restored.rules.clone(), &restored.snapshot_json().unwrap())
            .unwrap();
    }
}

#[test]
fn pending_research_boost_reports_round_trip_in_order() {
    use c6_sim::engine::Flow;

    let mut saved = serde_json::json!({"phase": "Decisions", "pending_events": []});
    let legacy: Flow = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(serde_json::to_value(legacy).unwrap(), saved);

    saved["pending_research_boosts"] = serde_json::json!(["shipbuilding", "early_empire"]);
    let restored: Flow = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(serde_json::to_value(restored).unwrap(), saved);
}

#[test]
fn pending_court_snapshot_rejects_old_envelope_and_game_schemas() {
    use c6_sim::{
        Simulator,
        engine::{Error, SNAPSHOT_VERSION},
    };
    let (sim, _) = pending_accession_simulator();
    let value: serde_json::Value = serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    for envelope_schema in [true, false] {
        let mut old = value.clone();
        if envelope_schema {
            old["version"] = (SNAPSHOT_VERSION - 1).into();
        } else {
            old["game"]["schema_version"] = (SNAPSHOT_VERSION - 1).into();
        }
        assert!(matches!(
            Simulator::from_snapshot_json(sim.rules.clone(), &serde_json::to_string(&old).unwrap()),
            Err(Error::Snapshot(_))
        ));
    }
}
