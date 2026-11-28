use c6_sim::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use c6_sim::model::UnitKind;
use c6_sim::{
    Simulator, air,
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, PlayerKind},
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::sync::Arc;

const FIRST: PlayerId = PlayerId(0);

fn fixture(city_states: u32, barbarians: bool) -> Simulator {
    let rules = Arc::new(Ruleset::stock());
    let mut game = new_game(
        &rules,
        GameConfig {
            major_players: 2,
            city_states,
            barbarians,
            tribal_villages: false,
            ..GameConfig::default()
        },
    )
    .unwrap();
    for (_, player) in game
        .players
        .iter_mut()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
    {
        player.gold.set_cents(100_000);
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
    }
    Simulator::new(rules, game).unwrap()
}

fn reactor_fallout(game: &mut Game, plot: PlotId, until: u32) {
    game.systems
        .environment
        .hazards
        .entry(plot)
        .or_default()
        .fallout_until = until;
}

fn unit(game: &Game, owner: PlayerId, kind: UnitKind) -> UnitId {
    *game
        .players
        .get(owner)
        .unwrap()
        .units
        .iter()
        .find(|&&id| game.units.get(id).unwrap().kind == kind)
        .unwrap()
}

#[test]
fn either_source_can_outlast_the_other() {
    for (weapon_lifetime, reactor_lifetime, expected_hp) in [(0, 1, 50), (1, 0, 50), (0, 0, 100)] {
        let mut sim = fixture(0, false);
        let guard = unit(&sim.game, FIRST, UnitKind::Warrior);
        let plot = sim.game.units.get(guard).unwrap().plot;
        let turn = sim.game.turn;
        sim.game
            .systems
            .air
            .fallout
            .insert(plot, turn + weapon_lifetime);
        reactor_fallout(&mut sim.game, plot, turn + reactor_lifetime);
        air::on_player_turn(&sim.rules, &mut sim.game, FIRST);
        assert_eq!(sim.game.units.get(guard).unwrap().hp, expected_hp);
    }
}
