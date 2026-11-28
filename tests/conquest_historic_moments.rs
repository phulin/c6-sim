#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::model::UnitKind;
use c6_sim::{
    Command, Simulator,
    capital::CapitalIdentity,
    engine::{AttackMode, AttackTarget},
    environment::{Event, HistoricMoment},
    ids::{CityId, PlayerId, PlotId},
    model::{VictoryConditions, VictoryKind},
    systems::{CaptureDisposition, SystemCommand},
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
    let attacker = unit(sim, owner.0, UnitKind::Warrior, from);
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
    let rival_settler = unit(&mut sim, RIVAL.0, UnitKind::Settler, PlotId(125));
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
