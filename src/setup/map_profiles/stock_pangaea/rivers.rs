use crate::{
    geography::lake_from_water_knowledge,
    hex::{Board, OwnedRiverEdge as Edge, RiverFlow as Flow, RiverSide as Side},
    ids::{Id, PlotId, RiverId},
    model::{Feature, Terrain},
    query::{is_navigable_water, is_passable_land, is_water},
    rng::Rng,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    East = 0,
    Southeast = 1,
    Southwest = 2,
    West = 3,
    Northwest = 4,
    Northeast = 5,
}

impl Flow {
    const ALL: [Self; 6] = [
        Self::North,
        Self::Northeast,
        Self::Southeast,
        Self::South,
        Self::Southwest,
        Self::Northwest,
    ];

    fn turns(self, steps: usize) -> Self {
        Self::ALL[(self as usize + steps) % Self::ALL.len()]
    }

    fn reference(self) -> Direction {
        match self {
            Self::North | Self::Northwest => Direction::Northwest,
            Self::Northeast => Direction::Northeast,
            Self::Southeast => Direction::East,
            Self::South => Direction::Southwest,
            Self::Southwest => Direction::West,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Segment {
    edge: Edge,
    flow: Flow,
}

#[derive(Debug, PartialEq, Eq)]
struct River {
    id: RiverId,
    segments: Vec<Segment>,
}

#[derive(Clone, Copy)]
enum SourcePass {
    Elevated,
    RandomInland,
    ElevatedWithQuota,
    AnyWithQuota,
}

impl SourcePass {
    const ALL: [Self; 4] = [
        Self::Elevated,
        Self::RandomInland,
        Self::ElevatedWithQuota,
        Self::AnyWithQuota,
    ];

    fn water_radii(self) -> (i32, i32) {
        match self {
            Self::Elevated | Self::RandomInland => (4, 3),
            Self::ElevatedWithQuota | Self::AnyWithQuota => (2, 1),
        }
    }
}

struct Area {
    plots: usize,
    river_edges: usize,
}

#[derive(Default)]
struct RiverPlot {
    area: usize,
    owned: [bool; 3],
    visited: Option<RiverId>,
    freshwater: bool,
}

fn adjacent(board: &Board, id: PlotId, direction: Direction) -> Option<PlotId> {
    let hex = board.hex(id).unwrap();
    board.id_at(hex.neighbor(direction as usize))
}

struct RiverStage<'a> {
    board: &'a Board,
    areas: Vec<Area>,
    plots: Vec<RiverPlot>,
    next_id: u32,
    rivers: Vec<River>,
}

impl<'a> RiverStage<'a> {
    fn new(board: &'a Board) -> Self {
        let geometry = board.geometry();
        let kinds: Vec<_> = board
            .plots
            .iter()
            .map(|plot| {
                let water = is_water(plot);
                let passable = if water {
                    is_navigable_water(plot)
                } else {
                    is_passable_land(plot)
                };
                (water, passable)
            })
            .collect();
        let lakes: Vec<_> = board
            .ids()
            .map(|id| {
                kinds[id.index()].0
                    && lake_from_water_knowledge(geometry, id, |plot| Some(kinds[plot.index()].0))
                        == Some(true)
            })
            .collect();
        let mut plots: Vec<_> = board
            .ids()
            .map(|id| RiverPlot {
                area: usize::MAX,
                freshwater: kinds[id.index()].1
                    && !kinds[id.index()].0
                    && board.neighbors(id).into_iter().chain([id]).any(|plot| {
                        lakes[plot.index()]
                            || board.plots[plot.index()].feature == Some(Feature::Oasis)
                    }),
                ..Default::default()
            })
            .collect();
        let mut areas = Vec::new();
        for id in board.ids() {
            if plots[id.index()].area != usize::MAX {
                continue;
            }
            let area = areas.len();
            plots[id.index()].area = area;
            let mut members = vec![id];
            let mut cursor = 0;
            let mut neighbors = [id; 6];
            while let Some(&plot) = members.get(cursor) {
                cursor += 1;
                for &neighbor in board.neighbors_into(plot, &mut neighbors) {
                    if plots[neighbor.index()].area == usize::MAX
                        && kinds[neighbor.index()] == kinds[id.index()]
                    {
                        plots[neighbor.index()].area = area;
                        members.push(neighbor);
                    }
                }
            }
            areas.push(Area {
                plots: members.len(),
                river_edges: 0,
            });
        }
        Self {
            board,
            plots,
            areas,
            next_id: 0,
            rivers: Vec::new(),
        }
    }

    fn is_water(&self, id: PlotId) -> bool {
        is_water(&self.board.plots[id.index()])
    }

    fn wet(&self, plot: Option<PlotId>) -> bool {
        plot.is_none_or(|plot| self.is_water(plot))
    }

    fn source_guard(&self, pass: SourcePass, id: PlotId, rng: &mut Rng) -> bool {
        let tile = &self.board.plots[id.index()];
        if is_water(tile) {
            return false;
        }
        let elevated = tile.hills || tile.terrain == Terrain::Mountain;
        let area = &self.areas[self.plots[id.index()].area];
        let within_quota = area.river_edges * 12 < area.plots + 12;
        match pass {
            SourcePass::Elevated => elevated,
            SourcePass::RandomInland => {
                !self
                    .board
                    .neighbors(id)
                    .into_iter()
                    .any(|neighbor| is_navigable_water(&self.board.plots[neighbor.index()]))
                    && rng.native_below(8) == 0
            }
            SourcePass::ElevatedWithQuota => elevated && within_quota,
            SourcePass::AnyWithQuota => within_quota,
        }
    }

    fn within_radius(&self, id: PlotId, radius: i32, matches: impl Fn(PlotId) -> bool) -> bool {
        let origin = self.board.hex(id).unwrap();
        for dq in -radius..=radius {
            let min_dr = (-radius).max(-dq - radius);
            let max_dr = radius.min(radius - dq);
            for dr in min_dr..=max_dr {
                let hex = crate::hex::Hex {
                    q: origin.q + dq,
                    r: origin.r + dr,
                };
                if self.board.id_at(hex).is_some_and(&matches) {
                    return true;
                }
            }
        }
        false
    }

    fn inland_corner(&self, id: PlotId, rng: &mut Rng) -> Option<PlotId> {
        let mut corners = [
            Some(id),
            adjacent(self.board, id, Direction::Northeast),
            adjacent(self.board, id, Direction::Northwest),
            adjacent(self.board, id, Direction::West),
        ];
        for cursor in 0..corners.len() {
            let offset = rng.native_below((corners.len() - cursor) as u16) as usize;
            corners.swap(cursor, cursor + offset);
        }
        corners.into_iter().flatten().find(|&corner| {
            !self.is_water(corner)
                && [Direction::East, Direction::Southeast]
                    .into_iter()
                    .all(|bank| {
                        !adjacent(self.board, corner, bank).is_some_and(|plot| self.is_water(plot))
                    })
        })
    }

    fn generate(&mut self, rng: &mut Rng) {
        // This stage runs before natural wonders or cliffs are placed.
        for pass in SourcePass::ALL {
            let (fresh, water) = pass.water_radii();
            for source in self.board.ids() {
                if !self.source_guard(pass, source, rng)
                    || self.within_radius(source, fresh, |plot| self.plots[plot.index()].freshwater)
                    || self.within_radius(source, water, |plot| self.is_water(plot))
                {
                    continue;
                }
                if let Some(corner) = self.inland_corner(source, rng) {
                    self.trace(corner, rng);
                }
            }
        }
    }

    fn elevation(&self, plot: PlotId) -> i32 {
        let tile = &self.board.plots[plot.index()];
        if tile.terrain == Terrain::Mountain {
            4
        } else if tile.hills {
            3
        } else if is_water(tile) {
            1
        } else {
            2
        }
    }

    fn score(&self, plot: PlotId, rng: &mut Rng) -> i32 {
        let mut score = 20 * self.elevation(plot);
        for direction in [
            Direction::East,
            Direction::Southeast,
            Direction::Southwest,
            Direction::West,
            Direction::Northwest,
            Direction::Northeast,
        ] {
            match adjacent(self.board, plot, direction) {
                Some(neighbor) => {
                    let tile = &self.board.plots[neighbor.index()];
                    score += self.elevation(neighbor);
                    if tile.terrain == Terrain::Desert && !tile.hills {
                        score += 4;
                    }
                }
                None => score += 40,
            }
        }
        score + rng.native_below(10) as i32
    }

    fn next_flow(
        &self,
        corner: PlotId,
        previous: Option<Flow>,
        original: Option<Flow>,
        rng: &mut Rng,
    ) -> Option<Flow> {
        let mut best = None;
        let mut best_score = i32::MAX;
        for flow in Flow::ALL {
            if previous.is_some_and(|prev| flow != prev.turns(1) && flow != prev.turns(5))
                || original.is_some_and(|first| flow == first.turns(3))
            {
                continue;
            }
            let Some(plot) = adjacent(self.board, corner, flow.reference()) else {
                continue;
            };
            let weight = if original == Some(flow) { 11 } else { 12 };
            let score = self.score(plot, rng) * weight;
            if score < best_score {
                best = Some(flow);
                best_score = score;
            }
        }
        best
    }

    fn has_edge(&self, owner: PlotId, side: Side) -> bool {
        self.plots[owner.index()].owned[side as usize]
    }

    fn write(&mut self, river: &mut River, edge: Edge, flow: Flow) {
        if river.segments.iter().all(|segment| segment.edge != edge) {
            river.segments.push(Segment { edge, flow });
        }
        let owner = &mut self.plots[edge.owner.index()];
        if owner.owned[edge.side as usize] {
            return;
        }
        owner.owned[edge.side as usize] = true;
        self.areas[owner.area].river_edges += 1;

        let other = edge.opposite(self.board);
        if self.is_water(edge.owner) || other.is_some_and(|plot| self.is_water(plot)) {
            return;
        }
        for plot in [Some(edge.owner), other].into_iter().flatten() {
            if is_passable_land(&self.board.plots[plot.index()]) {
                self.plots[plot.index()].freshwater = true;
            }
        }
    }

    fn step(&mut self, corner: PlotId, river: &mut River, flow: Flow) -> Option<PlotId> {
        use Direction::*;
        use Side::{East as E, Southeast as SE, Southwest as SW};

        let (owner, side) = match flow {
            Flow::North => (corner, E),
            Flow::Northeast => (corner, SE),
            Flow::Southeast => (adjacent(self.board, corner, East)?, SW),
            Flow::South => (adjacent(self.board, corner, Southwest)?, E),
            Flow::Southwest => (corner, SE),
            Flow::Northwest => (corner, SW),
        };
        self.plots[owner.index()].visited = Some(river.id);
        self.write(river, Edge { owner, side }, flow);

        let next = |direction| adjacent(self.board, owner, direction);
        let has = |side| self.has_edge(owner, side);
        let clear = |direction, sides: &[Side]| {
            next(direction).is_some_and(|plot| {
                !self.is_water(plot) && sides.iter().all(|&side| !self.has_edge(plot, side))
            })
        };
        let bank_clear =
            |direction, side| next(direction).is_some_and(|plot| !self.has_edge(plot, side));
        let next_corner = match flow {
            Flow::North => clear(Northeast, &[SW, SE]).then(|| next(Northeast).unwrap()),
            Flow::Northeast => (clear(East, &[SW]) && !has(E)).then_some(owner),
            Flow::Southeast => {
                (clear(Southeast, &[]) && !has(SE) && bank_clear(Southwest, E)).then_some(owner)
            }
            Flow::South => {
                (clear(Southeast, &[]) && !has(SE) && bank_clear(East, SW)).then_some(owner)
            }
            Flow::Southwest => (clear(Southwest, &[E]) && !has(SW)).then_some(owner),
            Flow::Northwest => clear(West, &[SE, E]).then(|| next(West).unwrap()),
        };
        next_corner.filter(|&plot| !self.wet(Some(plot)))
    }

    fn trace(&mut self, mut corner: PlotId, rng: &mut Rng) {
        let id = RiverId(self.next_id);
        self.next_id += 1;
        if self.plots[corner.index()].visited.is_some() {
            return;
        }
        let mut river = River {
            id,
            segments: Vec::new(),
        };
        let mut original = None;
        let mut previous = None;
        loop {
            let Some(flow) = self.next_flow(corner, previous, original, rng) else {
                if original == Some(Flow::Northeast) {
                    for (side, flow) in [
                        (Side::Southeast, Flow::Northeast),
                        (Side::East, Flow::North),
                    ] {
                        self.write(
                            &mut river,
                            Edge {
                                owner: corner,
                                side,
                            },
                            flow,
                        );
                    }
                }
                break;
            };
            original.get_or_insert(flow);
            previous = Some(flow);
            let Some(next) = self.step(corner, &mut river, flow) else {
                break;
            };
            corner = next;
        }
        if !river.segments.is_empty() {
            self.rivers.push(river);
        }
    }
}

pub(in crate::setup::map_profiles) fn generate(board: &mut Board, rng: &mut Rng) {
    let mut stage = RiverStage::new(board);
    stage.generate(rng);
    for river in stage.rivers {
        for segment in river.segments {
            board.register_native_river_edge(segment.edge, segment.flow, river.id);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::{model::Plot, setup::GameConfig};

    #[test]
    fn stepping_places_the_owned_edge_and_reaches_the_next_corner() {
        let board = Board::new(8, 8, true, Plot::default());
        let corner = PlotId(28);
        for (flow, owner, side, next) in [
            (Flow::North, 28, Side::East, 37),
            (Flow::Northeast, 28, Side::Southeast, 28),
            (Flow::Southeast, 29, Side::Southwest, 29),
            (Flow::South, 20, Side::East, 20),
            (Flow::Southwest, 28, Side::Southeast, 28),
            (Flow::Northwest, 28, Side::Southwest, 27),
        ] {
            let mut stage = RiverStage::new(&board);
            let mut river = River {
                id: RiverId(10),
                segments: Vec::new(),
            };
            assert_eq!(stage.step(corner, &mut river, flow), Some(PlotId(next)));
            assert_eq!(
                river.segments,
                [Segment {
                    edge: Edge {
                        owner: PlotId(owner),
                        side
                    },
                    flow
                }]
            );
            assert_eq!(stage.plots[owner as usize].visited, Some(river.id));
            assert_eq!(stage.areas[0].river_edges, 1);
        }
    }

    #[test]
    fn mountains_have_separate_quotas_and_can_share_a_river_membership() {
        let mut board = Board::new(
            10,
            10,
            true,
            Plot {
                terrain: Terrain::Mountain,
                ..Plot::default()
            },
        );
        for index in (0..10).chain(90..100) {
            board.plots[index].terrain = Terrain::Ocean;
        }
        let mut stage = RiverStage::new(&board);
        let mut rng = Rng::stock_gameplay(0x10);
        stage.generate(&mut rng);
        let common = Segment {
            edge: Edge {
                owner: PlotId(65),
                side: Side::Southwest,
            },
            flow: Flow::Southeast,
        };
        for id in [RiverId(13), RiverId(14)] {
            let river = stage.rivers.iter().find(|river| river.id == id).unwrap();
            assert_eq!(river.segments[0], common);
        }
        assert_eq!(stage.areas.len(), 3);
        assert_eq!(stage.areas[stage.plots[65].area].plots, 80);
        let active_owned = stage
            .plots
            .iter()
            .filter(|plot| plot.area == stage.plots[65].area)
            .flat_map(|plot| plot.owned)
            .filter(|&owned| owned)
            .count();
        assert_eq!(stage.areas[stage.plots[65].area].river_edges, active_owned);
        assert!(!stage.plots[65].freshwater);
    }

    #[test]
    fn a_polar_flag_supplies_freshwater_without_a_shared_edge() {
        let mut board = Board::new(
            8,
            8,
            true,
            Plot {
                terrain: Terrain::Mountain,
                ..Plot::default()
            },
        );
        let pole = PlotId(3);
        board.plots[pole.index()].terrain = Terrain::Grassland;
        let mut stage = RiverStage::new(&board);
        let mut previous = River {
            id: RiverId(99),
            segments: Vec::new(),
        };
        stage.write(
            &mut previous,
            Edge {
                owner: PlotId(4),
                side: Side::Southwest,
            },
            Flow::Southeast,
        );
        let mut rng = Rng::stock_gameplay(0x837dde1d);
        stage.trace(pole, &mut rng);
        let edge = Edge {
            owner: pole,
            side: Side::Southeast,
        };
        assert_eq!(edge.opposite(&board), None);
        assert_eq!(
            stage.rivers[0].segments,
            [Segment {
                edge,
                flow: Flow::Northeast
            }]
        );
        assert_eq!(rng.state, 0x185dabde);
        assert!(stage.plots[pole.index()].freshwater);
    }

    #[test]
    fn duel_river_draw_checkpoint() {
        let config = GameConfig {
            map_seed: Some(917431),
            ..GameConfig::default()
        };
        let mut board = Board::new(44, 26, true, Plot::default());
        let mut rng = Rng::stock_gameplay(config.map_seed.unwrap());
        let options = super::super::MapOptions::resolve(&config, &mut rng);
        let land = super::super::generate_base_terrain(&mut board, &mut rng, &options);
        super::super::stamp_duel_continent(&board, &mut rng);
        super::super::place_duel_volcanoes(&board, &land, options.world_age, &mut rng);
        assert_eq!(rng.state, 0x837dde1d);

        generate(&mut board, &mut rng);
        assert_eq!(rng.state, 0x0f3f8eab);
        assert_fixture_rivers(&board);
    }

    pub(in super::super) fn assert_fixture_rivers(board: &Board) {
        let mut counts = [0; 6];
        let mut hash = 0xcbf29ce484222325_u64;
        for &registration in board.river_registrations() {
            let crate::hex::RiverRegistration::Directed { edge, river, flow } = registration else {
                panic!("unexpected authored river registration");
            };
            counts[river.index()] += 1;
            let bytes = edge
                .owner
                .0
                .to_le_bytes()
                .into_iter()
                .chain([edge.side as u8 + 1])
                .chain(river.0.to_le_bytes())
                .chain([flow as u8]);
            for byte in bytes {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            }
        }
        assert_eq!(counts, [10, 22, 27, 12, 14, 19]);
        assert_eq!(hash, 0x2deaa042132ffd5c);
        assert_eq!(board.river_edges.len(), 104);
        assert_eq!(board.plots.iter().filter(|tile| tile.river).count(), 105);
    }
}
