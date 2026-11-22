//! Explicit prehistory for synthetic climate fixtures, never snapshot repair.
use c6_sim::model::{Feature, Game, OriginalVegetation, Plot, VegetationKind};

/// Author a bare tile without inheriting the generated vegetation history.
#[allow(dead_code)]
pub fn clear_feature(tile: &mut Plot) {
    tile.feature = None;
    tile.original_vegetation = OriginalVegetation::Absent;
}
#[allow(dead_code)]
pub fn removed(game: &Game) -> usize {
    game.board
        .plots
        .iter()
        .filter(|p| matches!(p.original_vegetation, OriginalVegetation::Removed(_)))
        .count()
}
#[allow(dead_code)]
pub fn neutral_climate(game: &mut Game) {
    let mut original = game
        .board
        .plots
        .iter()
        .filter(|p| p.original_vegetation != OriginalVegetation::Absent)
        .count();
    // Blank-map fixtures explicitly include nine surviving original Woods.
    if original == 0 {
        for p in game
            .board
            .plots
            .iter_mut()
            .filter(|p| {
                p.city.is_none()
                    && p.district.is_none()
                    && p.improvement.is_none()
                    && p.feature.is_none()
            })
            .take(9)
        {
            p.feature = Some(Feature::Woods);
            p.original_vegetation = OriginalVegetation::Intact(VegetationKind::Woods);
            original += 1;
        }
    }
    // Add known previously cleared originals on bare synthetic plots, retaining
    // current map features. removed/(surviving+removed) lies in the neutral band.
    let loss = original.div_ceil(9);
    let mut assigned = 0;
    for p in game
        .board
        .plots
        .iter_mut()
        .filter(|p| p.original_vegetation == OriginalVegetation::Absent && p.feature.is_none())
    {
        p.original_vegetation = OriginalVegetation::Removed(VegetationKind::Woods);
        assigned += 1;
        if assigned == loss {
            break;
        }
    }
    assert_eq!(assigned, loss);
    assert_eq!(c6_sim::environment::deforestation_percent(game), 100);
}
