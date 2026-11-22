use c6_sim::{
    Command, Simulator,
    ids::{PlayerId, UnitId},
};

pub fn upgrade(sim: &mut Simulator, actor: PlayerId, old: UnitId) -> UnitId {
    let roster = sim.game.players.get(actor).unwrap().units.clone();
    sim.execute(actor, Command::UpgradeUnit { unit: old })
        .unwrap();
    assert!(!sim.game.units.contains(old));
    let mut added = sim
        .game
        .players
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .filter(|id| !roster.contains(id));
    let replacement = added.next().expect("replacement is on the owner's roster");
    assert!(added.next().is_none());
    replacement
}
