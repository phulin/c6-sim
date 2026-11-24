#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::{
    Command, Simulator,
    capital::CapitalIdentity,
    diplomacy::{self, DefectionKind},
    engine::{self, AttackMode, AttackTarget},
    environment::{Event, HistoricMoment},
    ids::{CityId, PlayerId, PlotId},
    model::{Player, PlayerKind, VictoryConditions, VictoryKind},
    systems::{CaptureDisposition, SystemCommand},
    tactics,
};
use support::{activate, attack, city, unit};

const ACTOR: PlayerId = PlayerId(0);
const RIVAL: PlayerId = PlayerId(1);

fn conquest_fixture() -> (Simulator, CityId, CityId) {
    let (mut sim, own, rival, _, _) = support::fixture();
    sim.game.world.victory_conditions = VictoryConditions::from_enabled(
        VictoryKind::ALL
            .into_iter()
            .filter(|&kind| kind != VictoryKind::Domination),
    );
    sim.game.systems.npc.villages.clear();
    (sim, own, rival)
}

fn capital_fixture() -> (Simulator, CityId, CityId) {
    let (mut sim, own, rival) = conquest_fixture();
    for (owner, capital) in [(ACTOR, own), (RIVAL, rival)] {
        let plot = sim.game.cities.get(capital).unwrap().plot;
        let player = sim.game.players.get_mut(owner).unwrap();
        player.capital = Some(capital);
        player.capital_identity = Some(CapitalIdentity {
            first_founded_plot: plot,
            domination_city: capital,
        });
    }
    let second_city = sim.game.players.get(RIVAL).unwrap().cities[1];
    (sim, rival, second_city)
}

fn capture(sim: &mut Simulator, owner: PlayerId, city: CityId) {
    let target = sim.game.cities.get_mut(city).unwrap();
    target.hp = 1;
    let from = sim.game.board.neighbors(target.plot)[0];
    let attacker = unit(sim, owner.0, "warrior", from);
    activate(sim, owner);
    sim.execute(
        owner,
        attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().owner, owner);
}

fn disposition(
    sim: &mut Simulator,
    actor: PlayerId,
    city: CityId,
    disposition: CaptureDisposition,
) {
    sim.execute(
        actor,
        Command::System(SystemCommand::ResolveCapturedCity { city, disposition }),
    )
    .unwrap();
}

fn moments(sim: &Simulator, actor: PlayerId) -> Vec<(HistoricMoment, i32)> {
    sim.game
        .systems
        .environment
        .events
        .iter()
        .filter_map(|event| match event {
            Event::HistoricMoment {
                player,
                moment:
                    moment @ (HistoricMoment::CityConquered { .. }
                    | HistoricMoment::CivilizationEliminated { .. }
                    | HistoricMoment::CityReturnedToOriginalOwner { .. }),
                points,
            } if *player == actor => Some((moment.clone(), *points)),
            _ => None,
        })
        .collect()
}

#[test]
fn original_capital_and_final_noncapital_score_at_their_respective_captures() {
    let (mut sim, capital, final_city) = capital_fixture();
    let regular_city = city(&mut sim.game, RIVAL.0, PlotId(100));
    let rival_settler = unit(&mut sim, RIVAL.0, "settler", PlotId(125));
    for (observer, opponent) in [(ACTOR, RIVAL), (RIVAL, ACTOR)] {
        sim.game
            .players
            .get_mut(observer)
            .unwrap()
            .met
            .insert(opponent);
    }
    let score = sim.game.players.get(ACTOR).unwrap().era_score;

    capture(&mut sim, ACTOR, regular_city);
    assert!(moments(&sim, ACTOR).is_empty());
    disposition(&mut sim, ACTOR, regular_city, CaptureDisposition::Keep);

    capture(&mut sim, ACTOR, capital);
    let capital_moment = (
        HistoricMoment::CityConquered {
            city: capital,
            capital: true,
        },
        4,
    );
    assert_eq!(moments(&sim, ACTOR), std::slice::from_ref(&capital_moment));
    assert_eq!(
        sim.game.players.get(RIVAL).unwrap().capital,
        Some(final_city)
    );
    disposition(&mut sim, ACTOR, capital, CaptureDisposition::Keep);

    capture(&mut sim, ACTOR, final_city);
    assert_eq!(
        moments(&sim, ACTOR),
        [
            capital_moment,
            (HistoricMoment::CivilizationEliminated { player: RIVAL }, 5)
        ],
    );
    assert_eq!(sim.game.players.get(ACTOR).unwrap().era_score, score + 9);
    assert!(!sim.game.players.get(RIVAL).unwrap().alive);
    assert!(!sim.game.units.contains(rival_settler));
    assert_eq!(
        c6_sim::capital::domination_city(&sim.game, RIVAL),
        Some(capital)
    );
    assert!(sim.game.systems.pending_captures.contains_key(&final_city));
}

#[test]
fn final_original_capital_awards_only_the_final_city_moment() {
    let (mut sim, capital, second_city) = capital_fixture();
    engine::transfer_city(&sim.rules, &mut sim.game, second_city, ACTOR).unwrap();

    capture(&mut sim, ACTOR, capital);
    assert_eq!(
        moments(&sim, ACTOR),
        [(HistoricMoment::CivilizationEliminated { player: RIVAL }, 5)]
    );
    disposition(&mut sim, ACTOR, capital, CaptureDisposition::Keep);
    assert_eq!(moments(&sim, ACTOR).len(), 1);
}

#[test]
fn cityless_settler_defeat_and_minor_conquest_do_not_award_a_final_city_moment() {
    let (mut sim, _, _) = capital_fixture();
    let unfounded = sim.game.players.insert(Player {
        kind: PlayerKind::Major,
        alive: true,
        ..Player::default()
    });
    let attacker = unit(&mut sim, ACTOR.0, "warrior", PlotId(110));
    let target = unit(&mut sim, unfounded.0, "settler", PlotId(111));
    sim.game.diplomacy.relation_mut(ACTOR, unfounded).at_war = true;
    activate(&mut sim, ACTOR);
    sim.execute(
        ACTOR,
        Command::System(SystemCommand::Tactics(tactics::Command::CaptureCivilian {
            unit: attacker,
            target,
        })),
    )
    .unwrap();
    assert!(!sim.game.players.get(unfounded).unwrap().alive);
    assert!(moments(&sim, ACTOR).is_empty());

    let (free, _) = sim
        .game
        .players
        .iter()
        .find(|(_, player)| player.kind == PlayerKind::FreeCities)
        .unwrap();
    let free_city = city(&mut sim.game, free.0, PlotId(100));
    capture(&mut sim, ACTOR, free_city);
    assert!(sim.game.players.get(free).unwrap().cities.is_empty());
    assert!(moments(&sim, ACTOR).is_empty());
}

#[test]
fn once_per_plot_founder_recapture_survives_serialization_and_resettlement() {
    let (mut sim, _, founded_city) = capital_fixture();
    let plot = sim.game.cities.get(founded_city).unwrap().plot;
    engine::transfer_city(&sim.rules, &mut sim.game, founded_city, ACTOR).unwrap();

    capture(&mut sim, RIVAL, founded_city);
    let expected = [(HistoricMoment::CityReturnedToOriginalOwner { plot }, 2)];
    assert_eq!(moments(&sim, RIVAL), expected);
    disposition(&mut sim, RIVAL, founded_city, CaptureDisposition::Keep);
    let serialized = serde_json::to_string(&sim.game).unwrap();
    sim.game = serde_json::from_str(&serialized).unwrap();

    // Let the founder's occupation end before the next war.
    sim.game.cities.get_mut(founded_city).unwrap().occupied = false;
    sim.game.systems.diplomacy.occupations.remove(&founded_city);
    capture(&mut sim, ACTOR, founded_city);
    disposition(&mut sim, ACTOR, founded_city, CaptureDisposition::Raze);
    let resettled = city(&mut sim.game, RIVAL.0, plot);
    assert_ne!(resettled, founded_city);
    engine::transfer_city(&sim.rules, &mut sim.game, resettled, ACTOR).unwrap();
    capture(&mut sim, RIVAL, resettled);
    assert_eq!(moments(&sim, RIVAL), expected);
}

#[test]
fn only_an_accepted_free_city_return_to_founder_spends_the_recapture_claim() {
    for (founder, accept) in [(RIVAL, true), (ACTOR, false), (ACTOR, true)] {
        let (mut sim, _, target) = conquest_fixture();
        for (actor, other) in [(ACTOR, RIVAL), (RIVAL, ACTOR)] {
            sim.game.players.get_mut(actor).unwrap().met.insert(other);
        }
        let nearby = city(&mut sim.game, ACTOR.0, PlotId(40));
        sim.game.cities.get_mut(nearby).unwrap().population = 30;
        let state = sim.game.cities.get_mut(target).unwrap();
        state.founder = founder;
        state.loyalty = 1;
        let plot = state.plot;

        diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, target);
        let free = sim.game.cities.get(target).unwrap().owner;
        assert_eq!(
            sim.game.players.get(free).unwrap().kind,
            PlayerKind::FreeCities
        );
        sim.game.cities.get_mut(target).unwrap().loyalty = 1;
        diplomacy::settle_city_loyalty(&sim.rules, &mut sim.game, target);
        let intent = sim.game.systems.diplomacy.defections[&target];
        assert_eq!(intent.kind, DefectionKind::FreeCity);
        assert_eq!(intent.recipient, ACTOR);
        assert_eq!(sim.game.cities.get(target).unwrap().owner, ACTOR);
        assert!(moments(&sim, ACTOR).is_empty());

        activate(&mut sim, ACTOR);
        sim.execute(
            ACTOR,
            Command::System(SystemCommand::Diplomacy(
                diplomacy::Command::RespondDefection {
                    city: target,
                    accept,
                },
            )),
        )
        .unwrap();
        assert_eq!(
            sim.game.cities.get(target).unwrap().owner,
            if accept { ACTOR } else { free }
        );
        if founder == ACTOR && accept {
            let expected = [(HistoricMoment::CityReturnedToOriginalOwner { plot }, 2)];
            assert_eq!(moments(&sim, ACTOR), expected);
            engine::transfer_city(&sim.rules, &mut sim.game, target, RIVAL).unwrap();
            capture(&mut sim, ACTOR, target);
            assert_eq!(moments(&sim, ACTOR), expected);
        } else {
            assert!(moments(&sim, ACTOR).is_empty());
        }
    }
}
