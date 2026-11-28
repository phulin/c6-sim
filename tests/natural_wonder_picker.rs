use c6_sim::{
    geography::{NaturalWonder, natural_wonder_defs},
    ids::PlotId,
    model::Game,
    rules::Ruleset,
    setup::{GameConfig, new_game},
};
use std::collections::BTreeSet;

fn placements(game: &Game) -> Vec<(NaturalWonder, BTreeSet<PlotId>)> {
    game.systems
        .geography
        .wonders
        .values()
        .map(|wonder| (wonder.kind, wonder.tiles.clone()))
        .collect()
}

#[test]
fn omitted_picker_and_explicit_full_catalog_produce_the_same_game() {
    let rules = Ruleset::stock();
    let config = GameConfig::default();
    let from_omission = serde_json::to_value(&config).unwrap();
    assert!(from_omission.get("natural_wonder_pool").is_none());
    let default = new_game(&rules, serde_json::from_value(from_omission).unwrap()).unwrap();
    let full = new_game(
        &rules,
        GameConfig {
            natural_wonder_pool: Some(
                natural_wonder_defs()
                    .iter()
                    .rev()
                    .map(|definition| definition.key.into())
                    .collect(),
            ),
            ..config
        },
    )
    .unwrap();
    assert!(!placements(&default).is_empty());
    assert_eq!(
        serde_json::to_value(&default).unwrap(),
        serde_json::to_value(&full).unwrap()
    );
}
