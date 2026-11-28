use c6_sim::model::UnitKind;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::model::ResourceKind;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::religion::BeliefId;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use std::sync::Arc;

use c6_sim::{
    Command, MovementPoints, Simulator,
    capital::CapitalIdentity,
    culture::{self, CultureRivalProgress, Person, PersonLocation},
    engine::{Error, Report},
    ids::{CityId, PlayerId, PlotId},
    model::{
        City, District, Game, Phase, Player, PlayerKind, Production, Religion, Unit, Victory,
        VictoryConditions, VictoryKind,
    },
    policy::run_self_play_with_action_budget,
    production::ConstructionStatus,
    rules::Ruleset,
    setup::{GameConfig, TurnLimitMode, new_game},
    space_race::{EXPEDITION_DESTINATION, Expedition, SpaceProject, SpaceRacePhase},
    systems::{ScoreBreakdown, score_breakdown, victories},
    tactics::{self, PillageTarget},
    visibility::world_rankings::{CultureVictoryProgress, ScienceVictoryMilestone, WorldRankings},
};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);

fn match_config() -> GameConfig {
    GameConfig {
        major_players: 2,
        city_states: 0,
        barbarians: false,
        tribal_villages: false,
        turn_limit: 2,
        ..GameConfig::default()
    }
}

fn fixture() -> (Ruleset, Game) {
    let rules = Ruleset::stock();
    let game = new_game(&rules, match_config()).unwrap();
    (rules, game)
}

fn free_cities(game: &Game) -> PlayerId {
    game.players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap()
        .0
}

fn end_free_cities_activation(sim: &mut Simulator) -> Report {
    sim.execute(free_cities(&sim.game), Command::EndTurn)
        .unwrap()
}

fn player_rankings(sim: &Simulator) -> WorldRankings {
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), A);
    view.world_rankings().unwrap()
}

fn rankings(rules: &Ruleset, game: &Game) -> WorldRankings {
    let sim = Simulator {
        rules: Arc::new(rules.clone()),
        game: game.clone(),
    };
    player_rankings(&sim)
}

fn city(game: &mut Game, owner: PlayerId, plot: u32, population: u32) -> CityId {
    let plot = PlotId(plot);
    let city = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population,
        territory: [plot].into(),
        ..City::default()
    });
    let tile = game.board.get_mut(plot).unwrap();
    tile.owner = Some(owner);
    tile.city = Some(city);
    let player = game.players.get_mut(owner).unwrap();
    player.cities.push(city);
    player.capital.get_or_insert(city);
    city
}

#[test]
fn score_counts_completed_assets_and_historical_recruitment() {
    let (rules, mut game) = fixture();
    let capital = city(&mut game, A, 0, 4);
    let own_city = city(&mut game, A, 4, 2);
    let foreign_city = city(&mut game, B, 6, 4);
    let city_state = game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Player::default()
    });
    let converted_city_state = city(&mut game, city_state, 8, 2);
    let religion = game.world.religions.insert(Religion {
        founder: A,
        holy_city: Some(capital),
        beliefs: [BeliefId::WorkEthic, BeliefId::Tithe, BeliefId::Mosque].into(),
        ..Religion::default()
    });
    for (city, followers) in [(capital, 4), (foreign_city, 2), (converted_city_state, 2)] {
        game.cities
            .get_mut(city)
            .unwrap()
            .religion_followers
            .insert(religion, followers);
    }
    let player = game.players.get_mut(A).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Russia));
    player.leader = Some(LeaderKind::Peter);
    player.religion = Some(religion);
    player
        .technologies
        .extend([TechnologyId::Pottery, TechnologyId::FutureTech]);
    player
        .civics
        .extend([CivicId::CodeOfLaws, CivicId::FutureCivic]);
    player.research.additional_completions = 2;
    player.civic_research.additional_completions = 1;
    player.era_score = 11;
    let player = game.players.get_mut(B).unwrap();
    player.civilization = Some(PlayerCivilization::Major(CivilizationKind::Rome));
    player.leader = Some(LeaderKind::Trajan);
    for (kind, plot, buildings, construction) in [
        (
            DistrictKind::CityCenter,
            0,
            &[BuildingKind::Monument][..],
            ConstructionStatus::Complete,
        ),
        (
            DistrictKind::Lavra,
            1,
            &[BuildingKind::Shrine][..],
            ConstructionStatus::Complete,
        ),
        (DistrictKind::Campus, 2, &[][..], ConstructionStatus::Placed),
    ] {
        let plot = PlotId(plot);
        let district = game.districts.insert(District {
            kind: kind.into(),
            plot,
            city: capital,
            buildings: buildings.iter().copied().collect(),
            construction,
            ..District::default()
        });
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(A);
        tile.district = Some(district);
        let capital = game.cities.get_mut(capital).unwrap();
        capital.districts.push(district);
        capital.territory.insert(plot);
    }
    let wonder_plot = PlotId(3);
    game.world.wonders.insert(WonderKind::Pyramids, capital);
    let tile = game.board.get_mut(wonder_plot).unwrap();
    tile.owner = Some(A);
    tile.wonder = Some(WonderKind::Pyramids);
    game.cities
        .get_mut(capital)
        .unwrap()
        .territory
        .insert(wonder_plot);
    let culture = &mut game.systems.culture;
    culture
        .claimed
        .insert_id(c6_sim::culture::PersonDefId::Hypatia);
    culture.people.push(Person {
        owner: A,
        definition: c6_sim::culture::PersonDefId::Hypatia,
        location: PersonLocation::Retired,
        charges: 0,
        activations: 1,
        charge_grants: Default::default(),
    });
    culture
        .skipped
        .insert_id(c6_sim::culture::PersonDefId::Boudica);

    let score = score_breakdown(&rules, &game, A).unwrap();
    assert_eq!(
        score,
        ScoreBreakdown {
            cities: 2,
            population: 6,
            territory: 5,
            districts: 1,
            unique_districts: 1,
            buildings: 4,
            wonders: 1,
            great_people: 1,
            founded_religion: true,
            beliefs: 3,
            foreign_religious_cities: 1,
            technologies: 4,
            civics: 3,
            era_score: 11,
        }
    );
    assert_eq!(score.empire_points(), 24);
    assert_eq!(score.religion_points(), 17);
    assert_eq!(score.total(), 89);
    assert_eq!(rankings(&rules, &game).civilizations[&A].score, Some(89));

    let plot = PlotId(1);
    let district = game.board.get(plot).unwrap().district.unwrap();
    game.diplomacy.relation_mut(A, B).at_war = true;
    let raider = game.units.insert(Unit {
        owner: B,
        kind: UnitKind::Warrior,
        plot,
        movement: MovementPoints::from_whole(6),
        hp: 100,
        ..Unit::default()
    });
    game.players.get_mut(B).unwrap().units.push(raider);
    for target in [
        PillageTarget::Building(BuildingKind::Shrine),
        PillageTarget::District,
    ] {
        let command = tactics::Command::Pillage {
            unit: raider,
            target,
        };
        tactics::validate(&rules, &game, B, &command).unwrap();
        tactics::apply(&rules, &mut game, B, command);
    }
    let holy_site = game.districts.get(district).unwrap();
    assert!(holy_site.pillaged);
    assert!(holy_site.buildings.is_pillaged(BuildingKind::Shrine));
    assert_eq!(score_breakdown(&rules, &game, A), Some(score));

    // Resolve the retained inventory according to current ownership. The Palace
    // is now in A's replacement seat, and B already has its own Palace.
    game.cities.get_mut(capital).unwrap().owner = B;
    game.players.get_mut(A).unwrap().cities = vec![own_city];
    game.players.get_mut(A).unwrap().capital = Some(own_city);
    game.players.get_mut(B).unwrap().cities.push(capital);
    for plot in 0..4 {
        game.board.get_mut(PlotId(plot)).unwrap().owner = Some(B);
    }
    let a = score_breakdown(&rules, &game, A).unwrap();
    let b = score_breakdown(&rules, &game, B).unwrap();
    assert_eq!(
        (a.cities, a.territory, a.buildings, a.wonders),
        (1, 1, 1, 0)
    );
    assert_eq!(
        (
            b.cities,
            b.territory,
            b.buildings,
            b.wonders,
            b.districts,
            b.unique_districts
        ),
        (2, 5, 4, 1, 1, 0)
    );
    assert_eq!(a.foreign_religious_cities, 2);
    assert_eq!(a.great_people, 1);
}

#[test]
fn tied_teams_use_lowest_team_number_and_other_victories_take_precedence() {
    let (rules, mut game) = fixture();
    let eliminated = game.players.insert(Player {
        era_score: 100,
        ..Player::default()
    });
    let free = free_cities(&game);
    game.players.get_mut(free).unwrap().era_score = 100;
    assert_eq!(score_breakdown(&rules, &game, free), None);
    for kind in [PlayerKind::CityState, PlayerKind::Barbarian] {
        let id = game.players.insert(Player {
            kind,
            alive: true,
            era_score: 100,
            ..Player::default()
        });
        assert_eq!(score_breakdown(&rules, &game, id), None);
    }
    assert_eq!(score_breakdown(&rules, &game, eliminated), None);
    assert_eq!(score_breakdown(&rules, &game, PlayerId(u32::MAX)), None);
    game.players.get_mut(A).unwrap().era_score = -5;
    assert_eq!(score_breakdown(&rules, &game, A).unwrap().total(), 0);
    assert!(victories(&rules, &game).is_empty());

    game.turn = game.world.turn_limit;
    assert_eq!(victories(&rules, &game)[0].player, A);
    game.players.get_mut(A).unwrap().era_score = 3;
    game.players
        .get_mut(B)
        .unwrap()
        .civics
        .insert(CivicId::CodeOfLaws);
    let score = victories(&rules, &game);
    assert_eq!((score[0].player, score[0].kind), (A, VictoryKind::Score));

    game.players.get_mut(A).unwrap().team = Some(2);
    let score = victories(&rules, &game);
    assert_eq!((score[0].player, score[0].kind), (B, VictoryKind::Score));

    game.players.get_mut(A).unwrap().diplomatic_victory_points = 20;
    let wins = victories(&rules, &game);
    assert_eq!(wins.len(), 1);
    assert_eq!((wins[0].player, wins[0].kind), (A, VictoryKind::Diplomacy));

    game.players.get_mut(A).unwrap().alive = false;
    game.players.get_mut(B).unwrap().alive = false;
    assert!(victories(&rules, &game).is_empty());
}

#[test]
fn score_victory_sums_only_living_majors_on_each_team() {
    let rules = Ruleset::stock();
    let config = GameConfig {
        major_players: 3,
        victory_conditions: VictoryConditions::from_enabled([VictoryKind::Score]),
        ..match_config()
    };
    let mut game = new_game(&rules, config).unwrap();
    let teammate = PlayerId(2);
    for (actor, team, era_score) in [(A, Some(1), 6), (B, None, 10), (teammate, Some(1), 5)] {
        let player = game.players.get_mut(actor).unwrap();
        player.team = team;
        player.era_score = era_score;
    }
    let city_state = game.players.insert(Player {
        kind: PlayerKind::CityState,
        team: Some(1),
        alive: true,
        era_score: 100,
        ..Player::default()
    });
    assert_eq!(score_breakdown(&rules, &game, B).unwrap().total(), 10);
    assert_eq!(score_breakdown(&rules, &game, city_state), None);
    game.turn = game.world.turn_limit;
    let outcomes = victories(&rules, &game);
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].kind, VictoryKind::Score);
    assert_eq!(outcomes[0].player, A);

    game.players.get_mut(teammate).unwrap().alive = false;
    let outcomes = victories(&rules, &game);
    assert_eq!(outcomes.len(), 1);
    assert_eq!(
        (outcomes[0].player, outcomes[0].kind),
        (B, VictoryKind::Score)
    );
}

fn end_first_activation(sim: &mut Simulator, actor: PlayerId) -> Report {
    sim.execute(
        actor,
        Command::ChooseResearch {
            technology: TechnologyId::Mining,
        },
    )
    .unwrap();
    sim.execute(actor, Command::EndTurn).unwrap()
}

#[test]
fn end_turn_stores_score_winner_at_the_round_limit() {
    let (rules, game) = fixture();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    end_first_activation(&mut sim, A);
    end_first_activation(&mut sim, B);
    let report = end_free_cities_activation(&mut sim);
    assert_eq!((report.round, report.next_player), (2, Some(A)));
    assert_eq!(sim.game.phase, Phase::Decisions);
    assert!(victories(&sim.rules, &sim.game).is_empty());
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, B);
    let leader_score = score_breakdown(&sim.rules, &sim.game, A).unwrap().total();
    sim.game.players.get_mut(B).unwrap().era_score = i32::try_from(leader_score + 1).unwrap();
    assert!(score_breakdown(&sim.rules, &sim.game, B).unwrap().total() > leader_score);
    let unit = sim.game.players.get(A).unwrap().units[0];
    sim.game.units.get_mut(unit).unwrap().movement = MovementPoints::ZERO;
    sim.execute(B, Command::EndTurn).unwrap();
    let report = end_free_cities_activation(&mut sim);
    assert_eq!((report.round, report.next_player), (3, None));
    assert_eq!(sim.game.phase, Phase::Finished);
    let winner = sim.game.world.winner.as_ref().unwrap();
    assert_eq!(
        (winner.player, winner.kind, winner.turn),
        (B, VictoryKind::Score, 3)
    );
    assert_eq!(sim.game.active_player, A);
    assert!(sim.game.units.get(unit).unwrap().movement > MovementPoints::ZERO);
    sim.game.world.winner.as_mut().unwrap().turn = 2;
    assert!(matches!(
        Simulator::from_snapshot_json(sim.rules.clone(), &sim.snapshot_json().unwrap()),
        Err(Error::Snapshot(msg)) if msg.contains("Score Victory requires reaching the turn limit")
    ));
}

#[test]
fn victory_conditions_filter_each_satisfied_condition_and_score_fallback() {
    let (rules, mut game) = fixture();
    let capital = city(&mut game, A, 0, 3);
    let captured = city(&mut game, A, 4, 3);
    game.cities.get_mut(captured).unwrap().founder = B;
    let rival = city(&mut game, B, 8, 3);
    for (actor, plot, city) in [(A, 0, capital), (B, 4, captured)] {
        game.players.get_mut(actor).unwrap().capital_identity = Some(CapitalIdentity {
            first_founded_plot: PlotId(plot),
            domination_city: city,
        });
    }
    let religion = game.world.religions.insert(Religion {
        founder: A,
        holy_city: Some(capital),
        ..Religion::default()
    });
    for id in [capital, captured, rival] {
        game.cities
            .get_mut(id)
            .unwrap()
            .religion_followers
            .insert(religion, 3);
    }
    let player = game.players.get_mut(A).unwrap();
    player.religion = Some(religion);
    player.diplomatic_victory_points = 20;
    player.space_race = SpaceRacePhase::Expedition(Expedition {
        light_years: EXPEDITION_DESTINATION,
        lagrange_stations: 0,
    });
    c6_sim::culture::record_culture(&mut game, B, 10000);
    game.players.get_mut(A).unwrap().met.insert(B);
    game.players.get_mut(B).unwrap().met.insert(A);
    let threshold = c6_sim::culture::tourist_threshold(&game);
    c6_sim::culture::accrue_tourism(&mut game, A, B, threshold);
    game.turn = game.world.turn_limit;

    game.players.get_mut(A).unwrap().met.clear();
    let first = rankings(&rules, &game);
    assert_eq!(first.known_capital_claimants, Some(1));
    assert_eq!(first.civilizations[&A].known_capitals_held, Some(1));
    assert_eq!(
        first.civilizations[&A].known_civilizations_converted,
        Some(1)
    );

    game.players.get_mut(A).unwrap().met.insert(B);
    let complete = rankings(&rules, &game);
    let row = &complete.civilizations[&A];
    assert_eq!(
        row.score,
        Some(score_breakdown(&rules, &game, A).unwrap().total())
    );
    assert!(row.score > complete.civilizations[&B].score);
    assert_eq!(
        row.diplomatic_victory_points,
        complete.diplomatic_victory_point_goal
    );
    assert_eq!(
        row.science_milestone,
        Some(ScienceVictoryMilestone::ExoplanetExpeditionArrived)
    );
    assert_eq!(row.known_capitals_held, complete.known_capital_claimants);
    assert_eq!(row.known_civilizations_converted, Some(2));
    assert_eq!(
        complete.civilizations[&B].known_civilizations_converted,
        Some(0)
    );
    for (id, visiting_tourists) in [(A, 1), (B, 0)] {
        assert_eq!(
            complete.civilizations[&id].culture,
            Some(CultureVictoryProgress {
                domestic_tourists: 0,
                visiting_tourists
            })
        );
    }

    let outcomes = |game: &Game| {
        victories(&rules, game)
            .iter()
            .map(|v| (v.player, v.kind))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        outcomes(&game),
        VictoryKind::ALL
            .into_iter()
            .filter(|&kind| kind != VictoryKind::Score)
            .map(|kind| (A, kind))
            .collect::<Vec<_>>(),
    );
    for kind in VictoryKind::ALL {
        game.world.victory_conditions = VictoryConditions::from_enabled([kind]);
        assert_eq!(outcomes(&game), [(A, kind)]);
        let observed = rankings(&rules, &game);
        let row = &observed.civilizations[&A];
        assert_eq!(row.score.is_some(), kind == VictoryKind::Score);
        assert_eq!(
            row.diplomatic_victory_points.is_some(),
            kind == VictoryKind::Diplomacy
        );
        assert_eq!(
            row.science_milestone.is_some(),
            kind == VictoryKind::Science
        );
        assert_eq!(row.culture.is_some(), kind == VictoryKind::Culture);
        assert_eq!(
            row.known_capitals_held.is_some(),
            kind == VictoryKind::Domination
        );
        assert_eq!(
            row.known_civilizations_converted.is_some(),
            kind == VictoryKind::Religion
        );
    }
    game.world.victory_conditions = VictoryConditions::from_enabled([]);
    assert!(outcomes(&game).is_empty());
    assert!(score_breakdown(&rules, &game, A).unwrap().total() > 0);

    game.world.victory_conditions = VictoryConditions::default();
    game.players.get_mut(B).unwrap().alive = false;
    let eliminated = rankings(&rules, &game);
    assert!(!eliminated.civilizations.contains_key(&B));
    assert_eq!(eliminated.known_capital_claimants, Some(2));
    assert_eq!(eliminated.civilizations[&A].known_capitals_held, Some(2));
    assert_eq!(
        eliminated.civilizations[&A].known_civilizations_converted,
        Some(1)
    );
}

#[test]
fn domination_rankings_pool_only_known_claims_held_by_known_teammates() {
    let rules = Ruleset::stock();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 4,
            victory_conditions: VictoryConditions::from_enabled([VictoryKind::Domination]),
            ..match_config()
        },
    )
    .unwrap();
    let [known_rival, hidden_rival] = [PlayerId(2), PlayerId(3)];
    for (founder, holder, plot) in [
        (A, A, 0),
        (B, B, 4),
        (known_rival, B, 8),
        (hidden_rival, B, 12),
    ] {
        let capital = city(&mut game, holder, plot, 3);
        game.cities.get_mut(capital).unwrap().founder = founder;
        game.players.get_mut(founder).unwrap().capital_identity = Some(CapitalIdentity {
            first_founded_plot: PlotId(plot),
            domination_city: capital,
        });
    }
    game.players.get_mut(A).unwrap().team = Some(19);
    game.players.get_mut(B).unwrap().team = Some(19);
    game.players.get_mut(A).unwrap().met = [known_rival].into();

    let first = rankings(&rules, &game);
    assert!(!first.civilizations.contains_key(&B));
    assert_eq!(first.known_capital_claimants, Some(2));
    assert_eq!(first.civilizations[&A].known_capitals_held, Some(1));

    game.players.get_mut(A).unwrap().met.insert(B);
    let with_teammate = rankings(&rules, &game);
    assert!(!with_teammate.civilizations.contains_key(&hidden_rival));
    assert_eq!(with_teammate.known_capital_claimants, Some(3));
    for member in [A, B] {
        assert_eq!(
            with_teammate.civilizations[&member].known_capitals_held,
            Some(3)
        );
    }
    assert_eq!(
        with_teammate.civilizations[&known_rival].known_capitals_held,
        Some(0)
    );
}

#[test]
fn world_rankings_disclose_completed_milestones_and_points_after_contact() {
    let (rules, game) = fixture();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let actor = sim.game.active_player;
    assert_eq!(actor, A);
    let city_state = sim.game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Player::default()
    });
    sim.game.players.get_mut(A).unwrap().met = [city_state].into();
    sim.game.systems.environment.speed_percent = 50;
    let hidden_plot = sim
        .game
        .board
        .ids()
        .find(|plot| !sim.game.players.get(A).unwrap().visible.contains(plot))
        .unwrap();
    let hidden_city = city(&mut sim.game, B, hidden_plot.0, 5);
    let hidden_owner = sim.game.players.get_mut(B).unwrap();
    hidden_owner.diplomatic_victory_points = 13;
    hidden_owner.space_race = SpaceRacePhase::MoonLanding;
    let unmet = player_rankings(&sim);
    assert_eq!(unmet.civilizations.keys().copied().collect::<Vec<_>>(), [A]);
    assert_eq!(
        unmet.civilizations[&A].science_milestone,
        Some(ScienceVictoryMilestone::BeforeLaunch)
    );
    sim.game.players.get_mut(A).unwrap().met.insert(B);
    let view = sim.player_view().unwrap();
    assert!(!view.is_visible(hidden_plot));
    assert!(view.owned_city(hidden_city).is_none());
    assert!(
        view.entity_knowledge()
            .and_then(|facts| facts.cities.last_seen(hidden_city))
            .is_none()
    );
    let first = player_rankings(&sim);
    assert_eq!(
        first.civilizations.keys().copied().collect::<Vec<_>>(),
        [A, B]
    );
    assert_eq!(first.civilizations[&B].diplomatic_victory_points, Some(13));
    assert_eq!(
        first.civilizations[&B].science_milestone,
        Some(ScienceVictoryMilestone::MoonLanding)
    );

    sim.game.players.get_mut(B).unwrap().space_race = SpaceRacePhase::Expedition(Expedition {
        light_years: 5,
        lagrange_stations: 0,
    });
    let view = sim.player_view().unwrap();
    assert_eq!(view.expedition_destination(), None);
    assert_eq!(view.expedition_speed(), None);
    let before = player_rankings(&sim);
    assert_eq!(
        before.civilizations[&B].science_milestone,
        Some(ScienceVictoryMilestone::ExoplanetExpeditionLaunched)
    );
    let private_project = Production::Project(SpaceProject::TerrestrialLaser.kind());
    let city = sim.game.cities.get_mut(hidden_city).unwrap();
    city.production = Some(private_project.clone());
    city.production_bank
        .investments
        .push(c6_sim::production::ProductionInvestment {
            item: private_project,
            invested: 600.into(),
            completion_overflow: None,
            upfront_resources: Default::default(),
            pending_unit_carbon_payer: None,
            started_turn: sim.game.turn,
        });
    let hidden_owner = sim.game.players.get_mut(B).unwrap();
    hidden_owner.gold.set_cents(100);
    hidden_owner.resources.insert(ResourceKind::Aluminum, 15);
    hidden_owner.space_race = SpaceRacePhase::Expedition(Expedition {
        light_years: 24,
        lagrange_stations: 3,
    });
    let spare_tile = sim
        .game
        .board
        .plots
        .iter_mut()
        .find(|tile| tile.owner.is_none())
        .unwrap();
    spare_tile.owner = Some(B);
    let unchanged = player_rankings(&sim);
    assert_eq!(unchanged, before);
    assert!(
        !victories(&sim.rules, &sim.game)
            .iter()
            .any(|v| v.kind == VictoryKind::Science)
    );

    sim.game.players.get_mut(B).unwrap().space_race = SpaceRacePhase::Expedition(Expedition {
        light_years: 25,
        lagrange_stations: 3,
    });
    let after = player_rankings(&sim);
    assert_eq!(
        after.civilizations[&B].science_milestone,
        Some(ScienceVictoryMilestone::ExoplanetExpeditionArrived)
    );
    assert!(
        victories(&sim.rules, &sim.game)
            .iter()
            .any(|v| v.kind == VictoryKind::Science && v.player == B)
    );
}

#[test]
fn world_rankings_include_global_tourist_totals_and_only_own_contacted_rivals() {
    let (rules, mut game) = fixture();
    let hidden = game.players.insert(Player {
        kind: PlayerKind::Major,
        alive: true,
        met: [B].into(),
        ..Player::default()
    });
    game.players.get_mut(A).unwrap().met = [B].into();
    game.players.get_mut(B).unwrap().met = [A, hidden].into();
    culture::record_culture(&mut game, B, 20_000);
    culture::record_culture(&mut game, hidden, 30_000);
    let threshold = culture::tourist_threshold(&game);
    culture::accrue_tourism(&mut game, A, B, threshold);
    culture::accrue_tourism(&mut game, B, hidden, 2 * threshold);
    culture::accrue_tourism(&mut game, hidden, B, threshold);
    culture::on_player_turn(&rules, &mut game, A);

    let observed = rankings(&rules, &game);
    assert_eq!(
        observed.civilizations.keys().copied().collect::<Vec<_>>(),
        [A, B]
    );
    assert_eq!(
        observed.civilizations[&B].culture,
        Some(CultureVictoryProgress {
            domestic_tourists: 0,
            visiting_tourists: 2,
        })
    );
    let rivals = [(
        B,
        CultureRivalProgress {
            visiting_tourists_from: 1,
            culturally_dominates: true,
        },
    )]
    .into();
    assert_eq!(observed.culture_rivals, rivals);

    game.players.get_mut(hidden).unwrap().alive = false;
    assert_eq!(culture::domestic_tourists(&game, B), 0);
    culture::record_culture(&mut game, B, 1);
    culture::on_player_turn(&rules, &mut game, A);
    let observed = rankings(&rules, &game);
    assert_eq!(
        observed.civilizations[&B].culture,
        Some(CultureVictoryProgress {
            domestic_tourists: 1,
            visiting_tourists: 0,
        })
    );
    assert_eq!(observed.culture_rivals, rivals);
}

#[test]
fn absent_settings_preserve_all_enabled_in_config_and_snapshot() {
    let config_json = serde_json::to_value(match_config()).unwrap();
    assert!(config_json.get("victory_conditions").is_none());
    let config: GameConfig = serde_json::from_value(config_json).unwrap();
    assert_eq!(config.victory_conditions, VictoryConditions::default());

    let (rules, game) = fixture();
    let rules = Arc::new(rules);
    let sim = Simulator::new(rules.clone(), game).unwrap();
    let json = sim.snapshot_json().unwrap();
    let snapshot: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(
        snapshot["game"]["world"]
            .get("victory_conditions")
            .is_none()
    );
    let loaded = Simulator::from_snapshot_json(rules, &json).unwrap();
    assert_eq!(
        loaded.game.world.victory_conditions,
        VictoryConditions::default()
    );
    assert_eq!(loaded.game.world.finite_turn_limit().unwrap().get(), 3);
    assert_eq!(loaded.snapshot_json().unwrap(), json);
}

#[test]
fn winnerless_turn_limit_finishes_and_resumes_with_persisted_settings() {
    let rules = Arc::new(Ruleset::stock());
    let settings = VictoryConditions::from_enabled([VictoryKind::Science]);
    let config = GameConfig {
        victory_conditions: settings.clone(),
        ..match_config()
    };
    let config_json = serde_json::to_string(&config).unwrap();
    let mut game = new_game(&rules, serde_json::from_str(&config_json).unwrap()).unwrap();
    game.players.get_mut(A).unwrap().diplomatic_victory_points = 20;
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    assert_eq!(sim.game.world.victory_conditions, settings);

    assert_eq!(end_first_activation(&mut sim, A).next_player, Some(B));
    let json = sim.snapshot_json().unwrap();
    let mut resumed = Simulator::from_snapshot_json(rules.clone(), &json).unwrap();
    assert_eq!(resumed.game.world.victory_conditions, settings);
    end_first_activation(&mut resumed, B);
    let report = end_free_cities_activation(&mut resumed);
    assert_eq!((report.round, report.next_player), (2, Some(A)));
    resumed.execute(A, Command::EndTurn).unwrap();
    resumed.execute(B, Command::EndTurn).unwrap();
    let report = end_free_cities_activation(&mut resumed);
    assert_eq!(report.round, 3);
    assert_eq!(report.next_player, None);
    assert!(
        report
            .events
            .iter()
            .any(|e| e == "Turn limit reached without a winner")
    );
    assert_eq!(resumed.game.phase, Phase::Finished);
    assert!(resumed.game.world.winner.is_none());
    assert!(matches!(resumed.player_view(), Err(Error::GameOver)));

    let json = resumed.snapshot_json().unwrap();
    let restored = Simulator::from_snapshot_json(rules.clone(), &json).unwrap();
    assert!(matches!(restored.player_view(), Err(Error::GameOver)));
    assert_eq!(restored.snapshot_json().unwrap(), json);

    resumed.game.world.winner = Some(Victory {
        player: A,
        kind: VictoryKind::Diplomacy,
        turn: 3,
    });
    let invalid = resumed.snapshot_json().unwrap();
    assert!(matches!(
        Simulator::from_snapshot_json(rules, &invalid),
        Err(Error::Snapshot(msg)) if msg.contains("disabled victory condition")
    ));
}

#[test]
fn time_defeat_precedes_a_diplomatic_callback_when_score_is_disabled() {
    use c6_sim::espionage::{MissionState, Spy};

    let rules = Arc::new(Ruleset::stock());
    let config = GameConfig {
        victory_conditions: VictoryConditions::from_enabled([VictoryKind::Diplomacy]),
        city_states: 1,
        ..match_config()
    };
    let game = new_game(&rules, config).unwrap();
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    let city_state = sim
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::CityState)
        .unwrap()
        .0;
    for actor in [A, B] {
        let settler = sim
            .game
            .units
            .iter()
            .find(|(_, unit)| unit.owner == actor && unit.kind == UnitKind::Settler)
            .unwrap()
            .0;
        sim.execute(
            actor,
            Command::FoundCity {
                settler,
                name: format!("Capital {}", actor.0),
            },
        )
        .unwrap();
        let city = sim.game.players.get(actor).unwrap().capital.unwrap();
        sim.execute(
            actor,
            Command::SetProduction {
                city,
                production: Production::Unit(UnitKind::Warrior.into()),
            },
        )
        .unwrap();
        end_first_activation(&mut sim, actor);
    }
    let view = sim.player_view().unwrap();
    assert_eq!(view.player(), city_state);
    let founding = view.founding_options().next().unwrap();
    sim.execute(
        city_state,
        Command::FoundCity {
            settler: founding.settler,
            name: founding.suggested_name,
        },
    )
    .unwrap();
    sim.execute(city_state, Command::EndTurn).unwrap();
    end_free_cities_activation(&mut sim);
    sim.execute(A, Command::EndTurn).unwrap();
    sim.execute(B, Command::EndTurn).unwrap();
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .diplomatic_victory_points = 20;
    for (occupier, former_owner) in [(A, B), (B, A)] {
        let player = sim.game.players.get_mut(occupier).unwrap();
        player.met.insert(former_owner);
        let city = player.capital.unwrap();
        let state = sim.game.cities.get_mut(city).unwrap();
        state.occupied = true;
        state.owner_before_occupation = Some(former_owner);
        state.capture_grievance_penalties = Some([(former_owner, 50)].into());
        sim.game.systems.diplomacy.occupations.insert(
            city,
            c6_sim::diplomacy::Occupation {
                occupier,
                victim: former_owner,
                grievances: 50,
            },
        );
    }
    sim.game.diplomacy.relation_mut(A, B).at_war = true;
    let [a_capital, b_capital] =
        [A, B].map(|actor| sim.game.players.get(actor).unwrap().capital.unwrap());
    let npc_capital = sim.game.players.get(city_state).unwrap().capital.unwrap();
    // Give a surviving owner a captive Spy to observe its return on the finished board.
    let captive = sim.game.units.insert(Unit {
        kind: UnitKind::Spy,
        owner: city_state,
        plot: sim.game.cities.get(a_capital).unwrap().plot,
        experience: 15,
        hp: 100,
        ..Unit::default()
    });
    sim.game
        .players
        .get_mut(city_state)
        .unwrap()
        .units
        .push(captive);
    sim.game.systems.espionage.spies.insert(
        captive,
        Spy {
            owner: city_state,
            level: 1,
            status: MissionState::Captured { captor: A },
            promotions: Default::default(),
            promotion_pending: false,
            sources_until: 0,
            promotion_offers: Default::default(),
            intel: vec![],
        },
    );
    let major_units: Vec<_> = [A, B]
        .into_iter()
        .flat_map(|actor| {
            let player = sim.game.players.get(actor).unwrap();
            assert!(!player.units.is_empty());
            player.units.iter().copied()
        })
        .collect();
    let cities: Vec<_> = sim
        .game
        .cities
        .iter()
        .map(|(id, city)| (id, city.owner, city.territory.clone()))
        .collect();
    let npc_units = sim.game.players.get(city_state).unwrap().units.clone();
    assert!(!npc_units.is_empty());
    sim.execute(city_state, Command::EndTurn).unwrap();
    let report = end_free_cities_activation(&mut sim);
    assert_eq!((report.round, report.next_player), (3, None));
    assert_eq!(sim.game.active_player, A);
    assert_eq!(sim.game.phase, Phase::Finished);
    assert!(sim.game.world.winner.is_none());
    for actor in [A, B] {
        let player = sim.game.players.get(actor).unwrap();
        assert!(!player.alive);
        assert!(player.units.is_empty());
        assert_eq!(player.cities.len(), 1);
    }
    assert!(major_units.iter().all(|&id| !sim.game.units.contains(id)));
    assert!(!sim.game.diplomacy.relation(A, B).unwrap().at_war);
    assert!(sim.game.cities.get(a_capital).unwrap().occupied);
    assert!(!sim.game.cities.get(b_capital).unwrap().occupied);
    assert!(sim.game.systems.diplomacy.grievances.iter().any(|event| {
        event.victim == A
            && event.offender == B
            && event.remaining == 50
            && event.reason == "city ceded"
    }));
    let npc = sim.game.players.get(city_state).unwrap();
    assert!(npc.alive);
    assert_eq!(npc.units, npc_units);
    let returned = sim.game.units.get(captive).unwrap();
    assert_eq!(
        returned.plot,
        sim.game.cities.get(npc_capital).unwrap().plot
    );
    assert_eq!(returned.experience, 15);
    let spy = &sim.game.systems.espionage.spies[&captive];
    assert_eq!((spy.level, &spy.status), (1, &MissionState::Home));
    assert!(
        npc_units
            .into_iter()
            .all(|id| sim.game.units.get(id).unwrap().owner == city_state)
    );
    assert_eq!(
        sim.game
            .cities
            .iter()
            .map(|(id, city)| (id, city.owner, city.territory.clone()))
            .collect::<Vec<_>>(),
        cities
    );
    assert!(
        report
            .events
            .iter()
            .any(|event| event == "Turn limit reached without a winner")
    );
    assert!(matches!(
        sim.execute(city_state, Command::EndTurn),
        Err(Error::GameOver)
    ));
    let json = sim.snapshot_json().unwrap();
    let loaded = Simulator::from_snapshot_json(rules, &json).unwrap();
    assert_eq!(loaded.snapshot_json().unwrap(), json);
}

#[test]
fn score_and_diplomatic_callbacks_use_team_registration_order_at_the_limit() {
    for (high_score_player, winning_kind) in [(A, VictoryKind::Score), (B, VictoryKind::Diplomacy)]
    {
        let rules = Arc::new(Ruleset::stock());
        let config = GameConfig {
            victory_conditions: VictoryConditions::from_enabled([
                VictoryKind::Score,
                VictoryKind::Diplomacy,
            ]),
            ..match_config()
        };
        let mut game = new_game(&rules, config).unwrap();
        game.players.get_mut(A).unwrap().team = Some(9);
        game.players.get_mut(B).unwrap().team = Some(2);
        game.world.stock_activation_victory = None;
        let mut sim = Simulator::new(rules, game).unwrap();
        end_first_activation(&mut sim, A);
        end_first_activation(&mut sim, B);
        end_free_cities_activation(&mut sim);
        sim.execute(A, Command::EndTurn).unwrap();
        sim.game
            .players
            .get_mut(high_score_player)
            .unwrap()
            .era_score += 20;
        sim.game
            .players
            .get_mut(A)
            .unwrap()
            .diplomatic_victory_points = 20;

        sim.execute(B, Command::EndTurn).unwrap();
        let report = end_free_cities_activation(&mut sim);
        assert_eq!((report.round, report.next_player), (3, None));
        let winner = sim.game.world.winner.as_ref().unwrap();
        assert_eq!(
            (winner.player, winner.kind, winner.turn),
            (A, winning_kind, 3)
        );
    }
}

#[test]
fn a_surviving_teammate_retains_the_teams_original_callback_order() {
    let c = PlayerId(2);
    let rules = Arc::new(Ruleset::stock());
    let config = GameConfig {
        major_players: 3,
        victory_conditions: VictoryConditions::from_enabled([
            VictoryKind::Score,
            VictoryKind::Diplomacy,
        ]),
        ..match_config()
    };
    let mut game = new_game(&rules, config).unwrap();
    for teammate in [A, c] {
        game.players.get_mut(teammate).unwrap().team = Some(9);
    }
    game.world.stock_activation_victory = None;
    let mut sim = Simulator::new(rules, game).unwrap();
    for unit in sim.game.players.get(A).unwrap().units.clone() {
        sim.execute(A, Command::DisbandUnit { unit }).unwrap();
    }
    assert!(!sim.game.players.get(A).unwrap().alive);
    assert_eq!(sim.game.active_player, B);
    end_first_activation(&mut sim, B);
    end_first_activation(&mut sim, c);
    assert_eq!(end_free_cities_activation(&mut sim).next_player, Some(B));
    sim.execute(B, Command::EndTurn).unwrap();
    sim.game.players.get_mut(c).unwrap().era_score += 20;
    sim.game
        .players
        .get_mut(B)
        .unwrap()
        .diplomatic_victory_points = 20;

    sim.execute(c, Command::EndTurn).unwrap();
    let report = end_free_cities_activation(&mut sim);
    assert_eq!((report.round, report.next_player), (3, None));
    let winner = sim.game.world.winner.as_ref().unwrap();
    assert_eq!(
        (winner.player, winner.kind, winner.turn),
        (c, VictoryKind::Score, 3)
    );
}

#[test]
fn no_turn_limit_disables_score_and_keeps_other_victories_after_turn_500() {
    let rules = Arc::new(Ruleset::stock());
    let mut config = match_config();
    config.set_turn_limit_mode(TurnLimitMode::NoTurnLimit);
    let config_json = serde_json::to_string(&config).unwrap();
    let config: GameConfig = serde_json::from_str(&config_json).unwrap();
    assert_eq!(config.turn_limit_mode(), Ok(TurnLimitMode::NoTurnLimit));
    assert!(
        new_game(
            &rules,
            GameConfig {
                turn_limit: 2,
                ..config.clone()
            }
        )
        .is_err()
    );
    let mut game = new_game(&rules, config).unwrap();
    assert_eq!(game.world.finite_turn_limit(), None);
    assert_eq!(
        game.world.victory_conditions,
        VictoryConditions::from_enabled(
            VictoryKind::ALL
                .into_iter()
                .filter(|&kind| kind != VictoryKind::Score)
        )
    );
    game.turn = 500;
    let mut sim = Simulator::new(rules.clone(), game).unwrap();
    end_first_activation(&mut sim, A);
    end_first_activation(&mut sim, B);
    let report = end_free_cities_activation(&mut sim);
    assert_eq!((report.round, report.next_player), (501, Some(A)));
    assert!(victories(&rules, &sim.game).is_empty());

    let json = sim.snapshot_json().unwrap();
    let mut invalid: serde_json::Value = serde_json::from_str(&json).unwrap();
    invalid["game"]["world"]["victory_conditions"] =
        serde_json::to_value(VictoryConditions::default()).unwrap();
    assert!(matches!(
        Simulator::from_snapshot_json(rules.clone(), &invalid.to_string()),
        Err(Error::Snapshot(msg)) if msg.contains("No Turn Limit requires Score Victory to be disabled")
    ));
    let mut invalid: serde_json::Value = serde_json::from_str(&json).unwrap();
    invalid["game"]["phase"] = "Finished".into();
    assert!(matches!(
        Simulator::from_snapshot_json(rules.clone(), &invalid.to_string()),
        Err(Error::Snapshot(msg)) if msg.contains("phase inconsistent")
    ));
    let mut resumed = Simulator::from_snapshot_json(rules, &json).unwrap();
    assert_eq!(resumed.snapshot_json().unwrap(), json);
    resumed
        .game
        .players
        .get_mut(A)
        .unwrap()
        .diplomatic_victory_points = 20;
    let summary = run_self_play_with_action_budget(&mut resumed, 64).unwrap();
    assert!(summary.finished);
    let winner = summary.winner.unwrap();
    assert_eq!(
        (winner.player, winner.kind, winner.turn),
        (A, VictoryKind::Diplomacy, 502)
    );
}

#[test]
fn cli_saves_the_resolved_limit_and_resumes_after_an_action_budget() {
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_c6-sim"));
    let snapshot = binary.with_file_name(format!("test-turn-limit-{}.json", std::process::id()));
    for (mode, resolved, score) in [("speed", 251, true), ("500", 501, true), ("none", 0, false)] {
        let output = std::process::Command::new(binary)
            .args([
                "--turns",
                mode,
                "--game-speed",
                "online",
                "--victories",
                "score",
                "--action-budget",
                "1",
                "--json",
                "--save",
            ])
            .arg(&snapshot)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let batch: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(batch["games"][0]["actions"], 1);
        assert_eq!(batch["games"][0]["finished"], false);
        assert_eq!(batch["games"][0]["winner"], serde_json::Value::Null);
        let src = std::fs::read_to_string(&snapshot).unwrap();
        let game = Simulator::from_snapshot_json(Arc::new(Ruleset::stock()), &src)
            .unwrap()
            .game;
        assert_eq!(game.world.turn_limit, resolved);
        assert_eq!(
            game.world.victory_conditions.is_enabled(VictoryKind::Score),
            score
        );
        let output = std::process::Command::new(binary)
            .args(["--action-budget", "2", "--json", "--load"])
            .arg(&snapshot)
            .output()
            .unwrap();
        std::fs::remove_file(&snapshot).unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let batch: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(batch["games"][0]["actions"], 2);
        assert_eq!(batch["games"][0]["finished"], false);
    }
    for args in [
        ["--turns", "0", "--json", "--benchmark"],
        ["--load", "saved.json", "--turns", "none"],
    ] {
        let output = std::process::Command::new(binary)
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--turns"));
    }
}

#[test]
fn cli_selects_victory_conditions_for_new_games() {
    let cli = || std::process::Command::new(env!("CARGO_BIN_EXE_c6-sim"));
    for (selection, kind) in [
        ("score", Some("Score")),
        ("none", None),
        ("religious,diplomatic", None),
    ] {
        let output = cli()
            .args([
                "--players",
                "2",
                "--city-states",
                "0",
                "--barbarians",
                "false",
                "--turns",
                "2",
            ])
            .args(["--victories", selection, "--json"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        let game = &result["games"][0];
        assert_eq!(game["turn"], 3);
        assert_eq!(game["finished"], true);
        assert_eq!(game["winner"]["kind"].as_str(), kind);
    }

    for (args, expected) in [
        (&["--victories", "other"][..], "unknown victory type"),
        (
            &["--victories", "all", "--load", "saved.json"][..],
            "--load uses the saved victory conditions",
        ),
    ] {
        let output = cli().args(args).output().unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(expected));
    }
}
