use std::cmp::Reverse;
use std::collections::{BTreeMap, VecDeque};

use super::{WonderId, WonderInstance, water::MAX_LAKE_PLOTS, wonder_passable};
use crate::{
    hex::{Board, HexGeometry},
    ids::PlotId,
    query::{is_navigable_water, is_water},
};

const BODY: u8 = 255;
const OUTSIDE: u8 = 254;

const SHORE: u8 = 253;
const DEEP: u8 = 252;
const DEEP_FRINGE: u8 = 251;
const SEA_CORE: u8 = 250;
const MAX_SEA_REGIONS: u8 = 249;

const OCEAN_EDGE: u8 = 0;
const IMPASSABLE: u8 = 1;

// Hex::DIRECTIONS indices in stock enqueue order.
const FLOOD_ORDER: [usize; 6] = [5, 3, 1, 2, 0, 4];
const MERGE_ORDER: [usize; 6] = [5, 4, 3, 2, 1, 0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WaterRole {
    Lake,
    Sea,
    Ocean,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct WaterTerritory {
    pub(super) role: WaterRole,
    pub(super) plots: Vec<PlotId>,
}

/// Physical water territory membership for stock Duel Pangaea and Standard Continents.
/// Any water left unassigned by the split is available to the ordinary territory fallback.
pub(super) fn partition(
    board: &Board,
    wonders: &BTreeMap<WonderId, WonderInstance>,
) -> Vec<WaterTerritory> {
    let mut split = Split::new(board.geometry());
    for (mark, plot) in split.marks.iter_mut().zip(&board.plots) {
        if is_water(plot) {
            *mark = BODY;
        }
    }

    let mut bodies = Vec::new();
    let mut territories = Vec::new();
    for plot in split.plots() {
        if split.mark(plot) == BODY {
            let body = split.paint_component(plot, BODY, OUTSIDE, FLOOD_ORDER);
            if body.len() <= MAX_LAKE_PLOTS {
                territories.push(territory(WaterRole::Lake, body));
            } else {
                bodies.push(body);
            }
        }
    }
    bodies.sort_by_key(|body| (Reverse(body.len()), body[0]));
    for body in bodies {
        split.marks.fill(OUTSIDE);
        split.paint(&body, BODY);
        split.find_seas(&mut territories);
        split.find_oceans(board, wonders, &mut territories);
    }
    territories
}

fn territory(role: WaterRole, mut plots: Vec<PlotId>) -> WaterTerritory {
    plots.sort_unstable();
    WaterTerritory { role, plots }
}

#[derive(Clone, Copy)]
struct Step {
    plot: PlotId,
    depth: usize,
}

impl Step {
    fn seed(plot: PlotId) -> Self {
        Self { plot, depth: 0 }
    }
}

struct Split {
    geometry: HexGeometry,
    marks: Vec<u8>,
}

impl Split {
    fn new(geometry: HexGeometry) -> Self {
        Self {
            geometry,
            marks: vec![OUTSIDE; geometry.plot_count()],
        }
    }

    fn plots(&self) -> impl Iterator<Item = PlotId> + use<> {
        (0..self.marks.len() as u32).map(PlotId)
    }

    fn mark(&self, plot: PlotId) -> u8 {
        self.marks[plot.0 as usize]
    }

    fn set(&mut self, plot: PlotId, mark: u8) {
        self.marks[plot.0 as usize] = mark;
    }

    fn paint(&mut self, plots: &[PlotId], mark: u8) {
        for &plot in plots {
            self.set(plot, mark);
        }
    }

    fn paint_component(
        &mut self,
        origin: PlotId,
        old: u8,
        new: u8,
        order: [usize; 6],
    ) -> Vec<PlotId> {
        let mut component = vec![origin];
        self.set(origin, new);
        let mut next = 0;
        while let Some(&plot) = component.get(next) {
            for neighbor in neighbors(self.geometry, plot, order) {
                if self.mark(neighbor) == old {
                    self.set(neighbor, new);
                    component.push(neighbor);
                }
            }
            next += 1;
        }
        component
    }

    fn seed_boundary(&mut self, old: u8, bordering: u8, new: u8, queue: &mut VecDeque<Step>) {
        for plot in self.plots() {
            if self.mark(plot) == old
                && neighbors(self.geometry, plot, FLOOD_ORDER)
                    .any(|neighbor| self.mark(neighbor) == bordering)
            {
                self.set(plot, new);
                queue.push_back(Step::seed(plot));
            }
        }
    }

    /// A capped wave counts its seeds as the first layer.
    fn grow(
        &mut self,
        queue: &mut VecDeque<Step>,
        target: u8,
        layers: usize,
        mut leaf: impl FnMut(Step),
    ) {
        while let Some(step) = queue.pop_front() {
            if step.depth + 1 >= layers {
                continue;
            }
            let mark = self.mark(step.plot);
            let old_len = queue.len();
            for plot in neighbors(self.geometry, step.plot, FLOOD_ORDER) {
                if self.mark(plot) == target {
                    self.set(plot, mark);
                    queue.push_back(Step {
                        plot,
                        depth: step.depth + 1,
                    });
                }
            }
            if step.depth > 0 && queue.len() == old_len {
                leaf(step);
            }
        }
    }

    fn seed_and_grow(&mut self, old: u8, bordering: u8, new: u8, target: u8, layers: usize) {
        let mut queue = VecDeque::new();
        self.seed_boundary(old, bordering, new, &mut queue);
        self.grow(&mut queue, target, layers, |_| {});
    }

    fn retain_components(&mut self, old: u8, new: u8, min_size: usize, rejected: u8) {
        for plot in self.plots() {
            if self.mark(plot) == old {
                let component = self.paint_component(plot, old, new, FLOOD_ORDER);
                if component.len() < min_size {
                    self.paint(&component, rejected);
                }
            }
        }
    }

    fn emit_mark(&mut self, mark: u8, role: WaterRole, territories: &mut Vec<WaterTerritory>) {
        let mut plots = Vec::new();
        for plot in self.plots() {
            if self.mark(plot) == mark {
                self.set(plot, OUTSIDE);
                plots.push(plot);
            }
        }
        if !plots.is_empty() {
            territories.push(WaterTerritory { role, plots });
        }
    }

    fn find_seas(&mut self, territories: &mut Vec<WaterTerritory>) {
        self.seed_and_grow(BODY, OUTSIDE, SHORE, BODY, 3);
        self.retain_components(BODY, DEEP, 5, SHORE);
        self.seed_and_grow(SHORE, DEEP, DEEP_FRINGE, SHORE, 3);
        self.seed_and_grow(DEEP_FRINGE, SHORE, BODY, SHORE, 2);
        self.retain_components(SHORE, SEA_CORE, 5, BODY);

        let mut queue = VecDeque::new();
        self.seed_boundary(DEEP_FRINGE, BODY, DEEP_FRINGE, &mut queue);
        self.seed_boundary(SEA_CORE, BODY, SEA_CORE, &mut queue);
        self.grow(&mut queue, BODY, usize::MAX, |_| {});
        self.seed_boundary(SEA_CORE, OUTSIDE, SHORE, &mut queue);
        queue.clear();

        let mut sea_count = 0;
        for plot in self.plots() {
            if self.mark(plot) == SEA_CORE {
                let component = self.paint_component(plot, SEA_CORE, sea_count, FLOOD_ORDER);
                if component.len() < 3 || sea_count == MAX_SEA_REGIONS {
                    self.paint(&component, SHORE);
                } else {
                    sea_count += 1;
                }
            }
        }
        for mark in 0..sea_count {
            self.seed_boundary(mark, SHORE, mark, &mut queue);
        }
        self.grow(&mut queue, SHORE, usize::MAX, |_| {});
        for mark in 0..sea_count {
            self.emit_mark(mark, WaterRole::Sea, territories);
        }
        for plot in self.plots() {
            if self.mark(plot) == SHORE {
                let plots = self.paint_component(plot, SHORE, OUTSIDE, FLOOD_ORDER);
                territories.push(territory(WaterRole::Sea, plots));
            }
        }
    }

    fn find_oceans(
        &mut self,
        board: &Board,
        wonders: &BTreeMap<WonderId, WonderInstance>,
        territories: &mut Vec<WaterTerritory>,
    ) {
        for mark in &mut self.marks {
            if matches!(*mark, DEEP | DEEP_FRINGE) {
                *mark = BODY;
            }
        }
        let baseline = self.marks.clone();
        for plot in self.plots() {
            if self.mark(plot) == BODY
                && (!is_navigable_water(board.get(plot).unwrap())
                    || !wonder_passable(wonders, plot))
            {
                self.set(plot, IMPASSABLE);
            }
        }

        let mut queue = VecDeque::new();
        let mut leaves = Vec::new();
        self.seed_boundary(BODY, OUTSIDE, OCEAN_EDGE, &mut queue);
        self.seed_boundary(BODY, IMPASSABLE, OCEAN_EDGE, &mut queue);
        self.grow(&mut queue, BODY, usize::MAX, |step| leaves.push(step));
        if leaves.is_empty() {
            self.emit_mark(OCEAN_EDGE, WaterRole::Sea, territories);
            return;
        }

        self.marks = baseline;
        for step in leaves.drain(..).filter(|step| step.depth >= 4) {
            self.set(step.plot, OCEAN_EDGE);
        }
        let mut next_mark = 1;
        for plot in self.plots() {
            if self.mark(plot) == OCEAN_EDGE {
                // The two high markers stay reserved for body and outside.
                if next_mark == OUTSIDE {
                    break;
                }
                self.paint_component(plot, OCEAN_EDGE, next_mark, FLOOD_ORDER);
                next_mark += 1;
            }
        }
        for plot in self.plots() {
            let mark = self.mark(plot);
            if (1..next_mark).contains(&mark) {
                queue.push_back(Step::seed(plot));
            } else if mark == OCEAN_EDGE {
                self.set(plot, BODY);
            }
        }
        self.grow(&mut queue, BODY, usize::MAX, |step| leaves.push(step));
        for step in leaves.into_iter().take_while(|step| step.depth <= 2) {
            self.merge_at_leaf(step.plot, next_mark);
        }
        for mark in 1..next_mark {
            self.emit_mark(mark, WaterRole::Ocean, territories);
        }
    }

    fn merge_at_leaf(&mut self, plot: PlotId, next_mark: u8) {
        let mark = self.mark(plot);
        let regions = 1..next_mark;
        if !regions.contains(&mark) {
            return;
        }
        for neighbor in neighbors(self.geometry, plot, MERGE_ORDER) {
            let other = self.mark(neighbor);
            if other != mark && regions.contains(&other) {
                self.paint_component(plot, other, mark, MERGE_ORDER);
            }
        }
    }
}

fn neighbors(
    geometry: HexGeometry,
    plot: PlotId,
    order: [usize; 6],
) -> impl Iterator<Item = PlotId> {
    let hex = geometry.hex(plot).unwrap();
    order
        .into_iter()
        .filter_map(move |direction| geometry.id_at(hex.neighbor(direction)))
        .filter(move |&neighbor| neighbor != plot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        geography::NaturalWonder,
        model::{Feature, MapSize, Plot, Terrain},
        rules::Ruleset,
        setup::{GameConfig, MapProfile, Rainfall, new_game},
    };

    fn water_row(tiles: &str, wrap: bool) -> Board {
        let mut board = Board::new(tiles.len() as u32, 1, wrap, Plot::default());
        for (plot, tile) in board.plots.iter_mut().zip(tiles.bytes()) {
            match tile {
                b'.' => (),
                b'w' => plot.terrain = Terrain::Ocean,
                b'c' => plot.terrain = Terrain::Coast,
                b'i' => {
                    plot.terrain = Terrain::Ocean;
                    plot.feature = Some(Feature::Ice);
                }
                _ => panic!("invalid fixture tile"),
            }
        }
        board
    }

    fn keyed_sizes(territories: &[WaterTerritory]) -> Vec<(WaterRole, u32, usize)> {
        territories
            .iter()
            .map(|territory| (territory.role, territory.plots[0].0, territory.plots.len()))
            .collect()
    }

    #[test]
    fn wrapped_water_counts_coast_ocean_and_ice_as_one_lake_or_sea() {
        let mut board = water_row("c...wwwwwwwi", true);
        let wonders = BTreeMap::new();
        assert_eq!(
            keyed_sizes(&partition(&board, &wonders)),
            [(WaterRole::Lake, 0, 9)]
        );
        board.get_mut(PlotId(3)).unwrap().terrain = Terrain::Coast;
        let territories = partition(&board, &wonders);
        assert_eq!(keyed_sizes(&territories), [(WaterRole::Sea, 0, 10)]);
        assert_eq!(
            territories[0].plots,
            [0, 3, 4, 5, 6, 7, 8, 9, 10, 11].map(PlotId)
        );
    }

    #[test]
    fn larger_non_lakes_split_first_and_equal_sizes_keep_row_major_order() {
        let board = water_row(".wwwwwwwwww.ciwwwwwwwwwwww.wwwwwwwwww.", false);
        let territories = partition(&board, &BTreeMap::new());
        assert_eq!(
            keyed_sizes(&territories),
            [
                (WaterRole::Ocean, 12, 14),
                (WaterRole::Sea, 1, 10),
                (WaterRole::Sea, 27, 10),
            ]
        );
        assert_eq!(
            territories[0].plots,
            (12..26).map(PlotId).collect::<Vec<_>>()
        );
    }

    #[test]
    fn queue_marking_pins_seed_order_depth_cap_and_leaf_order() {
        let geometry = HexGeometry::new(7, 1, false).unwrap();
        let mut split = Split::new(geometry);
        split.marks = vec![10, BODY, BODY, BODY, BODY, BODY, 20];
        let mut queue = VecDeque::from([Step::seed(PlotId(6)), Step::seed(PlotId(0))]);
        let mut leaves = Vec::new();
        split.grow(&mut queue, BODY, 3, |step| leaves.push(step));
        assert_eq!(split.marks, [10, 10, 10, BODY, 20, 20, 20]);
        assert!(leaves.is_empty());
        let mut queue = VecDeque::from([Step::seed(PlotId(4)), Step::seed(PlotId(2))]);
        split.grow(&mut queue, BODY, usize::MAX, |step| {
            leaves.push(step);
        });
        assert_eq!(split.marks, [10, 10, 10, 20, 20, 20, 20]);
        assert_eq!(leaves.len(), 1);
        assert_eq!((leaves[0].plot, leaves[0].depth), (PlotId(3), 1));
    }

    #[test]
    fn native_neighbor_order_is_preserved_in_flood_leaves() {
        let geometry = HexGeometry::new(3, 3, false).unwrap();
        let mut split = Split::new(geometry);
        let origin = PlotId(4);
        let expected = [8, 3, 2, 1, 5, 7].map(PlotId);
        split.paint(&expected, BODY);
        split.set(origin, 0);
        let mut queue = VecDeque::from([Step::seed(origin)]);
        let mut leaves = Vec::new();
        split.grow(&mut queue, BODY, usize::MAX, |step| leaves.push(step.plot));
        assert_eq!(leaves, expected);
    }

    #[test]
    fn shallow_leaves_leave_water_for_fallback() {
        let board = water_row(".wwwwwiwwwww.", false);
        assert!(partition(&board, &BTreeMap::new()).is_empty());
    }

    #[test]
    fn an_impassable_water_wonder_can_leave_water_for_fallback() {
        let board = water_row(".wwwwwccwwww.", false);
        let mut wonders = BTreeMap::from([(
            WonderId(0),
            WonderInstance {
                kind: NaturalWonder::GreatBarrierReef,
                tiles: [PlotId(6), PlotId(7)].into(),
            },
        )]);
        assert_eq!(
            keyed_sizes(&partition(&board, &wonders)),
            [(WaterRole::Ocean, 1, 11)]
        );
        wonders.get_mut(&WonderId(0)).unwrap().kind = NaturalWonder::GalapagosIslands;
        assert!(partition(&board, &wonders).is_empty());
    }

    #[test]
    fn merging_at_a_leaf_takes_only_neighboring_components_of_each_region() {
        let mut split = Split::new(HexGeometry::new(6, 1, false).unwrap());
        split.marks = vec![2, 2, 1, 3, OUTSIDE, 3];
        split.merge_at_leaf(PlotId(2), 4);
        assert_eq!(split.marks, [1, 1, 1, 1, OUTSIDE, 3]);
    }

    #[test]
    fn no_positive_depth_leaves_yield_a_sea_without_impassable_water() {
        let board = water_row(".wiw.", false);
        let mut split = Split::new(board.geometry());
        split.paint(&[PlotId(1), PlotId(2), PlotId(3)], DEEP);
        let mut territories = Vec::new();
        split.find_oceans(&board, &BTreeMap::new(), &mut territories);
        assert_eq!(
            territories,
            [WaterTerritory {
                role: WaterRole::Sea,
                plots: vec![PlotId(1), PlotId(3)],
            }]
        );
        assert_eq!(split.mark(PlotId(2)), IMPASSABLE);
    }

    #[test]
    fn off_board_neighbors_do_not_seed_a_boundary() {
        let board = water_row("wwwwwwwwww", false);
        assert!(partition(&board, &BTreeMap::new()).is_empty());
    }

    #[test]
    fn wet_duel_pangaea_matches_native_water_territories() {
        let game = new_game(
            &Ruleset::stock(),
            GameConfig {
                map_size: MapSize::Duel,
                map_profile: MapProfile::Pangaea,
                width: 44,
                height: 26,
                seed: 591_945,
                map_seed: Some(917_431),
                rainfall: Rainfall::Wet,
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let wonders = &game.systems.geography.wonders;
        assert!(
            wonders
                .values()
                .any(|wonder| wonder.kind == NaturalWonder::GalapagosIslands)
        );
        let territories = partition(&game.board, wonders);
        let mut sizes = keyed_sizes(&territories);
        sizes.sort_unstable_by_key(|&(_, origin, _)| origin);
        assert_eq!(
            sizes,
            [
                (WaterRole::Ocean, 0, 660),
                (WaterRole::Sea, 200, 17),
                (WaterRole::Lake, 337, 3),
                (WaterRole::Lake, 373, 4),
                (WaterRole::Lake, 512, 3),
                (WaterRole::Lake, 683, 3),
                (WaterRole::Sea, 713, 7),
                (WaterRole::Lake, 854, 3),
                (WaterRole::Lake, 1116, 2),
            ]
        );
        let mut membership = Vec::new();
        for territory in &territories {
            let role = match territory.role {
                WaterRole::Lake => 0,
                WaterRole::Sea => 1,
                WaterRole::Ocean => 2,
            };
            membership.extend(
                territory
                    .plots
                    .iter()
                    .map(|&plot| (plot, territory.plots[0], role)),
            );
        }
        membership.sort_unstable();
        assert!(
            membership.iter().map(|&(plot, _, _)| plot).eq(game
                .board
                .ids()
                .filter(|&plot| is_water(game.board.get(plot).unwrap())))
        );
        let hash = membership
            .iter()
            .flat_map(|&(plot, first, role)| {
                plot.0
                    .to_le_bytes()
                    .into_iter()
                    .chain(first.0.to_le_bytes())
                    .chain([role])
            })
            .fold(0xcbf29ce484222325u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        assert_eq!(hash, 0x7b41f9341765497b);
        let ice_roles: Vec<_> = membership
            .iter()
            .filter_map(|&(plot, _, role)| {
                (game.board.get(plot).unwrap().feature == Some(Feature::Ice)).then_some(role)
            })
            .collect();
        assert_eq!(ice_roles.len(), 257);
        assert!(ice_roles.iter().all(|&role| role == 2));
    }
}
