use super::settle_owner_economy;
use crate::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
use crate::{
    research::ResearchKind,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};

#[test]
fn ordinary_income_skips_stock_barbarian_research_and_civics() {
    let stock_rules = Ruleset::stock();
    let mut game = new_game(
        &stock_rules,
        GameConfig {
            major_players: 2,
            city_states: 0,
            barbarians: true,
            ..Default::default()
        },
    )
    .unwrap();
    let actor = crate::npc::barbarian(&game).unwrap();
    let projects = [
        (
            ResearchKind::Technology,
            &ResearchKey::Technology(TechnologyId::Pottery),
        ),
        (
            ResearchKind::Civic,
            &ResearchKey::Civic(CivicId::CodeOfLaws),
        ),
    ];
    let player = game.players.get_mut(actor).unwrap();
    for (kind, key) in projects {
        let track = kind.track_mut(player);
        track.selected = Some(*key);
        track.overflow = 100.into();
        track.investments.insert(*key, 100);
    }

    settle_owner_economy(&stock_rules, &mut game, actor, &mut Vec::new(), None);
    let player = game.players.get(actor).unwrap();
    for (kind, key) in projects {
        let track = kind.track(player);
        assert_eq!(track.selected.as_ref(), Some(key));
        assert_eq!(track.overflow, 100);
        assert_eq!(track.invested(key), 100);
    }
}
