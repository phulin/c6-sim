use super::UnitMission;
use crate::{
    engine::Command,
    hex::HexGeometry,
    ids::{PlotId, UnitId},
    query::{MovementCapabilities, is_water, terrain_entry_allowed},
    rules::Domain,
    visibility::Observation,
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
    fn passable(&self, o: &Observation, caps: &MovementCapabilities, plot: PlotId) -> bool {
        !self.blocked.contains(&plot)
            && o.known_tiles
                .get(&plot)
                .is_some_and(|tile| terrain_entry_allowed(caps, tile))
    }
}

impl ScoutRoutes {
    pub(crate) fn for_choices<'a>(
        o: &Observation,
        choices: impl Iterator<Item = &'a Command>,
    ) -> Self {
        let Some(npc) = &o.domains.npc else {
            return Self::default();
        };
        let Some(geometry) = HexGeometry::new(o.width, o.height, o.wrap_x) else {
            return Self::default();
        };
        let mut offered = BTreeMap::<_, BTreeSet<_>>::new();
        for command in choices {
            if let Command::MoveUnit { unit, to } = command
                && let Some(UnitMission::Scout { return_to }) = npc.missions.get(unit)
            {
                offered.entry((*unit, *return_to)).or_default().insert(*to);
            }
        }
        offered.retain(|(_, home), destinations| {
            home.is_some()
                || destinations.len() > 1
                    && !destinations.iter().any(|&plot| {
                        !o.known_tiles.contains_key(&plot) || borders_unknown(o, geometry, plot)
                    })
        });
        if offered.is_empty() {
            return Self::default();
        }

        let mut blocked: BTreeSet<_> = o
            .cities
            .iter()
            .filter(|(_, city)| city.owner != o.player_id)
            .map(|(_, city)| city.plot)
            .collect();
        if let Some(tactics) = &o.domains.tactics {
            blocked.extend(
                tactics
                    .fortified_sites
                    .values()
                    .filter(|site| site.owner != o.player_id && site.inner_hp > 0)
                    .map(|site| site.plot),
            );
        }
        for wonder in o.geography.wonders.values() {
            if !crate::geography::definition(wonder.kind).passable {
                blocked.extend(&wonder.tiles);
            }
        }
        let obstacles = Obstacles {
            occupied: o.units.iter().map(|(_, unit)| unit.plot).collect(),
            blocked,
        };

        let mut preferred = BTreeMap::new();
        for ((unit, home), destinations) in offered {
            let (Some(caps), Some((_, scout))) = (
                o.unit_movement.get(&unit),
                o.units
                    .iter()
                    .find(|(id, scout)| *id == unit && scout.owner == o.player_id),
            ) else {
                continue;
            };
            let best = match home {
                Some(home) => return_steps(
                    o,
                    geometry,
                    caps,
                    scout.plot,
                    home,
                    &destinations,
                    &obstacles,
                ),
                None => exploration_steps(o, geometry, caps, scout.plot, &destinations, &obstacles),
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

fn open_edge(o: &Observation, caps: &MovementCapabilities, from: PlotId, to: PlotId) -> bool {
    match caps.domain {
        Domain::Land => {
            o.known_cliff_edges.get(&crate::cliffs::edge(from, to)) != Some(&true)
                || !crate::cliffs::observed_surface_blocked(
                    o,
                    from,
                    to,
                    is_water(&o.known_tiles[&from]),
                    is_water(&o.known_tiles[&to]),
                )
        }
        Domain::Sea => crate::canals::observed_naval_edge(o, from, to),
        Domain::Air => false,
    }
}

fn return_steps(
    o: &Observation,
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
            && obstacles.passable(o, caps, plot)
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
                    .filter(move |&from| enterable(from) && open_edge(o, caps, from, to))
            })
            .filter(|&plot| visited.insert(plot))
            .collect();
        steps += 1;
    }
}

fn borders_unknown(o: &Observation, geometry: HexGeometry, plot: PlotId) -> bool {
    let mut neighbors = [PlotId(0); 6];
    geometry
        .neighbors_into(plot, &mut neighbors)
        .iter()
        .any(|neighbor| !o.known_tiles.contains_key(neighbor))
}

fn exploration_steps(
    o: &Observation,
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
            .filter(|&plot| borders_unknown(o, geometry, plot))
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
                    && obstacles.passable(o, caps, next)
                    && open_edge(o, caps, plot, next)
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
                    && open_edge(o, caps, from, to)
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
