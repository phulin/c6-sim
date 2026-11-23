//! Unit handling before a Coastal Lowland becomes Coast.
use crate::{
    MovementPoints, bridges, canals, espionage, geography,
    hex::{Board, Hex},
    ids::{Id, PlotId, UnitId},
    model::{Feature, Game, Terrain},
    query::{self, MovementCapabilities, OccupancyLayer},
    rules::{Domain, Ruleset},
    tactics, trade,
};
use std::collections::{BTreeMap, BTreeSet};

const RANGE: i32 = 10;

/// Stock Area IDs stay fixed while a sea-level event converts multiple plots.
#[derive(Default)]
pub(super) struct Areas {
    changed: BTreeMap<PlotId, (bool, bool)>,
    ids: Option<Vec<PlotId>>,
}

impl Areas {
    pub(super) fn record_conversion(&mut self, game: &Game, plot: PlotId) {
        if self.ids.is_none() {
            self.changed
                .entry(plot)
                .or_insert_with(|| area_key(game, plot));
        }
    }

    fn ids(&mut self, game: &Game) -> &[PlotId] {
        self.ids
            .get_or_insert_with(|| connected_areas(game, &self.changed))
    }
}

pub(super) fn active_spies(game: &Game, plot: PlotId) -> Vec<UnitId> {
    game.systems
        .espionage
        .spies
        .iter()
        .filter_map(|(&id, spy)| {
            (matches!(spy.status, espionage::MissionState::Active { .. })
                && espionage::deployed_plot(game, id) == Some(plot))
            .then_some(id)
        })
        .collect()
}

pub(super) fn relocate(rules: &Ruleset, game: &mut Game, plot: PlotId, areas: &mut Areas) {
    for id in game.units.ids_at_plot_in_entry_order(plot) {
        let unit = game.units.get(id).unwrap();
        if unit.plot != plot || unit.kind == "spy" {
            continue;
        }
        if trade::is_trader(&unit.kind) {
            relocate_trader(game, id, plot);
            continue;
        }
        let Some(capabilities) = query::movement_capabilities(rules, game, id) else {
            continue;
        };
        if capabilities.domain == Domain::Air || can_occupy(rules, game, &capabilities, plot) {
            continue;
        }
        let Some((destination, members)) =
            alternate_plot(rules, game, id, plot, capabilities, areas)
        else {
            continue;
        };
        for (member, embarked) in members {
            let unit = game.units.relocate(member, destination).unwrap();
            unit.embarked = embarked;
            unit.mark_activity();
        }
    }
}

fn relocate_trader(game: &mut Game, id: UnitId, origin: PlotId) {
    if let Some(route) = trade::unit_route(game, id) {
        trade::cancel(game, route);
        return;
    }
    let owner = game.units.get(id).unwrap().owner;
    let Some(player) = game.players.get(owner).filter(|player| player.alive) else {
        return;
    };
    let closest = player
        .cities
        .iter()
        .filter_map(|&id| game.cities.get(id))
        .filter(|city| city.owner == owner)
        .filter_map(|city| Some((game.board.distance(origin, city.plot)?, city.plot)))
        .min_by_key(|&(distance, _)| distance);
    if let Some((_, plot)) = closest.filter(|&(distance, _)| distance != 0) {
        let unit = game.units.relocate(id, plot).unwrap();
        unit.embarked = false;
        unit.mark_activity();
        unit.movement = MovementPoints::ZERO;
    }
}

fn can_occupy(
    rules: &Ruleset,
    game: &Game,
    capabilities: &MovementCapabilities,
    plot: PlotId,
) -> bool {
    let tile = game.board.get(plot).unwrap();
    geography::passable(game, plot)
        && (capabilities.domain == Domain::Land && bridges::stock_deck(rules, game, plot)
            || query::terrain_entry_allowed_with_passage(
                capabilities,
                tile,
                canals::naval_passage(rules, game, plot),
            ))
}

fn alternate_plot(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    origin: PlotId,
    capabilities: MovementCapabilities,
    areas: &mut Areas,
) -> Option<(PlotId, Vec<(UnitId, bool)>)> {
    let unit = game.units.get(id)?;
    let owner = game.players.get(unit.owner)?;
    let candidates = plots_in_range(&game.board, origin);
    let preferred_source = if capabilities.domain == Domain::Sea && !water(&game.board, origin) {
        closest_water(game, origin).unwrap_or(origin)
    } else {
        origin
    };
    let areas = areas.ids(game);
    let preferred_area = areas[preferred_source.index()];
    let escort = tactics::active_escort(rules, game, id);
    let members: Vec<_> = escort.map_or_else(|| vec![id], |group| group.members().collect());

    candidates
        .into_iter()
        .filter(|&(plot, _)| owner.discovered.contains(&plot))
        .filter_map(|(plot, distance)| {
            let members: Vec<_> = members
                .iter()
                .map(|&member| {
                    landing(rules, game, member, plot).map(|embarked| (member, embarked))
                })
                .collect::<Option<_>>()?;
            if escort.is_some() {
                let &(anchor, embarked) = members.first()?;
                let anchor = game.units.get(anchor)?;
                let companions = members[1..]
                    .iter()
                    .map(|&(member, embarked)| (game.units.get(member).unwrap(), embarked));
                if !tactics::compatible_escort_members(rules, anchor, embarked, companions) {
                    return None;
                }
            }
            let factor = if areas[plot.index()] == preferred_area {
                1
            } else {
                3
            };
            Some((factor * distance, plot, members))
        })
        .min_by_key(|&(score, _, _)| score)
        .map(|(_, plot, members)| (plot, members))
}

fn landing(rules: &Ruleset, game: &Game, id: UnitId, to: PlotId) -> Option<bool> {
    let unit = game.units.get(id)?;
    let capabilities = query::movement_capabilities(rules, game, id)?;
    let tile = game.board.get(to)?;
    if !can_occupy(rules, game, &capabilities, to)
        || !query::movement::territorial_entry_allowed(rules, game, id, tile.owner)
        || crate::fortifications::blocks_entry(game, unit.owner, to)
        || tile
            .city
            .and_then(|city| game.cities.get(city))
            .is_some_and(|city| city.owner != unit.owner)
    {
        return None;
    }
    let embarked = bridges::embarked_on(capabilities.domain, query::is_water(tile), || {
        bridges::stock_deck(rules, game, to)
    });
    let layer = OccupancyLayer::for_unit(rules, &unit.kind, embarked)?;
    (!game.units.iter().any(|(other_id, other)| {
        other.plot == to
            && !espionage::is_covert_unit(game, other_id)
            && OccupancyLayer::for_unit(rules, &other.kind, other.embarked) == Some(layer)
            && (other.owner != unit.owner || other.kind == unit.kind)
    }))
    .then_some(embarked)
}

fn plots_in_range(board: &Board, origin: PlotId) -> Vec<(PlotId, u32)> {
    let geometry = board.geometry();
    let center = geometry.hex(origin).unwrap();
    let mut candidates = Vec::new();
    let mut seen = BTreeSet::new();
    for dq in -RANGE..=RANGE {
        for dr in -RANGE..=RANGE {
            if dq.abs().max(dr.abs()).max((dq + dr).abs()) > RANGE {
                continue;
            }
            let Some(plot) = translated_plot(board, center, dq, dr) else {
                continue;
            };
            if plot != origin && seen.insert(plot) {
                candidates.push((plot, geometry.distance(origin, plot).unwrap()));
            }
        }
    }
    candidates
}

fn translated_plot(board: &Board, center: Hex, dq: i32, dr: i32) -> Option<PlotId> {
    let q = center.q.checked_add(dq)?;
    let r = center.r.checked_add(dr)?;
    board.id_at(Hex { q, r })
}

fn water(board: &Board, plot: PlotId) -> bool {
    query::is_water(board.get(plot).unwrap())
}

fn closest_water(game: &Game, origin: PlotId) -> Option<PlotId> {
    let board = &game.board;
    let center = board.hex(origin).unwrap();
    let bound = board.width.max(board.height).div_ceil(2) as i32;
    let corners = [5, 3, 1, 2, 0, 4];
    let edges = [3, 1, 5, 0, 4, 2];
    let mut lake = None;
    let mut seen = BTreeSet::new();
    for ring in 1..=bound {
        for (corner, edge) in corners.into_iter().zip(edges) {
            let corner = Hex::DIRECTIONS[corner];
            let edge = Hex::DIRECTIONS[edge];
            for step in 0..ring {
                let dq = ring * corner.q + step * edge.q;
                let dr = ring * corner.r + step * edge.r;
                let Some(plot) = translated_plot(board, center, dq, dr) else {
                    continue;
                };
                if water(board, plot) && seen.insert(plot) {
                    if !geography::is_lake(game, plot) {
                        return Some(plot);
                    }
                    lake.get_or_insert(plot);
                }
            }
        }
    }
    lake
}

fn area_key(game: &Game, plot: PlotId) -> (bool, bool) {
    let tile = game.board.get(plot).unwrap();
    let impassable = tile.terrain == Terrain::Mountain
        || tile.feature == Some(Feature::Ice)
        || !geography::passable(game, plot);
    (query::is_water(tile), impassable)
}

fn connected_areas(game: &Game, changes: &BTreeMap<PlotId, (bool, bool)>) -> Vec<PlotId> {
    let board = &game.board;
    let keys: Vec<_> = board
        .ids()
        .map(|plot| {
            changes
                .get(&plot)
                .copied()
                .unwrap_or_else(|| area_key(game, plot))
        })
        .collect();
    let mut ids = vec![None; keys.len()];
    let mut pending = Vec::new();
    let mut neighbors = [PlotId(0); 6];
    for start in board.ids() {
        if ids[start.index()].is_some() {
            continue;
        }
        let key = keys[start.index()];
        ids[start.index()] = Some(start);
        pending.push(start);
        while let Some(plot) = pending.pop() {
            for &next in board.neighbors_into(plot, &mut neighbors) {
                if ids[next.index()].is_none() && keys[next.index()] == key {
                    ids[next.index()] = Some(start);
                    pending.push(next);
                }
            }
        }
    }
    ids.into_iter().map(Option::unwrap).collect()
}
