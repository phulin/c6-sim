//! Mountain Tunnel registrations and directional traversal edges.
use crate::model::ImprovementKind;
use crate::{
    hex::{Board, HexGeometry},
    ids::{PlayerId, PlotId},
    model::{Game, Player, Plot, Terrain},
    query::is_passable_land,
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const ENTRANCE_ORDER: [usize; 6] = [5, 3, 1, 2, 0, 4];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct MountainPortals {
    records: Vec<Entrance>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    observed: BTreeMap<PlayerId, BTreeMap<PlotId, ObservedEntrance>>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ObservedEntrance {
    exits: Vec<PlotId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    absent: BTreeSet<PlotId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entrance {
    plot: PlotId,
    sources: Vec<Source>,
    exits: Vec<PlotId>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct Source {
    plot: PlotId,
    area: PlotId,
}

impl MountainPortals {
    fn attach(&mut self, geometry: HexGeometry, source: Source, entrances: Vec<PlotId>) {
        for plot in entrances {
            let index = self
                .records
                .iter()
                .position(|entrance| entrance.plot == plot);
            let index = index.unwrap_or_else(|| {
                let index = self.records.len();
                self.records.push(Entrance {
                    plot,
                    sources: Vec::new(),
                    exits: Vec::new(),
                });
                index
            });
            if self.records[index]
                .sources
                .iter()
                .any(|s| s.plot == source.plot)
            {
                continue;
            }
            self.records[index].sources.push(source);
            for other in 0..self.records.len() {
                let other_plot = self.records[other].plot;
                if other == index
                    || geometry.distance(plot, other_plot) == Some(1)
                    || !self.records[other].sources.iter().any(|other| {
                        self.records[index]
                            .sources
                            .iter()
                            .any(|source| source.area == other.area)
                    })
                {
                    continue;
                }
                if !self.records[index].exits.contains(&other_plot) {
                    self.records[index].exits.push(other_plot);
                }
                if !self.records[other].exits.contains(&plot) {
                    self.records[other].exits.push(plot);
                }
            }
        }
    }

    fn detach(&mut self, geometry: HexGeometry, source: PlotId) {
        let Some(hex) = geometry.hex(source) else {
            return;
        };
        for plot in ENTRANCE_ORDER
            .into_iter()
            .filter_map(|dir| geometry.id_at(hex.neighbor(dir)))
        {
            let Some(index) = self.records.iter().position(|entry| entry.plot == plot) else {
                continue;
            };
            let entry = &mut self.records[index];
            let old_len = entry.sources.len();
            entry.sources.retain(|entry| entry.plot != source);
            if entry.sources.len() == old_len {
                continue;
            }
            if entry.sources.is_empty() {
                self.records.swap_remove(index);
                continue;
            }
            let areas: BTreeSet<_> = entry.sources.iter().map(|source| source.area).collect();
            for (other_index, other) in self.records.iter_mut().enumerate() {
                if other_index != index
                    && other
                        .sources
                        .iter()
                        .any(|source| areas.contains(&source.area))
                {
                    other.exits.retain(|&exit| exit != plot);
                }
            }
        }
    }

    fn remove_entrance(&mut self, plot: PlotId) {
        if let Some(index) = self
            .records
            .iter()
            .position(|entrance| entrance.plot == plot)
        {
            self.records.swap_remove(index);
        }
    }

    fn exits(&self, plot: PlotId) -> &[PlotId] {
        self.entrance(plot).map_or(&[], |entry| &entry.exits)
    }

    fn entrance(&self, plot: PlotId) -> Option<&Entrance> {
        self.records.iter().find(|entry| entry.plot == plot)
    }
}

pub(crate) fn source_active(plot: &Plot) -> bool {
    plot.terrain == Terrain::Mountain
        && plot.improvement.as_ref().is_some_and(|improvement| {
            improvement.kind == ImprovementKind::MountainTunnel && !improvement.pillaged
        })
}

fn mountain_area(board: &Board, plot: PlotId) -> PlotId {
    let mut visited = BTreeSet::from([plot]);
    let mut pending = vec![plot];
    let mut adjacent = [PlotId(0); 6];
    while let Some(plot) = pending.pop() {
        pending.extend(
            board
                .neighbors_into(plot, &mut adjacent)
                .iter()
                .copied()
                .filter(|&next| {
                    board
                        .get(next)
                        .is_some_and(|tile| tile.terrain == Terrain::Mountain)
                        && visited.insert(next)
                }),
        );
    }
    *visited.first().expect("source mountain is in its area")
}

fn registration(game: &Game, plot: PlotId) -> (Source, Vec<PlotId>) {
    let geometry = game.board.geometry();
    let hex = geometry
        .hex(plot)
        .expect("registered tunnel is on the board");
    let mut entrances = Vec::new();
    for next in ENTRANCE_ORDER
        .into_iter()
        .filter_map(|dir| geometry.id_at(hex.neighbor(dir)))
    {
        if !entrances.contains(&next) && game.board.get(next).is_some_and(is_passable_land) {
            entrances.push(next);
        }
    }
    (
        Source {
            plot,
            area: mountain_area(&game.board, plot),
        },
        entrances,
    )
}

fn land_entrance(game: &Game, plot: PlotId) -> bool {
    game.board.get(plot).is_some_and(is_passable_land) && crate::geography::passable(game, plot)
}

fn initialize(game: &mut Game, excluding: Option<PlotId>) {
    if game.board.mountain_portals.is_some() {
        return;
    }
    let mut portals = MountainPortals::default();
    let geometry = game.board.geometry();
    for plot in game
        .board
        .ids()
        .filter(|&plot| Some(plot) != excluding && game.board.get(plot).is_some_and(source_active))
    {
        let (source, entrances) = registration(game, plot);
        portals.attach(geometry, source, entrances);
    }
    game.board.mountain_portals = Some(portals);
}

pub(crate) fn attach(_rules: &Ruleset, game: &mut Game, plot: PlotId) {
    if !game.board.get(plot).is_some_and(source_active) {
        return;
    }
    initialize(game, Some(plot));
    let geometry = game.board.geometry();
    let (source, entrances) = registration(game, plot);
    game.board
        .mountain_portals
        .as_mut()
        .unwrap()
        .attach(geometry, source, entrances);
}

pub(crate) fn detach(_rules: &Ruleset, game: &mut Game, plot: PlotId) {
    if !game.board.get(plot).is_some_and(source_active) {
        return;
    }
    initialize(game, None);
    let geometry = game.board.geometry();
    game.board
        .mountain_portals
        .as_mut()
        .unwrap()
        .detach(geometry, plot);
}

pub(crate) fn remove_entrance(game: &mut Game, plot: PlotId) {
    if game.board.mountain_portals.is_none()
        && !game
            .board
            .neighbors_into(plot, &mut [PlotId(0); 6])
            .iter()
            .any(|&neighbor| game.board.get(neighbor).is_some_and(source_active))
    {
        return;
    }
    initialize(game, None);
    game.board
        .mountain_portals
        .as_mut()
        .unwrap()
        .remove_entrance(plot);
}

pub(crate) fn truth_exits(rules: &Ruleset, game: &Game, from: PlotId) -> Vec<PlotId> {
    if !game.board.get(from).is_some_and(is_passable_land) {
        return Vec::new();
    }
    let geometry = game.board.geometry();
    let tile = |plot| game.board.get(plot);
    if let Some(portals) = stock_graph(rules, game) {
        if !crate::geography::passable(game, from) {
            return Vec::new();
        }
        let mut exits = combine_with_qhapaq_nan(
            geometry,
            from,
            &tile,
            &TunnelSources::read(geometry, from, &tile),
            portals.exits(from).iter().copied().collect(),
        );
        exits.retain(|&plot| land_entrance(game, plot));
        exits
    } else {
        inferred_exits(geometry, from, tile).into_iter().collect()
    }
}

pub(crate) fn known_exits<'a>(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: PlotId,
    tile: impl Fn(PlotId) -> Option<&'a Plot>,
) -> Vec<PlotId> {
    known_exits_with_sources(rules, game, actor, from, &tile, |geometry| {
        TunnelSources::read(geometry, from, &tile)
    })
}

pub(crate) fn known_exits_with_sources<'a>(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: PlotId,
    tile: impl Fn(PlotId) -> Option<&'a Plot>,
    sources: impl FnOnce(HexGeometry) -> TunnelSources,
) -> Vec<PlotId> {
    if !tile(from).is_some_and(is_passable_land) {
        return Vec::new();
    }
    let geometry = game.board.geometry();
    let sources = sources(geometry);
    if let Some(portals) = stock_graph(rules, game) {
        let remembered = portals
            .observed
            .get(&actor)
            .and_then(|entrances| entrances.get(&from));
        let mut exits = remembered
            .into_iter()
            .flat_map(|known| known.exits.iter().copied())
            .filter(|&plot| tile(plot).is_some_and(is_passable_land))
            .collect::<Vec<_>>();
        for next in inferred_tunnel_exits(geometry, from, &tile, &sources, false) {
            if geometry.distance(from, next) != Some(1)
                && remembered.is_none_or(|known| !known.absent.contains(&next))
                && !exits.contains(&next)
            {
                exits.push(next);
            }
        }
        combine_with_qhapaq_nan(geometry, from, tile, &sources, exits)
    } else {
        inferred_tunnel_exits(geometry, from, tile, &sources, false)
            .into_iter()
            .collect()
    }
}

fn stock_graph<'a>(_rules: &Ruleset, game: &'a Game) -> Option<&'a MountainPortals> {
    Some(game.board.mountain_portals.as_ref()).flatten()
}

fn combine_with_qhapaq_nan<'a>(
    geometry: HexGeometry,
    from: PlotId,
    tile: impl Fn(PlotId) -> Option<&'a Plot>,
    sources: &TunnelSources,
    mut exits: Vec<PlotId>,
) -> Vec<PlotId> {
    for next in inferred_tunnel_exits(geometry, from, tile, sources, true) {
        if !exits.contains(&next) {
            exits.push(next);
        }
    }
    exits
}

fn can_inspect_entrance(geometry: HexGeometry, player: &Player, plot: PlotId) -> bool {
    player.visible.contains(&plot)
        && geometry
            .neighbors_into(plot, &mut [PlotId(0); 6])
            .iter()
            .all(|neighbor| {
                player.visible.contains(neighbor)
                    || player
                        .known_plots
                        .get(neighbor)
                        .is_some_and(|tile| tile.terrain != Terrain::Mountain)
            })
}

/// Update remembered edges only when a player can see the corresponding portal infrastructure.
pub(crate) fn refresh_knowledge(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let Some(portals) = stock_graph(rules, game) else {
        return;
    };
    let Some(player) = game.players.get(actor) else {
        return;
    };
    let previous = portals.observed.get(&actor);
    let geometry = game.board.geometry();
    let tile = |plot| player.known_plots.get(&plot);
    let possible_origins = player
        .visible
        .iter()
        .filter(|&plot| tile(plot).is_some_and(source_active))
        .flat_map(|source| geometry.neighbors(source));
    let entrances: BTreeSet<_> = possible_origins
        .chain(
            previous
                .into_iter()
                .flat_map(|entries| entries.keys().copied()),
        )
        .collect();
    let mut observed = BTreeMap::new();
    for from in entrances {
        if !tile(from).is_some_and(is_passable_land) {
            continue;
        }
        let remembered = previous.and_then(|entries| entries.get(&from));
        let old = remembered.map_or(&[][..], |entry| &entry.exits[..]);
        let registration = portals.entrance(from);
        let live = registration.map_or(&[][..], |entry| &entry.exits[..]);
        let from_current = can_inspect_entrance(geometry, player, from);
        let inspected = |to| {
            from_current && (registration.is_none() || can_inspect_entrance(geometry, player, to))
        };
        let mut absent = remembered.map_or_else(BTreeSet::new, |entry| entry.absent.clone());
        let mut exits = if old.iter().copied().all(inspected) {
            Vec::new()
        } else {
            old.iter()
                .copied()
                .filter(|&to| {
                    tile(to).is_some_and(is_passable_land) && (!inspected(to) || live.contains(&to))
                })
                .collect()
        };
        if from_current {
            let possible = inferred_exits(geometry, from, tile);
            for &to in possible
                .iter()
                .filter(|&&to| geometry.distance(from, to) != Some(1) && inspected(to))
            {
                if !live.contains(&to) {
                    absent.insert(to);
                }
            }
            for &to in live {
                if inspected(to)
                    && land_entrance(game, to)
                    && (possible.contains(&to)
                        || old.contains(&to)
                        || portals.entrance(to).is_none())
                {
                    absent.remove(&to);
                    if !exits.contains(&to) {
                        exits.push(to);
                    }
                }
            }
        }
        if !exits.is_empty() || !absent.is_empty() {
            observed.insert(from, ObservedEntrance { exits, absent });
        }
    }
    let portals = game.board.mountain_portals.as_mut().unwrap();
    if observed.is_empty() {
        portals.observed.remove(&actor);
    } else {
        portals.observed.insert(actor, observed);
    }
}

/// Shared infrastructure identity; malformed pillaged captures are unusable.
pub(crate) fn legacy_tunnel_plot(plot: &Plot) -> bool {
    legacy_tunnel_kind(plot).is_some()
}

fn legacy_tunnel_kind(plot: &Plot) -> Option<ImprovementKind> {
    if plot.terrain != Terrain::Mountain {
        return None;
    }
    let improvement = plot.improvement.as_ref()?;
    (!improvement.pillaged
        && matches!(
            improvement.kind,
            ImprovementKind::MountainTunnel | ImprovementKind::QhapaqNan
        ))
    .then_some(improvement.kind)
}

#[derive(Default)]
pub(crate) struct TunnelSources {
    plots: [PlotId; 6],
    entrances: u8,
    qhapaq_nan: u8,
}

impl TunnelSources {
    pub(crate) fn record(&mut self, index: usize, id: PlotId, tile: Option<&Plot>) {
        if let Some(kind) = tile.and_then(legacy_tunnel_kind) {
            let bit = 1 << index;
            self.plots[index] = id;
            self.entrances |= bit;
            if kind == ImprovementKind::QhapaqNan {
                self.qhapaq_nan |= bit;
            }
        }
    }

    fn read<'a>(
        geometry: HexGeometry,
        from: PlotId,
        tile: impl Fn(PlotId) -> Option<&'a Plot>,
    ) -> Self {
        let mut adjacent = [PlotId(0); 6];
        let mut sources = Self::default();
        for (index, &id) in geometry
            .neighbors_into(from, &mut adjacent)
            .iter()
            .enumerate()
        {
            sources.record(index, id, tile(id));
        }
        sources
    }

    fn pending(&self, require_qhapaq_nan: bool) -> Vec<(PlotId, bool)> {
        let mut entrances = self.entrances;
        let mut pending = Vec::with_capacity(entrances.count_ones() as usize);
        while entrances != 0 {
            let index = entrances.trailing_zeros() as usize;
            let bit = 1 << index;
            entrances &= !bit;
            pending.push((
                self.plots[index],
                !require_qhapaq_nan || self.qhapaq_nan & bit != 0,
            ));
        }
        pending
    }
}

/// Profile interpretation of a mountain range: an adjacent mountain component.
/// Only improved endpoints provide access; bare intervening mountains connect
/// the range but never become destinations. Owners do not restrict the portals.
fn inferred_exits<'a>(
    geometry: HexGeometry,
    from: PlotId,
    tile: impl Fn(PlotId) -> Option<&'a Plot>,
) -> BTreeSet<PlotId> {
    let sources = TunnelSources::read(geometry, from, &tile);
    inferred_tunnel_exits(geometry, from, tile, &sources, false)
}

pub(crate) fn is_qhapaq_nan(plot: &Plot) -> bool {
    legacy_tunnel_kind(plot) == Some(ImprovementKind::QhapaqNan)
}

fn inferred_tunnel_exits<'a>(
    geometry: HexGeometry,
    from: PlotId,
    tile: impl Fn(PlotId) -> Option<&'a Plot>,
    sources: &TunnelSources,
    require_qhapaq_nan: bool,
) -> BTreeSet<PlotId> {
    let mut visited = BTreeSet::new();
    let mut adjacent = [PlotId(0); 6];
    let mut pending = sources.pending(require_qhapaq_nan);
    let mut exits = BTreeSet::new();
    while let Some((id, eligible)) = pending.pop() {
        if !visited.insert((id, eligible)) {
            continue;
        }
        let Some(plot) = tile(id) else {
            continue;
        };
        if plot.terrain != Terrain::Mountain {
            continue;
        }
        let neighbors = geometry.neighbors_into(id, &mut adjacent);
        if legacy_tunnel_plot(plot) && (eligible || is_qhapaq_nan(plot)) {
            exits.extend(neighbors.iter().copied().filter(|&next| {
                next != from
                    && tile(next).is_some_and(|p| {
                        !matches!(
                            p.terrain,
                            Terrain::Mountain | Terrain::Coast | Terrain::Ocean
                        )
                    })
            }));
        }
        pending.extend(neighbors.iter().copied().filter_map(|next| {
            (!visited.contains(&(next, eligible))
                && tile(next).is_some_and(|p| p.terrain == Terrain::Mountain))
            .then_some((next, eligible))
        }));
    }
    exits
}

pub(crate) fn validate(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let Some(portals) = stock_graph(rules, game) else {
        return Ok(());
    };
    let mut seen = BTreeSet::new();
    let valid_exits = |plot, exits: &[PlotId]| {
        let mut seen = BTreeSet::new();
        exits.iter().all(|&exit| {
            game.board
                .distance(plot, exit)
                .is_some_and(|distance| distance >= 2)
                && seen.insert(exit)
        })
    };
    for entrance in &portals.records {
        let mut sources = BTreeSet::new();
        if !seen.insert(entrance.plot)
            || !game.board.get(entrance.plot).is_some_and(is_passable_land)
            || entrance.sources.is_empty()
            || !entrance.sources.iter().all(|source| {
                game.board.distance(entrance.plot, source.plot) == Some(1)
                    && game.board.get(source.plot).is_some_and(source_active)
                    && game.board.get(source.area).is_some()
                    && sources.insert(source.plot)
            })
            || !valid_exits(entrance.plot, &entrance.exits)
        {
            return Err("invalid Mountain Tunnel entrance registration".into());
        }
    }
    for (&actor, entrances) in &portals.observed {
        let player = game
            .players
            .get(actor)
            .ok_or("unknown Mountain Tunnel observer")?;
        for (&plot, entry) in entrances {
            if !player.known_plots.contains_key(&plot)
                || entry.exits.is_empty() && entry.absent.is_empty()
                || !entry
                    .exits
                    .iter()
                    .chain(&entry.absent)
                    .all(|exit| player.known_plots.contains_key(exit))
                || !valid_exits(plot, &entry.exits)
                || entry.absent.iter().any(|&exit| {
                    entry.exits.contains(&exit)
                        || game
                            .board
                            .distance(plot, exit)
                            .is_none_or(|distance| distance < 2)
                })
            {
                return Err("invalid remembered Mountain Tunnel exits".into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn twin_tunnels() -> (Ruleset, Game, PlayerId) {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(&rules, crate::setup::GameConfig::default()).unwrap();
        game.board = Board::new(5, 5, false, Plot::default());
        game.systems.geography = Default::default();
        let actor = game.active_player;
        for source in [PlotId(12), PlotId(13)] {
            game.board.get_mut(source).unwrap().terrain = Terrain::Mountain;
        }
        for source in [PlotId(12), PlotId(13)] {
            game.board.get_mut(source).unwrap().improvement = Some(crate::model::Improvement {
                kind: ImprovementKind::MountainTunnel,
                pillaged: false,
            });
            attach(&rules, &mut game, source);
        }
        (rules, game, actor)
    }

    fn observe(rules: &Ruleset, game: &mut Game, actor: PlayerId, hidden: &[PlotId]) {
        let player = game.players.get_mut(actor).unwrap();
        player.visible = game.board.ids().filter(|id| !hidden.contains(id)).collect();
        for plot in player.visible.iter() {
            player
                .known_plots
                .insert(plot, game.board.get(plot).unwrap().clone());
        }
        refresh_knowledge(rules, game, actor);
    }

    #[test]
    fn mountain_tunnel_registers_an_initially_impassable_land_entrance() {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(&rules, crate::setup::GameConfig::default()).unwrap();
        game.board = Board::new(5, 5, false, Plot::default());
        game.systems.geography = Default::default();
        let source = PlotId(12);
        let impassable = PlotId(17);
        let destination = PlotId(7);
        let wonder = crate::geography::place_wonder(
            &mut game,
            crate::geography::NaturalWonder::MountVesuvius,
            [impassable].into(),
        )
        .unwrap();
        let tile = game.board.get_mut(source).unwrap();
        tile.terrain = Terrain::Mountain;
        tile.improvement = Some(crate::model::Improvement {
            kind: ImprovementKind::MountainTunnel,
            pillaged: false,
        });
        attach(&rules, &mut game, source);
        let portals = game.board.mountain_portals.as_ref().unwrap();
        assert_eq!(portals.records[0].plot, impassable);
        assert!(portals.exits(impassable).contains(&destination));
        assert!(truth_exits(&rules, &game, impassable).is_empty());
        assert!(!truth_exits(&rules, &game, destination).contains(&impassable));
        validate(&rules, &game).unwrap();

        game.systems.geography.wonders.remove(&wonder);
        assert!(truth_exits(&rules, &game, impassable).contains(&destination));
        assert!(truth_exits(&rules, &game, destination).contains(&impassable));
    }

    #[test]
    fn mountain_tunnel_attachment_and_shared_source_removal_keep_order_and_direction() {
        let (rules, mut game, actor) = twin_tunnels();
        let ordered = |game: &Game| {
            game.board
                .mountain_portals
                .as_ref()
                .unwrap()
                .records
                .iter()
                .map(|entrance| entrance.plot.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(ordered(&game), [17, 11, 7, 6, 16, 18, 8, 14]);
        let source = PlotId(12);
        let shared = PlotId(7);
        let exclusive = PlotId(11);
        let origin = PlotId(14);
        let before = truth_exits(&rules, &game, origin);
        assert_eq!(before, [17, 11, 7, 6, 16].map(PlotId));
        observe(&rules, &mut game, actor, &[]);
        let known = |game: &Game| {
            known_exits(&rules, game, actor, origin, |plot| {
                game.players.get(actor).unwrap().known_plots.get(&plot)
            })
        };
        assert_eq!(known(&game), before);

        detach(&rules, &mut game, source);
        game.board.get_mut(source).unwrap().improvement = None;
        assert_eq!(ordered(&game), [17, 14, 7, 8, 18]);
        let live = truth_exits(&rules, &game, origin);
        assert_eq!(live, [11, 6, 16].map(PlotId));
        assert!(live.contains(&exclusive));
        assert!(truth_exits(&rules, &game, shared).contains(&origin));
        assert!(!truth_exits(&rules, &game, exclusive).contains(&origin));

        observe(&rules, &mut game, actor, &[source]);
        assert_eq!(known(&game), before);
        observe(&rules, &mut game, actor, &[origin]);
        let from_exclusive = known_exits(&rules, &game, actor, exclusive, |plot| {
            game.players.get(actor).unwrap().known_plots.get(&plot)
        });
        assert!(!from_exclusive.contains(&origin));
        observe(&rules, &mut game, actor, &[]);
        assert_eq!(known(&game), live);
        let newcomer = game.players.ids().find(|&id| id != actor).unwrap();
        observe(&rules, &mut game, newcomer, &[]);
        let newly_disclosed = known_exits(&rules, &game, newcomer, origin, |plot| {
            game.players.get(newcomer).unwrap().known_plots.get(&plot)
        });
        assert_eq!(newly_disclosed, live);

        let restored: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        assert_eq!(ordered(&restored), ordered(&game));
        assert_eq!(known(&restored), live);
        assert_eq!(truth_exits(&rules, &restored, origin), live);
        validate(&rules, &restored).unwrap();
    }
}
