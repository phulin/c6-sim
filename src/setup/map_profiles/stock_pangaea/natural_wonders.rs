use crate::{
    geography::NaturalWonder,
    hex::Board,
    ids::{Id, PlotId},
    model::{Feature, Terrain},
    query::is_water,
    rng::Rng,
};
use std::collections::{BTreeSet, VecDeque};

pub(in crate::setup) use crate::setup::placement_rank::{Ranked, rank};

use NaturalWonder::*;

// Clockwise from northeast, in the board's axial direction indices.
const DIRECTIONS: [usize; 6] = [5, 0, 1, 2, 3, 4];
const MIN_SALTWATER_PLOTS: usize = 10;
const MIN_WONDER_SPACING: u32 = 9;

const GRASS: u8 = 1 << 0;
const PLAINS: u8 = 1 << 1;
const DESERT: u8 = 1 << 2;
const TUNDRA: u8 = 1 << 3;
const COAST: u8 = 1 << 4;
const TEMPERATE: u8 = GRASS | PLAINS;
const COLD_LAND: u8 = TEMPERATE | TUNDRA;
const MOST_LAND: u8 = COLD_LAND | DESERT;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shore {
    Inland,
    Coastal,
    Either,
}

#[derive(Clone, Copy)]
enum Shape {
    Single,
    Pair,
    Triangle,
    Parallelogram,
    EastPair,
    Dover,
    Piopiotahi,
}

#[derive(Clone, Copy)]
enum Adjacency {
    Any,
    FlatOrHills,
    NoFeatureOrMountain,
    NoMountain,
    NoFlatSnow,
    NoFlatDesertOrSnowOrMountain,
    Woods,
    Rainforest,
}

struct PlacementRule {
    kind: NaturalWonder,
    /// Climate masks for flat land, hills, mountains, and water.
    terrain: [u8; 4],
    shore: Shore,
    shape: Shape,
    lake: bool,
    adjacency: Adjacency,
    land_distance: Option<(u32, u32)>,
}

const fn rule(kind: NaturalWonder, terrain: [u8; 4], shape: Shape) -> PlacementRule {
    PlacementRule {
        kind,
        terrain,
        shore: Shore::Inland,
        shape,
        lake: false,
        adjacency: Adjacency::Any,
        land_distance: None,
    }
}

// Active Natural Wonders in stock Gathering Storm feature order.
const RULES: [PlacementRule; 19] = [
    PlacementRule {
        shore: Shore::Either,
        land_distance: Some((1, 1)),
        ..rule(GreatBarrierReef, [0, 0, 0, COAST], Shape::Pair)
    },
    PlacementRule {
        shore: Shore::Coastal,
        ..rule(CliffsOfDover, [0, TEMPERATE, 0, 0], Shape::Dover)
    },
    PlacementRule {
        lake: true,
        ..rule(CraterLake, [PLAINS | TUNDRA, 0, 0, 0], Shape::Single)
    },
    PlacementRule {
        lake: true,
        adjacency: Adjacency::NoFeatureOrMountain,
        ..rule(DeadSea, [DESERT | GRASS, 0, 0, 0], Shape::Pair)
    },
    PlacementRule {
        adjacency: Adjacency::FlatOrHills,
        ..rule(MountEverest, [0, 0, MOST_LAND, 0], Shape::Triangle)
    },
    PlacementRule {
        shore: Shore::Either,
        land_distance: Some((2, 3)),
        ..rule(GalapagosIslands, [0, 0, 0, COAST], Shape::Pair)
    },
    PlacementRule {
        adjacency: Adjacency::NoMountain,
        ..rule(MountKilimanjaro, [0, 0, MOST_LAND, 0], Shape::Single)
    },
    PlacementRule {
        adjacency: Adjacency::NoFlatSnow,
        ..rule(Pantanal, [TEMPERATE, 0, 0, 0], Shape::Parallelogram)
    },
    PlacementRule {
        shore: Shore::Either,
        ..rule(Piopiotahi, [TEMPERATE, TEMPERATE, 0, 0], Shape::Piopiotahi)
    },
    PlacementRule {
        adjacency: Adjacency::NoFlatDesertOrSnowOrMountain,
        ..rule(
            TorresDelPaine,
            [COLD_LAND, COLD_LAND, 0, 0],
            Shape::EastPair,
        )
    },
    PlacementRule {
        adjacency: Adjacency::NoMountain,
        ..rule(
            TsingyDeBemaraha,
            [COLD_LAND, COLD_LAND, 0, 0],
            Shape::Single,
        )
    },
    PlacementRule {
        adjacency: Adjacency::Woods,
        ..rule(Yosemite, [PLAINS | TUNDRA, 0, 0, 0], Shape::EastPair)
    },
    rule(
        ChocolateHills,
        [TEMPERATE, TEMPERATE, TEMPERATE, 0],
        Shape::Parallelogram,
    ),
    rule(MatoTipila, [MOST_LAND, MOST_LAND, 0, 0], Shape::Single),
    rule(Gobustan, [PLAINS, PLAINS, PLAINS, 0], Shape::Triangle),
    PlacementRule {
        adjacency: Adjacency::Rainforest,
        ..rule(IkKil, [TEMPERATE, TEMPERATE, 0, 0], Shape::Single)
    },
    rule(
        Pamukkale,
        [TEMPERATE | DESERT, TEMPERATE | DESERT, 0, 0],
        Shape::Pair,
    ),
    PlacementRule {
        shore: Shore::Either,
        adjacency: Adjacency::FlatOrHills,
        ..rule(MountVesuvius, [0, 0, TEMPERATE, 0], Shape::Single)
    },
    rule(
        SaharaElBeyda,
        [DESERT, DESERT, DESERT, 0],
        Shape::Parallelogram,
    ),
];

// A shortest path on the board measures hex distance, including across the
// horizontal seam. Stop once all distances used by the rules are represented.
fn bounded_land_distances(board: &Board) -> Vec<u32> {
    let limit = RULES
        .iter()
        .filter_map(|rule| rule.land_distance.map(|(_, max)| max))
        .max()
        .unwrap_or(0);
    let mut distances = vec![u32::MAX; board.plots.len()];
    let mut frontier = VecDeque::new();
    for plot in board.ids() {
        if !is_water(&board.plots[plot.index()]) {
            distances[plot.index()] = 0;
            frontier.push_back(plot);
        }
    }

    let geometry = board.geometry();
    let mut neighbors = [PlotId(0); 6];
    while let Some(plot) = frontier.pop_front() {
        let distance = distances[plot.index()];
        if distance == limit {
            break;
        }
        for &neighbor in geometry.neighbors_into(plot, &mut neighbors) {
            let next = &mut distances[neighbor.index()];
            if *next == u32::MAX {
                *next = distance + 1;
                frontier.push_back(neighbor);
            }
        }
    }
    distances
}

fn near_river_plots(board: &Board) -> Vec<bool> {
    let mut near_river = vec![false; board.plots.len()];
    let mut neighbors = [PlotId(0); 6];
    let mut mark = |plot: PlotId| {
        let Some(near) = near_river.get_mut(plot.index()) else {
            return;
        };
        *near = true;
        for &neighbor in board.neighbors_into(plot, &mut neighbors) {
            near_river[neighbor.index()] = true;
        }
    };
    for &(a, b) in &board.river_edges {
        mark(a);
        mark(b);
    }
    for &edge in board.native_river_flags() {
        if edge.opposite(board).is_none() && board.has_border_river(edge.owner) {
            mark(edge.owner);
        }
    }
    near_river
}

fn near_ice_plots(board: &Board) -> Vec<bool> {
    // The area fraction uses a fixed-point value of 1/256.
    let plot_count = board.plots.len();
    let radius = (plot_count / 256).min(24) as u32;
    if radius == 0 {
        return vec![false; plot_count];
    }

    let geometry = board.geometry();
    // Each span adds coverage at its start and removes it just past its end.
    let mut changes = vec![0i32; plot_count + 1];
    for (index, plot) in board.plots.iter().enumerate() {
        if plot.feature != Some(Feature::Ice) {
            continue;
        }
        assert!(index < geometry.plot_count());
        let ice = PlotId(index as u32);
        geometry.visit_radius_row_spans(
            ice,
            radius,
            PlotId(0)..=PlotId(u32::MAX),
            |first, last| {
                changes[first.index()] += 1;
                changes[last.index() + 1] -= 1;
            },
        );

        // Cancel only this source's coverage of its own plot, even across a wrapped seam.
        changes[index] -= 1;
        changes[index + 1] += 1;
    }

    let mut coverage = 0;
    changes
        .into_iter()
        .take(plot_count)
        .map(|change| {
            coverage += change;
            coverage > 0
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Placement {
    pub kind: NaturalWonder,
    pub anchor: PlotId,
    pub tiles: Vec<PlotId>,
}

struct PlotChecks {
    lake: bool,
    coastal_land: bool,
    near_crossing: bool,
    land_distance: u32,
    near_ice: bool,
}

struct Eligibility<'a> {
    board: &'a Board,
    biomes: &'a [Terrain],
    volcanoes: &'a [PlotId],
    placed: &'a [Placement],
    checks: Vec<PlotChecks>,
}

impl<'a> Eligibility<'a> {
    fn new(
        board: &'a Board,
        biomes: &'a [Terrain],
        volcanoes: &'a [PlotId],
        placed: &'a [Placement],
        near_river: &[bool],
        near_ice: &[bool],
    ) -> Self {
        let landmass = super::cliffs::landmass_sizes(board);
        let mut neighbors = [PlotId(0); 6];
        let land_distances = bounded_land_distances(board);
        let checks = board
            .ids()
            .map(|plot| {
                let water = is_water(&board.plots[plot.index()]);
                let adjacent = board.neighbors_into(plot, &mut neighbors);
                PlotChecks {
                    lake: water && landmass[plot.index()] < MIN_SALTWATER_PLOTS,
                    coastal_land: !water
                        && adjacent.iter().any(|&neighbor| {
                            let tile = &board.plots[neighbor.index()];
                            is_water(tile)
                                && tile.feature != Some(Feature::Ice)
                                && landmass[neighbor.index()] >= MIN_SALTWATER_PLOTS
                        }),
                    near_crossing: near_river[plot.index()],
                    land_distance: land_distances[plot.index()],
                    near_ice: water && near_ice[plot.index()],
                }
            })
            .collect();
        Self {
            board,
            biomes,
            volcanoes,
            placed,
            checks,
        }
    }

    fn has_feature(&self, plot: PlotId) -> bool {
        self.board.plots[plot.index()].feature.is_some()
            || self.volcanoes.contains(&plot)
            || self
                .placed
                .iter()
                .any(|wonder| wonder.tiles.contains(&plot))
    }

    fn permits(&self, rule: &PlacementRule, plot: PlotId, ignore_feature: bool) -> bool {
        let index = plot.index();
        let tile = &self.board.plots[index];
        let checks = &self.checks[index];
        if tile.city.is_some()
            || !ignore_feature && self.has_feature(plot)
            || checks.near_crossing
            || checks.lake && !rule.lake
            || match rule.shore {
                Shore::Inland => checks.coastal_land,
                Shore::Coastal => !checks.coastal_land,
                Shore::Either => false,
            }
            || rule.land_distance.is_some_and(|(min, max)| {
                checks.land_distance < min || checks.land_distance > max || checks.near_ice
            })
            || self
                .placed
                .iter()
                .flat_map(|wonder| &wonder.tiles)
                .any(|&tile| self.board.distance(plot, tile).unwrap() < MIN_WONDER_SPACING)
        {
            return false;
        }

        let (relief, terrain) = match tile.terrain {
            Terrain::Mountain => (2, self.biomes[index]),
            Terrain::Coast | Terrain::Ocean => (3, tile.terrain),
            terrain => (usize::from(tile.hills), terrain),
        };
        let climate = match terrain {
            Terrain::Grassland => GRASS,
            Terrain::Plains => PLAINS,
            Terrain::Desert => DESERT,
            Terrain::Tundra => TUNDRA,
            Terrain::Coast => COAST,
            _ => 0,
        };
        if !(rule.lake && checks.lake) && rule.terrain[relief] & climate == 0 {
            return false;
        }

        let mut neighbors = [PlotId(0); 6];
        let mut adjacent = self
            .board
            .neighbors_into(plot, &mut neighbors)
            .iter()
            .copied();
        if rule.lake
            && adjacent
                .clone()
                .any(|neighbor| self.checks[neighbor.index()].lake)
        {
            return false;
        }
        let terrain_at = |neighbor: PlotId| self.board.plots[neighbor.index()].terrain;
        let tile_at = |neighbor: PlotId| &self.board.plots[neighbor.index()];
        match rule.adjacency {
            Adjacency::Any => true,
            Adjacency::FlatOrHills => adjacent.any(|neighbor| {
                !is_water(tile_at(neighbor)) && terrain_at(neighbor) != Terrain::Mountain
            }),
            Adjacency::NoFeatureOrMountain => adjacent.all(|neighbor| {
                !self.has_feature(neighbor) && terrain_at(neighbor) != Terrain::Mountain
            }),
            Adjacency::NoMountain => {
                adjacent.all(|neighbor| terrain_at(neighbor) != Terrain::Mountain)
            }
            Adjacency::NoFlatSnow => adjacent
                .all(|neighbor| terrain_at(neighbor) != Terrain::Snow || tile_at(neighbor).hills),
            Adjacency::NoFlatDesertOrSnowOrMountain => adjacent.all(|neighbor| {
                let terrain = terrain_at(neighbor);
                terrain != Terrain::Mountain
                    && (!matches!(terrain, Terrain::Desert | Terrain::Snow)
                        || tile_at(neighbor).hills)
            }),
            Adjacency::Woods => {
                let has_woods = adjacent
                    .clone()
                    .any(|neighbor| tile_at(neighbor).feature == Some(Feature::Woods));
                has_woods && adjacent.all(|neighbor| terrain_at(neighbor) != Terrain::Mountain)
            }
            Adjacency::Rainforest => {
                adjacent.any(|neighbor| tile_at(neighbor).feature == Some(Feature::Rainforest))
            }
        }
    }

    fn neighbor(&self, plot: PlotId, direction: usize) -> Option<PlotId> {
        self.board
            .id_at(self.board.hex(plot)?.neighbor(DIRECTIONS[direction % 6]))
    }

    fn footprint(
        &self,
        rule: &PlacementRule,
        anchor: PlotId,
        ignore_feature: bool,
    ) -> Option<Vec<PlotId>> {
        if !self.permits(rule, anchor, ignore_feature) {
            return None;
        }
        let eligible = |plot| self.permits(rule, plot, ignore_feature);
        let neighbor = |plot, direction| self.neighbor(plot, direction);
        let adjacent = |direction| neighbor(anchor, direction);
        let water = |plot: PlotId| is_water(&self.board.plots[plot.index()]);
        let saltwater = |plot: PlotId| water(plot) && !self.checks[plot.index()].lake;

        match rule.shape {
            Shape::Single => Some(vec![anchor]),
            Shape::EastPair => {
                let east = adjacent(1).filter(|&plot| eligible(plot))?;
                Some(vec![anchor, east])
            }
            Shape::Dover => {
                let [ne, east, se, sw, west, _] = std::array::from_fn(adjacent);
                let peer = if west.is_some_and(saltwater) && sw.is_some_and(water) {
                    se
                } else if sw.is_some_and(saltwater) && se.is_some_and(saltwater) {
                    east
                } else if sw.is_some() && east.is_some_and(saltwater) && se.is_some_and(saltwater) {
                    ne
                } else {
                    None
                };
                Some(vec![anchor, peer.filter(|&plot| eligible(plot))?])
            }
            Shape::Piopiotahi => {
                if !(0..6).all(|direction| adjacent(direction).is_some_and(|plot| !water(plot))) {
                    return None;
                }
                // Once a land pair qualifies, only its seaward border is checked.
                let (a, b, first, second) = [(2, 3), (1, 2), (3, 4), (4, 5), (0, 1), (5, 0)]
                    .into_iter()
                    .find_map(|(a, b)| {
                        let first = adjacent(a).filter(|&plot| eligible(plot))?;
                        let second = adjacent(b).filter(|&plot| eligible(plot))?;
                        Some((a, b, first, second))
                    })?;
                [neighbor(first, a), neighbor(second, a), neighbor(second, b)]
                    .into_iter()
                    .all(|plot| plot.is_some_and(water))
                    .then(|| vec![anchor, first, second])
            }
            Shape::Pair | Shape::Triangle | Shape::Parallelogram => (0..6).find_map(|direction| {
                let first = adjacent(direction).filter(|&plot| eligible(plot))?;
                if matches!(rule.shape, Shape::Pair) {
                    return Some(vec![anchor, first]);
                }
                let second = adjacent(direction + 1).filter(|&plot| eligible(plot))?;
                if matches!(rule.shape, Shape::Triangle) {
                    return Some(vec![anchor, first, second]);
                }
                let opposite = neighbor(second, direction).filter(|&plot| eligible(plot))?;
                Some(vec![anchor, first, second, opposite])
            }),
        }
    }
}

struct Candidate<'a> {
    rule: &'a PlacementRule,
    anchors: Vec<PlotId>,
}

fn candidates<'a>(
    map: &Eligibility<'_>,
    rules: impl IntoIterator<Item = &'a PlacementRule>,
) -> Vec<Candidate<'a>> {
    rules
        .into_iter()
        .filter_map(|rule| {
            let anchors: Vec<_> = map
                .board
                .ids()
                .filter(|&anchor| map.footprint(rule, anchor, false).is_some())
                .collect();
            (!anchors.is_empty()).then_some(Candidate { rule, anchors })
        })
        .collect()
}

fn grade_anchors(
    board: &Board,
    anchors: &[PlotId],
    counted: &[PlotId],
    rng: &mut Rng,
) -> Vec<Ranked<PlotId>> {
    let mut ranked: Vec<_> = anchors
        .iter()
        .map(|&anchor| {
            let distance = counted
                .iter()
                .map(|&previous| board.distance(anchor, previous).unwrap())
                .min()
                .unwrap_or(1_000_000);
            let distance_score = if distance <= 10 {
                distance * 100
            } else {
                990 + distance
            };
            Ranked {
                value: anchor,
                score: distance_score + rng.native_below(100),
            }
        })
        .collect();
    rank(&mut ranked);
    ranked
}

fn set_footprint(board: &mut Board, biomes: &[Terrain], rule: &PlacementRule, tiles: &[PlotId]) {
    if matches!(
        rule.shape,
        Shape::EastPair | Shape::Dover | Shape::Piopiotahi
    ) {
        for &plot in tiles {
            for neighbor in board.neighbors(plot) {
                if is_water(&board.plots[neighbor.index()]) {
                    board
                        .cliff_edges
                        .insert(crate::cliffs::edge(plot, neighbor));
                }
            }
        }
    }
    // Other wonders are outside the automatic setter's flattening radius by
    // construction, leaving only this footprint to reset.
    for &plot in tiles {
        if rule.lake && board.plots[plot.index()].terrain != Terrain::Coast {
            board.cliff_edges.retain(|&(a, b)| a != plot && b != plot);
        }
        let tile = &mut board.plots[plot.index()];
        crate::vegetation::remove(tile);
        if rule.lake {
            tile.terrain = Terrain::Coast;
        } else if tile.terrain == Terrain::Mountain {
            tile.terrain = biomes[plot.index()];
        }
        tile.hills = false;
    }
}

pub(super) fn supports_pool(pool: &BTreeSet<NaturalWonder>) -> bool {
    pool.iter()
        .all(|&kind| RULES.iter().any(|rule| rule.kind == kind))
}

fn rank_candidates(
    board: &Board,
    biomes: &[Terrain],
    volcanoes: &[PlotId],
    pool: Option<&BTreeSet<NaturalWonder>>,
    near_river: &[bool],
    near_ice: &[bool],
    rng: &mut Rng,
) -> Vec<Ranked<Candidate<'static>>> {
    let map = Eligibility::new(board, biomes, volcanoes, &[], near_river, near_ice);
    let rules = RULES
        .iter()
        .filter(|rule| pool.is_none_or(|pool| pool.contains(&rule.kind)));
    let mut ranked: Vec<_> = candidates(&map, rules)
        .into_iter()
        .map(|candidate| Ranked {
            value: candidate,
            score: rng.native_below(100),
        })
        .collect();
    rank(&mut ranked);
    ranked
}

pub(super) fn place(
    board: &mut Board,
    biomes: &[Terrain],
    volcanoes: &[PlotId],
    pool: Option<&BTreeSet<NaturalWonder>>,
    quota: usize,
    rng: &mut Rng,
) -> Vec<Placement> {
    if pool.is_some_and(BTreeSet::is_empty) {
        return Vec::new();
    }
    let mut placed = Vec::new();
    let mut counted = Vec::new();
    // Every footprint tile passes the river check. The setter leaves shared
    // crossings intact and can only change water status from land to water,
    // so active border river owners cannot change.
    let near_river = near_river_plots(board);
    // Include land in the mask because a lake wonder can convert it to water.
    let mut near_ice = near_ice_plots(board);
    let ranked = rank_candidates(board, biomes, volcanoes, pool, &near_river, &near_ice, rng);

    for Ranked {
        value: candidate, ..
    } in ranked
    {
        if counted.len() >= quota {
            break;
        }
        // Score the original cache even when an earlier placement disqualified a site.
        let anchor = grade_anchors(board, &candidate.anchors, &counted, rng)[0].value;
        let rule = candidate.rule;
        let map = Eligibility::new(board, biomes, volcanoes, &placed, &near_river, &near_ice);
        if !map.permits(rule, anchor, false) {
            continue;
        }
        // The selected anchor counts toward the quota before its footprint is set.
        counted.push(anchor);
        let ignore_feature = matches!(
            rule.shape,
            Shape::Pair | Shape::Triangle | Shape::Parallelogram
        );
        if let Some(tiles) = map.footprint(rule, anchor, ignore_feature) {
            let removes_ice = tiles
                .iter()
                .any(|&plot| board.plots[plot.index()].feature == Some(Feature::Ice));
            set_footprint(board, biomes, rule, &tiles);
            if removes_ice {
                near_ice = near_ice_plots(board);
            }
            placed.push(Placement {
                kind: rule.kind,
                anchor,
                tiles,
            });
        }
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::super::{
        MapOptions, generate_base_terrain_with_biomes, generate_shoreline, place_duel_volcanoes,
        rivers, stamp_duel_continent,
    };
    use super::*;
    use crate::{
        hex::{OwnedRiverEdge, RiverFlow, RiverSide},
        ids::RiverId,
        model::{MapSize, Plot},
        setup::{GameConfig, MapProfile, Rainfall},
    };

    fn eligibility<'a>(
        board: &'a Board,
        biomes: &'a [Terrain],
        volcanoes: &'a [PlotId],
        placed: &'a [Placement],
    ) -> Eligibility<'a> {
        Eligibility::new(
            board,
            biomes,
            volcanoes,
            placed,
            &near_river_plots(board),
            &near_ice_plots(board),
        )
    }

    #[test]
    fn near_river_plots_match_board_before_and_after_lake_placement() {
        for wrap_x in [false, true] {
            let mut board = Board::new(
                16,
                12,
                wrap_x,
                Plot {
                    terrain: Terrain::Plains,
                    ..Plot::default()
                },
            );
            let shared = PlotId(5 * 16);
            let other = PlotId(shared.0 + if wrap_x { 15 } else { 1 });
            assert!(board.set_river(shared, other, true));
            board.plots[other.index()].terrain = Terrain::Coast;

            let mouth = PlotId(5 * 16 + 10);
            let border = PlotId(7);
            let water_border = PlotId(11);
            board.plots[mouth.index() + 1].terrain = Terrain::Coast;
            board.plots[water_border.index()].terrain = Terrain::Coast;
            for (owner, side) in [
                (mouth, RiverSide::East),
                (border, RiverSide::Southeast),
                (water_border, RiverSide::Southwest),
            ] {
                board.register_native_river_edge(
                    OwnedRiverEdge { owner, side },
                    RiverFlow::North,
                    RiverId(1),
                );
            }

            let matches_board = |board: &Board, mask: &[bool]| {
                for plot in board.ids() {
                    assert_eq!(
                        mask[plot.index()],
                        board.has_river(plot)
                            || board
                                .neighbors(plot)
                                .into_iter()
                                .any(|p| board.has_river(p)),
                        "{plot:?}, wrap_x={wrap_x}"
                    );
                }
            };
            let near_river = near_river_plots(&board);
            matches_board(&board, &near_river);
            assert!(near_river[border.index()]);
            assert!(!near_river[mouth.index()]);
            assert!(!near_river[water_border.index()]);

            let biomes = vec![Terrain::Plains; board.plots.len()];
            let rule = RULES.iter().find(|rule| rule.kind == CraterLake).unwrap();
            let map = eligibility(&board, &biomes, &[], &[]);
            assert!(map.footprint(rule, border, true).is_none());
            let site = PlotId(9 * 16 + 6);
            let tiles = map.footprint(rule, site, false).unwrap();
            set_footprint(&mut board, &biomes, rule, &tiles);
            assert_eq!(board.plots[site.index()].terrain, Terrain::Coast);
            matches_board(&board, &near_river);
        }
    }

    #[test]
    fn near_ice_plots_match_board_distances_at_edges() {
        for wrap_x in [false, true] {
            for (width, height) in [
                (15, 15),
                (16, 16),
                (44, 26),
                (84, 54),
                (3, 389),
                (2, 384),
                (1, 6401),
            ] {
                let mut board = Board::new(width, height, wrap_x, Plot::default());
                let radius = (board.plots.len() / 256).min(24) as u32;
                let ice = [
                    PlotId(0),
                    PlotId(width - 1),
                    PlotId(width),
                    PlotId(width * height / 2),
                    PlotId(width * height - 1),
                ];
                for count in [0, 1, 3, ice.len()] {
                    for plot in &ice[..count] {
                        board.plots[plot.index()].feature = Some(Feature::Ice);
                    }
                    let near_ice = near_ice_plots(&board);
                    for plot in board.ids() {
                        let expected = ice[..count].iter().any(|&other| {
                            plot != other && board.distance(plot, other).unwrap() <= radius
                        });
                        assert_eq!(
                            near_ice[plot.index()],
                            expected,
                            "{width}x{height}, wrap_x={wrap_x}, ice count {count}, {plot:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn bounded_land_distances_match_board_distances_at_edges() {
        for wrap_x in [false, true] {
            for width in 1..=9 {
                for height in 1..=8 {
                    let mut board = Board::new(
                        width,
                        height,
                        wrap_x,
                        Plot {
                            terrain: Terrain::Ocean,
                            ..Plot::default()
                        },
                    );
                    assert!(
                        bounded_land_distances(&board)
                            .iter()
                            .all(|&d| d == u32::MAX)
                    );
                    for land in (0..width * height).map(PlotId) {
                        board.plots[land.index()].terrain = Terrain::Mountain;
                        let distances = bounded_land_distances(&board);
                        for plot in board.ids() {
                            let d = board.distance(plot, land).unwrap();
                            let expected = if d <= 3 { d } else { u32::MAX };
                            assert_eq!(
                                distances[plot.index()],
                                expected,
                                "{width}x{height}, wrap_x={wrap_x}, {plot:?} to {land:?}"
                            );
                        }
                        board.plots[land.index()].terrain = Terrain::Ocean;
                    }
                }
            }
        }
    }

    #[test]
    fn land_distances_use_current_wonder_footprint_terrain() {
        let mut board = Board::new(
            13,
            9,
            true,
            Plot {
                terrain: Terrain::Coast,
                ..Plot::default()
            },
        );
        let anchor = PlotId(58);
        for plot in std::iter::once(anchor).chain(board.neighbors(anchor)) {
            board.plots[plot.index()].terrain = Terrain::Plains;
        }
        let biomes = vec![Terrain::Plains; board.plots.len()];
        let rule = RULES.iter().find(|rule| rule.kind == CraterLake).unwrap();

        let before = eligibility(&board, &biomes, &[], &[]);
        assert_eq!(before.checks[anchor.index()].land_distance, 0);
        let tiles = before.footprint(rule, anchor, false).unwrap();
        set_footprint(&mut board, &biomes, rule, &tiles);

        let after = eligibility(&board, &biomes, &[], &[]);
        assert_eq!(after.checks[anchor.index()].land_distance, 1);
    }

    fn anchor_hash(anchors: &[PlotId]) -> u64 {
        anchors
            .iter()
            .flat_map(|&PlotId(id)| id.to_le_bytes())
            .fold(0xcbf29ce484222325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            })
    }

    #[test]
    fn wet_duel_wonders_match_stock_phase() {
        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591945,
            map_seed: Some(917431),
            rainfall: Rainfall::Wet,
            major_players: 2,
            city_states: 0,
            ..GameConfig::default()
        };
        let mut board = Board::new(config.width, config.height, true, Plot::default());
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let options = MapOptions::resolve(&config, &mut rng);
        let (land, biomes) = generate_base_terrain_with_biomes(&mut board, &mut rng, &options);
        let base_hills: Vec<_> = board.plots.iter().map(|tile| tile.hills).collect();
        stamp_duel_continent(&board, &mut rng);
        let volcanoes = place_duel_volcanoes(&board, &land, options.world_age, &mut rng);
        rivers::generate(&mut board, &mut rng);
        generate_shoreline(
            &mut board,
            &base_hills,
            &volcanoes,
            2,
            config.rainfall,
            None,
            &mut rng,
        );
        assert_eq!(rng.state, 0xeee1640c);

        let map = eligibility(&board, &biomes, &volcanoes, &[]);
        let pool = candidates(&map, &RULES);
        assert_eq!(
            pool.iter()
                .map(|entry| (entry.rule.kind, entry.anchors.len()))
                .collect::<Vec<_>>(),
            [
                (GreatBarrierReef, 33),
                (CraterLake, 17),
                (GalapagosIslands, 22),
                (MountKilimanjaro, 1),
                (Piopiotahi, 1),
                (TorresDelPaine, 11),
                (TsingyDeBemaraha, 55),
                (Yosemite, 3),
                (ChocolateHills, 14),
                (MatoTipila, 66),
                (Gobustan, 7),
                (IkKil, 19),
                (Pamukkale, 54),
                (MountVesuvius, 5),
            ]
        );

        let mut trace_rng = rng.clone();
        let ranked = rank_candidates(
            &board,
            &biomes,
            &volcanoes,
            None,
            &near_river_plots(&board),
            &near_ice_plots(&board),
            &mut trace_rng,
        );
        assert_eq!(trace_rng.state, 0xb444600e);
        let mut counted = Vec::new();
        for (entry, kind, roll, hash, anchor, score, expected_state) in [
            (
                &ranked[0],
                TsingyDeBemaraha,
                96,
                0x865829f6503b0022,
                PlotId(277),
                1001089,
                0xceaf3391,
            ),
            (
                &ranked[1],
                GalapagosIslands,
                92,
                0xdf77bfbddcd724d3,
                PlotId(604),
                1108,
                0x1edd7f83,
            ),
        ] {
            assert_eq!(entry.value.rule.kind, kind);
            assert_eq!(entry.score, roll);
            assert_eq!(anchor_hash(&entry.value.anchors), hash);
            let grade = grade_anchors(&board, &entry.value.anchors, &counted, &mut trace_rng);
            assert_eq!((grade[0].value, grade[0].score), (anchor, score));
            assert_eq!(trace_rng.state, expected_state);
            counted.push(anchor);
        }

        let placed = place(&mut board, &biomes, &volcanoes, None, 2, &mut rng);
        assert_eq!(
            placed,
            [
                Placement {
                    kind: TsingyDeBemaraha,
                    anchor: PlotId(277),
                    tiles: vec![PlotId(277)],
                },
                Placement {
                    kind: GalapagosIslands,
                    anchor: PlotId(604),
                    tiles: vec![PlotId(604), PlotId(561)],
                },
            ]
        );
        assert_eq!(rng.state, 0x1edd7f83);
    }

    #[test]
    fn new_game_publishes_stock_duel_wonders_before_resources_and_starts() {
        let rules = std::sync::Arc::new(crate::content::stock_ruleset());
        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591945,
            map_seed: Some(917431),
            rainfall: Rainfall::Wet,
            start_position: crate::setup::StartPosition::Balanced,
            major_players: 2,
            city_states: 1,
            ..GameConfig::default()
        };
        let game = crate::setup::new_game(&rules, config.clone()).unwrap();
        let wonders = &game.systems.geography.wonders;
        assert_eq!(wonders.len(), 2);
        let expected = [
            (0, TsingyDeBemaraha, &[277][..]),
            (1, GalapagosIslands, &[561, 604][..]),
        ];
        for (index, kind, plots) in expected {
            let id = crate::geography::WonderId(index);
            let wonder = &wonders[&id];
            assert_eq!(wonder.kind, kind);
            assert_eq!(wonder.tiles, plots.iter().copied().map(PlotId).collect());
            for &plot in &wonder.tiles {
                let tile = game.board.get(plot).unwrap();
                assert!(!tile.hills);
                assert!(tile.city.is_none() && tile.resource.is_none());
                assert_eq!(
                    crate::geography::natural_wonder_at(&game, plot),
                    Some((id, kind))
                );
                assert!(
                    !game
                        .systems
                        .culture
                        .people_effects
                        .starting_plots
                        .values()
                        .any(|&start| start == plot)
                );
            }
        }
        assert!(
            game.units
                .iter()
                .all(|(_, unit)| crate::geography::passable(&game, unit.plot))
        );

        let snapshot = crate::Simulator::new(rules.clone(), game)
            .unwrap()
            .snapshot_json()
            .unwrap();
        let restored = crate::Simulator::from_snapshot_json(rules.clone(), &snapshot)
            .unwrap()
            .game;
        assert_eq!(restored.systems.geography.wonders.len(), expected.len());
        for (index, kind, plots) in expected {
            let wonder = &restored.systems.geography.wonders[&crate::geography::WonderId(index)];
            assert_eq!(wonder.kind, kind);
            assert_eq!(wonder.tiles, plots.iter().copied().map(PlotId).collect());
        }

        let custom = GameConfig {
            natural_wonder_pool: Some(vec!["fountain_of_youth".into()]),
            ..config
        };
        let game = crate::setup::new_game(&rules, custom).unwrap();
        assert_eq!(game.systems.geography.wonders.len(), 1);
        assert_eq!(
            game.systems.geography.wonders.values().next().unwrap().kind,
            FountainOfYouth
        );
    }

    #[test]
    fn torres_del_paine_prevents_resources_on_and_next_to_its_footprint() {
        let rules = crate::content::stock_ruleset();
        let config = GameConfig {
            map_size: MapSize::Duel,
            map_profile: MapProfile::Pangaea,
            width: 44,
            height: 26,
            seed: 591945,
            map_seed: Some(917431),
            rainfall: Rainfall::Wet,
            start_position: crate::setup::StartPosition::Legendary,
            natural_wonder_pool: Some(vec!["torres_del_paine".into()]),
            major_players: 2,
            city_states: 0,
            ..GameConfig::default()
        };
        let game = crate::setup::new_game(&rules, config).unwrap();
        let wonders = &game.systems.geography.wonders;
        assert_eq!(wonders.len(), 1);
        let wonder = wonders.values().next().unwrap();
        assert_eq!(wonder.kind, TorresDelPaine);
        assert_eq!(wonder.tiles.len(), 2);
        assert!(wonder.tiles.iter().all(|&plot| {
            std::iter::once(plot)
                .chain(game.board.neighbors(plot))
                .all(|p| game.board.get(p).unwrap().resource.is_none())
        }));
    }

    #[test]
    fn rank_keeps_native_unstable_tie_order() {
        for (len, expected) in ["AB", "BAC", "BCAD", "CDABE", "ECDBAF"]
            .into_iter()
            .enumerate()
        {
            let mut equal: Vec<_> = ('A'..='F')
                .take(len + 2)
                .map(|value| Ranked { value, score: 0 })
                .collect();
            rank(&mut equal);
            assert_eq!(
                equal.into_iter().map(|item| item.value).collect::<String>(),
                expected
            );
        }
        let mut mixed: Vec<_> = [7, 1, 3, 4, 7, 6, 6, 3, 1, 21]
            .into_iter()
            .map(|score| Ranked { value: (), score })
            .collect();
        rank(&mut mixed);
        assert_eq!(
            mixed.into_iter().map(|item| item.score).collect::<Vec<_>>(),
            [21, 7, 7, 6, 6, 4, 3, 3, 1, 1]
        );
    }

    #[test]
    fn automatic_setter_rechecks_first_orientation_ignoring_existing_feature() {
        let mut board = Board::new(
            8,
            5,
            true,
            Plot {
                terrain: Terrain::Desert,
                hills: true,
                ..Plot::default()
            },
        );
        let biomes = vec![Terrain::Desert; board.plots.len()];
        let rule = RULES
            .iter()
            .find(|rule| rule.kind == SaharaElBeyda)
            .unwrap();
        let anchor = PlotId(23);
        let northeast = PlotId(31);
        board.plots[northeast.index()].feature = Some(Feature::Oasis);
        let map = eligibility(&board, &biomes, &[], &[]);
        assert_eq!(
            map.footprint(rule, anchor, true).unwrap(),
            [23, 31, 16, 24].map(PlotId)
        );
        assert_eq!(
            map.footprint(rule, anchor, false).unwrap(),
            [23, 16, 15, 8].map(PlotId)
        );
        set_footprint(
            &mut board,
            &biomes,
            rule,
            &[anchor, northeast, PlotId(16), PlotId(24)],
        );
        assert!(board.plots[northeast.index()].feature.is_none());
        assert!(!board.plots[northeast.index()].hills);
        assert!(board.plots[15].hills);
    }

    #[test]
    fn piopiotahi_checks_water_only_for_first_valid_inner_pair() {
        let mut board = Board::new(10, 7, true, Plot::default());
        let biomes = vec![Terrain::Grassland; board.plots.len()];
        let rule = RULES.iter().find(|rule| rule.kind == Piopiotahi).unwrap();
        let anchor = PlotId(33);
        let geometry = board.geometry();
        let adjacent = |plot, direction| {
            geometry
                .id_at(geometry.hex(plot).unwrap().neighbor(DIRECTIONS[direction]))
                .unwrap()
        };
        let southeast = adjacent(anchor, 2);
        let southwest = adjacent(anchor, 3);
        for plot in [
            adjacent(southeast, 2),
            adjacent(southwest, 2),
            adjacent(southwest, 3),
        ] {
            board.plots[plot.index()].terrain = Terrain::Coast;
        }
        let map = eligibility(&board, &biomes, &[], &[]);
        assert_eq!(
            map.footprint(rule, anchor, false).unwrap(),
            [anchor, southeast, southwest]
        );

        let east = adjacent(anchor, 1);
        board.plots[adjacent(east, 1).index()].terrain = Terrain::Coast;
        board.plots[adjacent(southeast, 1).index()].terrain = Terrain::Coast;
        board.plots[adjacent(southwest, 3).index()].terrain = Terrain::Grassland;
        let map = eligibility(&board, &biomes, &[], &[]);
        assert_eq!(map.footprint(rule, anchor, false), None);

        board.plots[southwest.index()].feature = Some(Feature::Woods);
        let map = eligibility(&board, &biomes, &[], &[]);
        assert_eq!(
            map.footprint(rule, anchor, false).unwrap(),
            [anchor, east, southeast]
        );
    }

    #[test]
    fn dover_rejects_a_failed_first_branch_without_trying_another() {
        let mut board = Board::new(
            12,
            9,
            true,
            Plot {
                hills: true,
                ..Plot::default()
            },
        );
        let rule = RULES
            .iter()
            .find(|rule| rule.kind == CliffsOfDover)
            .unwrap();
        let biomes = vec![Terrain::Grassland; board.plots.len()];
        for tile in &mut board.plots[..48] {
            tile.terrain = Terrain::Coast;
            tile.hills = false;
        }
        let (anchor, east, west) = (PlotId(53), PlotId(54), PlotId(52));
        board.plots[west.index()].terrain = Terrain::Coast;
        let map = eligibility(&board, &biomes, &[], &[]);
        assert!(map.permits(rule, anchor, false));
        assert!(map.permits(rule, east, false));
        assert_eq!(map.footprint(rule, anchor, false), None);

        board.plots[west.index()].terrain = Terrain::Grassland;
        let map = eligibility(&board, &biomes, &[], &[]);
        assert_eq!(map.footprint(rule, anchor, false).unwrap(), [anchor, east]);
        set_footprint(&mut board, &biomes, rule, &[anchor, east]);
        let coasts: Vec<_> = board
            .neighbors(east)
            .into_iter()
            .filter(|&plot| is_water(&board.plots[plot.index()]))
            .collect();
        assert!(!coasts.is_empty());
        assert!(coasts.into_iter().all(|coast| board.has_cliff(east, coast)));
        assert!(!board.plots[east.index()].hills);
    }

    #[test]
    fn spacing_uses_wrapped_distance_to_each_wonder_tile() {
        let board = Board::new(20, 7, true, Plot::default());
        let biomes = vec![Terrain::Grassland; board.plots.len()];
        let rule = RULES.iter().find(|rule| rule.kind == MatoTipila).unwrap();
        let placed = [Placement {
            kind: TorresDelPaine,
            anchor: PlotId(71),
            tiles: vec![PlotId(71), PlotId(72)],
        }];
        let map = eligibility(&board, &biomes, &[], &placed);
        assert_eq!(board.distance(PlotId(60), PlotId(71)), Some(9));
        assert_eq!(board.distance(PlotId(60), PlotId(72)), Some(8));
        assert!(!map.permits(rule, PlotId(60), false));
        assert!(map.permits(rule, PlotId(61), false));
    }

    #[test]
    fn explicit_pool_draws_for_cached_anchors_even_when_all_are_now_blocked() {
        let mut board = Board::new(9, 1, true, Plot::default());
        let biomes = vec![Terrain::Grassland; board.plots.len()];
        let pool = BTreeSet::from([MatoTipila, TsingyDeBemaraha, IkKil]);
        assert!(supports_pool(&pool));
        assert!(!supports_pool(&BTreeSet::from([BermudaTriangle])));
        let mut rng = Rng::stock_gameplay(7);
        let empty = BTreeSet::new();
        assert!(place(&mut board, &biomes, &[], Some(&empty), 2, &mut rng).is_empty());
        assert_eq!(rng.state, 7);

        let placed = place(&mut board, &biomes, &[], Some(&pool), 2, &mut rng);
        assert_eq!(placed.len(), 1);
        let mut expected = Rng::stock_gameplay(7);
        // Two nonempty kinds and nine original anchors for each of them.
        for _ in 0..20 {
            expected.native_below(100);
        }
        assert_eq!(rng, expected);
    }
}
