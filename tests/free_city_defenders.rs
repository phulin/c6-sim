use c6_sim::city_economy::FoodBank;
use c6_sim::model::DistrictKind;
#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::{
    Simulator,
    capital::CapitalIdentity,
    diplomacy::{self, Command, DefectionKind, GovernorKind, Promotion, Quest},
    engine::{self, AttackMode, AttackTarget},
    espionage::{self, Mission, MissionState, Spy},
    ids::*,
    model::{City, Era, Game, Governor, Player, PlayerKind, Production, Terrain, WonderLayout},
    policy::{NpcPolicy, Policy},
    production,
    rng::Rng,
    systems::SystemCommand,
    tactics::RepairTarget,
};

const CHALLENGER: PlayerId = PlayerId(0);
const OUTGOING: PlayerId = PlayerId(1);

fn pressured_city_state() -> (Simulator, PlayerId, CityId, PlayerId) {
    let (mut sim, source, ..) = support::fixture();
    let game = &mut sim.game;
    game.board.wrap_x = false;
    let free = game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0;
    let city_state = game.players.insert(Player {
        name: "Geneva".into(),
        civilization: "geneva".into(),
        kind: PlayerKind::CityState,
        alive: true,
        government: "chiefdom".into(),
        government_history: c6_sim::government::initial_history("chiefdom"),
        met: [CHALLENGER, OUTGOING].into(),
        ..Default::default()
    });
    let plot = PlotId(4);
    let city = support::city(game, city_state.0, plot);
    let state = game.players.get_mut(city_state).unwrap();
    state.capital = Some(city);
    state.capital_identity = Some(CapitalIdentity {
        first_founded_plot: plot,
        domination_city: city,
    });
    let target = game.cities.get_mut(city).unwrap();
    target.population = 6;
    target.food = FoodBank::from_hundredths(1200);
    let territory: Vec<_> = game
        .board
        .ids()
        .filter(|&tile| game.board.distance(plot, tile).is_some_and(|d| d <= 2))
        .collect();
    for tile in territory {
        game.board.get_mut(tile).unwrap().owner = Some(city_state);
        game.cities.get_mut(city).unwrap().territory.insert(tile);
    }
    let challenger = game.players.get_mut(CHALLENGER).unwrap();
    challenger.capital = Some(source);
    challenger.met.insert(city_state);
    challenger.research.selected = Some("pottery".into());
    challenger.civic_research.selected = Some("code_of_laws".into());
    challenger.governors.push(Governor {
        kind: GovernorKind::Amani.into(),
        city: Some(source),
        promotions: [Promotion::Emissary.key().into()].into_iter().collect(),
        ..Default::default()
    });
    game.players
        .get_mut(OUTGOING)
        .unwrap()
        .met
        .insert(city_state);
    let source_city = game.cities.get_mut(source).unwrap();
    source_city.population = 45;
    source_city.governor = Some(GovernorKind::Amani.key().into());
    production::select(&sim.rules, game, source, Production::Unit("warrior".into())).unwrap();
    diplomacy::ensure_city_states(game);
    diplomacy::grant_envoys(&sim.rules, game, CHALLENGER, city_state, 1);
    crate::disable_domination(game);
    (sim, city_state, city, free)
}

#[test]
fn city_state_loyalty_uses_the_largest_living_effective_envoy_delegation() {
    let (mut sim, city_state, city, free) = pressured_city_state();
    let envoys = |sim: &Simulator| diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).envoys;
    assert_eq!(envoys(&sim), 2);
    sim.game
        .players
        .get_mut(OUTGOING)
        .unwrap()
        .envoys
        .insert(city_state, 1);
    assert_eq!(envoys(&sim), 2);
    sim.game
        .players
        .get_mut(OUTGOING)
        .unwrap()
        .governors
        .push(Governor {
            kind: GovernorKind::Amani.into(),
            city: Some(city),
            promotions: [Promotion::Puppeteer.key().into()].into_iter().collect(),
            ..Default::default()
        });
    assert_eq!(
        diplomacy::effective_envoys(&sim.game, OUTGOING, city_state),
        6
    );
    assert_eq!(envoys(&sim), 12);
    sim.game.players.get_mut(OUTGOING).unwrap().alive = false;
    assert_eq!(envoys(&sim), 2);

    // Count the living roster even without contact, peace, or Suzerain status.
    sim.game.players.get_mut(free).unwrap().alive = true;
    sim.game
        .players
        .get_mut(free)
        .unwrap()
        .envoys
        .insert(city_state, 40);
    sim.game.diplomacy.relation_mut(free, city_state).at_war = true;
    assert_eq!(envoys(&sim), 80);
    std::sync::Arc::make_mut(&mut sim.rules).id = "authored".into();
    assert_eq!(envoys(&sim), 0);
    assert_eq!(
        diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).city_state,
        20
    );
}

#[test]
fn last_city_state_city_revolts_and_defeats_its_owner_during_activation() {
    for court_of_love in [false, true] {
        let (mut sim, city_state, city, free) = pressured_city_state();
        if court_of_love {
            let challenger = sim.game.players.get_mut(CHALLENGER).unwrap();
            challenger.civilization = "france".into();
            challenger.leader = "eleanor".into();
        }
        let unit = support::unit(&mut sim, city_state.0, "warrior", PlotId(100));
        support::activate(&mut sim, city_state);
        sim.execute(
            city_state,
            engine::Command::System(SystemCommand::Diplomacy(Command::IssueQuest {
                target: CHALLENGER,
                quest: Quest::BoostTechnology("pottery".into()),
            })),
        )
        .unwrap();
        diplomacy::enact_war_obligation(&mut sim.game, OUTGOING, city_state).unwrap();
        let forecast = sim.player_view().unwrap().city_loyalty(city).unwrap();
        assert!(!forecast.always_full);
        assert_eq!(forecast.population, -20);
        assert_eq!(forecast.happiness, -3);
        assert_eq!(forecast.governor_auras, -2);
        assert_eq!(forecast.city_state, 20);
        assert_eq!(forecast.envoys, 2);
        assert_eq!(forecast.total(), -3);

        sim.game.cities.get_mut(city).unwrap().set_loyalty(7);
        let forecast = sim.player_view().unwrap().city_loyalty(city).unwrap();
        assert_eq!(forecast.starvation, -4);
        assert_eq!(forecast.total(), -7);
        support::activate(&mut sim, free);
        sim.game.systems.district_pricing = Default::default();
        let mut sim = Simulator::new(sim.rules, sim.game).unwrap();
        let snapshot = sim.snapshot_json().unwrap();
        let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        for instance in [&mut sim, &mut restored] {
            let report = instance.execute(free, engine::Command::EndTurn).unwrap();
            assert_eq!(report.next_player, Some(CHALLENGER));
            let game = &instance.game;
            let rebelling = game.cities.get(city).unwrap();
            assert_eq!(
                rebelling.owner,
                if court_of_love { CHALLENGER } else { free }
            );
            assert_eq!(rebelling.loyalty_units(), City::MAX_LOYALTY_UNITS);
            assert_eq!(rebelling.founder, city_state);
            let former = game.players.get(city_state).unwrap();
            assert!(!former.alive);
            assert!(former.cities.is_empty());
            assert!(former.units.is_empty());
            assert!(former.capital.is_none());
            assert_eq!(former.capital_identity.unwrap().domination_city, city);
            assert!(!game.units.contains(unit));
            assert_eq!(diplomacy::effective_envoys(game, CHALLENGER, city_state), 0);
            assert!(
                game.systems.diplomacy.city_states[&city_state]
                    .quests
                    .is_empty()
            );
            assert!(!c6_sim::systems::is_at_war(game, OUTGOING, city_state));
            if court_of_love {
                assert_eq!(
                    game.systems.diplomacy.defections[&city].kind,
                    DefectionKind::CourtOfLove
                );
            } else {
                assert_eq!(defenders(game, city).len(), 2);
            }
        }
        assert!(sim.snapshot_json().unwrap() == restored.snapshot_json().unwrap());
    }
}

#[test]
fn city_state_survives_a_revolt_if_it_has_another_city() {
    let (mut sim, city_state, city, free) = pressured_city_state();
    let reserve = support::city(&mut sim.game, city_state.0, PlotId(185));
    sim.game.cities.get_mut(reserve).unwrap().population = 1;
    let unit = support::unit(&mut sim, city_state.0, "warrior", PlotId(185));
    support::activate(&mut sim, free);
    sim.game.cities.get_mut(city).unwrap().set_loyalty(8);
    let mut just_short = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    just_short.execute(free, engine::Command::EndTurn).unwrap();
    assert_eq!(
        just_short.game.cities.get(city).unwrap().loyalty_units(),
        City::LOYALTY_SCALE
    );

    sim.game.cities.get_mut(city).unwrap().set_loyalty(7);
    let report = sim.execute(free, engine::Command::EndTurn).unwrap();
    assert_eq!(report.next_player, Some(city_state));
    assert_eq!(sim.game.cities.get(city).unwrap().owner, free);
    let former = sim.game.players.get(city_state).unwrap();
    assert!(former.alive);
    assert_eq!(former.cities, [reserve]);
    assert_eq!(former.units, [unit]);
    assert_eq!(sim.game.units.get(unit).unwrap().owner, city_state);
    assert_eq!(
        diplomacy::effective_envoys(&sim.game, CHALLENGER, city_state),
        1
    );
}

fn pressured_city() -> (Simulator, CityId) {
    let (mut sim, _, target, _, _) = support::fixture();
    for (actor, other) in [(CHALLENGER, OUTGOING), (OUTGOING, CHALLENGER)] {
        sim.game.players.get_mut(actor).unwrap().met.insert(other);
    }
    let source = support::city(&mut sim.game, CHALLENGER.0, PlotId(40));
    sim.game.cities.get_mut(source).unwrap().population = 30;
    sim.game.cities.get_mut(target).unwrap().loyalty = 1;
    assert!(diplomacy::loyalty_change(&sim.rules, &sim.game, target) < 0);
    (sim, target)
}

fn defenders(game: &Game, city: CityId) -> Vec<(UnitId, &str, PlotId)> {
    let owner = game.cities.get(city).unwrap().owner;
    let player = game.players.get(owner).unwrap();
    assert_eq!(player.kind, PlayerKind::FreeCities);
    player
        .units
        .iter()
        .map(|&id| {
            let unit = game.units.get(id).unwrap();
            assert_eq!(unit.owner, owner);
            (id, unit.kind.as_str(), unit.plot)
        })
        .collect()
}

fn last_city(founded: bool) -> (Simulator, CityId, UnitId) {
    let (mut sim, city) = pressured_city();
    let spare = sim.game.players.get(OUTGOING).unwrap().cities[1];
    engine::transfer_city(&sim.rules, &mut sim.game, spare, CHALLENGER).unwrap();
    if founded {
        let state = sim.game.cities.get(city).unwrap();
        let player = sim.game.players.get_mut(OUTGOING).unwrap();
        player.capital = Some(city);
        player.capital_identity = Some(CapitalIdentity {
            first_founded_plot: state.plot,
            domination_city: city,
        });
    } else {
        // Both cities were acquired through transfer before the player founded one.
        for acquired in [city, spare] {
            sim.game.cities.get_mut(acquired).unwrap().founder = CHALLENGER;
        }
    }
    let settler = support::unit(&mut sim, OUTGOING.0, "settler", PlotId(100));
    sim.game.units.get_mut(settler).unwrap().movement = c6_sim::MovementPoints::ZERO;
    support::activate(&mut sim, CHALLENGER);
    (sim, city, settler)
}

#[test]
fn stock_defenders_choose_plots_before_the_former_owner_is_eliminated() {
    let (mut sim, city, _) = last_city(true);
    let first_landing = PlotId(23);
    let former_owner_unit = support::unit(&mut sim, OUTGOING.0, "builder", first_landing);

    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);

    assert!(!sim.game.units.contains(former_owner_unit));
    assert_eq!(
        defenders(&sim.game, city)
            .iter()
            .map(|&(_, _, plot)| plot)
            .collect::<Vec<_>>(),
        [PlotId(22), PlotId(54)]
    );
}

fn neighboring_loyalty_cities() -> (Simulator, CityId, CityId) {
    let (mut sim, _, _, _, _) = support::fixture();
    let game = &mut sim.game;
    game.board.wrap_x = false;
    let challenger = game.players.get_mut(CHALLENGER).unwrap();
    challenger.research.selected = Some("pottery".into());
    challenger.civic_research.selected = Some("code_of_laws".into());
    challenger.met.insert(OUTGOING);
    let challenger_city = challenger.cities[0];
    let state = game.cities.get_mut(challenger_city).unwrap();
    state.population = 50;
    state.production = Some(Production::Unit("warrior".into()));
    let outgoing = game.players.get_mut(OUTGOING).unwrap();
    outgoing.met.insert(CHALLENGER);
    for &id in &outgoing.cities {
        game.cities.get_mut(id).unwrap().population = 1;
    }

    let rebelling = support::city(game, OUTGOING.0, PlotId(3));
    let later = support::city(game, OUTGOING.0, PlotId(9));
    let state = game.cities.get_mut(rebelling).unwrap();
    state.population = 20;
    state.food = FoodBank::from_hundredths(5_000);
    state.set_loyalty(1);
    let state = game.cities.get_mut(later).unwrap();
    state.population = 1;
    state.set_loyalty(1);
    game.players
        .get_mut(OUTGOING)
        .unwrap()
        .cities
        .rotate_right(2);
    (sim, rebelling, later)
}

#[test]
fn a_rebelling_city_still_pressures_later_cities_during_its_owners_activation() {
    for court_of_love in [false, true] {
        let (mut sim, rebelling, later) = neighboring_loyalty_cities();
        if court_of_love {
            let challenger = sim.game.players.get_mut(CHALLENGER).unwrap();
            challenger.civilization = "france".into();
            challenger.leader = "eleanor".into();
        }
        assert!(diplomacy::loyalty_change(&sim.rules, &sim.game, rebelling) < 0);
        assert!(diplomacy::loyalty_change(&sim.rules, &sim.game, later) > 0);
        let mut standalone = sim.game.clone();
        diplomacy::settle_city_loyalty(&sim.rules, &mut standalone, rebelling);
        assert_ne!(standalone.cities.get(rebelling).unwrap().owner, OUTGOING);
        assert!(diplomacy::loyalty_change(&sim.rules, &standalone, later) < 0);

        sim.execute(CHALLENGER, engine::Command::EndTurn).unwrap();
        let rebelling_owner = sim.game.cities.get(rebelling).unwrap().owner;
        if court_of_love {
            assert_eq!(rebelling_owner, CHALLENGER);
            assert_eq!(
                sim.game.systems.diplomacy.defections[&rebelling].kind,
                DefectionKind::CourtOfLove
            );
        } else {
            assert_eq!(
                sim.game.players.get(rebelling_owner).unwrap().kind,
                PlayerKind::FreeCities
            );
        }
        let later = sim.game.cities.get(later).unwrap();
        assert_eq!(later.owner, OUTGOING);
        assert!(later.loyalty_units() > City::LOYALTY_SCALE);
    }
}

#[test]
fn a_later_city_can_restore_loyalty_before_the_revolt_transfers() {
    const WONDER: &str = "statue_of_liberty";
    let (mut sim, rebelling, later) = neighboring_loyalty_cities();
    let challenger = sim.game.players.get_mut(CHALLENGER).unwrap();
    challenger.civilization = "england".into();
    challenger.leader = "eleanor".into();
    let rules = std::sync::Arc::make_mut(&mut sim.rules);
    let wonder = rules.wonders.get_mut(WONDER).unwrap();
    wonder.requirements = Default::default();
    wonder.placement.clear();
    let cost = wonder.cost;
    let site = PlotId(8);
    let game = &mut sim.game;
    game.cities.get_mut(later).unwrap().territory.insert(site);
    game.board.get_mut(site).unwrap().owner = Some(OUTGOING);
    production::select(
        rules,
        game,
        later,
        Production::Wonder {
            kind: WONDER.into(),
            plot: site,
            layout: WonderLayout::SinglePlot,
        },
    )
    .unwrap();
    production::add(rules, game, later, cost).unwrap();
    let mut standalone = game.clone();
    diplomacy::settle_city_loyalty(rules, &mut standalone, rebelling);
    assert_eq!(
        standalone.systems.diplomacy.defections[&rebelling].kind,
        DefectionKind::CourtOfLove
    );

    let report = sim.execute(CHALLENGER, engine::Command::EndTurn).unwrap();
    assert_eq!(sim.game.world.wonders.get(WONDER), Some(&later));
    let restored = sim.game.cities.get(rebelling).unwrap();
    assert_eq!(restored.owner, OUTGOING);
    assert_eq!(restored.loyalty_units(), City::MAX_LOYALTY_UNITS);
    assert!(
        !sim.game
            .systems
            .diplomacy
            .defections
            .contains_key(&rebelling)
    );
    assert!(
        report
            .events
            .iter()
            .all(|event| !event.contains("rebelled"))
    );
}

#[test]
fn final_city_revolt_eliminates_a_founded_major_before_readiness() {
    for founded in [true, false] {
        let (mut sim, city, settler) = last_city(founded);
        crate::disable_domination(&mut sim.game);
        assert!(diplomacy::loyalty_change(&sim.rules, &sim.game, city) < 0);
        let challenger = sim.game.players.get_mut(CHALLENGER).unwrap();
        challenger.research.selected = Some("pottery".into());
        challenger.civic_research.selected = Some("code_of_laws".into());
        for &city in &challenger.cities {
            sim.game.cities.get_mut(city).unwrap().production =
                Some(Production::Unit("warrior".into()));
        }
        let outcome = sim.execute(CHALLENGER, engine::Command::EndTurn).unwrap();
        let recipient = sim.game.cities.get(city).unwrap().owner;
        assert_eq!(
            sim.game.players.get(recipient).unwrap().kind,
            PlayerKind::FreeCities
        );
        let former = sim.game.players.get(OUTGOING).unwrap();
        assert!(former.cities.is_empty());
        assert!(former.capital.is_none());
        assert_eq!(former.capital_identity.is_some(), founded);
        assert_eq!(former.alive, !founded);
        if founded {
            assert_eq!(sim.game.active_player, recipient);
            assert_eq!(outcome.next_player, Some(recipient));
            assert!(former.units.is_empty());
            assert!(!sim.game.units.contains(settler));
        } else {
            assert_eq!(sim.game.active_player, OUTGOING);
            assert_eq!(outcome.next_player, Some(OUTGOING));
            assert_eq!(former.units, [settler]);
            assert!(sim.game.units.get(settler).unwrap().movement > c6_sim::MovementPoints::ZERO);
        }
    }
}

#[test]
fn court_of_love_removes_remaining_units_before_the_recipient_decides() {
    let (mut sim, city, settler) = last_city(true);
    let challenger = sim.game.players.get_mut(CHALLENGER).unwrap();
    challenger.civilization = "france".into();
    challenger.leader = "eleanor".into();
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    assert_eq!(
        sim.game.systems.diplomacy.defections[&city].kind,
        DefectionKind::CourtOfLove
    );
    assert_eq!(sim.game.cities.get(city).unwrap().owner, CHALLENGER);
    assert!(!sim.game.players.get(OUTGOING).unwrap().alive);
    assert!(!sim.game.units.contains(settler));

    sim.execute(
        CHALLENGER,
        engine::Command::System(SystemCommand::Diplomacy(Command::RespondDefection {
            city,
            accept: true,
        })),
    )
    .unwrap();

    assert_eq!(sim.game.cities.get(city).unwrap().owner, CHALLENGER);
    let former = sim.game.players.get(OUTGOING).unwrap();
    assert!(!former.alive);
    assert!(former.cities.is_empty());
    assert!(former.units.is_empty());
    assert!(!sim.game.units.contains(settler));
}

#[test]
fn refusing_the_last_city_advances_the_eliminated_recipients_activation() {
    let (mut sim, city) = pressured_city();
    let challenger = sim.game.players.get_mut(CHALLENGER).unwrap();
    challenger.civilization = "france".into();
    challenger.leader = "eleanor".into();
    let prior_cities = challenger.cities.clone();
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    assert_eq!(sim.game.cities.get(city).unwrap().owner, CHALLENGER);
    for prior in prior_cities {
        engine::transfer_city(&sim.rules, &mut sim.game, prior, OUTGOING).unwrap();
    }
    support::activate(&mut sim, CHALLENGER);
    let report = sim
        .execute(
            CHALLENGER,
            engine::Command::System(SystemCommand::Diplomacy(Command::RespondDefection {
                city,
                accept: false,
            })),
        )
        .unwrap();

    assert!(!sim.game.players.get(CHALLENGER).unwrap().alive);
    assert_eq!(sim.game.active_player, OUTGOING);
    assert_eq!(report.next_player, Some(OUTGOING));
    assert_eq!(defenders(&sim.game, city).len(), 2);
}

#[test]
fn stock_revolt_deploys_two_generic_melee_units_without_paying_for_them() {
    let (mut sim, city) = pressured_city();
    sim.game.cities.get_mut(city).unwrap().founder = CHALLENGER;
    sim.game
        .players
        .get_mut(CHALLENGER)
        .unwrap()
        .technologies
        .insert("satellites".into());
    let previous = sim.game.players.get_mut(OUTGOING).unwrap();
    previous.civilization = "kongo".into();
    previous.leader = "mvemba_a_nzinga".into();
    previous.era = Era::Future;
    previous.technologies.insert("iron_working".into());
    previous.resources.clear();
    sim.game.world.era = Era::Future;

    let rng = sim.game.rng.clone();
    let turn = sim.game.turn;
    let mut replay: Game =
        serde_json::from_str(&serde_json::to_string(&sim.game).unwrap()).unwrap();
    diplomacy::settle_city_loyalty(&sim.rules, &mut replay, city);
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    let spawned = defenders(&sim.game, city);
    assert_eq!(
        spawned
            .iter()
            .map(|&(_, kind, plot)| (kind, plot))
            .collect::<Vec<_>>(),
        [("swordsman", PlotId(23)), ("swordsman", PlotId(22))]
    );
    assert_eq!(defenders(&replay, city), spawned);
    assert_eq!(sim.game.rng, rng);
    assert_eq!(sim.game.turn, turn);
    assert!(sim.game.players.get(OUTGOING).unwrap().resources.is_empty());
    assert_eq!(sim.game.cities.get(city).unwrap().loyalty, 100);
    let ids: Vec<_> = spawned.iter().map(|&(id, ..)| id).collect();

    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    let spawned = defenders(&sim.game, city);
    assert_eq!(spawned.iter().map(|&(id, ..)| id).collect::<Vec<_>>(), ids);

    let free_cities = sim.game.cities.get(city).unwrap().owner;
    sim.game.cities.get_mut(city).unwrap().loyalty = 1;
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    let intent = sim.game.systems.diplomacy.defections[&city];
    assert_eq!(intent.kind, DefectionKind::FreeCity);
    let command = Command::RespondDefection { city, accept: true };
    diplomacy::validate(&sim.rules, &sim.game, intent.recipient, &command).unwrap();
    diplomacy::apply(&sim.rules, &mut sim.game, intent.recipient, command);
    assert_eq!(sim.game.cities.get(city).unwrap().owner, intent.recipient);
    assert!(sim.game.players.get(free_cities).unwrap().units.is_empty());
    assert!(sim.game.units.is_empty());
}

fn two_revolts() -> (Simulator, CityId, CityId, PlayerId) {
    let (mut sim, first, second) = neighboring_loyalty_cities();
    crate::disable_domination(&mut sim.game);
    let source = sim.game.players.get(CHALLENGER).unwrap().cities[0];
    sim.game.cities.get_mut(source).unwrap().production = None;
    for city in [first, second] {
        diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    }
    let free = sim.game.cities.get(first).unwrap().owner;
    assert_eq!(sim.game.cities.get(second).unwrap().owner, free);
    assert_eq!(
        sim.game.players.get(free).unwrap().kind,
        PlayerKind::FreeCities
    );
    assert_eq!(sim.game.players.get(free).unwrap().units.len(), 4);
    (sim, first, second, free)
}

fn associated_defenders(game: &Game, city: CityId) -> Vec<UnitId> {
    game.systems
        .npc
        .free_city_defenders
        .iter()
        .filter_map(|(&unit, &home)| (city == home).then_some(unit))
        .collect()
}

#[test]
fn stock_accession_removes_only_the_departing_city_defenders_after_snapshot_restore() {
    let (mut sim, first, second, free) = two_revolts();
    let first_defenders = associated_defenders(&sim.game, first);
    let second_defenders = associated_defenders(&sim.game, second);
    assert_eq!(first_defenders.len(), 2);
    assert_eq!(second_defenders.len(), 2);
    let far = PlotId(160);
    let center = sim.game.cities.get(first).unwrap().plot;
    assert!(sim.game.board.distance(center, far).unwrap() > 3);
    assert!(!sim.game.cities.get(first).unwrap().territory.contains(&far));
    sim.game.units.get_mut(first_defenders[0]).unwrap().plot = far;
    let unrelated = support::unit(&mut sim, free.0, "warrior", PlotId(161));

    let sim = Simulator::new(sim.rules, sim.game).unwrap();
    let mut restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    assert_eq!(associated_defenders(&restored.game, first), first_defenders);
    assert_eq!(
        associated_defenders(&restored.game, second),
        second_defenders
    );

    let target = restored.game.cities.get_mut(first).unwrap();
    target.population = 1;
    target.set_loyalty(1);
    assert!(diplomacy::loyalty_change(&restored.rules, &restored.game, first) < 0);
    diplomacy::settle_city_loyalty(&restored.rules, &mut restored.game, first);

    assert_eq!(restored.game.cities.get(first).unwrap().owner, CHALLENGER);
    assert_eq!(restored.game.cities.get(second).unwrap().owner, free);
    assert!(
        first_defenders
            .iter()
            .all(|&unit| !restored.game.units.contains(unit))
    );
    assert!(associated_defenders(&restored.game, first).is_empty());
    let instances = &restored.game.systems.npc.free_city_reinforcements;
    assert!(instances.for_city(first).is_none());
    assert!(instances.for_city(second).is_some());
    assert_eq!(
        associated_defenders(&restored.game, second),
        second_defenders
    );
    assert!(
        second_defenders
            .iter()
            .all(|&unit| restored.game.units.contains(unit))
    );
    assert!(restored.game.units.contains(unrelated));
    let saved = restored.snapshot_json().unwrap();
    Simulator::from_snapshot_json(restored.rules.clone(), &saved).unwrap();
}

#[test]
fn stock_capture_removes_remaining_defenders_after_an_ordinary_unit_loss() {
    let (mut sim, first, second, free) = two_revolts();
    let first_defenders = associated_defenders(&sim.game, first);
    let second_defenders = associated_defenders(&sim.game, second);
    support::activate(&mut sim, free);
    sim.execute(
        free,
        engine::Command::DisbandUnit {
            unit: first_defenders[0],
        },
    )
    .unwrap();
    assert_eq!(associated_defenders(&sim.game, first), first_defenders[1..]);

    let target = sim.game.cities.get_mut(first).unwrap();
    target.hp = 1;
    let origin = sim
        .game
        .board
        .neighbors(target.plot)
        .into_iter()
        .find(|&plot| sim.game.units.ids_at_plot_in_entry_order(plot).is_empty())
        .unwrap();
    let attacker = support::unit(&mut sim, CHALLENGER.0, "tank", origin);
    support::activate(&mut sim, CHALLENGER);
    sim.execute(
        CHALLENGER,
        support::attack(attacker, AttackTarget::City(first), AttackMode::Melee),
    )
    .unwrap();

    assert_eq!(sim.game.cities.get(first).unwrap().owner, CHALLENGER);
    assert!(!sim.game.units.contains(first_defenders[1]));
    assert!(associated_defenders(&sim.game, first).is_empty());
    assert_eq!(associated_defenders(&sim.game, second), second_defenders);
    assert!(
        second_defenders
            .iter()
            .all(|&unit| sim.game.units.contains(unit))
    );
}

#[test]
fn stock_revolt_can_use_a_legion_to_select_the_generic_swordsman() {
    let (mut sim, city) = pressured_city();
    let previous = sim.game.players.get_mut(OUTGOING).unwrap();
    previous.technologies.insert("iron_working".into());
    previous.resources.insert("iron".into(), 20);
    assert_eq!(previous.civilization, "rome");
    assert!(
        c6_sim::query::can_produce(
            &sim.rules,
            &sim.game,
            city,
            &Production::Unit("legion".into())
        )
        .is_ok()
    );
    assert!(
        c6_sim::query::can_produce(
            &sim.rules,
            &sim.game,
            city,
            &Production::Unit("warrior".into())
        )
        .is_err()
    );

    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);

    let spawned = defenders(&sim.game, city);
    assert_eq!(spawned.len(), 2);
    assert!(spawned.iter().all(|&(_, kind, _)| kind == "swordsman"));
}

#[test]
fn stock_revolt_breaks_combat_ties_in_definition_order_after_trainability() {
    for (iron, expected_kind) in [(0, "warrior"), (20, "swordsman")] {
        let (mut sim, city) = pressured_city();
        let rules = std::sync::Arc::make_mut(&mut sim.rules);
        rules.units.get_mut("warrior").unwrap().melee = rules.units["swordsman"].melee;
        let previous = sim.game.players.get_mut(OUTGOING).unwrap();
        previous.civilization = "france".into();
        previous.leader = "catherine_de_medici".into();
        previous.technologies.insert("iron_working".into());
        if iron > 0 {
            previous.resources.insert("iron".into(), iron);
        }

        diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);

        let spawned = defenders(&sim.game, city);
        assert_eq!(spawned.len(), 2);
        assert!(spawned.iter().all(|&(_, kind, _)| kind == expected_kind));
    }
}

#[test]
fn authored_revolt_uses_owned_land_and_allows_fewer_defenders() {
    for terrain in [Terrain::Grassland, Terrain::Mountain] {
        let (mut sim, city) = pressured_city();
        std::sync::Arc::make_mut(&mut sim.rules).id = "authored".into();
        let center = sim.game.cities.get(city).unwrap().plot;
        let coastal = PlotId(38);
        let last = PlotId(55);
        let occupant = support::unit(&mut sim, OUTGOING.0, "warrior", center);
        sim.game.board.get_mut(coastal).unwrap().terrain = Terrain::Coast;
        sim.game.board.get_mut(last).unwrap().terrain = terrain;
        assert!(sim.game.board.neighbors(center).iter().any(|&plot| {
            let tile = sim.game.board.get(plot).unwrap();
            tile.terrain == Terrain::Grassland && tile.owner.is_none()
        }));
        diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);

        let spawned = defenders(&sim.game, city);
        assert_eq!(spawned.len(), usize::from(terrain == Terrain::Grassland));
        if let Some(&(_, kind, plot)) = spawned.first() {
            assert_eq!((kind, plot), ("warrior", last));
        }
        assert_eq!(sim.game.units.get(occupant).unwrap().plot, center);
    }
}

#[test]
fn stock_revolt_skips_districts_and_occupied_plots_and_searches_beyond_city_territory() {
    for foreign_plot_open in [true, false] {
        let (mut sim, city) = pressured_city();
        let center = sim.game.cities.get(city).unwrap().plot;
        let occupied = PlotId(23);
        let foreign = PlotId(22);
        let neutral = PlotId(70);
        let beyond_range = PlotId(35);
        assert_eq!(sim.game.board.distance(center, neutral), Some(2));
        assert_eq!(sim.game.board.distance(center, beyond_range), Some(4));

        for tile in &mut sim.game.board.plots {
            if tile.city.is_none() && tile.district.is_none() {
                tile.terrain = Terrain::Mountain;
            }
        }
        for plot in [occupied, neutral, beyond_range] {
            sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Grassland;
        }
        let foreign_tile = sim.game.board.get_mut(foreign).unwrap();
        foreign_tile.owner = Some(CHALLENGER);
        if foreign_plot_open {
            foreign_tile.terrain = Terrain::Grassland;
        }
        let civilian = support::unit(&mut sim, OUTGOING.0, "builder", occupied);

        diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);

        let spawned = defenders(&sim.game, city)
            .into_iter()
            .map(|(_, _, plot)| plot)
            .collect::<Vec<_>>();
        let expected = if foreign_plot_open {
            vec![foreign, neutral]
        } else {
            vec![neutral]
        };
        assert_eq!(spawned, expected);
        assert_eq!(sim.game.units.get(civilian).unwrap().plot, occupied);
    }
}

#[test]
fn court_of_love_spawns_defenders_only_after_refusal() {
    for accept in [true, false] {
        let (mut sim, city) = pressured_city();
        let challenger = sim.game.players.get_mut(CHALLENGER).unwrap();
        challenger.civilization = "france".into();
        challenger.leader = "eleanor".into();
        diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
        assert_eq!(
            sim.game.systems.diplomacy.defections[&city].kind,
            DefectionKind::CourtOfLove
        );
        assert!(sim.game.units.is_empty());
        assert_eq!(sim.game.cities.get(city).unwrap().owner, CHALLENGER);
        let command = Command::RespondDefection { city, accept };
        diplomacy::validate(&sim.rules, &sim.game, CHALLENGER, &command).unwrap();
        diplomacy::apply(&sim.rules, &mut sim.game, CHALLENGER, command);

        if accept {
            assert_eq!(sim.game.cities.get(city).unwrap().owner, CHALLENGER);
            assert!(sim.game.units.is_empty());
        } else {
            assert_eq!(defenders(&sim.game, city).len(), 2);
        }
    }
}

#[test]
fn successful_foment_unrest_deploys_defenders_at_loyalty_settlement() {
    let (mut sim, city) = pressured_city();
    let center = sim.game.cities.get(city).unwrap().plot;
    let spy_id = support::unit(&mut sim, CHALLENGER.0, "spy", center);
    let mission = Mission::FomentUnrest;
    sim.game.systems.espionage.spies.insert(
        spy_id,
        Spy {
            owner: CHALLENGER,
            level: 3,
            promotions: espionage::PROMOTIONS.into_iter().take(3).collect(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Default::default(),
            intel: vec![],
            status: MissionState::Active {
                city,
                owner: OUTGOING,
                mission,
                district: None,
                due: sim.game.turn,
            },
        },
    );
    let seed = (0..1000)
        .find(|&seed| Rng::new(seed).below(216).unwrap() == 215)
        .unwrap();
    sim.game.rng.gameplay = Rng::new(seed);
    let mut expected_rng = sim.game.rng.clone();
    expected_rng.gameplay.below(216).unwrap();

    espionage::on_player_turn(&sim.rules, &mut sim.game, CHALLENGER);
    let target = sim.game.cities.get(city).unwrap();
    assert_eq!((target.owner, target.loyalty), (OUTGOING, 0));
    assert_eq!(sim.game.units.len(), 1);
    assert_eq!(sim.game.rng, expected_rng);

    sim.game.turn += 1;
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    let spawned = defenders(&sim.game, city);
    assert_eq!(spawned.len(), 2);
    assert_eq!(spawned[0].2, PlotId(23));
    assert_eq!(sim.game.rng, expected_rng);
}

#[test]
fn military_capture_does_not_grant_revolt_defenders() {
    let (mut sim, _, city, _, _) = support::fixture();
    let target = sim.game.cities.get_mut(city).unwrap();
    target.loyalty = 0;
    target.hp = 1;
    let from = PlotId(40);
    let attacker = support::unit(&mut sim, CHALLENGER.0, "tank", from);
    sim.execute(
        CHALLENGER,
        support::attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().owner, CHALLENGER);
    assert_eq!(sim.game.units.len(), 1);
}

const REINFORCEMENT_CENTER: PlotId = PlotId(68);
const REINFORCEMENT_PLOT: PlotId = PlotId(52);
const RANGED_DRAW: u64 = 0x838ccd13;
const LIGHT_CAVALRY_DRAW: u64 = 0xc5531b80;

fn reinforcement_fixture() -> (Simulator, CityId, PlayerId) {
    reinforcement_fixture_with(|_, _| {})
}

fn reinforcement_fixture_with(
    before_revolt: impl FnOnce(&mut Simulator, CityId),
) -> (Simulator, CityId, PlayerId) {
    let (mut sim, ..) = support::fixture();
    sim.game.board.wrap_x = false;
    let source = support::city(&mut sim.game, CHALLENGER.0, PlotId(73));
    sim.game.cities.get_mut(source).unwrap().population = 60;
    let city = support::city(&mut sim.game, OUTGOING.0, REINFORCEMENT_CENTER);
    let target = sim.game.cities.get_mut(city).unwrap();
    target.population = 1;
    target.set_loyalty(1);
    for (actor, other) in [(CHALLENGER, OUTGOING), (OUTGOING, CHALLENGER)] {
        let player = sim.game.players.get_mut(actor).unwrap();
        player.met.insert(other);
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    assert!(diplomacy::loyalty_change(&sim.rules, &sim.game, city) < 0);
    crate::disable_domination(&mut sim.game);
    before_revolt(&mut sim, city);
    diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, city);
    let owner = sim.game.cities.get(city).unwrap().owner;
    assert_eq!(
        defenders(&sim.game, city)
            .into_iter()
            .map(|(_, name, plot)| (name, plot))
            .collect::<Vec<_>>(),
        [("warrior", PlotId(84)), ("warrior", PlotId(67))]
    );
    for (_, state) in sim.game.cities.iter_mut() {
        state.population = 1;
        state.workforce = None;
        state.worked_plots.clear();
    }
    let cities = sim.game.players.get(OUTGOING).unwrap().cities.clone();
    // Stock cities draw a border nomination on activation. Occupy the remaining
    // frontier so the fixture isolates the reinforcement draws.
    let frontier: std::collections::BTreeSet<_> = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .flat_map(|&plot| sim.game.board.neighbors(plot))
        .filter(|&plot| sim.game.board.get(plot).unwrap().owner.is_none())
        .collect();
    for plot in frontier {
        sim.game.board.get_mut(plot).unwrap().owner = Some(OUTGOING);
        sim.game
            .cities
            .get_mut(cities[0])
            .unwrap()
            .territory
            .insert(plot);
    }
    for city in cities {
        production::select(
            &sim.rules,
            &mut sim.game,
            city,
            Production::Unit("warrior".into()),
        )
        .unwrap();
    }
    sim.game.systems.district_pricing = Default::default();
    (Simulator::new(sim.rules, sim.game).unwrap(), city, owner)
}

fn activate_free_cities(sim: &mut Simulator, owner: PlayerId) {
    sim.game.turn += 1;
    support::activate(sim, OUTGOING);
    let report = sim.execute(OUTGOING, engine::Command::EndTurn).unwrap();
    assert_eq!(report.next_player, Some(owner));
}

fn reinforcement_counter(game: &Game, city: CityId) -> u32 {
    game.systems
        .npc
        .free_city_reinforcements
        .for_city(city)
        .unwrap()
        .turns_since_attempt
}

#[test]
fn stock_free_city_revolt_clears_orders_and_banks_unassigned_production() {
    let warrior = Production::Unit("warrior".into());
    let (mut sim, city, owner) = reinforcement_fixture_with(|sim, city| {
        support::activate(sim, OUTGOING);
        sim.execute(
            OUTGOING,
            engine::Command::SetProduction {
                city,
                production: warrior.clone(),
            },
        )
        .unwrap();
        production::add(&sim.rules, &mut sim.game, city, 300).unwrap();
        sim.execute(
            OUTGOING,
            engine::Command::EditProductionQueue {
                city,
                edit: production::QueueEdit::Append {
                    item: Production::Building("monument".into()),
                },
            },
        )
        .unwrap();
        let state = sim.game.cities.get(city).unwrap();
        assert!(!state.production_bank.queue.is_empty());
        assert_eq!(
            state
                .production_bank
                .exact_investment(&warrior)
                .hundredths(),
            300
        );
    });
    let state = sim.game.cities.get(city).unwrap();
    assert!(state.production.is_none());
    assert!(state.production_bank.queue.is_empty());
    assert!(state.production_bank.investments.is_empty());
    assert_eq!(
        state.production_bank.overflow,
        production::ProductionWork::ZERO
    );

    // Incoming research alone cannot add walls to the revolt's saved choices.
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .technologies
        .insert("masonry".into());
    activate_free_cities(&mut sim, owner);
    let state = sim.game.cities.get(city).unwrap();
    let carry = state.production_bank.overflow.raw_q8();
    assert!(carry > 0);
    assert!(state.production.is_none());
    for unit in associated_defenders(&sim.game, city) {
        sim.execute(owner, engine::Command::DisbandUnit { unit })
            .unwrap();
    }
    let view = sim.player_view().unwrap();
    assert!(view.obligations().is_empty());
    let command = NpcPolicy::new(1).choose_view(&view).unwrap();
    assert!(!matches!(
        command,
        Some(engine::Command::SetProduction { .. } | engine::Command::EditProductionQueue { .. })
    ));

    for activation in 2..=5 {
        activate_free_cities(&mut sim, owner);
        let state = sim.game.cities.get(city).unwrap();
        assert!(state.production.is_none());
        assert_eq!(state.production_bank.overflow.raw_q8(), carry * activation);
    }

    sim.execute(
        owner,
        engine::Command::SetProduction {
            city,
            production: warrior.clone(),
        },
    )
    .unwrap();
    activate_free_cities(&mut sim, owner);
    let state = sim.game.cities.get(city).unwrap();
    assert_eq!(state.production, Some(warrior.clone()));
    assert!(state.production_bank.exact_investment(&warrior).raw_q8() > 0);
}

#[test]
fn stock_free_city_uses_saved_walls_with_current_research_and_prerequisites() {
    let (sim, city, owner) = reinforcement_fixture_with(|sim, _| {
        sim.game
            .players
            .get_mut(OUTGOING)
            .unwrap()
            .technologies
            .extend(["masonry".into(), "castles".into()]);
    });
    let state = sim.game.cities.get(city).unwrap();
    assert!(state.production.is_none());
    assert_eq!(
        sim.game
            .systems
            .npc
            .free_city_reinforcements
            .for_city(city)
            .unwrap()
            .defensive_buildings,
        ["ancient_walls".into(), "medieval_walls".into()].into()
    );
    let snapshot = sim.snapshot_json().unwrap();
    let mut sim = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    activate_free_cities(&mut sim, owner);
    assert!(sim.game.cities.get(city).unwrap().production.is_none());

    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .technologies
        .extend(["masonry".into(), "castles".into(), "siege_tactics".into()]);
    let ancient = Production::Building("ancient_walls".into());
    let medieval = Production::Building("medieval_walls".into());
    activate_free_cities(&mut sim, owner);
    let state = sim.game.cities.get(city).unwrap();
    assert_eq!(state.production, Some(ancient.clone()));
    assert_eq!(
        state.production_bank.exact_investment(&ancient),
        production::ProductionWork::ZERO
    );
    assert!(state.production_bank.overflow.raw_q8() > 0);

    production::add(
        &sim.rules,
        &mut sim.game,
        city,
        sim.rules.buildings["ancient_walls"].cost,
    )
    .unwrap();
    activate_free_cities(&mut sim, owner);
    let state = sim.game.cities.get(city).unwrap();
    assert_eq!(state.production, Some(medieval.clone()));
    assert_eq!(
        state.production_bank.exact_investment(&medieval),
        production::ProductionWork::ZERO
    );
    production::add(
        &sim.rules,
        &mut sim.game,
        city,
        sim.rules.buildings["medieval_walls"].cost,
    )
    .unwrap();
    activate_free_cities(&mut sim, owner);
    assert!(sim.game.cities.get(city).unwrap().production.is_none());
}

#[test]
fn stock_free_city_repairs_districts_then_buildings_in_definition_order() {
    let (mut sim, city, owner) = reinforcement_fixture_with(|sim, city| {
        for (kind, plot) in [
            (DistrictKind::Encampment, PlotId(69)),
            (DistrictKind::Campus, PlotId(70)),
        ] {
            let id = support::district(&sim.rules, &mut sim.game, city, kind.as_str(), plot, true);
            sim.game.districts.get_mut(id).unwrap().pillaged = true;
        }
        let center = support::center(&sim.game, city);
        let buildings = &mut sim.game.districts.get_mut(center).unwrap().buildings;
        for key in ["granary", "monument"] {
            buildings.install(key.into());
            buildings.set_pillaged(key, true);
        }
        sim.game
            .players
            .get_mut(OUTGOING)
            .unwrap()
            .technologies
            .insert("masonry".into());
    });
    sim.game
        .players
        .get_mut(owner)
        .unwrap()
        .technologies
        .extend(["masonry".into(), "pottery".into()]);
    let center = support::center(&sim.game, city);
    let district = |sim: &Simulator, plot| sim.game.board.get(plot).unwrap().district.unwrap();
    let choices = [
        Production::Repair(RepairTarget::District(district(&sim, PlotId(70)))),
        Production::Repair(RepairTarget::District(district(&sim, PlotId(69)))),
        Production::Repair(RepairTarget::Building {
            district: center,
            building: "monument".into(),
        }),
        Production::Repair(RepairTarget::Building {
            district: center,
            building: "granary".into(),
        }),
        Production::Building("ancient_walls".into()),
    ];
    for item in choices {
        activate_free_cities(&mut sim, owner);
        let state = sim.game.cities.get(city).unwrap();
        assert_eq!(state.production, Some(item.clone()));
        assert_eq!(
            state.production_bank.exact_investment(&item),
            production::ProductionWork::ZERO
        );
        let cost =
            c6_sim::query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
        production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    }
}

#[test]
fn stock_free_city_skips_a_district_type_with_an_intact_instance() {
    let (mut sim, city, owner) = reinforcement_fixture_with(|sim, city| {
        let pillaged = support::district(
            &sim.rules,
            &mut sim.game,
            city,
            DistrictKind::Campus.as_str(),
            PlotId(69),
            true,
        );
        support::district(
            &sim.rules,
            &mut sim.game,
            city,
            DistrictKind::Campus.as_str(),
            PlotId(70),
            true,
        );
        sim.game.districts.get_mut(pillaged).unwrap().pillaged = true;
        let center = support::center(&sim.game, city);
        let buildings = &mut sim.game.districts.get_mut(center).unwrap().buildings;
        buildings.install("monument".into());
        buildings.set_pillaged("monument", true);
    });
    activate_free_cities(&mut sim, owner);
    assert_eq!(
        sim.game.cities.get(city).unwrap().production,
        Some(Production::Repair(RepairTarget::Building {
            district: support::center(&sim.game, city),
            building: "monument".into(),
        }))
    );
}

#[test]
fn stock_reinforcements_attempt_on_fifth_activation_and_use_the_revolt_roster_after_restore() {
    let (mut sim, city, owner) = reinforcement_fixture();
    sim.game
        .players
        .get_mut(OUTGOING)
        .unwrap()
        .technologies
        .extend(["archery".into(), "horseback_riding".into()]);
    for expected in 1..=4 {
        activate_free_cities(&mut sim, owner);
        assert_eq!(reinforcement_counter(&sim.game, city), expected);
        assert_eq!(associated_defenders(&sim.game, city).len(), 2);
    }
    let snapshot = sim.snapshot_json().unwrap();
    for (seed, next_rng, expected) in [
        (2, RANGED_DRAW, Some("slinger")),
        (3, LIGHT_CAVALRY_DRAW, None),
    ] {
        let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        restored.game.rng.gameplay = Rng::stock_gameplay(seed);
        activate_free_cities(&mut restored, owner);
        assert_eq!(restored.game.rng.gameplay.state, next_rng);
        assert_eq!(reinforcement_counter(&restored.game, city), 0);
        let defenders = defenders(&restored.game, city);
        assert_eq!(defenders.len(), 2 + usize::from(expected.is_some()));
        if let Some(kind) = expected {
            let (id, name, plot) = defenders[2];
            assert_eq!((name, plot), (kind, REINFORCEMENT_PLOT));
            assert_eq!(restored.game.systems.npc.free_city_defenders[&id], city);
            let unit = restored.game.units.get(id).unwrap();
            assert_eq!(unit.hp, 100);
            assert_eq!(unit.movement, c6_sim::MovementPoints::from_whole(2));
            assert_eq!(unit.attacks_remaining, 1);
        }
        activate_free_cities(&mut restored, owner);
        assert_eq!(reinforcement_counter(&restored.game, city), 1);
        assert_eq!(restored.game.rng.gameplay.state, next_rng);
    }
}

#[test]
fn old_free_city_save_keeps_defenders_without_inventing_a_revolt_roster() {
    let (sim, city, owner) = reinforcement_fixture();
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&sim.snapshot_json().unwrap()).unwrap();
    snapshot["game"]["systems"]["npc"]
        .as_object_mut()
        .unwrap()
        .remove("free_city_reinforcements");
    let mut restored =
        Simulator::from_snapshot_json(sim.rules.clone(), &snapshot.to_string()).unwrap();
    restored.game.rng.gameplay = Rng::stock_gameplay(2);
    for _ in 0..6 {
        activate_free_cities(&mut restored, owner);
    }
    assert_eq!(associated_defenders(&restored.game, city).len(), 2);
    assert_eq!(restored.game.rng.gameplay.state, 2);
    assert!(
        restored
            .game
            .systems
            .npc
            .free_city_reinforcements
            .for_city(city)
            .is_none()
    );
}

#[test]
fn stock_reinforcement_cap_defers_the_attempt_until_an_associated_unit_is_lost() {
    let (mut sim, city, owner) = reinforcement_fixture();
    for plot in [140, 141, 142, 143] {
        let unit = support::unit(&mut sim, owner.0, "warrior", PlotId(plot));
        sim.game.systems.npc.free_city_defenders.insert(unit, city);
    }
    support::unit(&mut sim, owner.0, "warrior", PlotId(144));
    sim.game.rng.gameplay = Rng::stock_gameplay(2);
    for expected in 1..=6 {
        activate_free_cities(&mut sim, owner);
        assert_eq!(reinforcement_counter(&sim.game, city), expected);
        assert_eq!(sim.game.rng.gameplay.state, 2);
        assert_eq!(associated_defenders(&sim.game, city).len(), 6);
    }
    let unit = *associated_defenders(&sim.game, city).last().unwrap();
    sim.execute(owner, engine::Command::DisbandUnit { unit })
        .unwrap();
    activate_free_cities(&mut sim, owner);
    assert_eq!(reinforcement_counter(&sim.game, city), 0);
    assert_eq!(sim.game.rng.gameplay.state, RANGED_DRAW);
    assert_eq!(associated_defenders(&sim.game, city).len(), 6);
}

#[test]
fn stock_free_cities_attempt_a_builder_for_foreign_repairs_without_drawing_a_class() {
    let (mut sim, city, owner) = reinforcement_fixture();
    let repair = PlotId(71);
    assert_eq!(
        sim.game.board.distance(REINFORCEMENT_CENTER, repair),
        Some(3)
    );
    sim.game.board.get_mut(repair).unwrap().owner = Some(CHALLENGER);
    sim.game.board.get_mut(repair).unwrap().improvement = Some(c6_sim::model::Improvement {
        kind: "farm".into(),
        pillaged: true,
    });
    for _ in 0..4 {
        activate_free_cities(&mut sim, owner);
    }
    sim.game.rng.gameplay = Rng::stock_gameplay(2);
    activate_free_cities(&mut sim, owner);
    assert_eq!(reinforcement_counter(&sim.game, city), 0);
    assert_eq!(sim.game.rng.gameplay.state, 2);
    let (builder, kind, plot) = defenders(&sim.game, city)[2];
    assert_eq!((kind, plot), ("builder", REINFORCEMENT_PLOT));
    assert_eq!(sim.game.units.get(builder).unwrap().charges, 3);

    for _ in 0..5 {
        activate_free_cities(&mut sim, owner);
    }
    assert_eq!(reinforcement_counter(&sim.game, city), 0);
    assert_eq!(sim.game.rng.gameplay.state, RANGED_DRAW);
    assert_eq!(defenders(&sim.game, city)[3].1, "slinger");
}

#[test]
fn stock_free_city_builder_skips_with_a_pillaged_farm_in_its_city() {
    use c6_sim::policy::{NpcPolicy, Policy};

    for farm in [REINFORCEMENT_PLOT, PlotId(69)] {
        let (mut sim, city, owner) = reinforcement_fixture();
        let challenger_cities = sim.game.players.get(CHALLENGER).unwrap().cities.clone();
        for city in challenger_cities {
            production::select(
                &sim.rules,
                &mut sim.game,
                city,
                Production::Unit("warrior".into()),
            )
            .unwrap();
        }
        assert_eq!(sim.game.board.distance(REINFORCEMENT_CENTER, farm), Some(1));
        for (_, state) in sim.game.cities.iter_mut() {
            state.territory.remove(&farm);
        }
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .territory
            .insert(farm);
        let tile = sim.game.board.get_mut(farm).unwrap();
        tile.owner = Some(owner);
        tile.improvement = Some(c6_sim::model::Improvement {
            kind: "farm".into(),
            pillaged: true,
        });
        for _ in 0..5 {
            activate_free_cities(&mut sim, owner);
        }
        let (builder, kind, spawn) = defenders(&sim.game, city)[2];
        assert_eq!((kind, spawn), ("builder", REINFORCEMENT_PLOT));
        let player = sim.game.players.get_mut(owner).unwrap();
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
        production::select(
            &sim.rules,
            &mut sim.game,
            city,
            Production::Unit("warrior".into()),
        )
        .unwrap();
        for unit in associated_defenders(&sim.game, city) {
            if unit != builder {
                sim.execute(owner, engine::Command::DisbandUnit { unit })
                    .unwrap();
            }
        }

        let repair = engine::Command::RepairTile { builder };
        let skip = engine::Command::SkipUnit { unit: builder };
        let mut policy = NpcPolicy::new(0);
        let mut warrior = None;
        for activation in 0..2 {
            let view = sim.player_view().unwrap();
            assert!(view.is_visible(farm));
            if let Some(warrior) = warrior {
                assert!(c6_sim::visibility::unit_visible(
                    &sim.rules, &sim.game, owner, warrior
                ));
                assert!(c6_sim::systems::is_at_war(&sim.game, owner, CHALLENGER));
            }
            assert_eq!(view.allows(&repair).unwrap(), spawn == farm);
            assert_eq!(policy.choose_view(&view).unwrap(), Some(skip.clone()));
            sim.execute(owner, skip.clone()).unwrap();
            let unit = sim.game.units.get(builder).unwrap();
            assert_eq!(unit.plot, spawn);
            assert_eq!(unit.charges, 3);
            assert_eq!(unit.standing_order, c6_sim::model::StandingOrder::Hold);
            assert!(
                sim.game
                    .board
                    .get(farm)
                    .unwrap()
                    .improvement
                    .as_ref()
                    .unwrap()
                    .pillaged
            );
            if activation == 0 {
                let hostile_plot = PlotId(53);
                assert_eq!(sim.game.board.distance(spawn, hostile_plot), Some(1));
                warrior = Some(support::unit(
                    &mut sim,
                    CHALLENGER.0,
                    "warrior",
                    hostile_plot,
                ));
            }
            for actor in [owner, CHALLENGER, OUTGOING] {
                sim.execute(actor, engine::Command::EndTurn).unwrap();
            }
            assert_eq!(sim.game.active_player, owner);
        }
        if spawn == farm {
            sim.execute(owner, repair).unwrap();
            assert!(
                !sim.game
                    .board
                    .get(farm)
                    .unwrap()
                    .improvement
                    .as_ref()
                    .unwrap()
                    .pillaged
            );
        }
    }
}

#[test]
fn stock_free_city_repairs_use_the_previous_priority_cache_and_current_target_plot() {
    for (seen_before_attempt, current, expected) in [
        (false, PlotId(70), "builder"),
        (true, PlotId(70), "slinger"),
        (true, PlotId(74), "builder"),
    ] {
        let (mut sim, city, owner) = reinforcement_fixture();
        sim.game.board.get_mut(PlotId(71)).unwrap().improvement =
            Some(c6_sim::model::Improvement {
                kind: "farm".into(),
                pillaged: true,
            });
        for _ in 0..3 {
            activate_free_cities(&mut sim, owner);
        }
        let target = seen_before_attempt
            .then(|| support::unit(&mut sim, CHALLENGER.0, "warrior", PlotId(70)));
        activate_free_cities(&mut sim, owner);
        if let Some(target) = target {
            assert!(c6_sim::visibility::unit_visible(
                &sim.rules, &sim.game, owner, target
            ));
            sim.game.units.get_mut(target).unwrap().plot = current;
        } else {
            support::unit(&mut sim, CHALLENGER.0, "warrior", current);
        }
        sim.game.rng.gameplay = Rng::stock_gameplay(2);
        activate_free_cities(&mut sim, owner);
        assert_eq!(reinforcement_counter(&sim.game, city), 0);
        assert_eq!(defenders(&sim.game, city)[2].1, expected);
        assert_eq!(
            sim.game.rng.gameplay.state,
            if expected == "slinger" {
                RANGED_DRAW
            } else {
                2
            }
        );
    }
}

#[test]
fn stock_free_city_target_memory_is_limited_to_one_targets_activation() {
    for (visible_at, expected) in [(2, "builder"), (3, "slinger")] {
        let (mut sim, city, owner) = reinforcement_fixture();
        sim.game.board.get_mut(PlotId(71)).unwrap().improvement =
            Some(c6_sim::model::Improvement {
                kind: "farm".into(),
                pillaged: true,
            });
        for _ in 1..visible_at {
            activate_free_cities(&mut sim, owner);
        }
        let target = support::unit(&mut sim, CHALLENGER.0, "warrior", PlotId(70));
        // The stronger defender gets the visible plot target, but the weaker unit is
        // still remembered if it moves into fog and the stronger defender leaves.
        let stronger = support::unit(&mut sim, OUTGOING.0, "tank", PlotId(70));
        activate_free_cities(&mut sim, owner);
        assert!(c6_sim::visibility::unit_visible(
            &sim.rules, &sim.game, owner, target
        ));
        sim.game.units.get_mut(target).unwrap().plot = PlotId(71);
        sim.game.units.get_mut(stronger).unwrap().plot = PlotId(79);
        sim.game.board.get_mut(PlotId(70)).unwrap().terrain = Terrain::Mountain;
        for _ in visible_at..4 {
            activate_free_cities(&mut sim, owner);
            assert!(!c6_sim::visibility::unit_visible(
                &sim.rules, &sim.game, owner, target
            ));
        }
        let snapshot = sim.snapshot_json().unwrap();
        let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
        restored.game.rng.gameplay = Rng::stock_gameplay(2);
        activate_free_cities(&mut restored, owner);
        assert_eq!(reinforcement_counter(&restored.game, city), 0);
        assert_eq!(defenders(&restored.game, city)[2].1, expected);
    }
}

#[test]
fn stock_free_cities_consume_the_class_draw_when_no_deployment_plot_is_open() {
    let (mut sim, city, owner) = reinforcement_fixture();
    for _ in 0..4 {
        activate_free_cities(&mut sim, owner);
    }
    let unoccupied: Vec<_> = sim
        .game
        .board
        .ids()
        .filter(|&plot| {
            sim.game.board.distance(REINFORCEMENT_CENTER, plot).unwrap() <= 3
                && sim.game.board.get(plot).unwrap().district.is_none()
                && sim.game.units.ids_at_plot_in_entry_order(plot).is_empty()
        })
        .collect();
    for plot in unoccupied {
        sim.game.board.get_mut(plot).unwrap().terrain = Terrain::Mountain;
    }
    sim.game.rng.gameplay = Rng::stock_gameplay(2);
    activate_free_cities(&mut sim, owner);
    assert_eq!(reinforcement_counter(&sim.game, city), 0);
    assert_eq!(sim.game.rng.gameplay.state, RANGED_DRAW);
    assert_eq!(associated_defenders(&sim.game, city).len(), 2);
}
