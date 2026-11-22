#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::{
    air::{Aircraft, Base, Command as AirCommand, Target},
    engine::{AttackMode, AttackTarget, Command, Simulator},
    ids::{PlayerId, PlotId},
    ordinary_content::{PolicyEffect, active_policy_effects},
    systems::SystemCommand,
    tactics,
};
use support::{activate, attack, fixture, unit, walls};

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
        ("warrior", AttackMode::Melee, 100, 32),
        ("warrior", AttackMode::Melee, 1, 80),
        ("archer", AttackMode::Ranged, 100, 32),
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
fn city_ranged_attacks_double_the_city_owners_war_weariness() {
    for (city_attack, plot_owner, invader_points, city_owner_points) in [
        (true, CITY_OWNER, 32, 32),
        (true, INVADER, 16, 32),
        (false, CITY_OWNER, 32, 16),
    ] {
        let (mut sim, home, city, district, _) = fixture();
        let plot = PlotId(54);
        sim.game.board.get_mut(plot).unwrap().owner = Some(plot_owner);
        let plot_city = if plot_owner == CITY_OWNER { city } else { home };
        sim.game
            .cities
            .get_mut(plot_city)
            .unwrap()
            .territory
            .insert(plot);
        walls(&mut sim.game, city, 1);
        unit(&mut sim, CITY_OWNER.0, "archer", PlotId(39));
        let target = unit(&mut sim, INVADER.0, "warrior", plot);
        activate(&mut sim, CITY_OWNER);
        let command = if city_attack {
            tactics::Command::CityRangedAttack { city, target }
        } else {
            tactics::Command::DistrictRangedAttack { district, target }
        };
        sim.execute(CITY_OWNER, Command::System(SystemCommand::Tactics(command)))
            .unwrap();
        assert_weariness(&sim, plot, invader_points, city_owner_points);
    }
}

#[test]
fn air_strikes_double_war_weariness_for_city_centers() {
    for city_strike in [true, false] {
        let (mut sim, home, city, district, _) = fixture();
        let origin = sim.game.cities.get(home).unwrap().plot;
        let bomber = unit(&mut sim, INVADER.0, "bomber", origin);
        sim.game.systems.air.aircraft.insert(
            bomber,
            Aircraft {
                base: Base::City(home),
                patrol: None,
            },
        );
        let (target, plot, defender_points) = if city_strike {
            (
                Target::City(city),
                sim.game.cities.get(city).unwrap().plot,
                32,
            )
        } else {
            (
                Target::District(district),
                sim.game.districts.get(district).unwrap().plot,
                16,
            )
        };
        sim.execute(
            INVADER,
            Command::System(SystemCommand::Air(AirCommand::Strike {
                unit: bomber,
                target,
            })),
        )
        .unwrap();
        assert_weariness(&sim, plot, 32, defender_points);
    }
}

#[test]
fn defense_of_the_motherland_still_applies_in_a_city_center() {
    let (mut sim, _, city, _, _) = fixture();
    let owner = sim.game.players.get_mut(CITY_OWNER).unwrap();
    owner.government = "communism".into();
    owner.civics.insert("communism".into());
    owner.policies = ["defense_of_motherland".into()].into();
    assert!(
        active_policy_effects(&sim.rules, &sim.game, CITY_OWNER)
            .any(|effect| matches!(effect, PolicyEffect::HomeWarWearinessImmune))
    );

    let plot = sim.game.cities.get(city).unwrap().plot;
    let from = sim.game.board.neighbors(plot)[0];
    let attacker = unit(&mut sim, INVADER.0, "archer", from);
    sim.execute(
        INVADER,
        attack(attacker, AttackTarget::City(city), AttackMode::Ranged),
    )
    .unwrap();
    assert_weariness(&sim, plot, 32, 0);
}
