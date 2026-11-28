use c6_sim::research::{membership::CivicId, membership::TechnologyId};
use c6_sim::{
    Simulator,
    action_space::{ActionFamily, Availability},
    content::stock_ruleset,
    diplomacy::{self, Alliance, AllianceKind, Command, OfferOutcome, Terms},
    engine::Command as EngineCommand,
    ids::PlayerId,
    setup::{GameConfig, GameSpeed, new_game},
    systems::SystemCommand,
};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);
const C: PlayerId = PlayerId(2);

fn fixture(speed: GameSpeed) -> Simulator {
    let rules = stock_ruleset();
    let mut game = new_game(
        &rules,
        GameConfig {
            game_speed: speed,
            major_players: 3,
            major_teams: Some(vec![Some(0), Some(0), Some(1)]),
            city_states: 0,
            barbarians: false,
            ..Default::default()
        },
    )
    .unwrap();
    for (id, player) in game.players.iter_mut().filter(|(id, _)| *id <= C) {
        player
            .met
            .extend([A, B, C].into_iter().filter(|&peer| peer != id));
        player.civics.insert(CivicId::CivilService);
    }
    let mut sim = Simulator::new(rules.into(), game).unwrap();
    for actor in [B, C, A] {
        sim.game.active_player = actor;
        super::configuration_fixture::repair(&mut sim, actor);
    }
    sim
}

fn order(command: Command) -> EngineCommand {
    EngineCommand::System(SystemCommand::Diplomacy(command))
}

fn run(sim: &mut Simulator, actor: PlayerId, command: Command) {
    sim.game.active_player = actor;
    sim.execute(actor, order(command)).unwrap();
}

fn negotiate(sim: &mut Simulator, target: PlayerId, terms: Terms) -> u32 {
    sim.game.active_player = A;
    let view = sim.player_view().unwrap();
    let duration = view
        .diplomatic_peer_options(target)
        .into_iter()
        .find_map(|family| match family.choices {
            ActionFamily::NegotiatedDeal(deal) => Some(deal.duration.max),
            _ => None,
        })
        .unwrap();
    let proposal = Command::Propose {
        target,
        give: terms.clone(),
        receive: terms,
        duration,
    };
    assert!(view.allows(&order(proposal.clone())).unwrap());
    let offer = sim.game.systems.diplomacy.offers.len() as u32;
    run(sim, A, proposal);
    sim.game.active_player = target;
    let accept = Command::Respond {
        offer,
        accept: true,
    };
    assert!(
        sim.player_view()
            .unwrap()
            .allows(&order(accept.clone()))
            .unwrap()
    );
    run(sim, target, accept);
    assert_eq!(
        sim.game.systems.diplomacy.offers[offer as usize].outcome,
        Some(OfferOutcome::Accepted)
    );
    offer
}

fn advance_to(sim: &mut Simulator, turn: u32) {
    while sim.game.turn < turn {
        sim.game.turn += 1;
        diplomacy::on_round(&sim.rules, &mut sim.game);
    }
}

fn alliance(sim: &mut Simulator, target: PlayerId) -> Alliance {
    sim.game.active_player = A;
    sim.player_view()
        .unwrap()
        .diplomatic_alliance(target)
        .unwrap()
        .clone()
}

#[test]
fn stock_teammates_form_a_typed_alliance_that_expires() {
    let mut sim = fixture(GameSpeed::Standard);
    let starting_turn = sim.game.turn;
    assert!(sim.player_view().unwrap().diplomatic_alliance(B).is_none());
    let offer = negotiate(
        &mut sim,
        B,
        Terms {
            alliance: Some(AllianceKind::Cultural),
            ..Terms::default()
        },
    );
    assert_eq!(alliance(&mut sim, B).until, starting_turn + 31);
    advance_to(&mut sim, starting_turn + 30);
    assert!(
        sim.player_view()
            .unwrap()
            .alliance_progress(B)
            .unwrap()
            .active
    );
    advance_to(&mut sim, starting_turn + 31);
    assert!(
        !sim.player_view()
            .unwrap()
            .alliance_progress(B)
            .unwrap()
            .active
    );
    assert!(!sim.game.diplomacy.relation(A, B).unwrap().alliance);
    assert_eq!(
        sim.player_view()
            .unwrap()
            .diplomatic_offer(offer)
            .unwrap()
            .outcome,
        Some(OfferOutcome::Accepted),
    );
    assert_eq!(
        sim.game.players.get(A).unwrap().team,
        sim.game.players.get(B).unwrap().team
    );
    negotiate(
        &mut sim,
        B,
        Terms {
            alliance: Some(AllianceKind::Economic),
            ..Terms::default()
        },
    );
    assert_eq!(alliance(&mut sim, B).kind, AllianceKind::Economic);
}

fn typed(kind: AllianceKind) -> Terms {
    Terms {
        alliance: Some(kind),
        ..Terms::default()
    }
}

fn assert_renewal_available(
    sim: &mut Simulator,
    actor: PlayerId,
    target: PlayerId,
    expected: bool,
) {
    sim.game.active_player = actor;
    let command = Command::RenewAlliance { target };
    let wrapped = order(command.clone());
    let view = sim.player_view().unwrap();
    assert_eq!(
        view.diplomatic_availability(&command),
        expected.then_some(Availability::Known)
    );
    assert_eq!(
        view.diplomatic_peer_options(target)
            .iter()
            .any(|family| family.choices.contains(&wrapped)),
        expected,
    );
    assert_eq!(view.allows(&wrapped).unwrap(), expected);
    assert_eq!(sim.validate(actor, &wrapped).is_ok(), expected);
}

#[test]
fn renewal_uses_each_game_speeds_last_five_turns_and_requires_a_typed_alliance() {
    for (speed, duration) in [
        (GameSpeed::Online, 20),
        (GameSpeed::Quick, 25),
        (GameSpeed::Standard, 30),
        (GameSpeed::Epic, 40),
        (GameSpeed::Marathon, 60),
    ] {
        let mut sim = fixture(speed);
        let starting_turn = sim.game.turn;
        assert_renewal_available(&mut sim, A, B, false);
        negotiate(&mut sim, B, typed(AllianceKind::Cultural));
        advance_to(&mut sim, starting_turn + duration - 6);
        assert_renewal_available(&mut sim, A, B, false);
        advance_to(&mut sim, starting_turn + duration - 5);
        assert_renewal_available(&mut sim, A, B, true);
        assert_renewal_available(&mut sim, B, A, true);
        advance_to(&mut sim, starting_turn + duration + 1);
        assert_renewal_available(&mut sim, A, B, false);
    }
}

#[test]
fn renewal_pending_across_alliance_expiry_cannot_restore_the_alliance() {
    let mut sim = fixture(GameSpeed::Standard);
    let starting_turn = sim.game.turn;
    negotiate(&mut sim, B, typed(AllianceKind::Cultural));
    advance_to(&mut sim, starting_turn + 25);
    run(&mut sim, A, Command::RenewAlliance { target: B });
    advance_to(&mut sim, starting_turn + 31);
    run(
        &mut sim,
        B,
        Command::Respond {
            offer: 1,
            accept: true,
        },
    );
    assert_eq!(
        sim.game.systems.diplomacy.offers[1].outcome,
        Some(OfferOutcome::Unavailable)
    );
    assert!(
        !sim.player_view()
            .unwrap()
            .alliance_progress(A)
            .unwrap()
            .active
    );
}

#[test]
fn renewal_restarts_research_alliance_eureka_cadence() {
    let mut sim = fixture(GameSpeed::Standard);
    let starting_turn = sim.game.turn;
    negotiate(&mut sim, B, typed(AllianceKind::Research));
    sim.game
        .systems
        .diplomacy
        .alliances
        .values_mut()
        .next()
        .unwrap()
        .experience = 8000;
    sim.game
        .players
        .get_mut(A)
        .unwrap()
        .technologies
        .insert(TechnologyId::Pottery);
    advance_to(&mut sim, starting_turn + 25);
    run(&mut sim, B, Command::RenewAlliance { target: A });
    run(
        &mut sim,
        A,
        Command::Respond {
            offer: 1,
            accept: true,
        },
    );
    advance_to(&mut sim, starting_turn + 54);
    assert!(
        !sim.game
            .players
            .get(B)
            .unwrap()
            .boosted_techs
            .contains(&TechnologyId::Pottery)
    );
    advance_to(&mut sim, starting_turn + 55);
    assert!(
        sim.game
            .players
            .get(B)
            .unwrap()
            .boosted_techs
            .contains(&TechnologyId::Pottery)
    );
}
