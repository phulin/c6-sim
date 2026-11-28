//! Independent public-reference rules. These tests make no native parity claim.
use super::owner_activation::next_activation;
use c6_sim::model::DistrictKind;
use c6_sim::{
    action_space::{ActionFamily, Availability},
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
    buildings: &[&str],
) -> DistrictId {
    let id = game.districts.insert(District {
        city,
        plot,
        kind: kind,
        buildings: buildings.iter().map(|k| (*k).into()).collect(),
        ..Default::default()
    });
    game.cities.get_mut(city).unwrap().districts.push(id);
    game.board.get_mut(plot).unwrap().district = Some(id);
    id
}
fn unit(game: &mut Game, owner: PlayerId, plot: PlotId, kind: &str) -> UnitId {
    let id = game.units.insert(Unit {
        owner,
        plot,
        kind: kind.into(),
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
fn luxury_defaults_use_the_saved_stock_order_after_map_changes_and_reload() {
    let (rules, mut initial) = fixture();
    initial.turn = 42;
    for plot in &mut initial.board.plots {
        plot.resource = None;
    }
    initial.board.plots[0].resource = Some("amber".into());
    initial.board.plots[1].resource = Some("cocoa".into());

    let (mut game, luxury_index) = (0..128)
        .find_map(|seed| {
            let mut game = initial.clone();
            game.rng.gameplay = c6_sim::rng::Rng::new(seed);
            congress::on_round(&rules, &mut game);
            assert!(congress::open_voting(&rules, &mut game, &mut vec![]));
            let luxury = ballot_options(&rules, &game, ACTOR)
                .into_iter()
                .find(|option| option.resolution == Resolution::LuxuryPolicy)?;
            Some((game, luxury.agenda))
        })
        .unwrap();
    let cocoa = Target::Resource("cocoa".into());
    let amber = Target::Resource("amber".into());
    let last_voter = PlayerId(2);
    let session = game.systems.congress.session.as_mut().unwrap();
    for (index, agenda) in session.agenda.iter_mut().enumerate() {
        for &actor in &session.participants {
            if index != luxury_index || actor != last_voter {
                agenda.ballots.insert(actor, None);
            }
        }
    }
    game.active_player = last_voter;
    let mut restored: Game = serde_json::from_value(serde_json::to_value(&game).unwrap()).unwrap();
    restored.board.plots[0].resource = Some("citrus".into());
    restored.board.plots[1].resource = None;
    congress::validate_state(&rules, &restored).unwrap();
    assert_eq!(
        targets(&rules, &restored, Resolution::LuxuryPolicy),
        [Target::Resource("citrus".into())]
    );
    assert_eq!(
        ballot_options(&rules, &restored, last_voter)[0].targets,
        [cocoa.clone(), amber.clone()]
    );
    let vote = congress::Command::Vote {
        agenda: luxury_index,
        side: Side::B,
        target: amber,
        votes: 1,
    };
    congress::validate(&rules, &restored, last_voter, &vote).unwrap();
    congress::apply(&rules, &mut restored, last_voter, vote);
    let law = restored
        .systems
        .congress
        .history
        .iter()
        .find(|law| law.resolution == Resolution::LuxuryPolicy)
        .unwrap();
    assert_eq!((law.side, &law.target), (Side::A, &cocoa));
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
            .contains("researcher")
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
        &["amphitheater", "broadcast_center"],
    );
    game.players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert("printing".into());
    game.systems.culture.works.push(Work {
        name: "fixture".into(),
        origin: ACTOR,
        kind: WorkKind::Writing,
        creator: "fixture".into(),
        era: Era::Classical,
        location: Slot {
            city: id,
            building: "amphitheater".into(),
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
            building: "broadcast_center".into(),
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
        player.government = "chiefdom".into();
        player.government_history = c6_sim::government::initial_history(&player.government);
        player.last_adopted_government_by_tier =
            c6_sim::government::initial_tier_history(&rules, &player.government);
        player.civics.insert("code_of_laws".into());
        player.civic_research.selected = None;
    }
    game.systems.congress.active.push(Enactment {
        resolution: Resolution::WorldIdeology,
        target: Target::Government("chiefdom".into()),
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
                    "discipline".into(),
                    "urban_planning".into(),
                    "god_king".into(),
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
                    technology: "mining".into()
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
                policies: vec!["discipline".into(), "god_king".into()],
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
        .insert("writing".into());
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
    let builder = unit(&mut game, ACTOR, plot, "builder");
    game.players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert("writing".into());
    game.players
        .get_mut(ACTOR)
        .unwrap()
        .technologies
        .insert("mining".into());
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
    let spy = unit(&mut game, ACTOR, plot, "spy");
    let commercial = district(&mut game, away, PlotId(6), DistrictKind::CommercialHub, &[]);
    let p = game.players.get_mut(ACTOR).unwrap();
    p.civics.insert("diplomatic_service".into());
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
fn religion_ballot_allows_peace_condemnation_with_real_favor_and_removal() {
    use c6_sim::religion::{self, Command};
    let (rules, mut game) = fixture();
    let faith = game.world.religions.insert(Religion {
        founder: PlayerId(1),
        ..Default::default()
    });
    let alternate_faith = game.world.religions.insert(Religion {
        founder: PlayerId(2),
        ..Default::default()
    });
    let plot = game
        .units
        .get(game.players.get(ACTOR).unwrap().units[0])
        .unwrap()
        .plot;
    let adjacent = game.board.neighbors(plot)[0];
    let military = unit(&mut game, ACTOR, plot, "warrior");
    let missionary = unit(&mut game, PlayerId(1), adjacent, "missionary");
    game.units.get_mut(missionary).unwrap().religion = Some(faith);
    game.players
        .get_mut(ACTOR)
        .unwrap()
        .visible
        .extend([plot, adjacent]);
    game.players.get_mut(ACTOR).unwrap().met.insert(PlayerId(1));
    let condemn = Command::Condemn {
        military,
        religious: missionary,
    };
    assert!(religion::validate(&rules, &game, ACTOR, &condemn).is_err());
    enact(
        &rules,
        &mut game,
        Resolution::WorldReligion,
        Target::Religion(faith),
        Side::B,
    );
    let rules = Arc::new(rules);
    let availability = |game: &Game| {
        let simulator = Simulator {
            rules: Arc::clone(&rules),
            game: game.clone(),
        };
        let view = simulator.player_view().unwrap();
        assert!(view.owned_unit(missionary).is_none());
        assert!(visibility::unit_visible(&rules, game, ACTOR, missionary));
        view.religion_unit_options(military)
            .into_iter()
            .find_map(|family| match family.choices {
                ActionFamily::Religion(commands) if commands.contains(&condemn) => {
                    Some(family.availability)
                }
                _ => None,
            })
    };
    assert!(religion::validate(&rules, &game, ACTOR, &condemn).is_err());
    assert!(availability(&game).is_none());

    game.units.get_mut(missionary).unwrap().plot = plot;
    religion::validate(&rules, &game, ACTOR, &condemn).unwrap();
    assert!(matches!(
        availability(&game),
        Some(Availability::Conditional { .. })
    ));
    let mut other_faith = game.clone();
    other_faith.units.get_mut(missionary).unwrap().religion = Some(alternate_faith);
    assert!(religion::validate(&rules, &other_faith, ACTOR, &condemn).is_err());
    assert_eq!(availability(&other_faith), availability(&game));
    let before = game.players.get(ACTOR).unwrap().diplomatic_favor;
    religion::apply(&rules, &mut game, ACTOR, condemn);
    assert_eq!(
        game.players.get(ACTOR).unwrap().diplomatic_favor,
        before + 25
    );
    assert!(!game.units.contains(missionary));
    assert!(game.units.get(military).unwrap().movement.is_empty());
}

#[test]
fn negative_ideology_preserves_foreign_commitments_and_yields_their_policy_choice() {
    let (rules, mut game) = fixture();
    let foreign = PlayerId(1);
    {
        let p = game.players.get_mut(foreign).unwrap();
        p.government = "classical_republic".into();
        p.government_history = c6_sim::government::initial_history(&p.government);
        p.last_adopted_government_by_tier =
            c6_sim::government::initial_tier_history(&rules, &p.government);
        p.civics
            .extend(["code_of_laws".into(), "political_philosophy".into()]);
        p.policies.insert("discipline".into());
    }
    assert_eq!(
        c6_sim::ordinary_content::policy_slots(&rules, &game, foreign).unwrap()[3],
        1
    );
    enact(
        &rules,
        &mut game,
        Resolution::WorldIdeology,
        Target::Government("classical_republic".into()),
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
            .contains("discipline")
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
                    government: "chiefdom".into()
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
                    "god_king".into(),
                    "urban_planning".into(),
                    "charismatic_leader".into(),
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
        p.civilization = "greece".into();
        p.leader = "pericles".into();
        p.government = "chiefdom".into();
        p.government_history = c6_sim::government::initial_history(&p.government);
        p.last_adopted_government_by_tier =
            c6_sim::government::initial_tier_history(&rules, &p.government);
    }
    assert_eq!(
        c6_sim::ordinary_content::policy_slots(&rules, &game, ACTOR).unwrap()[3],
        1
    );
    game.systems.congress.active.push(Enactment {
        resolution: Resolution::WorldIdeology,
        target: Target::Government("chiefdom".into()),
        side: Side::B,
        expires: game.turn + 30,
    });
    assert_eq!(
        c6_sim::ordinary_content::policy_slots(&rules, &game, ACTOR).unwrap()[3],
        0
    );
    {
        let p = game.players.get_mut(ACTOR).unwrap();
        p.civilization = "america".into();
        p.leader = "teddy_roosevelt".into();
        p.government = "classical_republic".into();
        p.government_history = c6_sim::government::initial_history(&p.government);
        p.last_adopted_government_by_tier =
            c6_sim::government::initial_tier_history(&rules, &p.government);
    }
    let baseline = c6_sim::ordinary_content::policy_slots(&rules, &game, ACTOR).unwrap()[3];
    assert_eq!(baseline, 2);
    enact(
        &rules,
        &mut game,
        Resolution::WorldIdeology,
        Target::Government("classical_republic".into()),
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
