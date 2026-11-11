//! Live definition-owned improvement adjacency; queries consume no RNG or state.
use crate::{
    ids::PlotId,
    model::Game,
    rules::{ImprovementAdjacencySource, Ruleset},
    yields::Yields,
};

/// Return yields and Tourism (hundredths) for an operating improvement.
/// Neighbor ownership and citizen assignments do not change physical adjacency.
/// Board geometry returns each neighboring plot once, including on tiny wraps.
pub fn effects(rules: &Ruleset, game: &Game, plot: PlotId) -> (Yields, i32) {
    let Some(tile) = game.board.get(plot) else {
        return (Yields::ZERO, 0);
    };
    let Some(def) = tile
        .improvement
        .as_ref()
        .filter(|i| !i.pillaged)
        .and_then(|i| rules.improvements.get(&i.kind))
    else {
        return (Yields::ZERO, 0);
    };
    if def.adjacency_effects.is_empty() {
        return (Yields::ZERO, 0);
    }
    let mut yields = Yields::ZERO;
    let mut tourism: i32 = 0;
    for neighbor in game.board.neighbors(plot) {
        let Some(source) = game.board.get(neighbor) else {
            continue;
        };
        for effect in &def.adjacency_effects {
            let matches = match &effect.source {
                ImprovementAdjacencySource::Improvement(kind) => source
                    .improvement
                    .as_ref()
                    .is_some_and(|i| !i.pillaged && &i.kind == kind),
                ImprovementAdjacencySource::Feature(feature) => source.feature == Some(*feature),
            };
            if matches {
                yields += effect.yields;
                tourism = tourism.saturating_add(effect.tourism);
            }
        }
    }
    (yields, tourism)
}
