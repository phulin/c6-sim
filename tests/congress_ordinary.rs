//! Independent public-reference rules. These tests make no native parity claim.
use super::owner_activation::next_activation;
use c6_sim::model::BuildingKind;
use c6_sim::model::CivilizationKind;
use c6_sim::model::DistrictKind;
use c6_sim::model::LeaderKind;
use c6_sim::model::PlayerCivilization;
use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use c6_sim::{
    action_space::ActionFamily,
    congress::{self as congress, *},
    content::stock_ruleset,
    culture::{self, Slot, Work, WorkKind},
    diplomacy::{self, CityStateCategory, Command as DiplomaticCommand, GovernorKind, Promotion},
    engine::{Command as EngineCommand, Obligation, Simulator},
    espionage::{self, Mission, MissionState},
    ids::*,
    model::*,
    rules::Ruleset,
    setup::{GameConfig, new_game},
    systems::SystemCommand,
    visibility,
};
use std::sync::Arc;

const ACTOR: PlayerId = PlayerId(0);
fn fixture() -> (Ruleset, Game) {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 3,
            city_states: 2,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    game.turn = 10;
    game.world.era = Era::Modern;
    game.systems.congress.last_session = 10;
    for (_, player) in game.players.iter_mut() {
        player.diplomatic_favor = 1000;
        player.gold.set_cents(100_000);
    }
    (rules, game)
}
fn session(game: &mut Game, resolution: Resolution) {
    game.phase = Phase::WorldCongress(c6_sim::congress::VotingSession::Regular);
    game.systems.congress.session = Some(Session {
        opened: game.turn,
        participants: vec![ACTOR, PlayerId(1), PlayerId(2)],
        agenda: vec![Agenda {
            resolution,
            ballots: Default::default(),
        }],
    });
}
fn vote(rules: &Ruleset, game: &mut Game, actor: PlayerId, side: Side, target: Target) {
    let command = congress::Command::Vote {
        agenda: 0,
        side,
        target,
        votes: 1,
    };
    congress::validate(rules, game, actor, &command).unwrap();
    congress::apply(rules, game, actor, command);
}
fn enact(rules: &Ruleset, game: &mut Game, resolution: Resolution, target: Target, side: Side) {
    let normal_actor = game.active_player;
    if let Target::Player(target) = &target {
        for actor in [ACTOR, PlayerId(1), PlayerId(2)] {
            game.players.get_mut(actor).unwrap().met.insert(*target);
        }
    }
    session(game, resolution);
    for actor in [ACTOR, PlayerId(1), PlayerId(2)] {
        vote(rules, game, actor, side, target.clone());
    }
    game.active_player = normal_actor;
}
fn city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
    let id = game.cities.insert(City {
        owner,
        founder: owner,
        plot,
        population: 4,
        hp: 200,
        loyalty: 100,
        territory: [plot].into(),
        ..Default::default()
    });
    let p = game.players.get_mut(owner).unwrap();
    p.cities.push(id);
    p.capital.get_or_insert(id);
    let tile = game.board.get_mut(plot).unwrap();
    *tile = Plot {
        owner: Some(owner),
        city: Some(id),
        ..Default::default()
    };
    id
}
fn district(
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    kind: DistrictKind,
    buildings: &[BuildingKind],
) -> DistrictId {
    let id = game.districts.insert(District {
        city,
        plot,
        kind,
        buildings: buildings.iter().copied().collect(),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    game.board.get_mut(plot).unwrap().district = Some(id);
    id
}
fn unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: UnitKind) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        plot,
        kind,
        movement: c6_sim::MovementPoints::from_whole(3),
        attacks_remaining: 1,
        hp: 100,
        charges: 3,
        ..Default::default()
    });
    game.players.get_mut(owner).unwrap().units.push(id);
    id
}
fn sim(rules: Ruleset, mut game: Game) -> Simulator {
    visibility::refresh_visibility(&rules, &mut game);
    Simulator {
        rules: Arc::new(rules),
        game,
    }
}
fn expire(game: &mut Game) {
    game.turn = game
        .systems
        .congress
        .active
        .iter()
        .map(|e| e.expires)
        .max()
        .unwrap();
}

#[test]
fn every_ordinary_resolution_is_admitted_and_ballot_replay_is_deterministic() {
    let (rules, mut game) = fixture();
    let rules = Arc::new(rules);
    for (_, player) in game.players.iter_mut() {
        player.met.extend([ACTOR, PlayerId(1), PlayerId(2)]);
    }
    game.world.religions.insert(Religion {
        founder: ACTOR,
        ..Default::default()
    });
    for resolution in ROSTER {
        assert!(resolution.supported(), "{resolution:?}");
        assert!(
            !targets(&rules, &game, *resolution).is_empty(),
            "{resolution:?}"
        );
        game.active_player = ACTOR;
        session(&mut game, *resolution);
        let sim = Simulator {
            rules: Arc::clone(&rules),
            game,
        };
        let targets = targets(&rules, &sim.game, *resolution);
        let target = targets[0].clone();
        let rng = sim.game.rng.clone();
        let view = sim.player_view().unwrap();
        assert_eq!(view.player(), ACTOR);
        let ballot = view
            .congress_options()
            .into_iter()
            .find_map(|family| match family.choices {
                ActionFamily::CongressBallot(ballot) => Some(ballot),
                _ => None,
            })
            .unwrap();
        assert_eq!(ballot.targets, targets);
        assert!(view.optional_congress_options().is_empty());
        let command = EngineCommand::System(SystemCommand::Congress(congress::Command::Vote {
            agenda: ballot.agenda,
            side: Side::A,
            target: target.clone(),
            votes: 1,
        }));
        assert!(view.allows(&command).unwrap());
        assert_eq!(sim.game.rng, rng);
        game = sim.game;
        vote(&rules, &mut game, ACTOR, Side::A, target.clone());
        let mut restored: Game =
            serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
        for state in [&mut game, &mut restored] {
            vote(&rules, state, PlayerId(1), Side::A, target.clone());
            vote(&rules, state, PlayerId(2), Side::A, target.clone());
        }
        assert_eq!(
            serde_json::to_string(&game).unwrap(),
            serde_json::to_string(&restored).unwrap()
        );
    }
}

#[test]
fn migration_changes_actual_growth_and_loyalty_and_expires_at_the_boundary() {
    let (rules, mut game) = fixture();
    let id = city(&mut game, ACTOR, PlotId(0));
    let before_growth = c6_sim::city_economy::growth_percent(&rules, &game, id);
    let before_loyalty = diplomacy::loyalty_change(&rules, &game, id);
    enact(
        &rules,
        &mut game,
        Resolution::MigrationTreaty,
        Target::Player(ACTOR),
        Side::A,
    );
    assert_eq!(
        c6_sim::city_economy::growth_percent(&rules, &game, id),
        before_growth * 120 / 100
    );
    assert_eq!(
        diplomacy::loyalty_change(&rules, &game, id),
        before_loyalty - 5
    );
    enact(
        &rules,
        &mut game,
        Resolution::MigrationTreaty,
        Target::Player(ACTOR),
        Side::B,
    );
    assert_eq!(
        c6_sim::city_economy::growth_percent(&rules, &game, id),
        before_growth * 80 / 100
    );
    assert_eq!(
        diplomacy::loyalty_change(&rules, &game, id),
        before_loyalty + 5
    );
    expire(&mut game);
    assert_eq!(
        c6_sim::city_economy::growth_percent(&rules, &game, id),
        before_growth
    );
    assert_eq!(diplomacy::loyalty_change(&rules, &game, id), before_loyalty);
}

#[test]
fn governor_appointment_and_promotion_award_favor_and_neutralization_removes_assignment() {
    let (rules, mut game) = fixture();
    let id = city(&mut game, ACTOR, PlotId(0));
    game.players.get_mut(ACTOR).unwrap().governor_titles = 3;
    enact(
        &rules,
        &mut game,
        Resolution::GovernanceDoctrine,
        Target::Governor(GovernorKind::Pingala),
        Side::A,
    );
    let before = game.players.get(ACTOR).unwrap().diplomatic_favor;
    for command in [
        DiplomaticCommand::AppointGovernor {
            kind: GovernorKind::Pingala,
            city: id,
        },
        DiplomaticCommand::PromoteGovernor {
            kind: GovernorKind::Pingala,
            promotion: Promotion::Researcher,
        },
    ] {
        diplomacy::validate(&rules, &game, ACTOR, &command).unwrap();
        diplomacy::apply(&rules, &mut game, ACTOR, command);
    }
    assert_eq!(
        game.players.get(ACTOR).unwrap().diplomatic_favor,
        before + 30
    );
    for destination in [None, Some(id)] {
        let reassign = DiplomaticCommand::AssignGovernor {
            kind: GovernorKind::Pingala,
            city: destination,
        };
        diplomacy::validate(&rules, &game, ACTOR, &reassign).unwrap();
        diplomacy::apply(&rules, &mut game, ACTOR, reassign);
        assert_eq!(
            game.players.get(ACTOR).unwrap().diplomatic_favor,
            before + 30
        );
    }
    for _ in 0..5 {
        game.turn += 1;
        c6_sim::systems::on_player_turn(&rules, &mut game, ACTOR);
    }
    assert!(diplomacy::established_governor(&game, id).is_some());
    enact(
        &rules,
        &mut game,
        Resolution::GovernanceDoctrine,
        Target::Governor(GovernorKind::Pingala),
        Side::B,
    );
    assert!(game.cities.get(id).unwrap().governor.is_none());
    assert!(diplomacy::established_governor(&game, id).is_none());
    let assign = DiplomaticCommand::AssignGovernor {
        kind: GovernorKind::Pingala,
        city: Some(id),
    };
    assert!(diplomacy::validate(&rules, &game, ACTOR, &assign).is_err());
    let mut replay: Game = serde_json::from_str(&serde_json::to_string(&game).unwrap()).unwrap();
    for _ in 0..6 {
        replay.turn += 1;
        c6_sim::systems::on_player_turn(&rules, &mut replay, ACTOR);
    }
    diplomacy::validate(&rules, &replay, ACTOR, &assign).unwrap();
    assert!(
        replay.players.get(ACTOR).unwrap().governors[0]
            .promotions
            .contains_id(Promotion::Researcher)
    );
}

#[test]
fn heritage_selects_and_expires_great_work_tourism_with_printing() {
    let (rules, mut game) = fixture();
    let id = city(&mut game, ACTOR, PlotId(0));
    district(
        &mut game,
        id,
        PlotId(0),
        DistrictKind::TheaterSquare,
        &[BuildingKind::Amphitheater, BuildingKind::BroadcastCenter],
    );
    game.players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert(TechnologyId::Printing);
    game.systems.culture.works.push(Work {
        name: "fixture".into(),
        origin: ACTOR,
        kind: WorkKind::Writing,
        creator: "fixture".into(),
        era: Era::Classical,
        location: Slot {
            city: id,
            owner: BuildingKind::Amphitheater.into(),
            index: 0,
        }
        .into(),
    });
    game.systems.culture.works.push(Work {
        name: "song".into(),
        origin: ACTOR,
        kind: WorkKind::Music,
        creator: "musician".into(),
        era: Era::Classical,
        location: Slot {
            city: id,
            owner: BuildingKind::BroadcastCenter.into(),
            index: 0,
        }
        .into(),
    });
    let before = culture::tourism(&rules, &game, ACTOR);
    assert_eq!(before, 800);
    enact(
        &rules,
        &mut game,
        Resolution::HeritageOrganization,
        Target::Work(WorkType::Writing),
        Side::A,
    );
    assert_eq!(
        congress::work_tourism_percent(&game, WorkKind::Writing),
        100
    );
    assert_eq!(congress::work_tourism_percent(&game, WorkKind::Music), 0);
    assert_eq!(culture::tourism(&rules, &game, ACTOR), 1200);
    enact(
        &rules,
        &mut game,
        Resolution::HeritageOrganization,
        Target::Work(WorkType::Writing),
        Side::B,
    );
    assert_eq!(
        congress::work_tourism_percent(&game, WorkKind::Writing),
        -100
    );
    assert_eq!(culture::tourism(&rules, &game, ACTOR), 400);
    expire(&mut game);
    assert_eq!(culture::tourism(&rules, &game, ACTOR), before);
}

#[test]
fn ideology_keeps_overfull_cards_pending_an_external_modal_choice_including_expiry() {
    let (rules, mut game) = fixture();
    {
        let player = game.players.get_mut(ACTOR).unwrap();
        player.government = Some(GovernmentKind::Chiefdom);
        player.government_history = c6_sim::government::initial_history(player.government);
        player.last_adopted_government_by_tier =
            c6_sim::government::initial_tier_history(&rules, player.government);
        player.civics.insert(CivicId::CodeOfLaws);
        player.civic_research.selected = None;
    }
    game.systems.congress.active.push(Enactment {
        resolution: Resolution::WorldIdeology,
        target: Target::Government(GovernmentKind::Chiefdom),
        side: Side::A,
        expires: game.turn + 30,
    });
    let slots = c6_sim::ordinary_content::policy_slots(&rules, &game, ACTOR).unwrap();
    assert_eq!(slots[3], 1);
    let mut simulator = sim(rules, game);
    simulator
        .execute(
            ACTOR,
            EngineCommand::SetPolicies {
                policies: vec![
                    PolicyKind::Discipline,
                    PolicyKind::UrbanPlanning,
                    PolicyKind::GodKing,
                ],
            },
        )
        .unwrap();
    let policies = simulator.game.players.get(ACTOR).unwrap().policies.clone();
    expire(&mut simulator.game);
    assert!(
        simulator
            .player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert_eq!(
        simulator.game.players.get(ACTOR).unwrap().policies,
        policies
    );
    assert!(
        simulator
            .validate(
                ACTOR,
                &EngineCommand::ChooseResearch {
                    technology: TechnologyId::Mining
                }
            )
            .is_err()
    );
    let view = simulator.player_view().unwrap();
    assert!(view.action_space().unwrap().families.iter().any(|f| {
        matches!(f.choices, ActionFamily::PolicyLoadout(_))
            && f.resolves.contains(&Obligation::PolicyLoadout)
    }));
    let saved = simulator.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(simulator.rules.clone(), &saved).unwrap();
    assert!(
        restored
            .player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    restored
        .execute(
            ACTOR,
            EngineCommand::SetPolicies {
                policies: vec![PolicyKind::Discipline, PolicyKind::GodKing],
            },
        )
        .unwrap();
    assert!(
        !restored
            .player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
}

#[test]
fn border_ban_preserves_culture_bank_and_district_completion_bombs_its_city() {
    let (rules, mut game) = fixture();
    let id = city(&mut game, ACTOR, PlotId(0));
    let plot = game.board.neighbors(PlotId(0))[0];
    game.board.get_mut(plot).unwrap().owner = None;
    enact(
        &rules,
        &mut game,
        Resolution::BorderControl,
        Target::Player(ACTOR),
        Side::B,
    );
    c6_sim::city_economy::advance_borders(&rules, &mut game, id, 100_000);
    assert_eq!(game.board.get(plot).unwrap().owner, None);
    assert!(!game.systems.city_economy.cities.contains_key(&id));
    enact(
        &rules,
        &mut game,
        Resolution::BorderControl,
        Target::Player(ACTOR),
        Side::A,
    );
    game.cities.get_mut(id).unwrap().population = 10;
    game.players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert(TechnologyId::Writing);
    game.cities.get_mut(id).unwrap().territory.insert(plot);
    *game.board.get_mut(plot).unwrap() = Plot {
        owner: Some(ACTOR),
        ..Default::default()
    };
    let bombed = game
        .board
        .neighbors(plot)
        .into_iter()
        .find(|p| *p != PlotId(0) && game.board.distance(PlotId(0), *p).is_some_and(|d| d <= 3))
        .unwrap();
    *game.board.get_mut(bombed).unwrap() = Plot::default();
    game.cities.get_mut(id).unwrap().production_bank.overflow = 100_000.into();
    let mut simulator = sim(rules, game);
    simulator
        .execute(
            ACTOR,
            EngineCommand::SetProduction {
                city: id,
                production: Production::District {
                    kind: DistrictKind::Campus,
                    plot,
                    layout: Default::default(),
                },
            },
        )
        .unwrap();
    next_activation(&mut simulator, ACTOR);
    assert_eq!(simulator.game.board.get(bombed).unwrap().owner, Some(ACTOR));
    assert!(
        simulator
            .game
            .cities
            .get(id)
            .unwrap()
            .territory
            .contains(&bombed)
    );
}

#[test]
fn treaty_favor_and_sovereignty_affect_real_upkeep_routes_and_unique_bonuses() {
    let (rules, mut game) = fixture();
    let cs = PlayerId(3);
    let category = game.systems.diplomacy.city_states[&cs].category;
    game.players.get_mut(ACTOR).unwrap().envoys.insert(cs, 3);
    let baseline = game.players.get(ACTOR).unwrap().diplomatic_favor;
    enact(
        &rules,
        &mut game,
        Resolution::TreatyOrganization,
        Target::CityState(category.into()),
        Side::A,
    );
    let after_vote = game.players.get(ACTOR).unwrap().diplomatic_favor;
    game.turn += 1;
    congress::on_round(&rules, &mut game);
    let boosted = game.players.get(ACTOR).unwrap().diplomatic_favor - after_vote;
    enact(
        &rules,
        &mut game,
        Resolution::TreatyOrganization,
        Target::CityState(category.into()),
        Side::B,
    );
    let after_vote = game.players.get(ACTOR).unwrap().diplomatic_favor;
    game.turn += 1;
    congress::on_round(&rules, &mut game);
    assert_eq!(
        boosted - (game.players.get(ACTOR).unwrap().diplomatic_favor - after_vote),
        2
    );
    assert!(baseline > 0);
    game.systems
        .diplomacy
        .city_states
        .get_mut(&cs)
        .unwrap()
        .category = CityStateCategory::Scientific;
    game.systems
        .diplomacy
        .city_states
        .get_mut(&cs)
        .unwrap()
        .identity = diplomacy::CityStateIdentity::Geneva;
    assert!(diplomacy::has_suzerain_ability(
        &game,
        ACTOR,
        diplomacy::SuzerainAbility::Geneva
    ));
    let origin = city(&mut game, ACTOR, PlotId(0));
    let dest = city(&mut game, cs, PlotId(5));
    district(&mut game, dest, PlotId(6), DistrictKind::Campus, &[]);
    let route = TradeRoute {
        path_domains: Vec::new(),
        owner: ACTOR,
        origin,
        destination: dest,
        trader: UnitId(0),
        path: vec![],
        path_index: 0,
        returning: false,
        elapsed_turns: 0,
        started_turn: None,
    };
    let before = c6_sim::trade::route_yields(&rules, &game, &route);
    enact(
        &rules,
        &mut game,
        Resolution::Sovereignty,
        Target::CityState(CityStateType::Scientific),
        Side::A,
    );
    let after = c6_sim::trade::route_yields(&rules, &game, &route);
    assert_eq!(after.science, before.science * 2);
    assert_eq!(after.gold, before.gold);
    enact(
        &rules,
        &mut game,
        Resolution::Sovereignty,
        Target::CityState(CityStateType::Scientific),
        Side::B,
    );
    assert!(!diplomacy::has_suzerain_ability(
        &game,
        ACTOR,
        diplomacy::SuzerainAbility::Geneva
    ));
    expire(&mut game);
    assert!(diplomacy::has_suzerain_ability(
        &game,
        ACTOR,
        diplomacy::SuzerainAbility::Geneva
    ));
}

#[test]
fn public_relations_scales_both_directions_before_netting_existing_grievances() {
    let (rules, mut game) = fixture();
    enact(
        &rules,
        &mut game,
        Resolution::PublicRelations,
        Target::Player(ACTOR),
        Side::A,
    );
    diplomacy::add_grievances(&mut game, PlayerId(1), ACTOR, 25, "fixture");
    assert_eq!(diplomacy::grievances(&game, PlayerId(1), ACTOR), 50);
    diplomacy::add_grievances(&mut game, ACTOR, PlayerId(1), 10, "fixture");
    assert_eq!(diplomacy::grievances(&game, PlayerId(1), ACTOR), 30);
    enact(
        &rules,
        &mut game,
        Resolution::PublicRelations,
        Target::Player(ACTOR),
        Side::B,
    );
    diplomacy::add_grievances(&mut game, PlayerId(2), ACTOR, 20, "fixture");
    assert_eq!(diplomacy::grievances(&game, PlayerId(2), ACTOR), 10);
    expire(&mut game);
    diplomacy::add_grievances(&mut game, PlayerId(2), ACTOR, 20, "fixture");
    assert_eq!(diplomacy::grievances(&game, PlayerId(2), ACTOR), 30);
}

#[test]
fn deforestation_pays_real_gold_and_blocks_builder_and_observed_placement_until_expiry() {
    let (rules, mut game) = fixture();
    let id = city(&mut game, ACTOR, PlotId(0));
    let plot = game.board.neighbors(PlotId(0))[0];
    *game.board.get_mut(plot).unwrap() = Plot {
        owner: Some(ACTOR),
        feature: Some(Feature::Woods),
        original_vegetation: c6_sim::model::OriginalVegetation::Intact(
            c6_sim::model::VegetationKind::Woods,
        ),
        ..Default::default()
    };
    game.cities.get_mut(id).unwrap().territory.insert(plot);
    let builder = unit(&mut game, ACTOR, plot, UnitKind::Builder);
    game.players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert(TechnologyId::Writing);
    game.players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert(TechnologyId::Mining);
    enact(
        &rules,
        &mut game,
        Resolution::DeforestationTreaty,
        Target::Feature(ClearableFeature::Woods),
        Side::A,
    );
    let before = game.players.get(ACTOR).unwrap().gold.cents();
    let mut simulator = sim(rules, game);
    simulator
        .execute(ACTOR, EngineCommand::RemoveFeature { builder })
        .unwrap();
    let progress = c6_sim::city_economy::research_progress_percent(
        &simulator.rules,
        simulator.game.players.get(ACTOR).unwrap(),
    );
    let whole_gold = 20 * (100 + 9 * progress) / 100;
    assert_eq!(
        simulator.game.players.get(ACTOR).unwrap().gold.cents(),
        before + 100 * whole_gold
    );
    simulator.game.board.get_mut(plot).unwrap().feature = Some(Feature::Woods);
    simulator.game.units.get_mut(builder).unwrap().movement = c6_sim::MovementPoints::from_whole(3);
    enact(
        &simulator.rules,
        &mut simulator.game,
        Resolution::DeforestationTreaty,
        Target::Feature(ClearableFeature::Woods),
        Side::B,
    );
    assert!(
        simulator
            .validate(ACTOR, &EngineCommand::RemoveFeature { builder })
            .is_err()
    );
    let production = Production::District {
        kind: DistrictKind::Campus,
        plot,
        layout: Default::default(),
    };
    assert!(
        c6_sim::query::can_produce(&simulator.rules, &simulator.game, id, &production).is_err()
    );
    visibility::refresh_visibility(&simulator.rules, &mut simulator.game);
    let view = simulator.player_view().unwrap();
    assert!(
        !view
            .allows(&EngineCommand::SetProduction {
                city: id,
                production: production.clone()
            })
            .unwrap()
    );
    expire(&mut simulator.game);
    assert!(
        simulator
            .validate(ACTOR, &EngineCommand::RemoveFeature { builder })
            .is_ok()
    );
    assert!(c6_sim::query::can_produce(&simulator.rules, &simulator.game, id, &production).is_ok());
}

#[test]
fn espionage_ban_cancels_running_operation_without_rng_and_keeps_observation_private() {
    let (rules, mut game) = fixture();
    let home = city(&mut game, ACTOR, PlotId(0));
    let away = city(&mut game, PlayerId(1), PlotId(5));
    let plot = game.cities.get(home).unwrap().plot;
    let spy = unit(&mut game, ACTOR, plot, UnitKind::Spy);
    let commercial = district(&mut game, away, PlotId(6), DistrictKind::CommercialHub, &[]);
    let p = game.players.get_mut(ACTOR).unwrap();
    p.civics.insert(CivicId::DiplomaticService);
    p.met.insert(PlayerId(1));
    p.known_plots
        .insert(PlotId(5), game.board.get(PlotId(5)).unwrap().clone());
    espionage::on_player_turn(&rules, &mut game, ACTOR);
    let command = espionage::Command::Travel { spy, city: away };
    espionage::validate(&rules, &game, ACTOR, &command).unwrap();
    espionage::apply(&rules, &mut game, ACTOR, command);
    let espionage::MissionState::Traveling { due, .. } = game.systems.espionage.spies[&spy].status
    else {
        panic!("spy should have a deployment due turn");
    };
    game.turn = due;
    espionage::on_player_turn(&rules, &mut game, ACTOR);
    let base =
        espionage::success_probability(&rules, &game, spy, Mission::SiphonFunds, Some(commercial));
    enact(
        &rules,
        &mut game,
        Resolution::EspionagePact,
        Target::Mission(Mission::SiphonFunds),
        Side::A,
    );
    assert!(
        espionage::success_probability(&rules, &game, spy, Mission::SiphonFunds, Some(commercial))
            > base
    );
    let command = espionage::Command::Start {
        spy,
        mission: Mission::SiphonFunds,
        district: Some(commercial),
    };
    espionage::validate(&rules, &game, ACTOR, &command).unwrap();
    espionage::apply(&rules, &mut game, ACTOR, command.clone());
    enact(
        &rules,
        &mut game,
        Resolution::EspionagePact,
        Target::Mission(Mission::SiphonFunds),
        Side::B,
    );
    let rng = game.rng.clone();
    espionage::reconcile(&rules, &mut game);
    assert_eq!(game.rng, rng);
    assert!(matches!(
        game.systems.espionage.spies[&spy].status,
        MissionState::Ready { .. }
    ));
    assert!(espionage::validate(&rules, &game, ACTOR, &command).is_err());
    let mut sim = Simulator {
        rules: Arc::new(rules),
        game,
    };
    let active_resolutions = |sim: &Simulator| {
        sim.player_view()
            .unwrap()
            .active_congress_resolutions()
            .cloned()
            .collect::<Vec<_>>()
    };
    let active = active_resolutions(&sim);
    assert!(active.iter().any(|law| {
        law.resolution == Resolution::EspionagePact
            && law.target == Target::Mission(Mission::SiphonFunds)
            && law.side == Side::B
    }));
    sim.game
        .players
        .get_mut(PlayerId(1))
        .unwrap()
        .gold
        .set_cents(1);
    assert_eq!(active_resolutions(&sim), active);
    expire(&mut sim.game);
    assert!(active_resolutions(&sim).is_empty());
    assert!(espionage::validate(&sim.rules, &sim.game, ACTOR, &command).is_ok());
}

#[test]
fn negative_ideology_preserves_foreign_commitments_and_yields_their_policy_choice() {
    let (rules, mut game) = fixture();
    let foreign = PlayerId(1);
    {
        let p = game.players.get_mut(foreign).unwrap();
        p.government = Some(GovernmentKind::ClassicalRepublic);
        p.government_history = c6_sim::government::initial_history(p.government);
        p.last_adopted_government_by_tier =
            c6_sim::government::initial_tier_history(&rules, p.government);
        p.civics
            .extend([CivicId::CodeOfLaws, CivicId::PoliticalPhilosophy]);
        p.policies.insert(PolicyKind::Discipline);
    }
    assert_eq!(
        c6_sim::ordinary_content::policy_slots(&rules, &game, foreign).unwrap()[3],
        1
    );
    enact(
        &rules,
        &mut game,
        Resolution::WorldIdeology,
        Target::Government(GovernmentKind::ClassicalRepublic),
        Side::B,
    );
    assert_eq!(
        c6_sim::ordinary_content::policy_slots(&rules, &game, foreign).unwrap()[3],
        0
    );
    assert!(
        game.players
            .get(foreign)
            .unwrap()
            .policies
            .contains(PolicyKind::Discipline)
    );
    game.active_player = foreign;
    let mut simulator = sim(rules, game);
    assert!(
        simulator
            .player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
    assert!(
        simulator
            .validate(
                foreign,
                &EngineCommand::SetGovernment {
                    government: GovernmentKind::Chiefdom
                }
            )
            .is_ok()
    );
    // Government adoption is an allowed alternative; a sparse empty policy target is not.
    let unchanged = serde_json::to_value(&simulator.game).unwrap();
    assert!(
        simulator
            .execute(foreign, EngineCommand::SetPolicies { policies: vec![] })
            .is_err()
    );
    assert_eq!(unchanged, serde_json::to_value(&simulator.game).unwrap());
    simulator
        .execute(
            foreign,
            EngineCommand::SetPolicies {
                policies: vec![
                    PolicyKind::GodKing,
                    PolicyKind::UrbanPlanning,
                    PolicyKind::CharismaticLeader,
                ],
            },
        )
        .unwrap();
    assert_eq!(
        simulator.game.players.get(foreign).unwrap().policies.len(),
        3
    );
    assert!(
        !simulator
            .player_view()
            .unwrap()
            .obligations()
            .contains(&Obligation::PolicyLoadout)
    );
}

#[test]
fn negative_ideology_adjusts_civilization_and_converted_wildcard_totals() {
    let (rules, mut game) = fixture();
    {
        let p = game.players.get_mut(ACTOR).unwrap();
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::Greece));
        p.leader = Some(LeaderKind::Pericles);
        p.government = Some(GovernmentKind::Chiefdom);
        p.government_history = c6_sim::government::initial_history(p.government);
        p.last_adopted_government_by_tier =
            c6_sim::government::initial_tier_history(&rules, p.government);
    }
    assert_eq!(
        c6_sim::ordinary_content::policy_slots(&rules, &game, ACTOR).unwrap()[3],
        1
    );
    game.systems.congress.active.push(Enactment {
        resolution: Resolution::WorldIdeology,
        target: Target::Government(GovernmentKind::Chiefdom),
        side: Side::B,
        expires: game.turn + 30,
    });
    assert_eq!(
        c6_sim::ordinary_content::policy_slots(&rules, &game, ACTOR).unwrap()[3],
        0
    );
    {
        let p = game.players.get_mut(ACTOR).unwrap();
        p.civilization = Some(PlayerCivilization::Major(CivilizationKind::America));
        p.leader = Some(LeaderKind::TeddyRoosevelt);
        p.government = Some(GovernmentKind::ClassicalRepublic);
        p.government_history = c6_sim::government::initial_history(p.government);
        p.last_adopted_government_by_tier =
            c6_sim::government::initial_tier_history(&rules, p.government);
    }
    let baseline = c6_sim::ordinary_content::policy_slots(&rules, &game, ACTOR).unwrap()[3];
    assert_eq!(baseline, 2);
    enact(
        &rules,
        &mut game,
        Resolution::WorldIdeology,
        Target::Government(GovernmentKind::ClassicalRepublic),
        Side::B,
    );
    assert_eq!(
        c6_sim::ordinary_content::policy_slots(&rules, &game, ACTOR).unwrap()[3],
        baseline - 1
    );
    expire(&mut game);
    assert_eq!(
        c6_sim::ordinary_content::policy_slots(&rules, &game, ACTOR).unwrap()[3],
        baseline
    );
}
