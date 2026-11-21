#[path = "support/fortified_sites.rs"]
mod support;

use c6_sim::{
    diplomacy,
    engine::{self, AttackMode, AttackTarget, Command, Simulator},
    ids::*,
    model::{Terrain, WonderLayout, WonderSite},
    production::ConstructionStatus,
    systems::{CaptureDisposition, SystemCommand},
};
use support::{activate, attack, fixture, unit};

fn capture(sim: &mut Simulator, actor: PlayerId, city: CityId) {
    let target = sim.game.cities.get_mut(city).unwrap();
    target.hp = 1;
    let plot = target.plot;
    let from = sim.game.board.neighbors(plot)[0];
    let attacker = unit(sim, actor.0, "warrior", from);
    activate(sim, actor);
    sim.execute(
        actor,
        attack(attacker, AttackTarget::City(city), AttackMode::Melee),
    )
    .unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().owner, actor);
}

#[test]
fn military_capture_sets_foreign_founded_city_loyalty_before_disposition() {
    let (mut sim, _, city, _, _) = fixture();
    let actor = PlayerId(0);
    sim.game.cities.get_mut(city).unwrap().loyalty = 23;

    capture(&mut sim, actor, city);

    let occupied = sim.game.cities.get(city).unwrap();
    assert!(occupied.occupied);
    assert_eq!(occupied.loyalty, 50);
    assert_eq!(diplomacy::loyalty_yield_percent(&sim.game, city), -50);
    assert!(sim.game.systems.pending_captures.contains_key(&city));

    sim.execute(
        actor,
        Command::System(SystemCommand::ResolveCapturedCity {
            city,
            disposition: CaptureDisposition::Liberate,
        }),
    )
    .unwrap();
    let liberated = sim.game.cities.get(city).unwrap();
    assert_eq!(liberated.owner, liberated.founder);
    assert!(!liberated.occupied);
    assert_eq!(liberated.loyalty, 100);
}

#[test]
fn military_capture_respects_the_new_owners_statue_of_liberty() {
    let (mut sim, host, city, _, _) = fixture();
    let key = "statue_of_liberty";
    let site = PlotId(18);
    sim.game.world.wonders.insert(key.into(), host);
    sim.game.world.wonder_sites.insert(
        site,
        WonderSite {
            city: host,
            kind: key.into(),
            layout: WonderLayout::default(),
            status: ConstructionStatus::Complete,
            admitted_feature: None,
        },
    );
    sim.game
        .cities
        .get_mut(host)
        .unwrap()
        .territory
        .insert(site);
    let tile = sim.game.board.get_mut(site).unwrap();
    tile.owner = Some(PlayerId(0));
    tile.terrain = Terrain::Coast;
    tile.wonder = Some(key.into());
    sim.game.cities.get_mut(city).unwrap().loyalty = 81;
    assert!(!diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).always_full);

    capture(&mut sim, PlayerId(0), city);

    assert_eq!(sim.game.cities.get(city).unwrap().loyalty, 100);
    assert!(diplomacy::loyalty_breakdown(&sim.rules, &sim.game, city).always_full);
}

#[test]
fn common_transfer_and_founder_recapture_preserve_existing_loyalty() {
    let (mut sim, _, city, _, _) = fixture();
    let founder = PlayerId(1);
    sim.game.cities.get_mut(city).unwrap().loyalty = 73;

    engine::transfer_city(&sim.rules, &mut sim.game, city, PlayerId(0)).unwrap();
    assert_eq!(sim.game.cities.get(city).unwrap().loyalty, 73);

    capture(&mut sim, founder, city);
    assert_eq!(sim.game.cities.get(city).unwrap().loyalty, 73);
}
