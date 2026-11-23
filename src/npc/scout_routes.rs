use super::{PolicyFacts, UnitMission};
use crate::{
    engine::Command,
    hex::HexGeometry,
    ids::{Id, PlotId, UnitId},
    query::{MovementCapabilities, is_water, terrain_entry_allowed},
    rules::Domain,
};
use std::{
    cell::{Cell, OnceCell},
    collections::{BTreeMap, BTreeSet},
};

const MAX_CONTINUATION_STEPS: u8 = 12;
const UNREACHED: u8 = u8::MAX;
// Cache plot eligibility within one search. A blocked edge can be retried from another neighbor.
const UNENTERABLE: u8 = u8::MAX - 1;

#[derive(Default)]
pub(crate) struct ScoutRoutes(BTreeMap<UnitId, BTreeSet<PlotId>>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum RememberedSurface {
    Unchecked,
    Unknown,
    Land,
    Water,
}

struct RouteSearch<'a, 'g> {
    facts: &'a PolicyFacts<'g>,
    geometry: HexGeometry,
    occupied: BTreeSet<PlotId>,
    blocked: BTreeSet<PlotId>,
    surfaces: OnceCell<Vec<Cell<RememberedSurface>>>,
}

impl RouteSearch<'_, '_> {
    #[inline]
    fn surface(&self, plot: PlotId) -> RememberedSurface {
        let surfaces = self.surfaces.get_or_init(|| {
            vec![Cell::new(RememberedSurface::Unchecked); self.geometry.plot_count()]
        });
        let mark = &surfaces[plot.index()];
        let remembered = mark.get();
        if remembered != RememberedSurface::Unchecked {
            return remembered;
        }
        let remembered = match self.facts.known_plot(plot) {
            Some(tile) if is_water(tile) => RememberedSurface::Water,
            Some(_) => RememberedSurface::Land,
            None => RememberedSurface::Unknown,
        };
        mark.set(remembered);
        remembered
    }

    fn open_edge(&self, caps: &MovementCapabilities, from: PlotId, to: PlotId) -> bool {
        match caps.domain {
            Domain::Land => {
                let from_water = self.surface(from) == RememberedSurface::Water;
                let to_water = self.surface(to) == RememberedSurface::Water;
                from_water == to_water || !self.facts.scout_cliff_blocks(from, to)
            }
            Domain::Sea => self.facts.scout_naval_edge(from, to),
            Domain::Air => false,
        }
    }

    fn passable(&self, caps: &MovementCapabilities, plot: PlotId) -> bool {
        !self.blocked.contains(&plot)
            && self
                .facts
                .known_plot(plot)
                .is_some_and(|tile| terrain_entry_allowed(caps, tile))
    }
}

impl ScoutRoutes {
    pub(crate) fn for_choices<'a>(
        facts: &PolicyFacts<'_>,
        choices: impl Iterator<Item = &'a Command>,
    ) -> Self {
        let Some(geometry) = facts.geometry() else {
            return Self::default();
        };
        let charted = facts.scout_has_charted_board(geometry);
        let mut offered = BTreeMap::<_, BTreeSet<_>>::new();
        for command in choices {
            if let Command::MoveUnit { unit, to } = command
                && let Some(UnitMission::Scout { return_to }) = facts.mission(*unit)
                && (return_to.is_some() || !charted)
            {
                offered.entry((*unit, return_to)).or_default().insert(*to);
            }
        }
        let knows = |plot| facts.known_plot(plot).is_some();
        offered.retain(|(_, home), destinations| {
            home.is_some()
                || destinations.len() > 1
                    && !destinations
                        .iter()
                        .any(|&plot| !knows(plot) || borders_unknown(geometry, plot, knows))
        });
        if offered.is_empty() {
            return Self::default();
        }

        let search = RouteSearch {
            facts,
            geometry,
            occupied: facts.scout_occupied_plots(),
            blocked: facts.scout_blocked_plots(),
            surfaces: OnceCell::new(),
        };

        let mut preferred = BTreeMap::new();
        let mut reached = Vec::new();
        for ((unit, home), destinations) in offered {
            let (Some(caps), Some(origin)) =
                (facts.scout_capabilities(unit), facts.scout_origin(unit))
            else {
                continue;
            };
            if reached.is_empty() {
                reached.resize(geometry.plot_count(), UNREACHED);
            } else {
                reached.fill(UNREACHED);
            }
            let best = match home {
                Some(home) => {
                    let include_home = !facts.scout_returns_to_ring(unit, home);
                    return_steps(
                        &search,
                        &caps,
                        origin,
                        home,
                        include_home,
                        &destinations,
                        &mut reached,
                    )
                }
                None => exploration_steps(&search, &caps, origin, &destinations, &mut reached),
            };
            if !best.is_empty() {
                preferred.insert(unit, best);
            }
        }
        Self(preferred)
    }

    pub(crate) fn preferred(&self, unit: UnitId, to: PlotId) -> Option<bool> {
        self.0.get(&unit).map(|plots| plots.contains(&to))
    }
}

fn return_steps(
    search: &RouteSearch<'_, '_>,
    caps: &MovementCapabilities,
    origin: PlotId,
    home: PlotId,
    include_home: bool,
    offered: &BTreeSet<PlotId>,
    reached: &mut [u8],
) -> BTreeSet<PlotId> {
    let geometry = search.geometry;
    // Offered first steps can share a tile with a compatible unit. If an
    // occupied offered tile enters the search, that layer ends the search.
    let enterable = |plot| {
        plot != origin
            && (!search.occupied.contains(&plot) || offered.contains(&plot))
            && search.passable(caps, plot)
    };

    // Search back from the report ring. The first layer with an offered move
    // gives every shortest continuation. Excluding the origin avoids scoring
    // a dead end by routing back through the Scout's current tile.
    let mut adjacent = [PlotId(0); 6];
    let mut layer: Vec<_> = include_home
        .then_some(home)
        .into_iter()
        .chain(geometry.neighbors_into(home, &mut adjacent).iter().copied())
        .filter(|&plot| {
            if let Some(depth) = reached.get_mut(plot.index())
                && enterable(plot)
                && (include_home || !search.occupied.contains(&plot))
            {
                *depth = 0;
                return true;
            }
            false
        })
        .collect();
    let mut next_layer = Vec::new();
    let mut steps = 0;
    loop {
        let best: BTreeSet<_> = layer
            .iter()
            .copied()
            .filter(|plot| offered.contains(plot))
            .collect();
        if !best.is_empty() || layer.is_empty() || steps == MAX_CONTINUATION_STEPS {
            return best;
        }
        steps += 1;
        for to in layer.drain(..) {
            for &from in geometry.neighbors_into(to, &mut adjacent) {
                let depth = &mut reached[from.index()];
                if *depth != UNREACHED {
                    continue;
                }
                if !enterable(from) {
                    *depth = UNENTERABLE;
                } else if search.open_edge(caps, from, to) {
                    *depth = steps;
                    next_layer.push(from);
                }
            }
        }
        std::mem::swap(&mut layer, &mut next_layer);
    }
}

fn borders_unknown(
    geometry: HexGeometry,
    plot: PlotId,
    mut knows: impl FnMut(PlotId) -> bool,
) -> bool {
    let mut neighbors = [PlotId(0); 6];
    geometry
        .neighbors_into(plot, &mut neighbors)
        .iter()
        .any(|&neighbor| !knows(neighbor))
}

fn exploration_steps(
    search: &RouteSearch<'_, '_>,
    caps: &MovementCapabilities,
    origin: PlotId,
    offered: &BTreeSet<PlotId>,
    reached: &mut [u8],
) -> BTreeSet<PlotId> {
    // Each offer begins at depth zero, including distant tunnel exits.
    // Exclude the origin from continuations unless it is itself offered.
    if let Some(depth) = reached.get_mut(origin.index()) {
        *depth = UNENTERABLE;
    }
    let mut layer = Vec::new();
    for &plot in offered {
        if let Some(depth) = reached.get_mut(plot.index()) {
            *depth = 0;
            layer.push(plot);
        }
    }

    let geometry = search.geometry;
    let knows = |plot| search.surface(plot) != RememberedSurface::Unknown;
    let mut next_layer = Vec::new();
    let mut adjacent = [PlotId(0); 6];
    let mut steps = 0;
    // for_choices has already established that none of the offers borders
    // unknown terrain.
    loop {
        if layer.is_empty() {
            return BTreeSet::new();
        }
        // Resolve the first continuation layer before expanding into a second.
        if steps == 1 {
            next_layer.extend(
                layer
                    .iter()
                    .copied()
                    .filter(|&plot| borders_unknown(geometry, plot, knows)),
            );
            if !next_layer.is_empty() {
                std::mem::swap(&mut layer, &mut next_layer);
                next_layer.clear();
                break;
            }
        }
        let mut found_frontier = false;
        layer.retain(|&plot| {
            let neighbors = geometry.neighbors_into(plot, &mut adjacent);
            let frontier = steps > 1 && neighbors.iter().any(|&next| !knows(next));
            found_frontier |= frontier;
            if found_frontier || steps == MAX_CONTINUATION_STEPS {
                return frontier;
            }
            for &next in neighbors {
                let depth = &mut reached[next.index()];
                if *depth != UNREACHED {
                    continue;
                }
                if search.occupied.contains(&next) || !search.passable(caps, next) {
                    *depth = UNENTERABLE;
                } else if search.open_edge(caps, plot, next) {
                    *depth = steps + 1;
                    next_layer.push(next);
                }
            }
            false
        });
        if found_frontier {
            // Earlier plots in this layer may have staged deeper visits.
            next_layer.clear();
            break;
        }
        if steps == MAX_CONTINUATION_STEPS {
            return BTreeSet::new();
        }
        steps += 1;
        std::mem::swap(&mut layer, &mut next_layer);
    }

    // Every preceding plot one step closer to an offer is part of a shortest
    // route if its edge is open in the original travel direction.
    for previous_step in (0..steps).rev() {
        for to in layer.drain(..) {
            for &from in geometry.neighbors_into(to, &mut adjacent) {
                let depth = &mut reached[from.index()];
                if *depth == previous_step && search.open_edge(caps, from, to) {
                    *depth = UNREACHED;
                    next_layer.push(from);
                }
            }
        }
        std::mem::swap(&mut layer, &mut next_layer);
    }
    layer.into_iter().collect()
}
