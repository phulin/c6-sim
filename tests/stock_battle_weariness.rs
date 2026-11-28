#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::model::{CivilizationKind, LeaderKind, PlayerCivilization};
use c6_sim::model::UnitKind;
use c6_sim::{
    diplomacy::{self as d, CasusBelli, War, WarKind},
    engine::{AttackMode, AttackTarget, Simulator},
    ids::*,
    model::{Diplomacy, Era, PlayerKind},
};
use support::{activate, attack, fixture, unit};

const A: PlayerId = PlayerId(0);
const B: PlayerId = PlayerId(1);

fn set_war(sim: &mut Simulator, casus_belli: CasusBelli, kind: WarKind) {
    sim.game.systems.diplomacy.wars.insert(
        Diplomacy::key(A, B),
        War {
            aggressor: B,
            started: sim.game.turn,
            casus_belli,
            kind,
        },
    );
}

fn points(sim: &Simulator, owner: PlayerId, opponent: PlayerId) -> i32 {
    sim.game
        .systems
        .diplomacy
        .weariness_by_war
        .get(&d::directed_key(owner, opponent))
        .copied()
        .unwrap_or_default()
}

#[test]
fn industrial_battles_use_active_war_type_and_combat_role() {
    for (war, territory, defeated, expected) in [
        (
            Some((CasusBelli::Surprise, WarKind::CasusBelli)),
            None,
            false,
            (104, 0),
        ),
        (
            Some((CasusBelli::Formal, WarKind::CasusBelli)),
            Some(A),
            false,
            (40, 0),
        ),
        (
            Some((CasusBelli::Formal, WarKind::Joint)),
            None,
            false,
            (80, 0),
        ),
        (
            Some((CasusBelli::GoldenAge, WarKind::CasusBelli)),
            None,
            false,
            (44, 0),
        ),
        (
            Some((CasusBelli::Liberation, WarKind::CasusBelli)),
            Some(B),
            true,
            (32, 64),
        ),
        (
            Some((CasusBelli::Formal, WarKind::DefensivePact)),
            None,
            true,
            (32, 80),
        ),
        (None, None, false, (32, 32)),
    ] {
        let (mut sim, ..) = fixture();
        sim.game.world.era = Era::Industrial;
        if let Some((casus, kind)) = war {
            set_war(&mut sim, casus, kind);
        }
        let plot = PlotId(10);
        sim.game.board.get_mut(plot).unwrap().owner = territory;
        let attacker = unit(&mut sim, A.0, UnitKind::Archer, PlotId(9));
        let defender = unit(&mut sim, B.0, UnitKind::Warrior, plot);
        if defeated {
            sim.game.units.get_mut(defender).unwrap().hp = 1;
        }
        activate(&mut sim, A);
        sim.execute(
            A,
            attack(attacker, AttackTarget::Unit(defender), AttackMode::Ranged),
        )
        .unwrap();
        assert_eq!(
            (points(&sim, A, B), points(&sim, B, A)),
            expected,
            "{war:?} {territory:?}"
        );
        assert_eq!(sim.game.units.contains(defender), !defeated);
        assert_eq!(sim.game.systems.diplomacy.weariness_battle_plots[&A], plot);
    }
}

#[test]
fn capture_uses_new_territory_owner_and_original_district_owner() {
    let (mut sim, _, city, ..) = fixture();
    sim.game.world.era = Era::Industrial;
    set_war(&mut sim, CasusBelli::Liberation, WarKind::CasusBelli);
    let target = sim.game.cities.get_mut(city).unwrap();
    target.hp = 1;
    let plot = target.plot;
    let from = sim.game.board.neighbors(plot)[0];
    let attacker = unit(&mut sim, A.0, UnitKind::Warrior, from);
    let garrison = unit(&mut sim, B.0, UnitKind::Warrior, plot);
    activate(&mut sim, A);
    sim.execute(
        A,
        attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().owner, A);
    assert_eq!(sim.game.board.get(plot).unwrap().owner, Some(A));
    assert!(!sim.game.units.contains(garrison));
    assert_eq!((points(&sim, A, B), points(&sim, B, A)), (16, 32));
}

#[test]
fn cyrus_caps_his_own_percent_even_when_his_opponent_declared_war() {
    let (mut sim, ..) = fixture();
    sim.game.world.era = Era::Industrial;
    sim.game.players.get_mut(A).unwrap().civilization =
        Some(PlayerCivilization::Major(CivilizationKind::Persia));
    sim.game.players.get_mut(A).unwrap().leader = Some(LeaderKind::Cyrus);
    set_war(&mut sim, CasusBelli::Surprise, WarKind::CasusBelli);
    let attacker = unit(&mut sim, A.0, UnitKind::Archer, PlotId(9));
    let defender = unit(&mut sim, B.0, UnitKind::Warrior, PlotId(10));
    activate(&mut sim, A);
    sim.execute(
        A,
        attack(attacker, AttackTarget::Unit(defender), AttackMode::Ranged),
    )
    .unwrap();
    assert_eq!((points(&sim, A, B), points(&sim, B, A)), (80, 0));
    assert_eq!(
        sim.game.systems.diplomacy.wars[&Diplomacy::key(A, B)].casus_belli,
        CasusBelli::Surprise
    );
}

#[test]
fn combat_against_free_cities_has_no_major_weariness_entry() {
    let (mut sim, ..) = fixture();
    sim.game.world.era = Era::Industrial;
    sim.game.players.get_mut(B).unwrap().kind = PlayerKind::FreeCities;
    let attacker = unit(&mut sim, A.0, UnitKind::Archer, PlotId(9));
    let defender = unit(&mut sim, B.0, UnitKind::Warrior, PlotId(10));
    activate(&mut sim, A);
    sim.execute(
        A,
        attack(attacker, AttackTarget::Unit(defender), AttackMode::Ranged),
    )
    .unwrap();
    assert!(sim.game.systems.diplomacy.weariness_by_war.is_empty());
}
