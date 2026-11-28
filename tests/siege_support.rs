#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::model::UnitKind;
use c6_sim::{
    diplomacy::{CityState, CityStateCategory, CityStateIdentity},
    engine::{AttackMode, AttackTarget, Simulator},
    fortifications::{self, FortifiedSiteId},
    ids::{CityId, PlayerId},
    model::{Player, PlayerKind},
};
use support::{attack, fixture, unit, walls};

const RAM: UnitKind = UnitKind::BatteringRam;
const TOWER: UnitKind = UnitKind::SiegeTower;

fn damage(
    sim: &Simulator,
    city: CityId,
    attacker_kind: UnitKind,
    supports: &[UnitKind],
) -> (u32, i32) {
    let mut sim = Simulator {
        rules: sim.rules.clone(),
        game: sim.game.clone(),
    };
    let actor = PlayerId(0);
    let target = FortifiedSiteId::City(city);
    let before = fortifications::site(&sim.rules, &sim.game, target).unwrap();
    let mut adjacent = sim
        .game
        .board
        .neighbors(before.plot)
        .into_iter()
        .filter(|&plot| sim.game.board.get(plot).unwrap().district.is_none())
        .collect::<Vec<_>>()
        .into_iter();
    let attacker = unit(&mut sim, actor.0, attacker_kind, adjacent.next().unwrap());
    for &kind in supports {
        unit(&mut sim, actor.0, kind, adjacent.next().unwrap());
    }
    sim.execute(
        actor,
        attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();
    let after = fortifications::site(&sim.rules, &sim.game, target).unwrap();
    (
        before.remaining - after.remaining,
        before.inner_hp - after.inner_hp,
    )
}

#[test]
fn ram_and_tower_apply_their_independent_damage_against_ancient_walls() {
    let (mut sim, _, city, _, _) = fixture();
    walls(&mut sim.game, city, 1);
    for attacker in [UnitKind::Swordsman, UnitKind::Spearman] {
        let (normal_wall, normal_inner) = damage(&sim, city, attacker, &[]);
        let (ram_wall, ram_inner) = damage(&sim, city, attacker, &[RAM]);
        let (tower_wall, tower_inner) = damage(&sim, city, attacker, &[TOWER]);
        let combined = damage(&sim, city, attacker, &[RAM, TOWER]);

        assert!(normal_wall > 0);
        assert!(ram_wall > normal_wall);
        assert_eq!(ram_inner, normal_inner);
        assert_eq!(tower_wall, normal_wall);
        assert!(tower_inner > normal_inner);
        assert_eq!(combined, (ram_wall, tower_inner));
    }
}

#[test]
fn ram_does_not_add_wall_damage_to_tower_supported_attacks_against_medieval_walls() {
    let (mut sim, _, city, _, _) = fixture();
    walls(&mut sim.game, city, 2);
    let normal = damage(&sim, city, UnitKind::Swordsman, &[]);
    let tower = damage(&sim, city, UnitKind::Swordsman, &[TOWER]);

    assert_eq!(damage(&sim, city, UnitKind::Swordsman, &[RAM]), normal);
    assert_eq!(tower.0, normal.0);
    assert!(tower.1 > normal.1);
    assert_eq!(
        damage(&sim, city, UnitKind::Swordsman, &[RAM, TOWER]),
        tower
    );
}

#[test]
fn akkad_and_tower_apply_their_independent_damage_against_medieval_walls() {
    let (mut sim, _, city, _, _) = fixture();
    walls(&mut sim.game, city, 2);
    let normal = damage(&sim, city, UnitKind::Swordsman, &[]);
    let tower = damage(&sim, city, UnitKind::Swordsman, &[TOWER]);

    let akkad = sim.game.players.insert(Player {
        kind: PlayerKind::CityState,
        alive: true,
        ..Default::default()
    });
    sim.game.systems.diplomacy.city_states.insert(
        akkad,
        CityState {
            identity: CityStateIdentity::Akkad,
            category: CityStateCategory::Militaristic,
            quests: Default::default(),
        },
    );
    sim.game
        .players
        .get_mut(PlayerId(0))
        .unwrap()
        .envoys
        .insert(akkad, 3);

    let suzerain = damage(&sim, city, UnitKind::Swordsman, &[]);
    assert!(suzerain.0 > normal.0);
    assert_eq!(suzerain.1, normal.1);
    assert_eq!(
        damage(&sim, city, UnitKind::Swordsman, &[TOWER]),
        (suzerain.0, tower.1),
    );
}
