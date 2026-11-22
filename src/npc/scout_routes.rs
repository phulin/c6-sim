use super::{PolicyFacts, UnitMission};
use crate::{
    engine::Command,
    hex::HexGeometry,
    ids::{PlotId, UnitId},
    query::{MovementCapabilities, terrain_entry_allowed},
    rules::Domain,
};
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

const MAX_CONTINUATION_STEPS: u32 = 12;

#[derive(Default)]
pub(crate) struct ScoutRoutes(BTreeMap<UnitId, BTreeSet<PlotId>>);

struct Obstacles {
    occupied: BTreeSet<PlotId>,
    blocked: BTreeSet<PlotId>,
}

impl Obstacles {
    fn passable(&self, facts: &PolicyFacts<'_>, caps: &MovementCapabilities, plot: PlotId) -> bool {
        !self.blocked.contains(&plot)
            && facts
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
        let mut offered = BTreeMap::<_, BTreeSet<_>>::new();
        for command in choices {
            if let Command::MoveUnit { unit, to } = command
                && let Some(UnitMission::Scout { return_to }) = facts.mission(*unit)
            {
                offered.entry((*unit, return_to)).or_default().insert(*to);
            }
        }
        offered.retain(|(_, home), destinations| {
            home.is_some()
                || destinations.len() > 1
                    && !destinations.iter().any(|&plot| {
                        facts.known_plot(plot).is_none() || borders_unknown(facts, geometry, plot)
                    })
        });
        if offered.is_empty() {
            return Self::default();
        }

        let obstacles = Obstacles {
            occupied: facts.scout_occupied_plots(),
            blocked: facts.scout_blocked_plots(),
        };

        let mut preferred = BTreeMap::new();
        for ((unit, home), destinations) in offered {
            let (Some(caps), Some(origin)) =
                (facts.scout_capabilities(unit), facts.scout_origin(unit))
            else {
                continue;
            };
            let best = match home {
                Some(home) => return_steps(
                    facts,
                    geometry,
                    &caps,
                    origin,
                    home,
                    &destinations,
                    &obstacles,
                ),
                None => {
                    exploration_steps(facts, geometry, &caps, origin, &destinations, &obstacles)
                }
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

fn open_edge(
    facts: &PolicyFacts<'_>,
    caps: &MovementCapabilities,
    from: PlotId,
    to: PlotId,
) -> bool {
    match caps.domain {
        Domain::Land => !facts.scout_cliff_blocks(from, to),
        Domain::Sea => facts.scout_naval_edge(from, to),
        Domain::Air => false,
    }
}

fn return_steps(
    facts: &PolicyFacts<'_>,
    geometry: HexGeometry,
    caps: &MovementCapabilities,
    origin: PlotId,
    home: PlotId,
    offered: &BTreeSet<PlotId>,
    obstacles: &Obstacles,
) -> BTreeSet<PlotId> {
    // Offered first steps can share a tile with a compatible unit. If an
    // occupied offered tile enters the search, that layer ends the search.
    let enterable = |plot| {
        plot != origin
            && (!obstacles.occupied.contains(&plot) || offered.contains(&plot))
            && obstacles.passable(facts, caps, plot)
    };

    // Search back from the report ring. The first layer with an offered move
    // gives every shortest continuation. Excluding the origin avoids scoring
    // a dead end by routing back through the Scout's current tile.
    let mut frontier: Vec<_> = std::iter::once(home)
        .chain(geometry.neighbors(home))
        .filter(|&plot| geometry.hex(plot).is_some() && enterable(plot))
        .collect();
    let mut visited: BTreeSet<_> = frontier.iter().copied().collect();
    let mut steps = 0;
    loop {
        let best: BTreeSet<_> = frontier
            .iter()
            .copied()
            .filter(|plot| offered.contains(plot))
            .collect();
        if !best.is_empty() || frontier.is_empty() || steps == MAX_CONTINUATION_STEPS {
            return best;
        }
        frontier = frontier
            .into_iter()
            .flat_map(|to| {
                geometry
                    .neighbors(to)
                    .into_iter()
                    .filter(move |&from| enterable(from) && open_edge(facts, caps, from, to))
            })
            .filter(|&plot| visited.insert(plot))
            .collect();
        steps += 1;
    }
}

fn borders_unknown(facts: &PolicyFacts<'_>, geometry: HexGeometry, plot: PlotId) -> bool {
    let mut neighbors = [PlotId(0); 6];
    geometry
        .neighbors_into(plot, &mut neighbors)
        .iter()
        .any(|neighbor| facts.known_plot(*neighbor).is_none())
}

fn exploration_steps(
    facts: &PolicyFacts<'_>,
    geometry: HexGeometry,
    caps: &MovementCapabilities,
    origin: PlotId,
    offered: &BTreeSet<PlotId>,
    obstacles: &Obstacles,
) -> BTreeSet<PlotId> {
    // Record the shortest distance from any offer. Tunnels can offer more
    // moves than the six adjacent plots, so the distance is independent of
    // the number of offers. Exclude the origin from continuations.
    let mut reached: BTreeMap<_, _> = offered.iter().map(|&plot| (plot, 0)).collect();
    reached.entry(origin).or_insert(u32::MAX);
    let mut layer: Vec<_> = offered.iter().copied().collect();
    let mut next_layer = Vec::new();
    let mut adjacent = [PlotId(0); 6];
    let mut steps = 0;
    loop {
        let frontier: Vec<_> = layer
            .iter()
            .copied()
            .filter(|&plot| borders_unknown(facts, geometry, plot))
            .collect();
        if !frontier.is_empty() {
            layer = frontier;
            break;
        }
        if layer.is_empty() || steps == MAX_CONTINUATION_STEPS {
            return BTreeSet::new();
        }
        steps += 1;
        for plot in layer.drain(..) {
            for &next in geometry.neighbors_into(plot, &mut adjacent) {
                if let Entry::Vacant(entry) = reached.entry(next)
                    && !obstacles.occupied.contains(&next)
                    && obstacles.passable(facts, caps, next)
                    && open_edge(facts, caps, plot, next)
                {
                    entry.insert(steps);
                    next_layer.push(next);
                }
            }
        }
        std::mem::swap(&mut layer, &mut next_layer);
    }

    // Every preceding plot one step closer to an offer is part of a shortest
    // route if its edge is open in the original travel direction.
    for previous_step in (0..steps).rev() {
        for to in layer.drain(..) {
            for &from in geometry.neighbors_into(to, &mut adjacent) {
                if let Entry::Occupied(entry) = reached.entry(from)
                    && *entry.get() == previous_step
                    && open_edge(facts, caps, from, to)
                {
                    entry.remove();
                    next_layer.push(from);
                }
            }
        }
        std::mem::swap(&mut layer, &mut next_layer);
    }
    layer.into_iter().collect()
}
