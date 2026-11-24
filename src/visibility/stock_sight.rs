//! Stock ground visibility propagates obstruction through successive hex rings.
use super::{SHORT_SIGHT_RADIUS, visit_sight_rings};
use crate::{
    content::STOCK_RULESET_ID,
    geography::{self, GroundSight},
    hex::Hex,
    ids::PlotId,
    model::{Feature, Game, Plot, Terrain},
    rules::Ruleset,
};

// Inward candidates for each walk direction, in Hex::DIRECTIONS order.
const INWARD: [[usize; 2]; 6] = [[2, 1], [2, 3], [3, 4], [4, 5], [0, 5], [0, 1]];

#[derive(Clone, Copy)]
struct Obstruction {
    height: u8,
    flagged: bool,
}

pub(super) fn applies(game: &Game, range: u32) -> bool {
    // On a narrow custom wrapping board a plot can occur in multiple images
    // within one footprint. Ordinary stock maps have one image in this range.
    game.ruleset_id == STOCK_RULESET_ID
        && (!game.board.wrap_x || game.board.width > range.saturating_mul(2))
}

pub(super) fn reveal(
    rules: &Ruleset,
    game: &Game,
    center: PlotId,
    range: u32,
    ground: Option<&GroundSight>,
    ignore_woods: bool,
    mut visit: impl FnMut(PlotId),
) {
    let board = &game.board;
    let geometry = board.geometry();
    let Some(origin) = geometry.hex(center) else {
        return;
    };
    let mountain = |plot| match ground {
        Some(ground) => ground.is_mountain_wonder(plot),
        None => geography::natural_wonder_at(game, plot)
            .is_some_and(|(_, wonder)| geography::definition(wonder).mountain),
    };
    let source_tile = board.get(center).unwrap();
    let source_height = if crate::query::movement::defensible_district_on_tile(
        rules,
        game,
        source_tile,
    )
    .is_some()
    {
        1
    } else {
        terrain_height(source_tile, mountain(center))
    };

    let radius = range as i32;
    let side = (2 * radius + 1) as usize;
    let mut short = [None; (2 * SHORT_SIGHT_RADIUS + 1).pow(2)];
    let mut long;
    let cache = if range <= SHORT_SIGHT_RADIUS as u32 {
        &mut short[..side * side]
    } else {
        long = vec![None; side * side];
        &mut long
    };
    let index = |offset: Hex| (offset.r + radius) as usize * side + (offset.q + radius) as usize;
    cache[index(Hex::default())] = Some(Obstruction {
        height: 0,
        flagged: false,
    });
    visit(center);
    visit_sight_rings(range, |offset, distance, direction| {
        let Some(plot) = geometry.id_at(Hex {
            q: origin.q + offset.q,
            r: origin.r + offset.r,
        }) else {
            return;
        };
        let candidates = INWARD[direction].map(|direction| {
            let predecessor = offset.neighbor(direction);
            if predecessor.distance(Hex::default()) != distance - 1 {
                return None;
            }
            cache[index(predecessor)].map(|obstruction| (predecessor, obstruction))
        });
        let tile = board.get(plot).unwrap();
        let height = terrain_height(tile, mountain(plot))
            + u8::from(
                !ignore_woods && matches!(tile.feature, Some(Feature::Woods | Feature::Rainforest)),
            );
        let Some((inherited, flagged)) = inherit(offset, height, candidates) else {
            return;
        };
        cache[index(offset)] = Some(Obstruction {
            height: inherited.max(height),
            flagged,
        });
        if height > inherited || inherited <= source_height {
            visit(plot);
        }
    });
}

fn terrain_height(tile: &Plot, mountain_wonder: bool) -> u8 {
    if tile.terrain == Terrain::Mountain || mountain_wonder {
        2
    } else {
        u8::from(tile.hills)
    }
}

fn inherit(
    offset: Hex,
    height: u8,
    candidates: [Option<(Hex, Obstruction)>; 2],
) -> Option<(u8, bool)> {
    if let [Some((first, a)), Some((second, b))] = candidates
        && !a.flagged
        && !b.flagged
        && a.height != b.height
    {
        // In axial coordinates the residual to the source/target line is
        // an integer determinant. Equal residuals have equal line distance.
        let residual = |plot: Hex| {
            (i64::from(offset.r) * i64::from(plot.q) - i64::from(offset.q) * i64::from(plot.r))
                .abs()
        };
        return Some(match residual(first).cmp(&residual(second)) {
            std::cmp::Ordering::Less => (a.height, false),
            std::cmp::Ordering::Greater => (b.height, false),
            std::cmp::Ordering::Equal => (a.height.min(b.height), a.height.max(b.height) > height),
        });
    }
    let first_valid = || candidates.iter().flatten().next();
    candidates
        .iter()
        .flatten()
        .find(|(_, obstruction)| !obstruction.flagged)
        .or_else(first_valid)
        .map(|(_, obstruction)| (obstruction.height, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::Board,
        setup::{GameConfig, new_game},
    };

    #[test]
    fn source_elevation_sees_over_lower_obstructions_at_outer_range() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.systems.geography = Default::default();
        game.board = Board::new(8, 5, false, Plot::default());
        let (source, woods, target) = (PlotId(17), PlotId(19), PlotId(20));
        game.board.get_mut(woods).unwrap().feature = Some(Feature::Woods);
        let seen = |game: &Game, ignore_woods| {
            let mut footprint = Vec::new();
            reveal(&rules, game, source, 3, None, ignore_woods, |plot| {
                footprint.push(plot);
            });
            footprint.contains(&target)
        };
        assert!(!seen(&game, false));
        assert!(seen(&game, true));
        game.board.get_mut(source).unwrap().hills = true;
        assert!(seen(&game, false));
        game.board.get_mut(woods).unwrap().hills = true;
        assert!(!seen(&game, false));
        game.board.get_mut(target).unwrap().terrain = Terrain::Mountain;
        assert!(!seen(&game, false));
        game.board.get_mut(woods).unwrap().hills = false;
        game.board.get_mut(source).unwrap().hills = false;
        assert!(seen(&game, false));
    }

    #[test]
    fn paired_inward_obstructions_follow_the_nearer_ray_and_flag_ties() {
        let parent = |q, r, height, flagged| Some((Hex { q, r }, Obstruction { height, flagged }));
        let equal = [parent(1, 0, 1, false), parent(0, 1, 0, false)];
        assert_eq!(inherit(Hex { q: 1, r: 1 }, 0, equal), Some((0, true)));
        assert_eq!(inherit(Hex { q: 1, r: 1 }, 1, equal), Some((0, false)));

        let nearer = [parent(1, 1, 1, false), parent(2, 0, 0, false)];
        assert_eq!(inherit(Hex { q: 2, r: 1 }, 0, nearer), Some((1, false)));
        let flagged = [parent(1, 1, 1, true), parent(2, 0, 0, false)];
        assert_eq!(inherit(Hex { q: 2, r: 1 }, 0, flagged), Some((0, false)));
        let flagged = [parent(1, 1, 1, true), parent(2, 0, 0, true)];
        assert_eq!(inherit(Hex { q: 2, r: 1 }, 0, flagged), Some((1, false)));
    }
}
