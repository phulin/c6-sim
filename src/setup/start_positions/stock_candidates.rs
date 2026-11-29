use super::{StartPosition, deposit};
use crate::model::ResourceKind;
use crate::{
    geography::{NaturalWonder, NaturalWonderMap, definition, lake_from_water_knowledge},
    hex::{Board, Hex, HexGeometry},
    ids::PlotId,
    model::{Feature, Plot, Terrain},
    query::{is_passable_land, is_water, terrain_feature_yields},
    rules::{ResourceClass, Ruleset},
    yields::Yields,
};

const MIN_MAJOR_DISTANCE: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum FallbackGrade {
    Unchecked = -1,
    Passable = 0,
    Land = 1,
    Separated = 2,
    Luxury = 3,
    WaterAccess = 4,
    StandardRing = 5,
    WonderBuffer = 6,
    CenterResource = 7,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CandidateGrade {
    Fallback(FallbackGrade),
    Full,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ChoppedEdges {
    pub(super) north: bool,
    pub(super) south: bool,
    pub(super) east: bool,
    pub(super) west: bool,
}

/// Region boundaries in the board's raw storage coordinates.
#[derive(Clone, Copy, Debug)]
pub(super) struct RegionBounds {
    pub(super) west: i32,
    pub(super) east: i32,
    pub(super) south: i32,
    pub(super) north: i32,
    pub(super) chopped: ChoppedEdges,
}

impl RegionBounds {
    fn fertility_penalty(self, x: i64, y: i64) -> i64 {
        let [west, east, south, north] =
            [self.west, self.east, self.south, self.north].map(i64::from);
        // Stock compares both east/west chopped edges against the row as well.
        if (self.chopped.north && y + 4 > north)
            || (self.chopped.south && y - 4 < south)
            || (self.chopped.east && y + 4 > east)
            || (self.chopped.west && y - 4 < west)
        {
            return 100;
        }

        let (cx, cy) = ((west + east) / 2, (south + north) / 2);
        let (dx, dy) = (east - cx, north - cy);
        if dx == 0 || dy == 0 {
            return 100;
        }
        ((y - cy) * 10 / dy).abs() + ((x - cx) * 10 / dx).abs()
    }
}

/// Ancient Era major start scoring and admission on stock maps.
pub(super) struct StockMajorStartCandidates<'a> {
    pub(super) board: &'a Board,
    pub(super) rules: &'a Ruleset,
    pub(super) wonders: &'a NaturalWonderMap,
}

struct StartYields {
    yields: Yields,
    doubles_terrain: bool,
}

impl StartYields {
    fn add_adjacent_wonder(&mut self, kind: NaturalWonder) {
        // Adjacent tiles of the same Natural Wonder each contribute.
        self.yields += definition(kind).adjacent_yields;
        self.doubles_terrain |= kind == NaturalWonder::TorresDelPaine;
    }

    fn finish(self, tile: &Plot, wonder: Option<NaturalWonder>) -> Yields {
        if self.doubles_terrain && wonder.is_none() {
            self.yields
                + terrain_feature_yields(&Plot {
                    terrain: tile.terrain,
                    hills: tile.hills,
                    ..Plot::default()
                })
        } else {
            self.yields
        }
    }
}

impl StockMajorStartCandidates<'_> {
    /// Score a plot before admission, including any regional position penalty.
    pub(super) fn fertility(&self, plot: PlotId, region: Option<RegionBounds>) -> Option<u32> {
        let tile = self.board.get(plot)?;
        if matches!(tile.terrain, Terrain::Mountain | Terrain::Snow) {
            return Some(0);
        }
        let wonder = self.wonder(plot);
        let mut start_yields = self.start_yields(tile, wonder);
        let can_have_freshwater = is_passable_land(tile) && start_yields.is_some();
        let mut freshwater =
            can_have_freshwater && (tile.river || provides_freshwater(tile, wonder));
        let mut adjacent_water = [PlotId(0); 6];
        let mut water_count = 0;
        let mut mountains = 0;
        let mut adjacent_wonder = false;
        let mut ring = [PlotId(0); 6];
        for &id in self.board.neighbors_into(plot, &mut ring) {
            let neighbor = self.board.get(id).unwrap();
            if neighbor.feature == Some(Feature::Ice) {
                return Some(0);
            }
            let nearby_wonder = self.wonder(id);
            if let Some(kind) = nearby_wonder {
                adjacent_wonder = true;
                if let Some(yields) = &mut start_yields {
                    yields.add_adjacent_wonder(kind);
                }
            }
            mountains += i64::from(neighbor.terrain == Terrain::Mountain);
            if can_have_freshwater && !freshwater {
                freshwater = provides_freshwater(neighbor, nearby_wonder);
                if is_water(neighbor) {
                    adjacent_water[water_count] = id;
                    water_count += 1;
                }
            }
        }
        let freshwater = freshwater || self.has_adjacent_lake(&adjacent_water[..water_count]);
        let yields = start_yields.map_or(Yields::ZERO, |yields| yields.finish(tile, wonder));
        let non_gold = [
            yields.food,
            yields.production,
            yields.science,
            yields.culture,
            yields.faith,
        ]
        .into_iter()
        .map(|value| i64::from(value) / 100)
        .sum::<i64>();
        let mut score = i64::from(yields.gold) / 100 + 2 * non_gold;
        score += 2 * i64::from(freshwater);
        score += i64::from(tile.river);
        score += mountains;
        score += i64::from(adjacent_wonder);
        if deposit(self.rules, tile).is_some_and(|def| def.class == ResourceClass::Luxury)
            || matches!(
                tile.resource,
                Some(ResourceKind::Horses | ResourceKind::Iron)
            )
        {
            score += 5;
        }
        if tile.terrain == Terrain::Tundra {
            score -= 5;
        }

        let penalty = region.map_or(0, |region| {
            let x = i64::from(plot.0 % self.board.width);
            let y = i64::from(plot.0 / self.board.width);
            region.fertility_penalty(x, y)
        });
        let retained_percent = (100 - penalty).max(0);
        Some((score.max(0) * retained_percent / 100) as u32)
    }

    pub(super) fn omniscient_yields(&self, plot: PlotId) -> Option<Yields> {
        let tile = self.board.get(plot)?;
        let wonder = self.wonder(plot);
        let Some(mut yields) = self.start_yields(tile, wonder) else {
            return Some(Yields::ZERO);
        };
        let mut ring = [PlotId(0); 6];
        for kind in self
            .board
            .neighbors_into(plot, &mut ring)
            .iter()
            .filter_map(|&id| self.wonder(id))
        {
            yields.add_adjacent_wonder(kind);
        }
        Some(yields.finish(tile, wonder))
    }

    fn start_yields(&self, tile: &Plot, wonder: Option<NaturalWonder>) -> Option<StartYields> {
        if !passable_with_wonder(tile, wonder) {
            return None;
        }
        let yields = wonder.map_or_else(
            || terrain_feature_yields(tile),
            |kind| definition(kind).yields,
        ) + deposit(self.rules, tile).map_or(Yields::ZERO, |def| def.yields);
        Some(StartYields {
            yields,
            doubles_terrain: false,
        })
    }

    /// A later selector visits plots in fertility order and retains the first
    /// fallback at each strictly higher grade.
    pub(super) fn grade(
        &self,
        plot: PlotId,
        prior_majors: &[PlotId],
        require_luxury: bool,
        start_position: StartPosition,
    ) -> Option<CandidateGrade> {
        use FallbackGrade::*;
        let fallback = |grade| Some(CandidateGrade::Fallback(grade));
        let tile = self.board.get(plot)?;
        if !self.passable(plot, tile) {
            return fallback(Unchecked);
        }
        if is_water(tile) {
            return fallback(Passable);
        }
        if prior_majors.iter().any(|&start| {
            self.board
                .distance(plot, start)
                .is_some_and(|d| d <= MIN_MAJOR_DISTANCE)
        }) {
            return fallback(Land);
        }
        let mut nearby = axial_scan(self.board.geometry(), self.board.hex(plot)?, 2);
        let water_fallback = if require_luxury {
            if !nearby.clone().any(|id| {
                // Board deposits represent presence with Some and have no quantity.
                deposit(self.rules, self.board.get(id).unwrap())
                    .is_some_and(|def| def.class == ResourceClass::Luxury)
            }) {
                return fallback(Separated);
            }
            Luxury
        } else {
            Separated
        };

        let mut ring = [PlotId(0); 6];
        let ring = self.board.neighbors_into(plot, &mut ring);
        if !self.freshwater(plot, tile, ring)
            && !ring.iter().any(|&id| {
                let neighbor = self.board.get(id).unwrap();
                is_water(neighbor) && self.passable(id, neighbor)
            })
        {
            return fallback(water_fallback);
        }
        if !self.admits_ring(plot, tile, ring, start_position) {
            return fallback(WaterAccess);
        }
        if nearby.any(|id| self.wonder(id).is_some()) {
            return fallback(StandardRing);
        }
        if tile.resource.is_some()
            && !deposit(self.rules, tile).is_some_and(|def| def.class == ResourceClass::Bonus)
        {
            return fallback(WonderBuffer);
        }
        if tile.feature == Some(Feature::Oasis) {
            return fallback(CenterResource);
        }
        Some(CandidateGrade::Full)
    }

    pub(super) fn wonder(&self, plot: PlotId) -> Option<NaturalWonder> {
        self.wonders.at(plot).map(|(_, kind)| kind)
    }

    pub(super) fn passable(&self, plot: PlotId, tile: &Plot) -> bool {
        passable_with_wonder(tile, self.wonder(plot))
    }

    fn freshwater(&self, plot: PlotId, tile: &Plot, ring: &[PlotId]) -> bool {
        is_passable_land(tile)
            && self.passable(plot, tile)
            && (tile.river
                || ring.iter().copied().chain([plot]).any(|id| {
                    let neighbor = self.board.get(id).unwrap();
                    provides_freshwater(neighbor, self.wonder(id))
                        || (is_water(neighbor) && self.is_lake(self.board.geometry(), id))
                }))
    }

    fn has_adjacent_lake(&self, water: &[PlotId]) -> bool {
        let Some((&first, rest)) = water.split_first() else {
            return false;
        };
        let geometry = self.board.geometry();
        if self.is_lake(geometry, first) {
            return true;
        }
        let mut previous = first;
        for &plot in rest {
            // Adjacent water plots belong to the same body.
            if geometry.distance(previous, plot) != Some(1) && self.is_lake(geometry, plot) {
                return true;
            }
            previous = plot;
        }
        false
    }

    fn is_lake(&self, geometry: HexGeometry, plot: PlotId) -> bool {
        lake_from_water_knowledge(geometry, plot, |id| self.board.get(id).map(is_water))
            == Some(true)
    }

    fn admits_ring(
        &self,
        plot: PlotId,
        tile: &Plot,
        ring: &[PlotId],
        start_position: StartPosition,
    ) -> bool {
        let height = u64::from(self.board.height);
        let excluded_rows = (height * 15).div_ceil(100);
        let y = u64::from(plot.0 / self.board.width);
        if y <= excluded_rows || y > height - excluded_rows {
            return false;
        }

        let (mut impassable, mut water) = (0, 0);
        let (mut desert, mut snow) = (
            usize::from(tile.terrain == Terrain::Desert),
            usize::from(tile.terrain == Terrain::Snow),
        );
        for &id in ring {
            let neighbor = self.board.get(id).unwrap();
            impassable += usize::from(!self.passable(id, neighbor));
            water += usize::from(is_water(neighbor));
            desert += usize::from(neighbor.terrain == Terrain::Desert);
            snow += usize::from(neighbor.terrain == Terrain::Snow);
        }
        let allowance = usize::from(start_position == StartPosition::Balanced);
        impassable + allowance <= 1
            && water + allowance <= 2
            && impassable + water + allowance <= 3
            && desert + allowance <= 2
            && snow + allowance <= 1
    }
}

fn passable_with_wonder(tile: &Plot, wonder: Option<NaturalWonder>) -> bool {
    (is_passable_land(tile) || is_water(tile))
        && tile.feature != Some(Feature::Ice)
        && wonder.is_none_or(|kind| definition(kind).passable)
}

fn provides_freshwater(tile: &Plot, wonder: Option<NaturalWonder>) -> bool {
    tile.feature == Some(Feature::Oasis) || wonder.is_some_and(|kind| definition(kind).freshwater)
}

pub(super) fn axial_scan(
    geometry: HexGeometry,
    center: Hex,
    radius: i32,
) -> impl Iterator<Item = PlotId> + Clone {
    (-radius..=radius).flat_map(move |dq| {
        (-radius..=radius).filter_map(move |dr| {
            geometry.id_at(Hex {
                q: center.q + dq,
                r: center.r + dr,
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geography::{WonderId, WonderInstance};
    use CandidateGrade::{Fallback, Full};
    use FallbackGrade::*;
    use std::collections::BTreeMap;

    fn board() -> Board {
        Board::new(30, 41, true, Plot::default())
    }

    fn at(board: &Board, x: u32, y: u32) -> PlotId {
        PlotId(y * board.width + x)
    }

    fn offset(board: &Board, plot: PlotId, dq: i32, dr: i32) -> PlotId {
        let center = board.hex(plot).unwrap();
        board
            .id_at(Hex {
                q: center.q + dq,
                r: center.r + dr,
            })
            .unwrap()
    }

    fn terrain(board: &mut Board, plot: PlotId, terrain: Terrain) {
        board.get_mut(plot).unwrap().terrain = terrain;
    }

    fn wonders(kind: NaturalWonder, tiles: &[PlotId]) -> NaturalWonderMap {
        BTreeMap::from([(
            WonderId(0),
            WonderInstance {
                kind,
                tiles: tiles.iter().copied().collect(),
            },
        )])
        .into()
    }

    #[test]
    fn admission_checks_passability_then_land_then_wrapped_spacing() {
        let mut board = board();
        let rules = Ruleset::stock();
        let center = at(&board, 0, 12);
        let too_close = at(&board, 20, 12);
        let far_enough = at(&board, 19, 12);
        let no_wonders = NaturalWonderMap::default();
        let grade = |board: &Board, wonders, starts: &[PlotId]| {
            StockMajorStartCandidates {
                board,
                rules: &rules,
                wonders,
            }
            .grade(center, starts, false, StartPosition::Standard)
        };

        assert_eq!(board.distance(center, too_close), Some(10));
        assert_eq!(board.distance(center, far_enough), Some(11));
        terrain(&mut board, center, Terrain::Mountain);
        assert_eq!(grade(&board, &no_wonders, &[]), Some(Fallback(Unchecked)));
        terrain(&mut board, center, Terrain::Coast);
        board.get_mut(center).unwrap().feature = Some(Feature::Ice);
        assert_eq!(grade(&board, &no_wonders, &[]), Some(Fallback(Unchecked)));
        board.get_mut(center).unwrap().feature = None;
        assert_eq!(grade(&board, &no_wonders, &[]), Some(Fallback(Passable)));

        terrain(&mut board, center, Terrain::Plains);
        let wonder = wonders(NaturalWonder::MountEverest, &[center]);
        assert_eq!(grade(&board, &wonder, &[]), Some(Fallback(Unchecked)));
        assert_eq!(
            grade(&board, &no_wonders, &[too_close]),
            Some(Fallback(Land))
        );
        assert_eq!(
            grade(&board, &no_wonders, &[far_enough]),
            Some(Fallback(Separated))
        );
    }

    #[test]
    fn luxury_and_wonder_gates_include_wrapped_axial_corners() {
        let mut board = board();
        let rules = Ruleset::stock();
        let center = at(&board, 0, 12);
        let corner = offset(&board, center, -2, -2);
        assert_eq!(board.distance(center, corner), Some(4));
        assert_eq!(corner.0 % board.width, 27);

        let empty = NaturalWonderMap::default();
        let wonder = wonders(NaturalWonder::MountEverest, &[corner]);
        let grade = |board: &Board, wonders, require_luxury| {
            StockMajorStartCandidates {
                board,
                rules: &rules,
                wonders,
            }
            .grade(center, &[], require_luxury, StartPosition::Standard)
        };

        board.get_mut(corner).unwrap().resource = Some(ResourceKind::Wheat);
        assert_eq!(grade(&board, &empty, true), Some(Fallback(Separated)));
        board.get_mut(corner).unwrap().resource = Some(ResourceKind::Diamonds);
        assert_eq!(grade(&board, &empty, false), Some(Fallback(Separated)));
        assert_eq!(grade(&board, &empty, true), Some(Fallback(Luxury)));
        assert!(board.set_river(center, offset(&board, center, 1, 0), true));
        assert_eq!(grade(&board, &empty, true), Some(Full));
        assert_eq!(grade(&board, &wonder, true), Some(Fallback(StandardRing)));
    }

    #[test]
    fn center_resource_and_oasis_are_separate_final_gates() {
        let mut board = board();
        let rules = Ruleset::stock();
        let empty = NaturalWonderMap::default();
        let center = at(&board, 10, 12);
        let grade = |board: &Board| {
            StockMajorStartCandidates {
                board,
                rules: &rules,
                wonders: &empty,
            }
            .grade(center, &[], false, StartPosition::Standard)
        };
        board.set_river(center, offset(&board, center, 1, 0), true);
        assert_eq!(grade(&board), Some(Full));
        board.get_mut(center).unwrap().resource = Some(ResourceKind::Horses);
        assert_eq!(grade(&board), Some(Fallback(WonderBuffer)));
        board.get_mut(center).unwrap().resource = Some(ResourceKind::Diamonds);
        assert_eq!(grade(&board), Some(Fallback(WonderBuffer)));
        board.get_mut(center).unwrap().resource = Some(ResourceKind::Wheat);
        assert_eq!(grade(&board), Some(Full));
        let tile = board.get_mut(center).unwrap();
        tile.resource = None;
        tile.terrain = Terrain::Desert;
        tile.feature = Some(Feature::Oasis);
        assert_eq!(grade(&board), Some(Fallback(CenterResource)));
    }

    #[test]
    fn standard_rows_and_neighbors_follow_inclusive_stock_limits() {
        let mut board = board();
        let rules = Ruleset::stock();
        let empty = NaturalWonderMap::default();
        let grade = |board: &Board, plot| {
            StockMajorStartCandidates {
                board,
                rules: &rules,
                wonders: &empty,
            }
            .grade(plot, &[], false, StartPosition::Standard)
        };
        for (y, expected) in [
            (7, Fallback(WaterAccess)),
            (8, Full),
            (34, Full),
            (35, Fallback(WaterAccess)),
        ] {
            let plot = at(&board, 15, y);
            board.set_river(plot, offset(&board, plot, 1, 0), true);
            assert_eq!(grade(&board, plot), Some(expected), "row {y}");
        }

        let center = at(&board, 15, 19);
        let ring = board.neighbors(center);
        assert!(board.set_river(center, ring[0], true));
        terrain(&mut board, ring[0], Terrain::Coast);
        terrain(&mut board, ring[1], Terrain::Ocean);
        board.get_mut(ring[1]).unwrap().feature = Some(Feature::Ice);
        assert_eq!(grade(&board, center), Some(Full));
        // The Ice counts as both water and impassable.
        terrain(&mut board, ring[2], Terrain::Mountain);
        assert_eq!(grade(&board, center), Some(Fallback(WaterAccess)));
        board.get_mut(ring[1]).unwrap().feature = None;
        assert_eq!(grade(&board, center), Some(Full));
        terrain(&mut board, ring[2], Terrain::Coast);
        assert_eq!(grade(&board, center), Some(Fallback(WaterAccess)));

        terrain(&mut board, center, Terrain::Desert);
        terrain(&mut board, ring[2], Terrain::Desert);
        board.get_mut(ring[2]).unwrap().hills = true;
        terrain(&mut board, ring[3], Terrain::Snow);
        board.get_mut(ring[3]).unwrap().hills = true;
        assert_eq!(grade(&board, center), Some(Full));
        terrain(&mut board, ring[4], Terrain::Snow);
        assert_eq!(grade(&board, center), Some(Fallback(WaterAccess)));
        terrain(&mut board, ring[4], Terrain::Desert);
        assert_eq!(grade(&board, center), Some(Fallback(WaterAccess)));
    }

    #[test]
    fn balanced_admission_has_stricter_neighbor_limits() {
        let mut board = board();
        let rules = Ruleset::stock();
        let wonders = NaturalWonderMap::default();
        let center = at(&board, 15, 19);
        let ring = board.neighbors(center);
        assert!(board.set_river(center, ring[0], true));
        let grade = |board: &Board, position| {
            StockMajorStartCandidates {
                board,
                rules: &rules,
                wonders: &wonders,
            }
            .grade(center, &[], false, position)
        };
        assert_eq!(grade(&board, StartPosition::Balanced), Some(Full));
        for (first, second) in [
            (Terrain::Mountain, Terrain::Plains),
            (Terrain::Coast, Terrain::Coast),
            (Terrain::Desert, Terrain::Desert),
            (Terrain::Snow, Terrain::Plains),
        ] {
            terrain(&mut board, ring[0], first);
            terrain(&mut board, ring[1], second);
            assert_eq!(grade(&board, StartPosition::Standard), Some(Full));
            assert_eq!(
                grade(&board, StartPosition::Balanced),
                Some(Fallback(WaterAccess))
            );
        }
    }

    #[test]
    fn lakes_and_seas_have_distinct_fertility_but_both_satisfy_water_access() {
        let mut board = board();
        let rules = Ruleset::stock();
        let empty = NaturalWonderMap::default();
        let center = at(&board, 0, 12);
        let grade_and_score = |board: &Board| {
            let candidates = StockMajorStartCandidates {
                board,
                rules: &rules,
                wonders: &empty,
            };
            (
                candidates.grade(center, &[], false, StartPosition::Standard),
                candidates.fertility(center, None),
            )
        };
        for x in 1..=9 {
            let water = at(&board, x, 12);
            terrain(&mut board, water, Terrain::Ocean);
        }
        assert_eq!(grade_and_score(&board), (Some(Full), Some(6)));
        let tenth = at(&board, 10, 12);
        terrain(&mut board, tenth, Terrain::Coast);
        assert_eq!(grade_and_score(&board), (Some(Full), Some(4)));

        let adjacent_water = at(&board, 1, 12);
        board.get_mut(adjacent_water).unwrap().feature = Some(Feature::Ice);
        assert_eq!(
            grade_and_score(&board),
            (Some(Fallback(Separated)), Some(0))
        );
    }

    #[test]
    fn fertility_checks_separate_water_bodies_across_the_wrapped_seam() {
        let mut board = board();
        let rules = Ruleset::stock();
        let empty = NaturalWonderMap::default();
        let center = at(&board, 0, 12);
        let score = |board: &Board| {
            StockMajorStartCandidates {
                board,
                rules: &rules,
                wonders: &empty,
            }
            .fertility(center, None)
        };

        for x in 1..=9 {
            let water = at(&board, x, 12);
            terrain(&mut board, water, Terrain::Ocean);
        }
        let ice = at(&board, 9, 12);
        board.get_mut(ice).unwrap().feature = Some(Feature::Ice);
        let second_sea_plot = offset(&board, center, 1, -1);
        terrain(&mut board, second_sea_plot, Terrain::Coast);
        assert_eq!(score(&board), Some(4));

        let lake = offset(&board, center, -1, 0);
        terrain(&mut board, lake, Terrain::Coast);
        assert_eq!(score(&board), Some(6));
    }

    #[test]
    fn fertility_counts_each_plot_once_on_a_narrow_wrapped_board() {
        let mut board = Board::new(1, 3, true, Plot::default());
        let rules = Ruleset::stock();
        let center = PlotId(1);
        let wonder = wonders(NaturalWonder::Yosemite, &[PlotId(0)]);
        terrain(&mut board, PlotId(2), Terrain::Mountain);
        let candidates = StockMajorStartCandidates {
            board: &board,
            rules: &rules,
            wonders: &wonder,
        };
        assert_eq!(candidates.fertility(center, None), Some(11));
    }

    #[test]
    fn freshwater_checks_true_radius_one_and_requires_passable_land() {
        let mut board = board();
        let rules = Ruleset::stock();
        let empty = NaturalWonderMap::default();
        let center = at(&board, 0, 12);
        let neighbor = offset(&board, center, -1, 0);
        let distant = offset(&board, center, -2, 0);
        let fresh = |board: &Board, wonders, plot| {
            StockMajorStartCandidates {
                board,
                rules: &rules,
                wonders,
            }
            .freshwater(plot, board.get(plot).unwrap(), &board.neighbors(plot))
        };

        board.set_river(neighbor, distant, true);
        assert!(!fresh(&board, &empty, center));
        board.get_mut(distant).unwrap().feature = Some(Feature::Oasis);
        assert!(!fresh(&board, &empty, center));
        board.get_mut(neighbor).unwrap().feature = Some(Feature::Oasis);
        assert!(fresh(&board, &empty, center));
        terrain(&mut board, center, Terrain::Coast);
        assert!(!fresh(&board, &empty, center));

        terrain(&mut board, center, Terrain::Grassland);
        board.get_mut(neighbor).unwrap().feature = None;
        let inland_wonder = wonders(NaturalWonder::IkKil, &[neighbor]);
        assert!(fresh(&board, &inland_wonder, center));
        board.set_river(center, neighbor, true);
        let impassable_center = wonders(NaturalWonder::MountEverest, &[center]);
        assert!(!fresh(&board, &impassable_center, center));
    }

    #[test]
    fn fertility_uses_hidden_yields_and_stock_fixed_bonuses() {
        let mut board = board();
        let rules = Ruleset::stock();
        let empty = NaturalWonderMap::default();
        let center = at(&board, 15, 19);
        let ring = board.neighbors(center);
        let score = |board: &Board, wonders| {
            StockMajorStartCandidates {
                board,
                rules: &rules,
                wonders,
            }
            .fertility(center, None)
        };

        assert_eq!(score(&board, &empty), Some(4));
        for (resource, expected) in [
            (ResourceKind::Horses, 13),
            (ResourceKind::Iron, 11),
            (ResourceKind::Niter, 8),
            (ResourceKind::Wheat, 6),
            (ResourceKind::Diamonds, 12),
        ] {
            board.get_mut(center).unwrap().resource = Some(resource);
            assert_eq!(score(&board, &empty), Some(expected), "{resource}");
        }
        assert!(board.set_river(center, ring[0], true));
        terrain(&mut board, ring[2], Terrain::Mountain);
        terrain(&mut board, ring[3], Terrain::Mountain);
        assert_eq!(score(&board, &empty), Some(17));
        let adjacent_wonder = wonders(NaturalWonder::ChocolateHills, &ring[..2]);
        assert_eq!(score(&board, &adjacent_wonder), Some(18));
        terrain(&mut board, center, Terrain::Snow);
        assert_eq!(score(&board, &empty), Some(0));
        terrain(&mut board, center, Terrain::Mountain);
        assert_eq!(score(&board, &empty), Some(0));

        board.clear_rivers();
        board.get_mut(center).unwrap().resource = None;
        terrain(&mut board, center, Terrain::Tundra);
        assert_eq!(score(&board, &empty), Some(0));
        terrain(&mut board, center, Terrain::Grassland);
        board.get_mut(ring[0]).unwrap().feature = Some(Feature::Ice);
        assert_eq!(score(&board, &empty), Some(0));
    }

    #[test]
    fn fertility_uses_oasis_and_intrinsic_natural_wonder_yields() {
        let mut board = board();
        let rules = Ruleset::stock();
        let empty = NaturalWonderMap::default();
        let center = at(&board, 15, 19);
        let score = |board: &Board, wonders| {
            StockMajorStartCandidates {
                board,
                rules: &rules,
                wonders,
            }
            .fertility(center, None)
        };
        terrain(&mut board, center, Terrain::Desert);
        board.get_mut(center).unwrap().feature = Some(Feature::Oasis);
        assert_eq!(score(&board, &empty), Some(9));

        terrain(&mut board, center, Terrain::Grassland);
        board.get_mut(center).unwrap().feature = None;
        let wonder = wonders(NaturalWonder::ChocolateHills, &[center]);
        assert_eq!(score(&board, &wonder), Some(8));
    }

    #[test]
    fn fertility_uses_natural_wonder_yields_per_adjacent_tile() {
        let mut board = board();
        let rules = Ruleset::stock();
        let center = at(&board, 15, 19);
        let ring = board.neighbors(center);
        let score = |board: &Board, plot, wonders| {
            StockMajorStartCandidates {
                board,
                rules: &rules,
                wonders,
            }
            .fertility(plot, None)
        };

        let yosemite = wonders(NaturalWonder::Yosemite, &ring[..2]);
        assert_eq!(score(&board, center, &yosemite), Some(15));
        assert_eq!(score(&board, ring[0], &yosemite), Some(1));

        let torres = wonders(NaturalWonder::TorresDelPaine, &ring[..2]);
        let tile = board.get_mut(center).unwrap();
        tile.feature = Some(Feature::Woods);
        tile.resource = Some(ResourceKind::Wheat);
        assert_eq!(score(&board, center, &torres), Some(13));

        terrain(&mut board, center, Terrain::Ocean);
        terrain(&mut board, ring[0], Terrain::Ocean);
        let tile = board.get_mut(center).unwrap();
        tile.feature = None;
        tile.resource = None;
        let bermuda = wonders(NaturalWonder::BermudaTriangle, &[center, ring[0]]);
        assert_eq!(score(&board, center, &bermuda), Some(11));
    }

    #[test]
    fn region_penalties_use_raw_coordinates_and_stock_chopped_edges() {
        let mut board = board();
        let rules = Ruleset::stock();
        let empty = NaturalWonderMap::default();
        let center = at(&board, 14, 9);
        let ring = board.neighbors(center);
        assert!(board.set_river(center, ring[0], true));
        board.get_mut(center).unwrap().resource = Some(ResourceKind::Horses);
        let candidates = StockMajorStartCandidates {
            board: &board,
            rules: &rules,
            wonders: &empty,
        };

        let region = RegionBounds {
            west: 1,
            east: 29,
            south: 1,
            north: 27,
            chopped: ChoppedEdges::default(),
        };
        assert_eq!(region.fertility_penalty(14, 9), 3);
        assert_eq!(candidates.fertility(center, None), Some(16));
        assert_eq!(candidates.fertility(center, Some(region)), Some(15));
        assert_eq!(
            RegionBounds {
                south: 27,
                ..region
            }
            .fertility_penalty(14, 9),
            100
        );

        let region = RegionBounds {
            west: 5,
            east: 13,
            south: 5,
            north: 13,
            chopped: ChoppedEdges::default(),
        };
        let all_chopped = RegionBounds {
            chopped: ChoppedEdges {
                north: true,
                south: true,
                east: true,
                west: true,
            },
            ..region
        };
        assert_eq!(all_chopped.fertility_penalty(14, 9), 12);
        for region in [
            RegionBounds {
                north: 12,
                chopped: ChoppedEdges {
                    north: true,
                    ..Default::default()
                },
                ..region
            },
            RegionBounds {
                south: 6,
                chopped: ChoppedEdges {
                    south: true,
                    ..Default::default()
                },
                ..region
            },
            RegionBounds {
                east: 12,
                chopped: ChoppedEdges {
                    east: true,
                    ..Default::default()
                },
                ..region
            },
            RegionBounds {
                west: 6,
                chopped: ChoppedEdges {
                    west: true,
                    ..Default::default()
                },
                ..region
            },
        ] {
            assert_eq!(candidates.fertility(center, Some(region)), Some(0));
        }
        assert_eq!(region.fertility_penalty(100, 100), 454);
        assert_eq!(
            candidates.fertility(at(&board, 29, 40), Some(region)),
            Some(0)
        );
    }
}
