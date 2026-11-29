//! Live definition-owned improvement adjacency; queries consume no RNG or state.
use crate::{
    ids::PlotId,
    model::{Game, Plot},
    rules::{ImprovementAdjacencySource, ImprovementDef, Ruleset},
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
        .and_then(|i| rules.improvements.get(i.kind))
    else {
        return (Yields::ZERO, 0);
    };
    effects_for(rules, game, plot, def)
}

pub(crate) fn effects_for(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    def: &ImprovementDef,
) -> (Yields, i32) {
    effects_with_neighbors(rules, game, plot, def, None)
}

pub(crate) fn effects_with_neighbors(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    def: &ImprovementDef,
    neighbors: Option<&[PlotId]>,
) -> (Yields, i32) {
    if def.adjacency_effects.is_empty() {
        return (Yields::ZERO, 0);
    }
    let mut yields = Yields::ZERO;
    let mut tourism: i32 = 0;
    let mut buffer = [PlotId(0); 6];
    let neighbors = match neighbors {
        Some(neighbors) => neighbors,
        None => game.board.geometry().neighbors_into(plot, &mut buffer),
    };
    for &neighbor in neighbors {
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
                ImprovementAdjacencySource::District(family) => source
                    .district
                    .and_then(|id| game.districts.get(id))
                    .is_some_and(|d| {
                        crate::production::district_operational(d)
                            && crate::civilization::is_district(rules, d.kind, *family)
                    }),
            };
            if matches {
                yields += effect.yields;
                tourism = tourism.saturating_add(effect.tourism);
            }
        }
    }
    (yields, tourism)
}

/// Current-owner research and capital conditions; captured improvements retain
/// their installed effects without retaining their builder's civilization.
pub fn context_yields(rules: &Ruleset, game: &Game, plot: PlotId) -> Yields {
    let Some(tile) = game.board.get(plot) else {
        return Yields::ZERO;
    };
    let Some(def) = tile
        .improvement
        .as_ref()
        .filter(|i| !i.pillaged)
        .and_then(|i| rules.improvements.get(i.kind))
    else {
        return Yields::ZERO;
    };
    context_yields_for(game, plot, tile, def)
}

pub(crate) fn context_yields_for(
    game: &Game,
    plot: PlotId,
    tile: &Plot,
    def: &ImprovementDef,
) -> Yields {
    use crate::rules::ImprovementEffect;
    let Some(owner) = tile.owner else {
        return Yields::ZERO;
    };
    let Some(player) = game.players.get(owner) else {
        return Yields::ZERO;
    };
    def.effects.iter().fold(Yields::ZERO, |sum, effect| {
        sum + match effect {
            ImprovementEffect::ForeignCapitalContinentYields(yields)
                if crate::geography::continent(game, plot)
                    .zip(crate::geography::current_capital_continent(game, owner))
                    .is_some_and(|(continent, home)| continent != home) =>
            {
                *yields
            }
            ImprovementEffect::CivicYields { civic, yields } if player.civics.contains(civic) => {
                *yields
            }
            _ => Yields::ZERO,
        }
    })
}

/// Strongest operating adjacent source, once per city and independent of work.
/// Only a plot owned by this city owner can support its Loyalty. The city's
/// location, rather than the improvement's location, selects the home continent.
pub fn city_loyalty(rules: &Ruleset, game: &Game, city: crate::ids::CityId) -> i32 {
    use crate::rules::ImprovementEffect;
    let Some(city) = game.cities.get(city) else {
        return 0;
    };
    if !crate::geography::continent(game, city.plot)
        .zip(crate::geography::original_capital_continent(
            game, city.owner,
        ))
        .is_some_and(|(continent, home)| continent != home)
        || game.board.get(city.plot).is_none()
    {
        return 0;
    }
    let mut neighbors = [PlotId(0); 6];
    game.board
        .geometry()
        .neighbors_into(city.plot, &mut neighbors)
        .iter()
        .filter_map(|&plot| game.board.get(plot))
        .filter(|tile| {
            tile.owner == Some(city.owner)
                && tile.city.is_none()
                && tile.district.is_none()
                && tile.wonder.is_none()
        })
        .filter_map(|tile| tile.improvement.as_ref().filter(|i| !i.pillaged))
        .filter_map(|i| rules.improvements.get(i.kind))
        .flat_map(|def| &def.effects)
        .filter_map(|effect| match effect {
            ImprovementEffect::ForeignOriginalCapitalContinentCityLoyalty(amount) => Some(*amount),
            _ => None,
        })
        .fold(0, i32::max)
}
