use crate::owner_activation::next_activation;
use c6_sim::model::{DistrictKind, WonderKind};
use c6_sim::{
    Command, MovementPoints, Simulator,
    civilization::CivilizationSelection,
    congress::{self, Enactment, Resolution, ScoredCompetition, ScoredKind, Side, Target},
    diplomacy::{self, CasusBelli, Command as DiplomaticCommand, DiplomaticMission},
    engine,
    ids::*,
    model::*,
    production, query,
    rules::Ruleset,
    setup::{GameConfig, GameSpeed, new_game_with_roster},
    tactics::{self, PillageTarget, RepairTarget},
};
use std::sync::Arc;

const OWNER: PlayerId = PlayerId(0);
const PARTNER: PlayerId = PlayerId(1);
const RIVAL: PlayerId = PlayerId(2);
const THIRD: PlayerId = PlayerId(3);

fn fixture() -> (Simulator, CityId, PlotId) {
    let mut rules = Ruleset::stock();
    rules.technologies.get_mut("pottery").unwrap().cost = 1_000_000;
    rules.civics.get_mut("code_of_laws").unwrap().cost = 1_000_000;
    let rome = CivilizationSelection {
        civilization: "rome".into(),
        leader: "trajan".into(),
    };
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            width: 24,
            height: 16,
            major_players: 4,
            city_states: 2,
            city_state_pool: Some(vec!["geneva".into(), "zanzibar".into()]),
            barbarians: false,
            tribal_villages: false,
            ..Default::default()
        },
        &[rome.clone(), rome.clone(), rome.clone(), rome],
    )
    .unwrap();
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    let found = sim
        .player_view()
        .unwrap()
        .founding_options()
        .next()
        .map(|option| Command::FoundCity {
            settler: option.settler,
            name: option.suggested_name,
        })
        .unwrap();
    sim.execute(OWNER, found).unwrap();
    let city = sim.game.players.get(OWNER).unwrap().capital.unwrap();
    let center = sim.game.cities.get(city).unwrap().plot;
    let plot = sim.game.board.neighbors(center)[0];
    sim.game
        .cities
        .get_mut(city)
        .unwrap()
        .territory
        .insert(plot);
    *sim.game.board.get_mut(plot).unwrap() = Plot {
        terrain: Terrain::Grassland,
        owner: Some(OWNER),
        river: true,
        ..Default::default()
    };
    c6_sim::visibility::refresh_visibility(&sim.rules, &mut sim.game);
    for (id, player) in sim.game.players.iter_mut() {
        player.gold.set_cents(1_000_000);
        player.diplomatic_favor = 100;
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
        player.met.extend(
            [OWNER, PARTNER, RIVAL, THIRD]
                .into_iter()
                .filter(|&i| i != id),
        );
    }
    (sim, city, plot)
}

fn prepare_completion(sim: &mut Simulator, city: CityId, production: Production) {
    let actor = sim.game.active_player;
    sim.execute(
        actor,
        Command::SetProduction {
            city,
            production: production.clone(),
        },
    )
    .unwrap();
    sim.execute(
        actor,
        Command::EditProductionQueue {
            city,
            edit: production::QueueEdit::Append {
                item: Production::Unit("scout".into()),
            },
        },
    )
    .unwrap();
    let cost = query::production_cost_in_city(&sim.rules, &sim.game, city, &production).unwrap();
    production::add(&sim.rules, &mut sim.game, city, cost - 1).unwrap();
}

fn favor(sim: &Simulator, actor: PlayerId) -> i32 {
    sim.game.players.get(actor).unwrap().diplomatic_favor
}

fn round_favor(sim: &Simulator, actor: PlayerId) -> i32 {
    let before = favor(sim, actor);
    let mut game = sim.game.clone();
    game.turn += 1;
    congress::on_round(&sim.rules, &mut game);
    game.players.get(actor).unwrap().diplomatic_favor - before
}

fn diplomacy(sim: &mut Simulator, actor: PlayerId, command: DiplomaticCommand) {
    diplomacy::apply_checked(&sim.rules, &mut sim.game, actor, command).unwrap();
}

fn mission(sim: &mut Simulator, from: PlayerId, to: PlayerId, embassy: bool, accept: bool) -> u32 {
    let offer = sim.game.systems.diplomacy.offers.len() as u32;
    diplomacy(
        sim,
        from,
        DiplomaticCommand::SendMission {
            target: to,
            embassy,
        },
    );
    if accept {
        diplomacy(sim, to, DiplomaticCommand::Respond { offer, accept });
    }
    offer
}

fn pillage(sim: &mut Simulator, plot: PlotId, target: PillageTarget) {
    let unit = sim.game.units.insert(Unit {
        owner: RIVAL,
        kind: "warrior".into(),
        plot,
        hp: 100,
        movement: MovementPoints::from_whole(2),
        ..Default::default()
    });
    sim.game.players.get_mut(RIVAL).unwrap().units.push(unit);
    sim.game.diplomacy.relation_mut(OWNER, RIVAL).at_war = true;
    let command = tactics::Command::Pillage { unit, target };
    tactics::validate(&sim.rules, &sim.game, RIVAL, &command).unwrap();
    tactics::apply(&sim.rules, &mut sim.game, RIVAL, command);
}

#[test]
fn foreign_ministry_completion_and_operation_feed_one_signed_payout() {
    let (mut sim, city, plot) = fixture();
    let plaza = sim.game.districts.insert(District {
        kind: DistrictKind::GovernmentPlaza,
        city,
        plot,
        buildings: ["ancestral_hall".into()].into_iter().collect(),
        ..Default::default()
    });
    sim.game.cities.get_mut(city).unwrap().districts.push(plaza);
    sim.game.board.get_mut(plot).unwrap().district = Some(plaza);
    next_activation(&mut sim, OWNER);
    next_activation(&mut sim, OWNER);
    sim.game.players.get_mut(OWNER).unwrap().government = "monarchy".into();
    assert_eq!(round_favor(&sim, OWNER), 2);

    sim.game.systems.congress.scored.push(ScoredCompetition {
        kind: ScoredKind::NobelPeace,
        opened: sim.game.turn,
        deadline: sim.game.turn + 10,
        members: vec![OWNER],
        scores: [(OWNER, 0)].into(),
        last_scored_turn: sim.game.turn,
        resolved: false,
    });
    sim.game.systems.environment.emissions.insert(OWNER, 12_000);
    prepare_completion(
        &mut sim,
        city,
        Production::Building("foreign_ministry".into()),
    );
    let before = favor(&sim, OWNER);
    next_activation(&mut sim, OWNER);
    assert_eq!(favor(&sim, OWNER) - before, -1);
    assert_eq!(sim.game.systems.congress.scored[0].scores[&OWNER], 0);
    let before = favor(&sim, OWNER);
    next_activation(&mut sim, OWNER);
    assert_eq!(favor(&sim, OWNER) - before, 5);
    assert_eq!(sim.game.systems.congress.scored[0].scores[&OWNER], 0);

    pillage(
        &mut sim,
        plot,
        PillageTarget::Building("foreign_ministry".into()),
    );
    assert_eq!(round_favor(&sim, OWNER), 2);
    let repair = RepairTarget::Building {
        district: plaza,
        building: "foreign_ministry".into(),
    };
    tactics::validate_repair(&sim.rules, &sim.game, city, &repair).unwrap();
    tactics::complete_repair(&sim.rules, &mut sim.game, repair);
    assert_eq!(round_favor(&sim, OWNER), 5);

    engine::transfer_city(&sim.rules, &mut sim.game, city, RIVAL).unwrap();
    assert!(!sim.game.districts.contains(plaza));
    assert_eq!(round_favor(&sim, OWNER), 2);
    assert_eq!(round_favor(&sim, RIVAL), -5);
}

#[test]
fn diplomatic_quarter_counts_live_incoming_partners_through_mission_and_city_changes() {
    let (mut sim, city, plot) = fixture();
    mission(&mut sim, PARTNER, OWNER, false, true);
    mission(&mut sim, OWNER, PARTNER, false, true);
    mission(&mut sim, OWNER, RIVAL, false, true);
    mission(&mut sim, THIRD, OWNER, false, true);
    let pending = mission(&mut sim, RIVAL, OWNER, false, false);
    sim.game.players.get_mut(THIRD).unwrap().alive = false;

    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert("mathematics".into());
    prepare_completion(
        &mut sim,
        city,
        Production::District {
            kind: DistrictKind::DiplomaticQuarter,
            plot,
            layout: Default::default(),
        },
    );
    assert_eq!(round_favor(&sim, OWNER), 0);
    let before = favor(&sim, OWNER);
    next_activation(&mut sim, OWNER);
    assert_eq!(favor(&sim, OWNER), before);
    next_activation(&mut sim, OWNER);
    assert_eq!(favor(&sim, OWNER), before + 1);
    let quarter = sim.game.board.get(plot).unwrap().district.unwrap();

    sim.game
        .players
        .get_mut(PARTNER)
        .unwrap()
        .civics
        .insert("diplomatic_service".into());
    mission(&mut sim, PARTNER, OWNER, true, true);
    assert_eq!(round_favor(&sim, OWNER), 1);
    diplomacy(
        &mut sim,
        OWNER,
        DiplomaticCommand::Respond {
            offer: pending,
            accept: true,
        },
    );
    assert_eq!(round_favor(&sim, OWNER), 2);

    let mut damaged = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    pillage(&mut damaged, plot, PillageTarget::District);
    assert_eq!(round_favor(&damaged, OWNER), 0);
    let repair = RepairTarget::District(quarter);
    tactics::validate_repair(&damaged.rules, &damaged.game, city, &repair).unwrap();
    tactics::complete_repair(&damaged.rules, &mut damaged.game, repair);
    assert_eq!(round_favor(&damaged, OWNER), 1);

    diplomacy(
        &mut sim,
        PARTNER,
        DiplomaticCommand::DeclareWar {
            target: OWNER,
            casus_belli: CasusBelli::Surprise,
        },
    );
    let key = diplomacy::directed_key(PARTNER, OWNER);
    assert!(!sim.game.systems.diplomacy.missions.contains_key(&key));
    sim.game.systems.diplomacy.missions.insert(
        key,
        DiplomaticMission {
            from: PARTNER,
            to: OWNER,
            embassy: true,
        },
    );
    assert_eq!(round_favor(&sim, OWNER), 1);

    diplomacy(
        &mut sim,
        OWNER,
        DiplomaticCommand::Denounce { target: RIVAL },
    );
    let key = diplomacy::directed_key(RIVAL, OWNER);
    assert!(!sim.game.systems.diplomacy.missions.contains_key(&key));
    sim.game.systems.diplomacy.missions.insert(
        key,
        DiplomaticMission {
            from: RIVAL,
            to: OWNER,
            embassy: false,
        },
    );
    assert_eq!(round_favor(&sim, OWNER), 0);

    mission(&mut sim, PARTNER, RIVAL, false, true);
    engine::transfer_city(&sim.rules, &mut sim.game, city, RIVAL).unwrap();
    assert_eq!(round_favor(&sim, OWNER), 0);
    assert_eq!(round_favor(&sim, RIVAL), -4);
}

#[test]
fn orszaghaz_scales_current_suzerainty_after_treaty_organization() {
    let (mut sim, city, plot) = fixture();
    let mut states = sim.game.systems.diplomacy.city_states.iter();
    let (&matched, state) = states.next().unwrap();
    let category = state.category;
    let (&other, _) = states.next().unwrap();
    sim.game.players.get_mut(OWNER).unwrap().envoys = [(matched, 3), (other, 3)].into();
    sim.game.systems.congress.active.push(Enactment {
        resolution: Resolution::TreatyOrganization,
        target: Target::CityState(category.into()),
        side: Side::A,
        expires: sim.game.turn + 10,
    });
    assert_eq!(round_favor(&sim, OWNER), 3);

    sim.game
        .players
        .get_mut(OWNER)
        .unwrap()
        .technologies
        .insert("sanitation".into());
    prepare_completion(
        &mut sim,
        city,
        Production::Wonder {
            kind: WonderKind::Orszaghaz,
            plot,
            layout: Default::default(),
        },
    );
    let before = favor(&sim, OWNER);
    next_activation(&mut sim, OWNER);
    assert_eq!(favor(&sim, OWNER) - before, 3);
    next_activation(&mut sim, OWNER);
    assert_eq!(favor(&sim, OWNER) - before, 9);
    sim.game.players.get_mut(OWNER).unwrap().government = "classical_republic".into();
    sim.game.systems.congress.active[0].side = Side::B;
    assert_eq!(round_favor(&sim, OWNER), 3);
    sim.game.systems.congress.active[0].expires = sim.game.turn;
    assert_eq!(round_favor(&sim, OWNER), 5);

    let rival_envoys = diplomacy::effective_envoys(&sim.game, OWNER, matched) + 1;
    sim.game
        .players
        .get_mut(RIVAL)
        .unwrap()
        .envoys
        .insert(matched, rival_envoys);
    assert_eq!(diplomacy::suzerain(&sim.game, matched), Some(RIVAL));
    assert_eq!(round_favor(&sim, OWNER), 3);
    engine::transfer_city(&sim.rules, &mut sim.game, city, RIVAL).unwrap();
    assert_eq!(round_favor(&sim, OWNER), 2);
    assert_eq!(round_favor(&sim, RIVAL), -3);
}

#[test]
fn begin_round_awards_every_living_major_before_the_first_decision() {
    let mut rules = Ruleset::stock();
    rules
        .governments
        .get_mut("chiefdom")
        .unwrap()
        .abilities
        .favor_per_turn = 2;
    let rome = CivilizationSelection {
        civilization: "rome".into(),
        leader: "trajan".into(),
    };
    let game = new_game_with_roster(
        &rules,
        GameConfig {
            major_players: 2,
            city_states: 1,
            barbarians: false,
            ..Default::default()
        },
        &[rome.clone(), rome],
    )
    .unwrap();
    let player_of_kind = |kind| {
        game.players
            .iter()
            .find_map(|(id, player)| (player.kind == kind).then_some(id))
            .unwrap()
    };
    let city_state = player_of_kind(PlayerKind::CityState);
    let free_cities = player_of_kind(PlayerKind::FreeCities);
    let players = [OWNER, PARTNER, city_state, free_cities];
    let mut sim = Simulator::new(Arc::new(rules), game).unwrap();
    assert_eq!(sim.game.active_player, OWNER);
    assert!(sim.game.systems.congress.session.is_none());
    assert_eq!(players.map(|id| favor(&sim, id)), [2, 2, 0, 0]);

    let initial_sample = c6_sim::environment::carbon_round_sample(&sim.game)
        .unwrap()
        .clone();
    assert_eq!(initial_sample.turn, sim.game.turn);
    assert_eq!(initial_sample.changes, [(OWNER, 0), (PARTNER, 0)].into());
    sim.game
        .systems
        .environment
        .emissions
        .insert(PARTNER, 12_000);

    for id in [OWNER, PARTNER] {
        let player = sim.game.players.get_mut(id).unwrap();
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
    }
    sim.execute(OWNER, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, PARTNER);
    assert_eq!(
        c6_sim::environment::carbon_round_sample(&sim.game),
        Some(&initial_sample)
    );
    assert_eq!(players.map(|id| favor(&sim, id)), [2, 2, 0, 0]);
    sim.execute(PARTNER, Command::EndTurn).unwrap();
    sim.execute(city_state, Command::EndTurn).unwrap();
    assert_eq!(players.map(|id| favor(&sim, id)), [2, 2, 0, 0]);
    sim.execute(free_cities, Command::EndTurn).unwrap();
    assert_eq!(sim.game.active_player, OWNER);
    assert_eq!(players.map(|id| favor(&sim, id)), [4, 2, 0, 0]);
    let sample = c6_sim::environment::carbon_round_sample(&sim.game).unwrap();
    assert_eq!(sample.turn, sim.game.turn);
    assert_eq!(sample.changes, [(OWNER, 0), (PARTNER, 12)].into());
    assert_eq!(sample.mean, 6);
}

#[test]
fn carbon_favor_uses_signed_whole_round_changes_and_caps_only_the_excess() {
    let (mut sim, _, _) = fixture();
    let game = &mut sim.game;
    game.map_size = MapSize::Huge;
    game.systems.environment.speed_percent = GameSpeed::Online.percent();
    game.systems.environment.emissions = [
        (OWNER, 3_500),
        (PARTNER, -5_500),
        (RIVAL, -5_500),
        (PlayerId(4), 1_000_000),
    ]
    .into();
    assert_eq!(congress::pollution_favor_penalty(game, OWNER), 0);

    game.turn += 1;
    congress::on_round(&sim.rules, game);
    let sample = c6_sim::environment::carbon_round_sample(game).unwrap();
    assert_eq!(
        sample.changes,
        [(OWNER, 7), (PARTNER, -11), (RIVAL, -11), (THIRD, 0)].into()
    );
    assert_eq!(sample.mean, -3);
    assert_eq!(congress::pollution_favor_penalty(game, OWNER), 3);
    assert_eq!(congress::pollution_favor_penalty(game, PARTNER), 0);
    assert_eq!(congress::pollution_favor_penalty(game, THIRD), 1);
    assert_eq!(congress::pollution_favor_penalty(game, PlayerId(4)), 0);

    game.systems.environment.emissions.insert(OWNER, 150_000);
    congress::on_round(&sim.rules, game);
    assert_eq!(congress::pollution_favor_penalty(game, OWNER), 3);

    game.turn += 1;
    assert_eq!(congress::pollution_favor_penalty(game, OWNER), 0);
    congress::on_round(&sim.rules, game);
    assert_eq!(congress::pollution_favor_penalty(game, OWNER), 20);

    game.turn += 1;
    congress::on_round(&sim.rules, game);
    assert_eq!(congress::pollution_favor_penalty(game, OWNER), 0);
}

#[test]
fn grievance_decay_precedes_the_round_award() {
    let (mut sim, _, _) = fixture();
    diplomacy::add_grievances(&mut sim.game, PARTNER, OWNER, 250, "test transgression");
    let before = favor(&sim, OWNER);
    next_activation(&mut sim, OWNER);
    assert_eq!(favor(&sim, OWNER), before);
    assert_eq!(diplomacy::grievances(&sim.game, PARTNER, OWNER), 240);
    let view = sim.player_view().unwrap();
    assert_eq!(view.diplomatic_grievance_balance(PARTNER), Some(-240));
    assert_eq!(view.diplomatic_grievance_balance(OWNER), None);
    assert_eq!(view.diplomatic_grievance_balance(PlayerId(u32::MAX)), None);
    assert_eq!(view.diplomatic_grievances().next().unwrap().remaining, 250);

    sim.game.diplomacy.relation_mut(OWNER, PARTNER).at_war = true;
    diplomacy::add_grievances(&mut sim.game, PARTNER, OWNER, 10, "test transgression");
    next_activation(&mut sim, OWNER);
    assert_eq!(favor(&sim, OWNER), before - 1);
}

#[test]
fn grievance_decay_on_the_era_boundary_precedes_favor_and_city_loyalty() {
    let (mut sim, city, _) = fixture();
    let state = sim.game.cities.get_mut(city).unwrap();
    state.founder = PARTNER;
    state.set_loyalty(50);
    // Decaying 259 by the incoming Classical rate would leave a Favor penalty.
    sim.game.systems.environment.world_era_transition_turn = Some(sim.game.turn + 1);
    diplomacy::add_grievances(&mut sim.game, PARTNER, OWNER, 259, "test transgression");
    let before = favor(&sim, OWNER);
    let mut control = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    control.game.systems.diplomacy.grievances.clear();
    control.game.systems.diplomacy.grievance_balances.clear();

    next_activation(&mut sim, OWNER);
    next_activation(&mut control, OWNER);
    assert_eq!(sim.game.world.era, Era::Classical);
    assert_eq!(diplomacy::grievances(&sim.game, PARTNER, OWNER), 249);
    assert_eq!(favor(&sim, OWNER), before);
    assert_eq!(
        sim.game.cities.get(city).unwrap().loyalty_units(),
        control.game.cities.get(city).unwrap().loyalty_units() - 249 * 6
    );
}

#[test]
fn nobel_peace_scores_net_sampled_balance_with_a_round_lag_and_respects_the_deadline() {
    let (mut sim, _, _) = fixture();
    // Establish a baseline for every owner before enrolling the contestants.
    next_activation(&mut sim, OWNER);
    next_activation(&mut sim, OWNER);
    let round = sim.game.turn;
    sim.game.systems.congress.scored.push(ScoredCompetition {
        kind: ScoredKind::NobelPeace,
        opened: round,
        deadline: round + 4,
        members: vec![OWNER, PARTNER],
        scores: [(OWNER, 0), (PARTNER, 0)].into(),
        last_scored_turn: round,
        resolved: false,
    });
    let scores = |s: &Simulator| {
        let scores = &s.game.systems.congress.scored[0].scores;
        [scores[&OWNER], scores[&PARTNER]]
    };
    sim.game.systems.congress.session = Some(congress::Session {
        opened: round,
        participants: vec![OWNER],
        agenda: vec![congress::Agenda {
            resolution: Resolution::MercenaryCompanies,
            ballots: Default::default(),
        }],
    });
    congress::add_favor(&mut sim.game, OWNER, 40);
    sim.game.phase = c6_sim::model::Phase::WorldCongress(congress::VotingSession::Regular);
    congress::apply(
        &sim.rules,
        &mut sim.game,
        OWNER,
        congress::Command::Vote {
            agenda: 0,
            side: Side::A,
            target: Target::Currency("gold".into()),
            votes: 3,
        },
    );
    congress::add_favor(&mut sim.game, RIVAL, 90);
    assert_eq!(scores(&sim), [0, 0]);
    next_activation(&mut sim, OWNER);
    assert_eq!(scores(&sim), [0, 0]);
    let save = sim.snapshot_json().unwrap();
    let mut restored = Simulator::from_snapshot_json(sim.rules.clone(), &save).unwrap();
    for game in [&mut sim, &mut restored] {
        congress::add_favor(&mut game.game, OWNER, -20);
        next_activation(game, OWNER);
        assert_eq!(scores(game), [10_000, 0]);
        congress::add_favor(&mut game.game, OWNER, 40);
        next_activation(game, OWNER);
        assert_eq!(scores(game), [10_000, 0]);
        next_activation(game, OWNER);
        assert!(game.game.systems.congress.scored[0].resolved);
        assert_eq!(scores(game), [10_000, 0]);
    }
    assert_eq!(
        sim.snapshot_json().unwrap(),
        restored.snapshot_json().unwrap()
    );
}
