use c6_sim::research::membership::CivicId;
#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::model::GovernmentKind;
use c6_sim::model::PolicyKind;
use c6_sim::model::UnitKind;
use c6_sim::{
    engine::{AttackMode, AttackTarget, Simulator},
    ids::{PlayerId, PlotId},
    modifier::recipient::{Modifier, PlayerModifier},
    ordinary_content::active_policy_keys,
};
use support::{attack, fixture, unit};

const INVADER: PlayerId = PlayerId(0);
const CITY_OWNER: PlayerId = PlayerId(1);

fn assert_weariness(sim: &Simulator, target: PlotId, invader: i32, city_owner: i32) {
    let diplomacy = &sim.game.systems.diplomacy;
    for (player, expected) in [(INVADER, invader), (CITY_OWNER, city_owner)] {
        assert_eq!(
            diplomacy.weariness.get(&player).copied().unwrap_or(0),
            expected
        );
        assert_eq!(
            diplomacy.weariness_battle_plots.get(&player).copied(),
            (expected > 0).then_some(target)
        );
    }
}

#[test]
fn city_centers_take_double_war_weariness_from_ground_attacks() {
    for (kind, mode, hp, points) in [
        (UnitKind::Warrior, AttackMode::Melee, 100, 32),
        (UnitKind::Warrior, AttackMode::Melee, 1, 80),
        (UnitKind::Archer, AttackMode::Ranged, 100, 32),
    ] {
        let (mut sim, _, city, _, _) = fixture();
        let plot = sim.game.cities.get(city).unwrap().plot;
        let from = sim.game.board.neighbors(plot)[0];
        let attacker = unit(&mut sim, INVADER.0, kind, from);
        sim.game.units.get_mut(attacker).unwrap().hp = hp;
        sim.execute(INVADER, attack(attacker, AttackTarget::City(city), mode))
            .unwrap();
        assert_weariness(&sim, plot, points, 32);
    }
}

#[test]
fn defense_of_the_motherland_does_not_reduce_district_weariness() {
    let (mut sim, _, city, _, _) = fixture();
    let owner = sim.game.players.get_mut(CITY_OWNER).unwrap();
    owner.government = Some(GovernmentKind::Communism);
    owner.civics.insert(CivicId::Communism);
    owner.policies = [PolicyKind::DefenseOfMotherland].into();
    assert!(
        sim.rules.policies[PolicyKind::DefenseOfMotherland]
            .modifiers
            .contains(&Modifier::Player(PlayerModifier::HomeWarWearinessImmune))
    );
    assert!(
        active_policy_keys(&sim.rules, &sim.game, CITY_OWNER)
            .any(|key| key == PolicyKind::DefenseOfMotherland)
    );

    let plot = sim.game.cities.get(city).unwrap().plot;
    let from = sim.game.board.neighbors(plot)[0];
    let attacker = unit(&mut sim, INVADER.0, UnitKind::Archer, from);
    sim.execute(
        INVADER,
        attack(attacker, AttackTarget::City(city), AttackMode::Ranged),
    )
    .unwrap();
    assert_weariness(&sim, plot, 32, 32);
}
