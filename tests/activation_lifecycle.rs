use c6_sim::model::UnitKind;
use c6_sim::model::ResourceKind;
use crate::city_state_opening::found_city_state_capital;
use c6_sim::city_economy::FoodBank;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::{
    RouteTier, city_economy,
    civilization::CivilizationSelection,
    culture::{self, Class, Payment},
    engine::{
        AttackTarget, Command, DecisionSession, Obligation, Report, ResolutionPhase, Simulator,
    },
    geography::Discovery,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{
        Era, Feature, Game, MapSize, Phase, PlayerKind, Production, StandingOrder, Terrain,
        Treasury, Unit, VictoryConditions,
    },
    modifier::{Operation, RecipientCondition, RecipientKind, Rule, Value},
    ordinary_content::{
        PendingUnitGrant, UnitGrantSource, WonderGrant, WonderPlacement, pending_unit_grants,
    },
    policy::{NpcPolicy, Policy},
    production, query,
    research::{self, ResearchKind, ResearchWork},
    rules::{Ruleset, WonderDef},
    setup::{
        GameConfig, GameDifficulty, GameSpeed, MapProfile, Rainfall, StartEra, StartPosition,
        new_game, new_game_with_roster,
    },
    systems::SystemCommand,
    visibility,
    yields::Yields,
};
use std::sync::Arc;

fn fixture(major_players: u32, city_states: u32) -> Simulator {
    fixture_with_rules(Ruleset::stock(), major_players, city_states)
}

fn fixture_with_rules(rules: Ruleset, major_players: u32, city_states: u32) -> Simulator {
    let rules = Arc::new(rules);
    let game = new_game(
        &rules,
        GameConfig {
            major_players,
            city_states,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

fn select_research(sim: &mut Simulator, actor: PlayerId) {
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    )
    .unwrap();
    if sim
        .game
        .players
        .get(actor)
        .unwrap()
        .civic_research
        .selected
        .is_none()
    {
        sim.execute(
            actor,
            Command::ChooseCivic {
                civic: CivicId::CodeOfLaws,
            },
        )
        .unwrap();
    }
}

fn player_of_kind(game: &Game, kind: PlayerKind) -> PlayerId {
    game.players
        .iter()
        .find_map(|(id, player)| (player.kind == kind).then_some(id))
        .unwrap()
}

fn end_turn_through_free_cities(sim: &mut Simulator, outgoing: PlayerId) -> Report {
    let free_cities = player_of_kind(&sim.game, PlayerKind::FreeCities);
    let turn = sim.game.turn;
    let report = sim.execute(outgoing, Command::EndTurn).unwrap();
    assert_eq!(
        (report.round, report.next_player),
        (turn, Some(free_cities))
    );
    let player = sim.game.players.get(free_cities).unwrap();
    assert!(player.cities.is_empty() && player.units.is_empty());
    sim.execute(free_cities, Command::EndTurn).unwrap()
}

fn add_ship(sim: &mut Simulator, owner: PlayerId, kind: UnitKind, plot: PlotId) -> UnitId {
    let id = sim.game.units.insert(Unit {
        owner,
        kind,
        plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(sim.rules.units[kind].movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    sim.game.players.get_mut(owner).unwrap().units.push(id);
    id
}

#[test]
fn ancient_stock_majors_start_with_code_of_laws_in_their_civic_queue() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(&rules, GameConfig::default()).unwrap();
    assert_eq!(game.active_player, PlayerId(0));
    for (_, player) in game.players.iter() {
        let expected =
            (player.kind == PlayerKind::Major).then_some(ResearchKey::Civic(CivicId::CodeOfLaws));
        assert!(player.civic_research.scheduled().copied().eq(expected));
        assert!(player.civic_research.destination.is_none());
        assert!(
            player
                .civic_research
                .investments
                .get(&ResearchKey::Civic(CivicId::CodeOfLaws))
                .is_none()
        );
        assert!(!player.civics.contains(&CivicId::CodeOfLaws));
        assert!(player.research.selected.is_none());
    }
    let sim = Simulator::new(Arc::clone(&rules), game).unwrap();
    let snapshot = sim.snapshot_json().unwrap();
    let resumed = Simulator::from_snapshot_json(rules, &snapshot).unwrap();
    assert_eq!(resumed.snapshot_json().unwrap(), snapshot);
    for sim in [&sim, &resumed] {
        let view = sim.player_view().unwrap();
        assert_eq!((view.turn(), view.player()), (1, PlayerId(0)));
        assert_eq!(
            view.research_queue(ResearchKind::Civic),
            [ResearchKey::Civic(CivicId::CodeOfLaws)]
        );
        assert!(view.research_queue(ResearchKind::Technology).is_empty());
        assert!(view.obligations().is_empty());
        assert!(view.can_end_turn());
        let choose_again = Command::ChooseCivic {
            civic: CivicId::CodeOfLaws,
        };
        assert!(!view.allows(&choose_again).unwrap());
        assert!(sim.validate(view.player(), &choose_again).is_err());
        assert!(sim.game.flow.pending_events.is_empty());
    }
}

#[test]
fn opening_discovery_credits_foreign_trade_before_any_command() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game(
        &rules,
        GameConfig {
            seed: 5,
            map_seed: Some(2), // Opening sight crosses a continent boundary.
            ..Default::default()
        },
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let actor = PlayerId(0);
    let view = sim.player_view().unwrap();
    assert_eq!((view.turn(), view.player()), (1, actor));
    assert!(sim.game.systems.geography.discoveries.iter().any(|discovery| {
        matches!(discovery, Discovery::Continent { player, foreign: true, .. } if *player == actor)
    }));
    let player = sim.game.players.get(actor).unwrap();
    assert!(player.boosted_civics.contains(&CivicId::ForeignTrade));
    let credit = player.civic_research.investments[&ResearchKey::Civic(CivicId::ForeignTrade)];
    assert_eq!(credit, 1_500);
    assert_eq!(
        view.research_queue(ResearchKind::Civic),
        [ResearchKey::Civic(CivicId::CodeOfLaws)]
    );
    assert_eq!(sim.game.flow.phase, ResolutionPhase::Decisions);
    assert!(sim.game.flow.pending_events.is_empty());

    let (unit, _) = view.owned_units().next().unwrap();
    let movement = sim.game.units.get(unit).unwrap().movement;
    let discoveries = sim.game.systems.geography.discoveries.clone();
    let rng = sim.game.rng.clone();
    let report = sim.execute(actor, Command::SkipUnit { unit }).unwrap();
    assert!(
        !report
            .events
            .iter()
            .any(|event| event == "Research boost: foreign_trade")
    );
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(
        player.civic_research.investments[&ResearchKey::Civic(CivicId::ForeignTrade)],
        credit
    );
    assert_eq!(sim.game.systems.geography.discoveries, discoveries);
    assert_eq!(sim.game.rng, rng);

    let snapshot = sim.snapshot_json().unwrap();
    let resumed = Simulator::from_snapshot_json(sim.rules.clone(), &snapshot).unwrap();
    assert_eq!(resumed.snapshot_json().unwrap(), snapshot);
    let held = resumed.game.units.get(unit).unwrap();
    assert_eq!(held.standing_order, c6_sim::model::StandingOrder::Hold);
    assert_eq!(held.movement, movement);
    assert_eq!(
        resumed
            .player_view()
            .unwrap()
            .research_queue(ResearchKind::Civic),
        [ResearchKey::Civic(CivicId::CodeOfLaws)]
    );
}

#[test]
fn babylon_opening_eureka_finishes_research_before_publication() {
    let rules = Ruleset::stock();
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            seed: 20,
            map_seed: Some(51), // Opening sight includes a Natural Wonder.
            major_players: 1,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
        &[CivilizationSelection {
            civilization: CivilizationKind::Babylon,
            leader: LeaderKind::Hammurabi,
        }],
    )
    .unwrap();
    let player = game.players.get(game.active_player).unwrap();
    assert!(player.boosted_techs.contains(&TechnologyId::Astrology));
    assert!(player.technologies.contains(&TechnologyId::Astrology));
    assert_eq!(game.flow.phase, ResolutionPhase::Decisions);
    assert!(game.flow.pending_events.is_empty());
}

#[test]
fn wonder_research_updates_personal_era_on_the_following_activation() {
    const WONDER: WonderKind = WonderKind::GreatLibrary;
    let mut rules = Ruleset::stock();
    rules.wonders.insert(
        WONDER,
        WonderDef {
            name: "Research Library".into(),
            cost: 2_000,
            placement: vec![WonderPlacement::Land],
            grants: vec![WonderGrant::Technology(1)],
            ..Default::default()
        },
    );
    let mut sim = fixture_with_rules(rules, 1, 0);
    sim.game.world.victory_conditions = VictoryConditions::from_enabled([]);
    let actor = PlayerId(0);
    let founder = settler(&sim, actor);
    let city = found_city(&mut sim, actor, founder);
    let plot = sim.game.cities.get(city).unwrap().plot;
    sim.game.board.get_mut(plot).unwrap().road = RouteTier::Ancient;
    // The wonder's one eligible grant is guaranteed to be a Classical Technology.
    let ancient = sim
        .rules
        .technologies
        .iter()
        .filter(|(_, def)| def.era == Era::Ancient)
        .map(|(key, _)| key.clone());
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .technologies
        .extend(ancient.into_iter().filter_map(|key| key.technology()));
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: TechnologyId::Engineering,
        },
    )
    .unwrap();

    let wonder = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .map(|&plot| Production::Wonder {
            kind: WONDER,
            plot,
            layout: Default::default(),
        })
        .find(|item| query::can_produce(&sim.rules, &sim.game, city, item).is_ok())
        .unwrap();
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: wonder.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &wonder).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost).unwrap();
    end_turn_through_free_cities(&mut sim, actor);

    assert_eq!(sim.game.world.wonders.get(&WONDER), Some(&city));
    let player = sim.game.players.get(actor).unwrap();
    assert_eq!(
        player
            .technologies
            .iter()
            .filter(|key| sim.rules.technologies[&(**key).into()].era == Era::Classical)
            .count(),
        1
    );
    assert_eq!(player.era, Era::Ancient);
    assert_eq!(sim.game.board.get(plot).unwrap().road, RouteTier::Ancient);

    if player.research.selected.is_none() {
        sim.execute(
            actor,
            Command::ChooseResearch {
                technology: TechnologyId::Shipbuilding,
            },
        )
        .unwrap();
    }
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    )
    .unwrap();
    end_turn_through_free_cities(&mut sim, actor);
    assert_eq!(sim.game.players.get(actor).unwrap().era, Era::Classical);
    assert_eq!(sim.game.board.get(plot).unwrap().road, RouteTier::Classical);
}

#[test]
fn naval_raider_stays_visible_to_opponent_until_its_next_activation() {
    let mut sim = fixture(2, 0);
    let (actor, other) = (PlayerId(0), PlayerId(1));
    let (raider_plot, target_plot) = (PlotId(0), PlotId(2));
    assert_eq!(sim.game.board.distance(raider_plot, target_plot), Some(2));
    for plot in [raider_plot, PlotId(1), target_plot] {
        let tile = sim.game.board.get_mut(plot).unwrap();
        tile.terrain = Terrain::Coast;
        tile.feature = None;
        tile.hills = false;
    }
    let raider = add_ship(&mut sim, actor, UnitKind::Privateer, raider_plot);
    let frigate = add_ship(&mut sim, other, UnitKind::Frigate, target_plot);
    sim.game.diplomacy.relation_mut(actor, other).at_war = true;
    visibility::refresh_visibility(&sim.rules, &mut sim.game);
    assert!(
        sim.game
            .players
            .get(other)
            .unwrap()
            .visible
            .contains(&raider_plot)
    );
    assert!(!visibility::unit_visible(
        &sim.rules, &sim.game, other, raider
    ));

    select_research(&mut sim, actor);
    sim.execute(
        actor,
        Command::Attack {
            mode: c6_sim::engine::AttackMode::Ranged,
            attacker: raider,
            target: AttackTarget::Unit(frigate),
        },
    )
    .unwrap();
    let spent_movement = sim.game.units.get(raider).unwrap().movement;
    assert_eq!(sim.game.units.get(raider).unwrap().attacks_remaining, 0);
    let report = sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (1, Some(other)));
    assert_eq!(sim.game.units.get(raider).unwrap().movement, spent_movement);
    assert_eq!(sim.game.units.get(raider).unwrap().attacks_remaining, 0);

    let view = sim.player_view().unwrap();
    assert!(
        view.entity_knowledge()
            .unwrap()
            .units
            .current(raider)
            .is_some()
    );
    let counterattack = Command::Attack {
        mode: c6_sim::engine::AttackMode::Ranged,
        attacker: frigate,
        target: AttackTarget::Unit(raider),
    };
    assert!(view.allows(&counterattack).unwrap());
    assert!(sim.validate(other, &counterattack).is_ok());

    select_research(&mut sim, other);
    let report = end_turn_through_free_cities(&mut sim, other);
    assert_eq!((report.round, report.next_player), (2, Some(actor)));
    let ready = sim.game.units.get(raider).unwrap();
    assert_eq!(ready.attacks_remaining, 1);
    assert_eq!(
        ready.movement,
        c6_sim::MovementPoints::from_whole(sim.rules.units[UnitKind::Privateer].movement)
    );
    assert!(
        sim.game
            .players
            .get(other)
            .unwrap()
            .visible
            .contains(&raider_plot)
    );
    let sightings = sim.game.systems.entity_knowledge.for_player(other).unwrap();
    assert!(sightings.units.current(raider).is_none());
    assert!(sightings.units.last_seen(raider).is_some());
}

#[test]
fn first_city_state_activation_credits_yields_and_production_once() {
    let mut sim = fixture(1, 1);
    let major = PlayerId(0);
    let owner = player_of_kind(&sim.game, PlayerKind::CityState);
    let city = found_city_state_capital(&mut sim, owner);
    assert!(c6_sim::capital::has_operational_palace(&sim.game, city));
    let item = Production::Unit(UnitKind::Warrior.into());
    production::select(&sim.rules, &mut sim.game, city, item).unwrap();
    let initial_food = sim.game.cities.get(city).unwrap().food;
    let opening = query::city_yields(&sim.rules, &sim.game, city);
    let production_rate = query::production_yield(&sim.rules, &sim.game, city, opening.production);
    assert!(production_rate > 0);

    select_research(&mut sim, major);
    let report = sim.execute(major, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (1, Some(owner)));
    let after_food = sim.game.cities.get(city).unwrap().food;
    assert!(after_food > initial_food);
    assert_eq!(production::progress(&sim.game, city), production_rate);
    assert_eq!(sim.player_view().unwrap().player(), owner);

    let saved = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &saved).unwrap();
    assert_eq!(restored.snapshot_json().unwrap(), saved);
    let report = end_turn_through_free_cities(&mut sim, owner);
    let restored_report = end_turn_through_free_cities(&mut restored, owner);
    assert_eq!((report.round, report.next_player), (2, Some(major)));
    assert_eq!(report.events, restored_report.events);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
    assert_eq!(sim.game.cities.get(city).unwrap().food, after_food);
    assert_eq!(production::progress(&sim.game, city), production_rate);
}

#[test]
fn granary_food_and_housing_feed_growth_before_borders_and_loyalty() {
    let mut sim = fixture(1, 0);
    sim.game.world.victory_conditions = VictoryConditions::from_enabled([]);
    let owner = PlayerId(0);
    let founder = settler(&sim, owner);
    let city = found_city(&mut sim, owner, founder);
    assert_eq!(sim.game.cities.get(city).unwrap().food, FoodBank::default());
    select_research(&mut sim, owner);
    c6_sim::engine::grant_research(
        &sim.rules,
        &mut sim.game,
        owner,
        &ResearchKey::Technology(TechnologyId::Pottery),
        false,
    )
    .unwrap();
    sim.execute(
        owner,
        Command::ChooseResearch {
            technology: TechnologyId::Mining,
        },
    )
    .unwrap();
    let item = Production::Building(BuildingKind::Granary);
    sim.execute(
        owner,
        Command::SetProduction {
            city,
            production: item.clone(),
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &item).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost - 1).unwrap();

    let original_housing = city_economy::housing_hundredths(&sim.rules, &sim.game, city);
    let c = sim.game.cities.get_mut(city).unwrap();
    c.housing_bonus += 2 - original_housing.div_euclid(100);
    c.loyalty = 75;
    let food_before = query::city_yields(&sim.rules, &sim.game, city).food;
    let growth_before = city_economy::growth_percent(&sim.rules, &sim.game, city);
    let mut completed = sim.game.clone();
    c6_sim::engine::grant_building(&sim.rules, &mut completed, city, BuildingKind::Granary)
        .unwrap();
    let food_after = query::city_yields(&sim.rules, &completed, city).food;
    let growth_after = city_economy::growth_percent(&sim.rules, &completed, city);
    assert!(food_after > food_before.max(200));
    assert!(growth_after > growth_before);
    let food_credit = FoodBank::from_hundredths(food_after - 200).raw_q8() * 192 / 256;
    assert!(food_credit > 0);
    sim.game.cities.get_mut(city).unwrap().food = FoodBank::from_raw_q8(15 * 256 - food_credit);
    let border_threshold = city_economy::border_culture_threshold_for_game(&sim.game, 0);
    sim.game
        .systems
        .city_economy
        .cities
        .entry(city)
        .or_default()
        .border_culture = city_economy::BorderCulture::from_hundredths(border_threshold - 1);

    let report = end_turn_through_free_cities(&mut sim, owner);
    assert_eq!((report.round, report.next_player), (2, Some(owner)));
    let completion = report
        .events
        .iter()
        .position(|event| event.ends_with("completed granary"))
        .unwrap();
    let growth = report
        .events
        .iter()
        .position(|event| event.ends_with("grew to 2"))
        .unwrap();
    let borders = report
        .events
        .iter()
        .position(|event| event.contains("expanded to plot"))
        .unwrap();
    assert!(completion < growth && growth < borders);
    let c = sim.game.cities.get(city).unwrap();
    assert_eq!((c.population, c.food), (2, FoodBank::default()));
    assert!(c.loyalty > 75);
    assert_eq!(sim.game.systems.city_economy.cities[&city].culture_tiles, 1);
    assert_eq!(c.worked_plots.len(), 2);
    assert!(
        sim.player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::Production(city))
    );
}

#[test]
fn granary_completion_and_growth_match_recorded_gathering_storm_activation() {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            game_speed: GameSpeed::Standard,
            start_era: StartEra::Ancient,
            difficulty: Some(GameDifficulty::Prince),
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
        &[
            CivilizationSelection {
                civilization: CivilizationKind::America,
                leader: LeaderKind::TeddyRoosevelt,
            },
            CivilizationSelection {
                civilization: CivilizationKind::Japan,
                leader: LeaderKind::HojoTokimune,
            },
        ],
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let (owner, other) = (PlayerId(0), PlayerId(1));
    let founder = settler(&sim, owner);
    let center = sim.game.units.get(founder).unwrap().plot;
    let neighbors = sim.game.board.neighbors(center);
    let (first_worker, second_worker) = (neighbors[0], neighbors[1]);

    // Reproduce the capital's worked yields from the granary-growth/native-1
    // recording in a controlled local plot ring.
    for plot in std::iter::once(center).chain(neighbors) {
        let tile = sim.game.board.get_mut(plot).unwrap();
        assert!(tile.wonder.is_none());
        tile.terrain = if [center, first_worker, second_worker].contains(&plot) {
            Terrain::Grassland
        } else {
            Terrain::Snow
        };
        tile.hills = plot == center || plot == first_worker;
        tile.feature = (plot == second_worker).then_some(Feature::Woods);
        tile.original_vegetation = if plot == second_worker {
            c6_sim::model::OriginalVegetation::Intact(c6_sim::model::VegetationKind::Woods)
        } else {
            Default::default()
        };
        tile.resource = (plot == first_worker).then_some(ResourceKind::Copper);
        tile.improvement = None;
    }
    assert!(sim.game.board.set_river(center, first_worker, true));
    let city = found_city(&mut sim, owner, founder);
    select_research(&mut sim, owner);
    c6_sim::engine::grant_research(
        &sim.rules,
        &mut sim.game,
        owner,
        &ResearchKey::Technology(TechnologyId::Pottery),
        false,
    )
    .unwrap();
    sim.execute(
        owner,
        Command::ChooseResearch {
            technology: TechnologyId::Mining,
        },
    )
    .unwrap();
    let granary = Production::Building(BuildingKind::Granary);
    sim.execute(
        owner,
        Command::SetProduction {
            city,
            production: granary.clone(),
        },
    )
    .unwrap();

    // Seed the two starting ledgers at the exact Q8 precision of the recording.
    let c = sim.game.cities.get_mut(city).unwrap();
    c.food = FoodBank::from_raw_q8(3839);
    c.production_bank
        .investments
        .iter_mut()
        .find(|investment| investment.item == granary)
        .unwrap()
        .invested = production::ProductionWork::from_raw_q8(16_639);

    let report = sim.execute(owner, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (1, Some(other)));
    select_research(&mut sim, other);
    let food_consumed_per_citizen_q8 = 512;
    let c = sim.game.cities.get(city).unwrap();
    assert!(c6_sim::capital::has_operational_palace(&sim.game, city));
    assert!(!c.occupied);
    assert_eq!(c.population, 1);
    assert_eq!(c.food.raw_q8(), 3839);
    assert_eq!(
        FoodBank::from_hundredths(city_economy::growth_threshold_for_game(
            &sim.game,
            c.population
        ))
        .raw_q8(),
        3840
    );
    assert_eq!(c.worked_plots, [first_worker].into());
    assert_eq!(query::housing(&sim.rules, &sim.game, city), 6);
    assert_eq!(
        city_economy::growth_percent(&sim.rules, &sim.game, city),
        100
    );
    let yields = query::city_yields(&sim.rules, &sim.game, city);
    let gross_food = FoodBank::from_hundredths(yields.food).raw_q8();
    assert_eq!(gross_food, 1024);
    assert_eq!(
        gross_food - food_consumed_per_citizen_q8 * c.population as i32,
        512
    );
    assert_eq!(
        query::production_yield(&sim.rules, &sim.game, city, yields.production),
        400
    );
    assert_eq!(c.production.as_ref(), Some(&granary));
    assert!(c.production_bank.queue.is_empty());
    assert_eq!(c.production_bank.overflow, production::ProductionWork::ZERO);
    assert_eq!(
        c.production_bank.pending_wonder_salvage,
        production::ProductionWork::ZERO
    );
    assert_eq!(
        c.production_bank.exact_investment(&granary).raw_q8(),
        16_639
    );
    assert_eq!(
        query::production_cost_in_city(&sim.rules, &sim.game, city, &granary)
            .map(|cost| production::ProductionWork::from_hundredths(cost).raw_q8()),
        Some(16_640)
    );

    let report = end_turn_through_free_cities(&mut sim, other);
    assert_eq!((report.round, report.next_player), (2, Some(owner)));
    let view = sim.player_view().unwrap();
    assert_eq!((view.turn(), view.player()), (2, owner));
    let completion = report
        .events
        .iter()
        .position(|event| event.ends_with("completed granary"))
        .unwrap();
    let growth = report
        .events
        .iter()
        .position(|event| event.ends_with("grew to 2"))
        .unwrap();
    assert!(completion < growth);

    let c = sim.game.cities.get(city).unwrap();
    assert!(c6_sim::ordinary_content::has_building(
        &sim.rules,
        &sim.game,
        city,
        BuildingKind::Granary
    ));
    assert!(c.production.is_none());
    assert!(c.production_bank.queue.is_empty());
    assert!(c.production_bank.investment(&granary).is_none());
    assert_eq!(c.production_bank.overflow.raw_q8(), 1023);
    assert_eq!(c.population, 2);
    assert_eq!(c.food.raw_q8(), 767);
    let threshold = FoodBank::from_hundredths(city_economy::growth_threshold_for_game(
        &sim.game,
        c.population,
    ))
    .raw_q8();
    assert_eq!(threshold, 6144);
    assert_eq!(threshold - c.food.raw_q8(), 5377);
    assert_eq!(c.worked_plots, [first_worker, second_worker].into());
    assert_eq!(query::housing(&sim.rules, &sim.game, city), 8);
    let yields = query::city_yields(&sim.rules, &sim.game, city);
    let gross_food = FoodBank::from_hundredths(yields.food).raw_q8();
    assert_eq!(gross_food, 1792);
    assert_eq!(
        gross_food - food_consumed_per_citizen_q8 * c.population as i32,
        768
    );
    assert_eq!(yields.production, 500);
    assert!(view.obligations().contains(&Obligation::Production(city)));
}

fn new_wet_duel() -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591_945,
            map_seed: Some(917_431),
            rainfall: Rainfall::Wet,
            start_position: StartPosition::Standard,
            game_speed: GameSpeed::Standard,
            start_era: StartEra::Ancient,
            difficulty: Some(GameDifficulty::Prince),
            major_players: 2,
            city_states: 0,
            barbarians: true,
            tribal_villages: true,
            ..Default::default()
        },
        &[
            CivilizationSelection {
                civilization: CivilizationKind::America,
                leader: LeaderKind::TeddyRoosevelt,
            },
            CivilizationSelection {
                civilization: CivilizationKind::Japan,
                leader: LeaderKind::HojoTokimune,
            },
        ],
    )
    .unwrap();
    Simulator::new(rules, game).unwrap()
}

#[test]
fn recorded_wet_duel_hands_off_to_japan_without_paying_america() {
    // The first Japan decision on turn 1 follows America's capital and Warrior orders.
    let mut sim = new_wet_duel();
    let rules = sim.rules.clone();
    let mut replay = sim.decision_session();
    let (america, japan) = (PlayerId(0), PlayerId(1));
    let opening_rng = replay.game().rng.clone();
    let view = replay.player_view().unwrap();
    assert_eq!((view.turn(), view.player()), (1, america));
    let monument = Production::Building(BuildingKind::Monument);
    let (city, founder, warrior) =
        play_wet_duel_capital(&mut replay, america, "Washington", &monument);
    let gold_before = replay.game().players.get(america).unwrap().gold;
    let report = opening_command(&mut replay, america, Command::EndTurn);
    assert_eq!((report.round, report.next_player), (1, Some(japan)));

    let view = replay.player_view().unwrap();
    assert_eq!((view.turn(), view.player()), (1, japan));
    assert!(view.owned_cities().next().is_none());
    assert!(view.research_queue(ResearchKind::Technology).is_empty());
    assert_eq!(
        view.research_queue(ResearchKind::Civic),
        [ResearchKey::Civic(CivicId::CodeOfLaws)]
    );
    for (kind, plot) in [
        (UnitKind::Settler, PlotId(741)),
        (UnitKind::Warrior, PlotId(740)),
    ] {
        let (id, unit) = view
            .owned_units()
            .find(|(_, unit)| unit.kind == kind)
            .unwrap();
        assert_eq!(unit.plot, plot, "Japan turn 1 {kind}");
        assert_eq!(unit.movement, c6_sim::MovementPoints::from_whole(2));
        assert!(view.allows(&Command::SkipUnit { unit: id }).unwrap());
        if kind == UnitKind::Settler {
            assert!(
                view.allows(&Command::FoundCity {
                    settler: id,
                    name: "Kyoto".into(),
                })
                .unwrap()
            );
        }
    }

    let game = replay.game();
    assert_eq!(game.phase, Phase::Decisions);
    assert_eq!(game.flow.phase, ResolutionPhase::Decisions);
    assert!(game.flow.pending_events.is_empty());
    assert!(game.units.get(founder).is_none());
    let held = game.units.get(warrior).unwrap();
    assert_eq!(held.plot, PlotId(676));
    assert_eq!(held.movement, c6_sim::MovementPoints::from_whole(2));
    assert_eq!(held.standing_order, StandingOrder::Hold);
    assert!(!held.needs_orders());

    let washington = game.cities.get(city).unwrap();
    assert_eq!(washington.name, "Washington");
    assert_eq!(
        (washington.owner, washington.plot, washington.population),
        (america, PlotId(677), 1)
    );
    assert_eq!(washington.production.as_ref(), Some(&monument));
    assert!(washington.production_bank.queue.is_empty());
    assert_eq!(
        washington.production_bank.exact_investment(&monument),
        production::ProductionWork::ZERO
    );
    assert_eq!(washington.food.raw_q8(), 0);
    // The city-yield query reports hundredths. Native Culture was 332/256.
    assert_eq!(
        query::city_yields(&rules, game, city),
        Yields {
            food: 300,
            production: 600,
            gold: 500,
            science: 250,
            culture: 129,
            faith: 0,
        }
    );

    let american = game.players.get(america).unwrap();
    let japanese = game.players.get(japan).unwrap();
    assert_eq!(american.gold, gold_before);
    assert_eq!(
        american.research.selected,
        Some(ResearchKey::Technology(TechnologyId::Pottery))
    );
    assert_eq!(
        american
            .research
            .invested_work(&ResearchKey::Technology(TechnologyId::Pottery)),
        ResearchWork::ZERO
    );
    for player in [american, japanese] {
        assert_eq!(
            player.civic_research.selected.as_ref(),
            Some(&ResearchKey::Civic(CivicId::CodeOfLaws))
        );
        assert_eq!(
            player
                .civic_research
                .invested_work(&ResearchKey::Civic(CivicId::CodeOfLaws)),
            ResearchWork::ZERO
        );
    }
    assert_eq!(game.rng, opening_rng);
    assert_eq!(game.rng.map.state, 0xbc10afeb);
    assert_eq!(game.rng.gameplay.state, 0xa12c7558, "Japan turn 1");
    assert!(
        !view.obligations().contains(&Obligation::Research),
        "Japan turn 1"
    );
    assert!(
        !view.obligations().contains(&Obligation::Civic),
        "Japan turn 1"
    );
}

fn play_wet_duel_capital(
    replay: &mut DecisionSession<'_>,
    actor: PlayerId,
    name: &str,
    monument: &Production,
) -> (CityId, UnitId, UnitId) {
    let view = replay.player_view().unwrap();
    let [settler, warrior] = [UnitKind::Settler, UnitKind::Warrior].map(|kind| {
        view.owned_units()
            .find_map(|(id, unit)| (unit.kind == kind).then_some(id))
            .unwrap_or_else(|| panic!("missing starting {kind} for {name}"))
    });
    assert!(replay.game().units.get(warrior).unwrap().needs_orders());
    opening_command(
        replay,
        actor,
        Command::FoundCity {
            settler,
            name: name.into(),
        },
    );
    let city = replay.game().players.get(actor).unwrap().capital.unwrap();
    let view = replay.player_view().unwrap();
    assert!(view.obligations().contains(&Obligation::Research), "{name}");
    assert!(
        view.obligations().contains(&Obligation::Production(city)),
        "{name}"
    );
    opening_command(
        replay,
        actor,
        Command::ChooseResearch {
            technology: TechnologyId::Pottery,
        },
    );
    opening_command(
        replay,
        actor,
        Command::EditProductionQueue {
            city,
            edit: production::QueueEdit::Append {
                item: monument.clone(),
            },
        },
    );
    opening_command(replay, actor, Command::SkipUnit { unit: warrior });
    (city, settler, warrior)
}

#[test]
fn recorded_wet_duel_regions_place_the_first_barbarian_outpost() {
    let mut sim = new_wet_duel();
    let regions = sim.game.systems.geography.map_regions.as_ref().unwrap();
    let region_order: std::collections::BTreeMap<_, _> = regions
        .regions
        .iter()
        .enumerate()
        .map(|(index, region)| (region.id, index))
        .collect();
    let mut footprints = vec![(u32::MAX, 0); regions.regions.len()];
    let mut fingerprint = 0xcbf29ce484222325u64;
    for plot in sim.game.board.ids() {
        let ordinal = regions.plot_regions.get(&plot).map_or(255, |id| {
            let index = region_order[id];
            let (seed, size) = &mut footprints[index];
            *seed = (*seed).min(plot.0);
            *size += 1;
            index as u64
        });
        fingerprint = (fingerprint ^ ordinal).wrapping_mul(0x100000001b3);
    }
    assert_eq!(
        footprints,
        [
            (29, 5),
            (59, 365),
            (102, 17),
            (160, 21),
            (379, 5),
            (534, 4),
            (535, 9),
            (728, 1),
            (804, 1),
            (849, 1),
            (895, 1),
            (940, 1),
        ]
    );
    assert_eq!(fingerprint, 0x59e4f31ab56d85fd);
    let area = regions.regions[0].area.unwrap();
    assert_eq!(regions.areas[&area].size, 431);
    assert!(
        regions
            .regions
            .iter()
            .all(|region| region.area == Some(area))
    );

    let mut replay = sim.decision_session();
    let [america, japan] = [PlayerId(0), PlayerId(1)];
    let monument = Production::Building(BuildingKind::Monument);
    play_wet_duel_capital(&mut replay, america, "Washington", &monument);
    let report = opening_command(&mut replay, america, Command::EndTurn);
    assert_eq!((report.round, report.next_player), (1, Some(japan)));
    play_wet_duel_capital(&mut replay, japan, "Kyoto", &monument);

    let mut policy_rng = replay.game().rng.policy.clone();
    let mut report = opening_command(&mut replay, japan, Command::EndTurn);
    for (kind, gameplay_state) in [
        (PlayerKind::FreeCities, 0xa12c7558),
        (PlayerKind::Barbarian, 0x01de2722),
    ] {
        let view = replay.player_view().unwrap();
        assert_eq!((view.turn(), view.kind()), (1, kind));
        assert_eq!(replay.game().rng.gameplay.state, gameplay_state);
        let actor = view.player();
        if kind == PlayerKind::Barbarian {
            let player = replay.game().players.get(actor).unwrap();
            assert!(player.technologies.contains(&TechnologyId::Shipbuilding));
            assert_eq!(player.era, Era::Ancient);
        }
        let mut policy = NpcPolicy::new(policy_rng.next_u64());
        while report.next_player == Some(actor) {
            let view = replay.player_view().unwrap();
            let command = policy.choose_view(&view).unwrap().unwrap();
            report = opening_command(&mut replay, actor, command);
        }
    }
    assert_eq!((report.round, report.next_player), (2, Some(america)));
    let game = replay.game();
    assert_eq!(game.rng.gameplay.state, 0xc3089770);
    assert_eq!(
        game.world.camps.keys().copied().collect::<Vec<_>>(),
        [PlotId(878)]
    );
    let barbarian = player_of_kind(game, PlayerKind::Barbarian);
    let barbarian = game.players.get(barbarian).unwrap();
    assert_eq!(barbarian.units.len(), 2);
    for (kind, plot) in [
        (UnitKind::Spearman, PlotId(878)),
        (UnitKind::Scout, PlotId(923)),
    ] {
        let unit = barbarian
            .units
            .iter()
            .filter_map(|&id| game.units.get(id))
            .find(|unit| unit.kind == kind)
            .unwrap();
        assert_eq!(unit.plot, plot);
        assert_eq!(unit.movement, c6_sim::MovementPoints::ZERO);
    }
}

#[test]
fn standard_continents_setup_saves_generated_map_regions() {
    let rules = Arc::new(Ruleset::stock());
    let config = GameConfig {
        map_size: MapSize::Standard,
        map_profile: MapProfile::Continents,
        width: 84,
        height: 54,
        seed: 591_941,
        map_seed: Some(917_431),
        major_players: 8,
        city_states: 12,
        ..GameConfig::default()
    };
    let game = new_game(&rules, config).unwrap();
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let partition = sim.game.systems.geography.map_regions.as_ref().unwrap();
    assert!(!partition.regions.is_empty());
    assert!(!partition.plot_regions.is_empty());
    assert_eq!(
        partition
            .areas
            .values()
            .map(|area| area.size)
            .sum::<usize>(),
        sim.game.board.plots.len()
    );
    let saved = sim.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(rules, &saved).unwrap();
    assert_eq!(
        restored.game.systems.geography.map_regions.as_ref(),
        Some(partition)
    );
}

#[test]
fn recorded_gathering_storm_opening_replays_capital_development() {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game_with_roster(
        &rules,
        GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            major_players: 2,
            city_states: 0,
            width: 44,
            height: 26,
            natural_wonder_pool: Some(vec![]),
            game_speed: GameSpeed::Standard,
            start_era: StartEra::Ancient,
            difficulty: Some(GameDifficulty::Prince),
            seed: 591_945,
            map_seed: Some(917_431),
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
        &[
            CivilizationSelection {
                civilization: CivilizationKind::America,
                leader: LeaderKind::TeddyRoosevelt,
            },
            CivilizationSelection {
                civilization: CivilizationKind::Japan,
                leader: LeaderKind::HojoTokimune,
            },
        ],
    )
    .unwrap();
    let (owner, other) = (PlayerId(0), PlayerId(1));

    // The owner-ready checkpoints come from linux-exploration-city-development/native-1/action.
    // Stage the T6 decision boundary with the recorded center, Copper and Cocoa plots.
    // The surrounding low-yield terrain isolates the recorded border acquisition.
    game.turn = 6;
    game.players.get_mut(owner).unwrap().gold = Treasury::from_stock_q8(2_560);
    let (center, copper_plot, cocoa_plot) = (PlotId(502), PlotId(459), PlotId(591));
    let local_plots: Vec<_> = game
        .board
        .ids()
        .filter(|&plot| game.board.distance(center, plot).unwrap() <= 2)
        .collect();
    game.board
        .cliff_edges
        .retain(|(a, b)| !local_plots.contains(a) && !local_plots.contains(b));
    for plot in local_plots {
        let tile = game.board.get_mut(plot).unwrap();
        tile.terrain = if plot == center || plot == copper_plot {
            Terrain::Grassland
        } else if plot == cocoa_plot {
            Terrain::Plains
        } else {
            Terrain::Snow
        };
        tile.hills = tile.terrain != Terrain::Snow;
        tile.feature = (plot == cocoa_plot).then_some(Feature::Rainforest);
        tile.original_vegetation = if plot == cocoa_plot {
            c6_sim::model::OriginalVegetation::Intact(c6_sim::model::VegetationKind::Rainforest)
        } else {
            Default::default()
        };
        tile.resource = match plot {
            p if p == copper_plot => Some(ResourceKind::Copper),
            p if p == cocoa_plot => Some(ResourceKind::Cocoa),
            _ => None,
        };
        tile.improvement = None;
    }
    assert!(game.board.set_river(center, copper_plot, true));
    let [founder, warrior] = game.players.get(owner).unwrap().units[..] else {
        panic!("expected the two Ancient starting units");
    };
    for unit in [founder, warrior] {
        game.units.get_mut(unit).unwrap().plot = center;
    }
    let scout = game.units.insert(Unit {
        owner,
        kind: UnitKind::Scout,
        plot: copper_plot,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(rules.units[UnitKind::Scout].movement),
        attacks_remaining: 1,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(scout);
    let [other_settler, other_warrior] = game.players.get(other).unwrap().units[..] else {
        panic!("expected the two rival Ancient starting units");
    };
    // The American research targets and boosts precede this replay. Idle Japanese
    // targets let the other hotseat turn advance; its economy is outside the comparison.
    for actor in [owner, other] {
        research::select(
            &rules,
            &mut game,
            actor,
            ResearchKind::Technology,
            ResearchKey::Technology(TechnologyId::Pottery),
        )
        .unwrap();
    }
    for tech in [
        &ResearchKey::Technology(TechnologyId::Astrology),
        &ResearchKey::Technology(TechnologyId::BronzeWorking),
    ] {
        research::grant_boost(&rules, &mut game, owner, tech, ResearchKind::Technology).unwrap();
    }
    visibility::refresh_visibility(&rules, &mut game);

    let mut sim = Simulator::new(Arc::clone(&rules), game).unwrap();
    let mut replay = sim.decision_session();
    let free_cities = player_of_kind(replay.game(), PlayerKind::FreeCities);
    let player = replay.game().players.get(owner).unwrap();
    assert_eq!(
        player
            .research
            .invested_work(&ResearchKey::Technology(TechnologyId::Pottery)),
        ResearchWork::ZERO
    );
    assert_eq!(
        player
            .civic_research
            .invested_work(&ResearchKey::Civic(CivicId::CodeOfLaws)),
        ResearchWork::ZERO
    );
    assert_eq!(replay.player_view().unwrap().turn(), 6);
    opening_command(
        &mut replay,
        owner,
        Command::FoundCity {
            settler: founder,
            name: "Washington".into(),
        },
    );
    let city = replay.game().players.get(owner).unwrap().capital.unwrap();
    let monument = Production::Building(BuildingKind::Monument);
    let granary = Production::Building(BuildingKind::Granary);
    opening_command(
        &mut replay,
        owner,
        Command::SetProduction {
            city,
            production: monument.clone(),
        },
    );

    assert_eq!(
        replay.game().players.get(owner).unwrap().gold,
        Treasury::from_stock_q8(2_560)
    );

    // Q8 columns are Food, current Production, current Technology, current Civic,
    // then Treasury and local border Culture at the sampled balances.
    let checkpoints = [
        (7, 512, 1_024, 640, 332, Some(4_352), None),
        (8, 1_024, 2_048, 1_280, 664, Some(6_144), None),
        (9, 1_536, 3_072, 1_920, 996, Some(7_936), None),
        (10, 2_048, 4_096, 2_560, 1_328, None, None),
        (11, 2_560, 5_120, 3_200, 1_660, None, None),
        (12, 3_072, 6_144, 3_840, 1_992, None, None),
        (13, 3_584, 7_168, 4_480, 2_324, None, Some(2_324)),
        (14, 256, 8_192, 5_120, 2_656, Some(16_896), Some(173)),
        (15, 768, 9_728, 5_888, 3_065, Some(19_456), Some(582)),
        (16, 1_280, 11_264, 0, 3_474, Some(22_016), Some(991)),
        (17, 1_792, 12_800, 1_024, 3_883, Some(24_576), Some(1_400)),
        (18, 2_304, 14_336, 1_792, 4_292, Some(27_136), Some(1_809)),
        (19, 2_816, 0, 2_560, 4_701, Some(29_696), Some(2_730)),
        (20, 3_328, 2_048, 3_328, 0, Some(32_256), Some(3_651)),
        (21, 3_840, 3_840, 4_096, 1_423, Some(34_816), Some(4_572)),
    ];
    for (turn, food, work, science, culture, gold, border_culture) in checkpoints {
        for (actor, units, next, expected_turn) in [
            (owner, [scout, warrior].as_slice(), other, turn - 1),
            (
                other,
                [other_settler, other_warrior].as_slice(),
                free_cities,
                turn - 1,
            ),
            (free_cities, &[], owner, turn),
        ] {
            for &unit in units {
                opening_command(&mut replay, actor, Command::SkipUnit { unit });
            }
            let report = opening_command(&mut replay, actor, Command::EndTurn);
            assert_eq!(
                (report.round, report.next_player),
                (expected_turn, Some(next))
            );
        }
        let view = replay.player_view().unwrap();
        assert_eq!((view.turn(), view.player()), (turn, owner));
        let player = replay.game().players.get(owner).unwrap();
        let technology = match turn {
            ..=15 => Some(&ResearchKey::Technology(TechnologyId::Pottery)),
            16 => None,
            _ => Some(&ResearchKey::Technology(TechnologyId::AnimalHusbandry)),
        };
        let civic = match turn {
            ..=19 => Some(&ResearchKey::Civic(CivicId::CodeOfLaws)),
            20 => None,
            _ => Some(&ResearchKey::Civic(CivicId::Craftsmanship)),
        };
        for (track, selected, expected) in [
            (&player.research, technology, science),
            (&player.civic_research, civic, culture),
        ] {
            assert_eq!(track.selected.as_ref(), selected, "T{turn} research target");
            if let Some(key) = selected {
                assert_eq!(
                    track.invested_work(key),
                    ResearchWork::from_raw_q8(expected),
                    "T{turn} {key}"
                );
            }
        }
        assert_eq!(
            player.technologies.contains(&TechnologyId::Pottery),
            turn >= 16
        );
        assert_eq!(player.civics.contains(&CivicId::CodeOfLaws), turn >= 20);
        assert_eq!(
            player.civic_research.overflow,
            ResearchWork::from_raw_q8(if turn == 20 { 502 } else { 0 }),
            "T{turn} Civic overflow"
        );
        if let Some(gold) = gold {
            assert_eq!(player.gold, Treasury::from_stock_q8(gold), "T{turn} Gold");
        }
        let capital = replay.game().cities.get(city).unwrap();
        let grew = turn >= 14;
        let borders = &replay.game().systems.city_economy.cities[&city];
        assert_eq!(borders.culture_tiles, u32::from(grew), "T{turn} expansions");
        if let Some(bank) = border_culture {
            assert_eq!(
                borders.border_culture.raw_q8(),
                bank,
                "T{turn} border Culture"
            );
        }
        assert_eq!(
            query::housing(&rules, replay.game(), city),
            6,
            "T{turn} Housing"
        );
        assert_eq!(
            capital.territory.contains(&cocoa_plot),
            grew,
            "T{turn} Cocoa annexation"
        );
        assert_eq!(
            capital.population,
            if grew { 2 } else { 1 },
            "T{turn} population"
        );
        assert_eq!(capital.food.raw_q8(), food, "T{turn} Food");
        assert_eq!(
            capital.worked_plots,
            std::iter::once(copper_plot)
                .chain(grew.then_some(cocoa_plot))
                .collect(),
            "T{turn} worked plots"
        );
        let construction = match turn {
            ..=18 => Some(&monument),
            19 => None,
            _ => Some(&granary),
        };
        assert_eq!(
            capital.production.as_ref(),
            construction,
            "T{turn} production"
        );
        if let Some(item) = construction {
            assert_eq!(
                capital.production_bank.exact_investment(item),
                production::ProductionWork::from_raw_q8(work),
                "T{turn} {item:?}"
            );
        }
        assert_eq!(
            capital.production_bank.overflow,
            production::ProductionWork::from_raw_q8(if turn == 19 { 512 } else { 0 }),
            "T{turn} Production overflow"
        );
        assert_eq!(
            c6_sim::ordinary_content::has_building(
                &rules,
                replay.game(),
                city,
                BuildingKind::Monument
            ),
            turn >= 19
        );
        match turn {
            16 => {
                assert!(view.obligations().contains(&Obligation::Research));
                opening_command(
                    &mut replay,
                    owner,
                    Command::ChooseResearch {
                        technology: TechnologyId::AnimalHusbandry,
                    },
                );
            }
            19 => {
                assert!(view.obligations().contains(&Obligation::Production(city)));
                opening_command(
                    &mut replay,
                    owner,
                    Command::SetProduction {
                        city,
                        production: granary.clone(),
                    },
                );
            }
            20 => {
                assert!(view.obligations().contains(&Obligation::Civic));
                assert!(view.obligations().contains(&Obligation::PolicyLoadout));
                opening_command(
                    &mut replay,
                    owner,
                    Command::SetPolicies {
                        policies: vec![PolicyKind::Discipline, PolicyKind::UrbanPlanning],
                    },
                );
                opening_command(
                    &mut replay,
                    owner,
                    Command::ChooseCivic {
                        civic: CivicId::Craftsmanship,
                    },
                );
            }
            21 => {
                assert!(player.policies.contains(PolicyKind::Discipline));
                assert!(player.policies.contains(PolicyKind::UrbanPlanning));
            }
            _ => {}
        }
    }
}

fn opening_command(replay: &mut DecisionSession<'_>, actor: PlayerId, command: Command) -> Report {
    let view = replay.player_view().unwrap();
    let turn = view.turn();
    assert_eq!(view.player(), actor, "T{turn} {command:?}");
    assert!(
        view.allows(&command).unwrap(),
        "T{turn} {actor:?} {command:?} unavailable with {:?}",
        view.obligations()
    );
    let description = format!("T{turn} {actor:?} {command:?}");
    replay
        .execute(actor, command)
        .unwrap_or_else(|error| panic!("{description}: {error}"))
}

#[test]
fn first_and_subsequent_npc_activations_reset_only_incoming_readiness() {
    let mut sim = fixture(1, 1);
    let actor = PlayerId(0);
    let city_state = player_of_kind(&sim.game, PlayerKind::CityState);
    let npc_city = found_city_state_capital(&mut sim, city_state);
    let major_units = sim.game.players.get(actor).unwrap().units.clone();
    let rested = major_units[0];
    let moved = major_units[1];
    let npc = sim.game.players.get(city_state).unwrap();
    let npc_unit = npc
        .units
        .iter()
        .copied()
        .find(|&id| sim.game.units.get(id).unwrap().kind == UnitKind::Warrior)
        .unwrap();
    assert_eq!(npc.kind, PlayerKind::CityState);
    let first = sim.player_view().unwrap();
    assert_eq!((first.turn(), first.player()), (1, actor));
    assert!(major_units.iter().all(|&id| {
        let unit = sim.game.units.get(id).unwrap();
        !unit.movement.is_empty() && unit.attacks_remaining == 1
    }));
    assert_eq!(sim.game.flow.phase, ResolutionPhase::Decisions);
    assert!(sim.game.flow.pending_events.is_empty());
    assert_eq!(sim.game.players.get(actor).unwrap().diplomatic_favor, 0);

    for id in [rested, moved, npc_unit] {
        sim.game.units.get_mut(id).unwrap().hp = 70;
    }
    sim.game.units.get_mut(npc_unit).unwrap().movement = c6_sim::MovementPoints::from_whole(0);
    sim.game.units.get_mut(npc_unit).unwrap().attacks_remaining = 0;
    sim.game
        .systems
        .ordinary_content
        .pending_units
        .push(PendingUnitGrant {
            actor: city_state,
            city: npc_city,
            order: UnitKind::Builder.into(),
            remaining: 1,
            source: UnitGrantSource::Other,
        });
    select_research(&mut sim, actor);
    assert_eq!(pending_unit_grants(&sim.game, city_state).len(), 1);
    // Spend movement on a real order: Skip alone preserves idle recovery.
    let allowance = sim.game.units.get(moved).unwrap().movement;
    let move_order = sim
        .player_view()
        .unwrap()
        .action_space()
        .unwrap()
        .representative_commands()
        .into_iter()
        .find(|command| {
            matches!(command, Command::MoveUnit { unit, to }
                if *unit == moved && c6_sim::query::movement_cost(
                    &sim.rules, &sim.game, moved, *to
                ).is_ok_and(|cost| cost < allowance))
        })
        .unwrap();
    sim.execute(actor, move_order).unwrap();
    let moved_remaining = sim.game.units.get(moved).unwrap().movement;
    sim.execute(actor, Command::SkipUnit { unit: moved })
        .unwrap();
    let report = sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (1, Some(city_state)));
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), city_state);
    assert!(pending_unit_grants(&sim.game, city_state).is_empty());
    let (_, builder) = view
        .owned_units()
        .find(|(_, unit)| unit.kind == UnitKind::Builder)
        .unwrap();
    assert_eq!(
        builder.movement,
        c6_sim::MovementPoints::from_whole(sim.rules.units[UnitKind::Builder].movement)
    );
    let npc_unit_state = sim.game.units.get(npc_unit).unwrap();
    assert_eq!(npc_unit_state.hp, 70);
    assert_eq!(
        npc_unit_state.movement,
        c6_sim::MovementPoints::from_whole(sim.rules.units[UnitKind::Warrior].movement)
    );
    assert_eq!(npc_unit_state.attacks_remaining, 1);
    assert_eq!(sim.game.units.get(rested).unwrap().hp, 70);
    assert_eq!(sim.game.units.get(moved).unwrap().movement, moved_remaining);
    assert!(!sim.game.units.get(moved).unwrap().needs_orders());

    sim.game.systems.tactics.city_attacks.insert(npc_city);
    sim.game
        .systems
        .tactics
        .city_attack_counts
        .insert(npc_city, 1);
    let npc_remaining = sim.game.units.get(npc_unit).unwrap().movement;
    sim.execute(city_state, Command::SkipUnit { unit: npc_unit })
        .unwrap();
    let report = end_turn_through_free_cities(&mut sim, city_state);
    assert_eq!((report.round, report.next_player), (2, Some(actor)));
    assert!(sim.game.systems.tactics.city_attacks.contains(&npc_city));
    assert_eq!(
        sim.game.units.get(npc_unit).unwrap().movement,
        npc_remaining
    );
    assert!(sim.game.units.get(npc_unit).unwrap().needs_orders());
    assert!(sim.game.units.get(rested).unwrap().hp > 70);
    assert_eq!(sim.game.units.get(moved).unwrap().hp, 70);
    assert!(!sim.game.units.get(moved).unwrap().movement.is_empty());
    assert!(sim.game.units.get(moved).unwrap().needs_orders());

    let report = sim.execute(actor, Command::EndTurn).unwrap();
    assert_eq!((report.round, report.next_player), (2, Some(city_state)));
    assert!(!sim.game.systems.tactics.city_attacks.contains(&npc_city));
    assert!(
        !sim.game
            .systems
            .tactics
            .city_attack_counts
            .contains_key(&npc_city)
    );
    // Idle Skip preserves recovery; it settles only on the next activation.
    assert_eq!(sim.game.units.get(npc_unit).unwrap().hp, 90);
    assert!(!sim.game.units.get(npc_unit).unwrap().movement.is_empty());
}

#[test]
fn campus_begins_earning_great_person_points_at_the_following_owner_activation() {
    let rules = Arc::new(Ruleset::stock());
    let (actor, other) = (PlayerId(0), PlayerId(1));
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
        &[
            CivilizationSelection {
                civilization: CivilizationKind::Babylon,
                leader: LeaderKind::Hammurabi,
            },
            CivilizationSelection {
                civilization: CivilizationKind::Rome,
                leader: LeaderKind::Trajan,
            },
        ],
    )
    .unwrap();
    let mut sim = Simulator::new(rules, game).unwrap();
    let first_settler = settler(&sim, actor);
    let city = found_city(&mut sim, actor, first_settler);
    c6_sim::engine::grant_research(
        &sim.rules,
        &mut sim.game,
        actor,
        &ResearchKey::Technology(TechnologyId::Writing),
        false,
    )
    .unwrap();
    select_research(&mut sim, actor);
    let plot = sim
        .game
        .cities
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            c6_sim::query::can_place_district(
                &sim.rules,
                &sim.game,
                city,
                plot,
                DistrictKind::Campus,
            )
            .is_ok()
        })
        .unwrap();
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: Production::District {
                kind: DistrictKind::Campus,
                plot,
                layout: Default::default(),
            },
        },
    )
    .unwrap();
    c6_sim::production::add(&sim.rules, &mut sim.game, city, 100_000).unwrap();

    let other_city = {
        assert_eq!(
            sim.execute(actor, Command::EndTurn).unwrap().next_player,
            Some(other)
        );
        let other_settler = settler(&sim, other);
        found_city(&mut sim, other, other_settler)
    };
    select_research(&mut sim, other);
    let train_warrior = |city| Command::SetProduction {
        city,
        production: Production::Unit(UnitKind::Warrior.into()),
    };
    sim.execute(other, train_warrior(other_city)).unwrap();
    let mut resumed =
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()).unwrap();
    let report = end_turn_through_free_cities(&mut sim, other);
    let resumed_report = end_turn_through_free_cities(&mut resumed, other);
    assert_eq!(report.next_player, Some(actor));
    let district = sim.game.board.get(plot).unwrap().district.unwrap();
    assert!(culture::building_active(
        &sim.game,
        district,
        BuildingKind::Library
    ));
    assert_eq!(
        sim.game
            .players
            .get(actor)
            .unwrap()
            .great_people_points
            .get_class(c6_sim::culture::Class::Scientist),
        None
    );
    assert_eq!(sim.game.flow.phase, ResolutionPhase::Decisions);
    assert!(sim.game.flow.pending_events.is_empty());
    assert_eq!(report.events, resumed_report.events);
    assert_eq!(
        sim.snapshot_json().unwrap(),
        resumed.snapshot_json().unwrap()
    );
    let class = Class::Scientist;
    let candidate = culture::candidate(&sim.game, class).unwrap();
    let cost = culture::recruitment_cost(&sim.game, actor, candidate);
    // Babylon's free Library supplies 100 points on top of the Campus each turn.
    let bank = cost - 200;
    sim.game
        .players
        .get_mut(actor)
        .unwrap()
        .great_people_points
        .insert_class(c6_sim::culture::Class::Scientist, bank);
    let recruit = Command::System(SystemCommand::Culture(culture::Command::Recruit {
        class,
        payment: Payment::Points,
    }));
    assert!(!sim.player_view().unwrap().allows(&recruit).unwrap());
    sim.execute(actor, train_warrior(city)).unwrap();
    assert_eq!(
        sim.execute(actor, Command::EndTurn).unwrap().next_player,
        Some(other)
    );
    assert_eq!(
        sim.game.players.get(actor).unwrap().great_people_points[c6_sim::culture::Class::Scientist],
        bank
    );
    assert_eq!(
        end_turn_through_free_cities(&mut sim, other).next_player,
        Some(actor)
    );
    assert_eq!(
        sim.game.players.get(actor).unwrap().great_people_points[c6_sim::culture::Class::Scientist],
        cost
    );
    assert!(sim.player_view().unwrap().allows(&recruit).unwrap());
}

#[test]
fn regional_wonder_production_reaches_later_cities_before_the_next_civic_income() {
    const WONDER: WonderKind = WonderKind::HangingGardens;
    const CIVIC: &ResearchKey = &ResearchKey::Civic(CivicId::CodeOfLaws);
    let mut rules = Ruleset::stock();
    rules.wonders.insert(
        WONDER,
        WonderDef {
            name: "Regional Workshop".into(),
            cost: 2_000,
            placement: vec![WonderPlacement::Land],
            modifier_rules: vec![Rule {
                recipient: RecipientKind::City,
                conditions: vec![
                    RecipientCondition::SameOwner,
                    RecipientCondition::WithinRadius(6),
                ],
                operations: vec![
                    Operation::Add(Value::Production(300)),
                    Operation::Add(Value::Culture(300)),
                ],
            }],
            ..Default::default()
        },
    );
    let mut sim = fixture_with_rules(rules, 1, 0);
    sim.game.world.victory_conditions = VictoryConditions::from_enabled([]);
    let actor = PlayerId(0);
    let founder = settler(&sim, actor);
    let host = found_city(&mut sim, actor, founder);
    let center = sim.game.cities.get(host).unwrap().plot;
    let recipient_site = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            sim.game.board.distance(center, plot) == Some(4)
                && query::is_passable_land(sim.game.board.get(plot).unwrap())
                && c6_sim::geography::natural_wonder_at(&sim.game, plot).is_none()
        })
        .unwrap();
    let founder = sim.game.units.insert(Unit {
        owner: actor,
        kind: UnitKind::Settler,
        plot: recipient_site,
        hp: 100,
        movement: c6_sim::MovementPoints::from_whole(2),
        ..Default::default()
    });
    sim.game.players.get_mut(actor).unwrap().units.push(founder);
    let recipient = found_city(&mut sim, actor, founder);
    assert_eq!(
        sim.game.players.get(actor).unwrap().cities,
        [host, recipient]
    );
    select_research(&mut sim, actor);

    let wonder = sim
        .game
        .cities
        .get(host)
        .unwrap()
        .territory
        .iter()
        .map(|&plot| Production::Wonder {
            kind: WONDER,
            plot,
            layout: Default::default(),
        })
        .find(|item| query::can_produce(&sim.rules, &sim.game, host, item).is_ok())
        .unwrap();
    let warrior = Production::Unit(UnitKind::Warrior.into());
    for (city, production) in [(host, wonder.clone()), (recipient, warrior.clone())] {
        sim.execute(actor, Command::SetProduction { city, production })
            .unwrap();
    }
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, host, &wonder).unwrap();
    production::add(&sim.rules, &mut sim.game, host, cost).unwrap();

    let rates = |sim: &Simulator| {
        let yields = query::city_yields(&sim.rules, &sim.game, recipient);
        (
            query::production_yield(&sim.rules, &sim.game, recipient, yields.production),
            query::player_recurring_culture(&sim.rules, &sim.game, actor),
        )
    };
    let investments_q8 = |sim: &Simulator| {
        (
            sim.game
                .cities
                .get(recipient)
                .unwrap()
                .production_bank
                .exact_investment(&warrior)
                .raw_q8(),
            sim.game
                .players
                .get(actor)
                .unwrap()
                .civic_research
                .invested_work(CIVIC)
                .raw_q8(),
        )
    };
    // Each city has one citizen. The Palace adds 1 Culture, the recipient
    // starts at 1 Production with a 10% Amenity penalty, and the wonder adds
    // 3 Production and Culture to both cities.
    let population_culture_q8 = 30 * 256 / 100;
    let culture_income_q8 = |bonus_q8: i64| {
        let host = 256 + population_culture_q8 + bonus_q8;
        let recipient = population_culture_q8 + bonus_q8;
        host + recipient - recipient * 10 / 100
    };
    let opening_culture_q8 = culture_income_q8(0);
    let next_culture_q8 = culture_income_q8(3 * 256);
    let next_production_q8 = (1 + 3) * 256 * 90 / 100;
    let (production, culture) = rates(&sim);
    let (initial_work, initial_culture) = investments_q8(&sim);
    let report = end_turn_through_free_cities(&mut sim, actor);
    assert_eq!(sim.game.world.wonders.get(&WONDER), Some(&host));
    assert!(
        report
            .events
            .contains(&format!("Completed wonder {WONDER}"))
    );

    let view = sim.player_view().unwrap();
    assert_eq!((view.turn(), view.player()), (2, actor));
    let (next_production, next_culture) = rates(&sim);
    assert!(next_production > production);
    assert!(next_culture > culture);
    assert_eq!(
        investments_q8(&sim),
        (
            initial_work + next_production_q8,
            initial_culture + opening_culture_q8
        )
    );
    sim.execute(
        actor,
        Command::SetProduction {
            city: host,
            production: warrior.clone(),
        },
    )
    .unwrap();
    end_turn_through_free_cities(&mut sim, actor);
    assert_eq!(
        investments_q8(&sim),
        (
            initial_work + 2 * next_production_q8,
            initial_culture + opening_culture_q8 + next_culture_q8
        )
    );
}

#[test]
fn revolt_on_activation_selects_the_next_living_player() {
    let mut sim = fixture(2, 0);
    let (first, second) = (PlayerId(0), PlayerId(1));
    let first_settler = settler(&sim, first);
    let first_city = found_city(&mut sim, first, first_settler);
    select_research(&mut sim, first);
    sim.execute(
        first,
        Command::SetProduction {
            city: first_city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    )
    .unwrap();
    sim.execute(first, Command::EndTurn).unwrap();

    let first_plot = sim.game.cities.get(first_city).unwrap().plot;
    let second_settler = settler(&sim, second);
    let second_site = sim
        .game
        .board
        .ids()
        .find(|&plot| {
            sim.game.board.distance(first_plot, plot) == Some(4)
                && sim.game.board.get(plot).unwrap().terrain == Terrain::Grassland
                && c6_sim::geography::natural_wonder_at(&sim.game, plot).is_none()
        })
        .unwrap();
    sim.game.units.get_mut(second_settler).unwrap().plot = second_site;
    let second_city = found_city(&mut sim, second, second_settler);
    for (owner, rival) in [(first, second), (second, first)] {
        sim.game.players.get_mut(owner).unwrap().met.insert(rival);
    }
    sim.game.cities.get_mut(second_city).unwrap().population = 8;
    sim.game.cities.get_mut(first_city).unwrap().loyalty = 1;
    let first_units = std::mem::take(&mut sim.game.players.get_mut(first).unwrap().units);
    for unit in first_units {
        sim.game.units.remove(unit);
    }
    assert!(c6_sim::diplomacy::loyalty_change(&sim.rules, &sim.game, first_city) < 0);
    select_research(&mut sim, second);
    sim.execute(
        second,
        Command::SetProduction {
            city: second_city,
            production: Production::Unit(UnitKind::Warrior.into()),
        },
    )
    .unwrap();

    let report = end_turn_through_free_cities(&mut sim, second);
    assert_eq!((report.round, report.next_player), (2, Some(second)));
    assert!(!sim.game.players.get(first).unwrap().alive);
    assert_eq!(sim.player_view().unwrap().player(), second);
}

fn settler(sim: &Simulator, actor: PlayerId) -> UnitId {
    sim.game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| sim.game.units.get(*id).unwrap().kind == UnitKind::Settler)
        .unwrap()
}

fn found_city(sim: &mut Simulator, actor: PlayerId, settler: UnitId) -> CityId {
    let plot = sim.game.units.get(settler).unwrap().plot;
    sim.execute(
        actor,
        Command::FoundCity {
            settler,
            name: format!("City {}", actor.0),
        },
    )
    .unwrap();
    sim.game.board.get(plot).unwrap().city.unwrap()
}
