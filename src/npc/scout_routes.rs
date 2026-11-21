use super::UnitMission;
use crate::{
    engine::Command,
    hex::HexGeometry,
    ids::{PlotId, UnitId},
    query::{MovementCapabilities, is_water, terrain_entry_allowed},
    rules::Domain,
    visibility::Observation,
};
use std::collections::{BTreeMap, BTreeSet};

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
        Domain::Land => !crate::cliffs::observed_surface_blocked(
            o,
            from,
            to,
            is_water(&o.known_tiles[&from]),
            is_water(&o.known_tiles[&to]),
        ),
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
    geometry
        .neighbors(plot)
        .into_iter()
        .any(|neighbor| !o.known_tiles.contains_key(&neighbor))
}

fn exploration_steps(
    o: &Observation,
    geometry: HexGeometry,
    caps: &MovementCapabilities,
    origin: PlotId,
    offered: &BTreeSet<PlotId>,
    obstacles: &Obstacles,
) -> BTreeSet<PlotId> {
    // Search from all offered moves at once. Nodes reached in the same layer
    // keep every shortest first step. Exclude the origin to avoid backtracking.
    let mut visited = BTreeSet::from([origin]);
    let mut layer: BTreeMap<_, _> = offered
        .iter()
        .map(|&plot| (plot, BTreeSet::from([plot])))
        .collect();
    let mut steps = 0;
    loop {
        let best: BTreeSet<_> = layer
            .iter()
            .filter(|(plot, _)| borders_unknown(o, geometry, **plot))
            .flat_map(|(_, first_steps)| first_steps.iter().copied())
            .collect();
        if !best.is_empty() || layer.is_empty() || steps == MAX_CONTINUATION_STEPS {
            return best;
        }

        visited.extend(layer.keys().copied());
        let mut next_layer = BTreeMap::<_, BTreeSet<_>>::new();
        for (plot, first_steps) in layer {
            for next in geometry.neighbors(plot).into_iter().filter(|&next| {
                !visited.contains(&next)
                    && !obstacles.occupied.contains(&next)
                    && obstacles.passable(o, caps, next)
                    && open_edge(o, caps, plot, next)
            }) {
                next_layer.entry(next).or_default().extend(&first_steps);
            }
        }
        layer = next_layer;
        steps += 1;
    }
}
