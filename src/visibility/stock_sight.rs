//! Stock ground visibility propagates obstruction through successive hex rings.
use super::{
    SHORT_SIGHT_PLOTS, SHORT_SIGHT_RADIUS, SHORT_SIGHT_RINGS, sight_radius_size, visit_sight_rings,
};
use crate::{
    content::STOCK_RULESET_ID,
    geography::{self, GroundSight},
    hex::{Hex, HexGeometry},
    ids::{Id, PlotId},
    model::{Feature, Game, Plot, Terrain},
    rules::Ruleset,
};
use std::{
    cmp::Ordering,
    collections::BTreeSet,
    sync::{Mutex, OnceLock},
};

// Inward candidates for each walk direction, in Hex::DIRECTIONS order.
const INWARD: [[usize; 2]; 6] = [[2, 1], [2, 3], [3, 4], [4, 5], [0, 5], [0, 1]];

#[derive(Clone, Copy)]
struct Obstruction {
    height: u8,
    flagged: bool,
}

#[derive(Clone, Copy)]
struct RingPlot {
    offset: Hex,
    column_offsets: [i8; 2],
    inward: [usize; 2],
    nearer_ray: Ordering,
}

// The short footprint has the same predecessor topology at every origin.
// Compute it in raw ring order, before individual maps clip or wrap any plots.
const SHORT_RING_PLOTS: [RingPlot; SHORT_SIGHT_PLOTS] = {
    let origin = Hex { q: 0, r: 0 };
    let mut plots = [RingPlot {
        offset: origin,
        column_offsets: [0; 2],
        inward: [0, 0],
        nearer_ray: Ordering::Equal,
    }; SHORT_SIGHT_PLOTS];
    let mut ring = 1;
    while ring <= SHORT_SIGHT_RADIUS {
        let previous_start = if ring == 1 {
            0
        } else {
            sight_radius_size(ring - 2)
        };
        let start = sight_radius_size(ring - 1);
        let mut i = start;
        while i < sight_radius_size(ring) {
            let (offset, direction) = SHORT_SIGHT_RINGS[i];
            let mut inward = [None; 2];
            let mut parent = 0;
            while parent < 2 {
                let delta = Hex::DIRECTIONS[INWARD[direction][parent]];
                let mut j = previous_start;
                while j < start {
                    let previous = plots[j].offset;
                    if previous.q == offset.q + delta.q && previous.r == offset.r + delta.r {
                        inward[parent] = Some(j);
                        break;
                    }
                    j += 1;
                }
                parent += 1;
            }
            let [first, second] = match inward {
                [Some(a), Some(b)] => [a, b],
                // A corner has one predecessor. Duplicating it preserves the same fallback.
                [Some(a), None] | [None, Some(a)] => [a, a],
                [None, None] => panic!("ring plot has no predecessor"),
            };
            plots[i] = RingPlot {
                offset,
                column_offsets: [
                    (offset.q + offset.r.div_euclid(2)) as i8,
                    (offset.q + (offset.r + 1).div_euclid(2)) as i8,
                ],
                inward: [first, second],
                nearer_ray: compare_rays(offset, plots[first].offset, plots[second].offset),
            };
            i += 1;
        }
        ring += 1;
    }
    plots
};

/// Session-local footprints in original sight ring order. The four slots per
/// plot cover ranges two and three, with and without Sentry.
pub(super) struct ShortFootprints {
    geometry: HexGeometry,
    obstructions: Mutex<FootprintObstructions>,
    entries: Vec<[OnceLock<Box<[PlotId]>>; 4]>,
}

impl ShortFootprints {
    pub(super) fn reconcile(
        current: &mut Option<Self>,
        rules: &Ruleset,
        game: &Game,
        ground: &GroundSight,
        changed: Option<&BTreeSet<PlotId>>,
    ) {
        let geometry = ground.geometry;
        let plot_count = game.board.plots.len();
        if let Some(cache) = current
            && cache.geometry == geometry
            && cache.entries.len() == plot_count
            && !cache
                .obstructions
                .get_mut()
                .unwrap()
                .changed(rules, game, ground, changed)
        {
            return;
        }
        *current = Some(Self {
            geometry,
            obstructions: Mutex::new(FootprintObstructions::new(plot_count)),
            entries: (0..plot_count)
                .map(|_| std::array::from_fn(|_| OnceLock::new()))
                .collect(),
        });
    }

    pub(super) fn get(
        &self,
        rules: &Ruleset,
        game: &Game,
        ground: &GroundSight,
        center: PlotId,
        range: u32,
        ignore_woods: bool,
    ) -> Option<&[PlotId]> {
        if !matches!(range, 2 | 3) {
            return None;
        }
        let index = (range - 2) as usize + 2 * usize::from(ignore_woods);
        let entry = self.entries.get(center.index())?.get(index)?;
        Some(entry.get_or_init(|| {
            let mut footprint = Vec::with_capacity(sight_radius_size(range as usize));
            let mut obstructions = self.obstructions.lock().unwrap();
            reveal_with_obstructions(
                rules,
                game,
                center,
                range,
                Some(ground),
                ignore_woods,
                Some(&mut obstructions),
                |plot| footprint.push(plot),
            );
            footprint.into_boxed_slice()
        }))
    }
}

/// Retain only the authoritative facts read while computing cached footprints.
struct FootprintObstructions {
    facts: Vec<u8>,
    targets: Vec<PlotId>,
    sources: Vec<PlotId>,
}

impl FootprintObstructions {
    // Three bits each for target and source facts, plus a presence bit each.
    const TARGET: u8 = 0b1000_0000;
    const SOURCE: u8 = 0b0100_0000;
    const FACT_MASK: u8 = 0b111;
    const SOURCE_SHIFT: u32 = 3;

    fn new(plot_count: usize) -> Self {
        Self {
            facts: vec![0; plot_count],
            targets: Vec::new(),
            sources: Vec::new(),
        }
    }

    fn record_target(&mut self, plot: PlotId, height: u8, woods: bool) {
        let fact = &mut self.facts[plot.index()];
        if *fact & Self::TARGET == 0 {
            self.targets.push(plot);
            *fact |= Self::TARGET | pack_target(height, woods);
        }
    }

    fn record_source(&mut self, plot: PlotId, height: u8) {
        let fact = &mut self.facts[plot.index()];
        if *fact & Self::SOURCE == 0 {
            self.sources.push(plot);
            *fact |= Self::SOURCE | (height << Self::SOURCE_SHIFT);
        }
    }

    fn changed(
        &self,
        rules: &Ruleset,
        game: &Game,
        ground: &GroundSight,
        changed: Option<&BTreeSet<PlotId>>,
    ) -> bool {
        let target_changed = |plot: PlotId, fact| {
            let tile = &game.board.plots[plot.index()];
            let (height, woods) = target_obstruction(tile, ground.is_mountain_wonder(plot));
            fact & Self::FACT_MASK != pack_target(height, woods)
        };
        let source_changed = |plot: PlotId, fact| {
            let tile = &game.board.plots[plot.index()];
            let height = source_height(rules, game, tile, || {
                terrain_height(tile, ground.is_mountain_wonder(plot))
            });
            (fact >> Self::SOURCE_SHIFT) & Self::FACT_MASK != height
        };
        if let Some(changed) = changed {
            return changed.iter().copied().any(|plot| {
                self.facts.get(plot.index()).is_some_and(|&fact| {
                    (fact & Self::TARGET != 0 && target_changed(plot, fact))
                        || (fact & Self::SOURCE != 0 && source_changed(plot, fact))
                })
            });
        }
        self.targets
            .iter()
            .copied()
            .any(|plot| target_changed(plot, self.facts[plot.index()]))
            || self
                .sources
                .iter()
                .copied()
                .any(|plot| source_changed(plot, self.facts[plot.index()]))
    }
}

fn pack_target(height: u8, woods: bool) -> u8 {
    height | (u8::from(woods) << 2)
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
    visit: impl FnMut(PlotId),
) {
    reveal_with_obstructions(
        rules,
        game,
        center,
        range,
        ground,
        ignore_woods,
        None,
        visit,
    );
}

#[allow(clippy::too_many_arguments)]
fn reveal_with_obstructions(
    rules: &Ruleset,
    game: &Game,
    center: PlotId,
    range: u32,
    ground: Option<&GroundSight>,
    ignore_woods: bool,
    mut obstructions: Option<&mut FootprintObstructions>,
    mut visit: impl FnMut(PlotId),
) {
    let board = &game.board;
    let geometry = ground.map_or_else(|| board.geometry(), |ground| ground.geometry);
    let Some(origin) = geometry.hex(center) else {
        return;
    };
    let mountain = |plot| match ground {
        Some(ground) => ground.is_mountain_wonder(plot),
        None => geography::natural_wonder_at(game, plot)
            .is_some_and(|(_, wonder)| geography::definition(wonder).mountain),
    };
    let source_tile = board.get(center).unwrap();
    let source_height = source_height(rules, game, source_tile, || {
        terrain_height(source_tile, mountain(center))
    });
    if let Some(obstructions) = obstructions.as_mut() {
        obstructions.record_source(center, source_height);
    }

    let plot_at = |offset: Hex| {
        geometry.id_at(Hex {
            q: origin.q + offset.q,
            r: origin.r + offset.r,
        })
    };
    let mut target_height = |plot| {
        let tile = board.get(plot).unwrap();
        let (height, woods) = target_obstruction(tile, mountain(plot));
        if let Some(obstructions) = obstructions.as_mut() {
            obstructions.record_target(plot, height, woods);
        }
        height + u8::from(!ignore_woods && woods)
    };
    let source_obstruction = Obstruction {
        height: 0,
        flagged: false,
    };
    visit(center);
    let mut propagate = |(plot, height), (inherited, flagged): (u8, bool)| {
        if height > inherited || inherited <= source_height {
            visit(plot);
        }
        Obstruction {
            height: inherited.max(height),
            flagged,
        }
    };

    if range <= SHORT_SIGHT_RADIUS as u32 {
        let row = origin.r as u32;
        let column = (origin.q + origin.r / 2) as u32;
        // With every raw coordinate inside the board, translate the offsets
        // directly into the plot store. Wrapped and clipped edges use geometry.
        let interior = row >= range
            && row + range < board.height
            && column >= range
            && column + range < board.width;
        let rings = &SHORT_RING_PLOTS[..sight_radius_size(range as usize)];
        if interior {
            let parity = (row & 1) as usize;
            let plot_at = |ring_plot: &RingPlot| {
                let offset = i64::from(ring_plot.offset.r) * i64::from(board.width)
                    + i64::from(ring_plot.column_offsets[parity]);
                PlotId((i64::from(center.0) + offset) as u32)
            };
            // Interior rings have no clipped predecessors. Adjacent cells
            // inherit zero obstruction directly from the source.
            let mut obstructions = [source_obstruction; SHORT_SIGHT_PLOTS];
            let mut targets = rings.iter().enumerate().skip(1);
            for (index, ring_plot) in targets.by_ref().take(6) {
                let plot = plot_at(ring_plot);
                obstructions[index] = propagate((plot, target_height(plot)), (0, false));
            }
            if range == 2 {
                // Adjacent predecessors have unflagged heights and
                // equidistant rays, with one predecessor repeated at corners.
                // The final ring needs only their minimum inherited height.
                for (_, ring_plot) in targets {
                    let plot = plot_at(ring_plot);
                    let [first, second] =
                        ring_plot.inward.map(|parent| obstructions[parent].height);
                    let inherited = first.min(second);
                    if inherited <= source_height || target_height(plot) > inherited {
                        visit(plot);
                    }
                }
                return;
            }
            let second_ring_size = sight_radius_size(2) - sight_radius_size(1);
            for (index, ring_plot) in targets.by_ref().take(second_ring_size) {
                let plot = plot_at(ring_plot);
                let height = target_height(plot);
                let [first, second] = ring_plot.inward.map(|parent| obstructions[parent]);
                let inherited = inherit_pair(height, first, second, || ring_plot.nearer_ray);
                obstructions[index] = propagate((plot, height), inherited);
            }
            for (_, ring_plot) in targets {
                let [first, second] = ring_plot.inward.map(|parent| obstructions[parent]);
                // The last ring has no successors. Its target height cannot
                // change the inherited height, and no ray flag is needed.
                let (inherited, _) = inherit_pair(u8::MAX, first, second, || ring_plot.nearer_ray);
                let plot = plot_at(ring_plot);
                if inherited <= source_height || target_height(plot) > inherited {
                    visit(plot);
                }
            }
            return;
        }

        let mut obstructions = [None; SHORT_SIGHT_PLOTS];
        obstructions[0] = Some(source_obstruction);
        for (index, ring_plot) in rings.iter().enumerate().skip(1) {
            let Some(plot) = plot_at(ring_plot.offset) else {
                continue;
            };
            let height = target_height(plot);
            let candidates = ring_plot.inward.map(|parent| obstructions[parent]);
            if let Some(inherited) = inherit(height, candidates, || ring_plot.nearer_ray) {
                obstructions[index] = Some(propagate((plot, height), inherited));
            }
        }
        return;
    }

    let radius = range as i32;
    let side = (2 * radius + 1) as usize;
    let mut obstructions = vec![None; side * side];
    let index = |offset: Hex| (offset.r + radius) as usize * side + (offset.q + radius) as usize;
    obstructions[index(Hex::default())] = Some(source_obstruction);
    visit_sight_rings(range, |offset, distance, direction| {
        let Some(plot) = plot_at(offset) else {
            return;
        };
        let height = target_height(plot);
        let [first, second] = INWARD[direction].map(|direction| offset.neighbor(direction));
        let candidates = [first, second].map(|predecessor| {
            if predecessor.distance(Hex::default()) == distance - 1 {
                obstructions[index(predecessor)]
            } else {
                None
            }
        });
        if let Some(inherited) = inherit(height, candidates, || compare_rays(offset, first, second))
        {
            obstructions[index(offset)] = Some(propagate((plot, height), inherited));
        }
    });
}

fn source_height(rules: &Ruleset, game: &Game, tile: &Plot, height: impl FnOnce() -> u8) -> u8 {
    if crate::query::movement::defensible_district_on_tile(rules, game, tile).is_some() {
        1
    } else {
        height()
    }
}

fn target_obstruction(tile: &Plot, mountain_wonder: bool) -> (u8, bool) {
    (
        terrain_height(tile, mountain_wonder),
        matches!(tile.feature, Some(Feature::Woods | Feature::Rainforest)),
    )
}

fn terrain_height(tile: &Plot, mountain_wonder: bool) -> u8 {
    if tile.terrain == Terrain::Mountain || mountain_wonder {
        2
    } else {
        u8::from(tile.hills)
    }
}

fn inherit(
    height: u8,
    candidates: [Option<Obstruction>; 2],
    nearer_ray: impl FnOnce() -> Ordering,
) -> Option<(u8, bool)> {
    match candidates {
        [Some(a), Some(b)] => Some(inherit_pair(height, a, b, nearer_ray)),
        [Some(a), None] | [None, Some(a)] => Some((a.height, false)),
        [None, None] => None,
    }
}

fn inherit_pair(
    height: u8,
    a: Obstruction,
    b: Obstruction,
    nearer_ray: impl FnOnce() -> Ordering,
) -> (u8, bool) {
    if !a.flagged && !b.flagged && a.height != b.height {
        match nearer_ray() {
            Ordering::Less => (a.height, false),
            Ordering::Greater => (b.height, false),
            Ordering::Equal => (a.height.min(b.height), a.height.max(b.height) > height),
        }
    } else if a.flagged && !b.flagged {
        (b.height, false)
    } else {
        (a.height, false)
    }
}

const fn ray_residual(offset: Hex, predecessor: Hex) -> i64 {
    // The axial determinant is proportional to the line distance.
    (offset.r as i64 * predecessor.q as i64 - offset.q as i64 * predecessor.r as i64).abs()
}

const fn compare_rays(offset: Hex, first: Hex, second: Hex) -> Ordering {
    let a = ray_residual(offset, first);
    let b = ray_residual(offset, second);
    if a < b {
        Ordering::Less
    } else if b < a {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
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
    fn interior_range_two_uses_source_and_target_elevation_beyond_woods() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.systems.geography = Default::default();
        game.board = Board::new(9, 9, false, Plot::default());
        let geometry = game.board.geometry();
        let origin = Hex { q: 2, r: 4 };
        let center = geometry.id_at(origin).unwrap();
        let woods = geometry.id_at(origin.neighbor(0)).unwrap();
        let target = geometry.id_at(origin.neighbor(0).neighbor(0)).unwrap();
        game.board.get_mut(woods).unwrap().feature = Some(Feature::Woods);
        let sees_target = |game: &Game| {
            let mut seen = false;
            reveal(&rules, game, center, 2, None, false, |plot| {
                seen |= plot == target;
            });
            seen
        };

        assert!(!sees_target(&game));
        game.board.get_mut(target).unwrap().terrain = Terrain::Mountain;
        assert!(sees_target(&game));
        game.board.get_mut(target).unwrap().terrain = Terrain::Grassland;
        game.board.get_mut(center).unwrap().hills = true;
        assert!(sees_target(&game));
    }

    #[test]
    fn interior_range_three_compares_terminal_height_with_inherited_obstruction() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.systems.geography = Default::default();
        game.board = Board::new(9, 9, true, Plot::default());
        let geometry = game.board.geometry();
        let origin = Hex { q: 2, r: 4 };
        let center = geometry.id_at(origin).unwrap();
        let woods_hex = origin.neighbor(0);
        let woods = geometry.id_at(woods_hex).unwrap();
        let target = geometry.id_at(woods_hex.neighbor(0).neighbor(0)).unwrap();
        game.board.get_mut(woods).unwrap().feature = Some(Feature::Woods);
        let sees_target = |game: &Game| {
            let mut seen = false;
            reveal(&rules, game, center, 3, None, false, |plot| {
                seen |= plot == target;
            });
            seen
        };

        assert!(!sees_target(&game));
        game.board.get_mut(target).unwrap().feature = Some(Feature::Woods);
        assert!(!sees_target(&game));
        game.board.get_mut(target).unwrap().terrain = Terrain::Mountain;
        assert!(sees_target(&game));
        game.board.get_mut(target).unwrap().terrain = Terrain::Grassland;
        game.board.get_mut(center).unwrap().hills = true;
        assert!(sees_target(&game));
    }

    #[test]
    fn short_footprints_match_dynamic_rings_in_the_interior_and_at_board_edges() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, GameConfig::default()).unwrap();
        game.systems.geography = Default::default();
        for wrap in [false, true] {
            game.board = Board::new(11, 8, wrap, Plot::default());
            for (index, plot) in game.board.plots.iter_mut().enumerate() {
                plot.hills = index % 3 == 0;
                plot.feature = match index % 5 {
                    0 => Some(Feature::Woods),
                    1 => Some(Feature::Rainforest),
                    _ => None,
                };
                if index % 7 == 0 {
                    plot.terrain = Terrain::Mountain;
                }
            }
            let geometry = game.board.geometry();
            for index in 0..game.board.plots.len() {
                let source = PlotId(index as u32);
                let origin = geometry.hex(source).unwrap();
                for ignore_woods in [false, true] {
                    let mut long = Vec::new();
                    let long_range = SHORT_SIGHT_RADIUS as u32 + 1;
                    reveal(
                        &rules,
                        &game,
                        source,
                        long_range,
                        None,
                        ignore_woods,
                        |plot| {
                            long.push(plot);
                        },
                    );
                    for short_range in 0..long_range {
                        let mut short = Vec::new();
                        reveal(
                            &rules,
                            &game,
                            source,
                            short_range,
                            None,
                            ignore_woods,
                            |plot| {
                                short.push(plot);
                            },
                        );
                        let expected = long
                            .iter()
                            .copied()
                            .filter(|&plot| {
                                game.board
                                    .distance(source, plot)
                                    .is_some_and(|distance| distance <= short_range)
                            })
                            .collect::<Vec<_>>();
                        assert_eq!(
                            short, expected,
                            "origin {origin:?}, wrap {wrap}, range {short_range}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn paired_inward_obstructions_follow_the_nearer_ray_and_flag_ties() {
        let parent = |height, flagged| Some(Obstruction { height, flagged });
        let pair = [parent(1, false), parent(0, false)];
        let equal = || compare_rays(Hex { q: 1, r: 1 }, Hex { q: 1, r: 0 }, Hex { q: 0, r: 1 });
        assert_eq!(inherit(0, pair, equal), Some((0, true)));
        assert_eq!(inherit(1, pair, equal), Some((0, false)));

        let nearer = || compare_rays(Hex { q: 2, r: 1 }, Hex { q: 1, r: 1 }, Hex { q: 2, r: 0 });
        assert_eq!(inherit(0, pair, nearer), Some((1, false)));
        let flagged = [parent(1, true), parent(0, false)];
        assert_eq!(inherit(0, flagged, nearer), Some((0, false)));
        let flagged = [parent(1, true), parent(0, true)];
        assert_eq!(inherit(0, flagged, nearer), Some((1, false)));
    }
}
