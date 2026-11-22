//! Ordinary physical shoreline edges, distinct from the Cliffs of Dover wonder.
//! Public-documentation profile; map generation is deliberately approximate.
use crate::{
    hex::Board,
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass},
    visibility::Observation,
};

pub fn edge(a: PlotId, b: PlotId) -> (PlotId, PlotId) {
    (a.min(b), a.max(b))
}

/// Cliff geometry is hills against Coast, irrespective of ownership or structures.
pub fn eligible(board: &Board, a: PlotId, b: PlotId) -> bool {
    board.neighbors(a).contains(&b)
        && [(a, b), (b, a)].into_iter().any(|(land, sea)| {
            board.get(land).is_some_and(|p| {
                !crate::query::is_water(p) && p.terrain != Terrain::Mountain && p.hills
            }) && board.get(sea).is_some_and(|p| p.terrain == Terrain::Coast)
        })
}

/// Personal capability: escort formations do not transfer cliff scaling.
pub fn can_scale(rules: &Ruleset, unit: &Unit) -> bool {
    rules.units.get(unit.kind.as_str()).is_some_and(|d| {
        d.class == UnitClass::GiantDeathRobot
            || crate::tactics::PROMOTIONS
                .iter()
                .any(|p| p.class == d.class && p.scales_cliffs && unit.promotions.contains_id(p.id))
    })
}

pub(crate) fn harbor(game: &Game, owner: PlayerId, at: PlotId) -> bool {
    game.board
        .get(at)
        .filter(|p| {
            p.owner == Some(owner)
                && !crate::air::fallout_at(game, at)
                && !crate::environment::flood_at(game, at)
        })
        .and_then(|p| p.district)
        .and_then(|d| game.districts.get(d))
        .is_some_and(|d| {
            !d.pillaged
                && crate::production::district_completed(d)
                && matches!(d.kind.as_str(), "harbor" | "royal_navy_dockyard" | "cothon")
        })
}

pub(crate) fn surface_blocked(
    game: &Game,
    owner: PlayerId,
    from: PlotId,
    to: PlotId,
    from_sea: bool,
    to_sea: bool,
) -> bool {
    crate::traversal::CliffEdge {
        present: Some(game.board.has_cliff(from, to)),
    }
    .blocks(from_sea, to_sea, || {
        harbor(game, owner, from) || harbor(game, owner, to)
    })
}
pub(crate) fn observed_surface_blocked(
    o: &Observation,
    from: PlotId,
    to: PlotId,
    from_sea: bool,
    to_sea: bool,
) -> bool {
    crate::traversal::CliffEdge {
        present: o.known_cliff_edges.get(&edge(from, to)).copied(),
    }
    .blocks(from_sea, to_sea, || {
        o.cliff_harbors.contains(&from) || o.cliff_harbors.contains(&to)
    })
}

/// Local actor knowledge, without constructing an observation or reading the
/// hidden cliff set. Owned harbor bypasses retain their current-state policy.
pub(crate) fn known_surface_blocked(
    game: &Game,
    owner: PlayerId,
    from: PlotId,
    to: PlotId,
    from_sea: bool,
    to_sea: bool,
) -> bool {
    crate::traversal::CliffEdge {
        present: game
            .players
            .get(owner)
            .and_then(|p| p.known_cliff_edges.get(&edge(from, to)))
            .copied(),
    }
    .blocks(from_sea, to_sea, || {
        harbor(game, owner, from) || harbor(game, owner, to)
    })
}

/// Only changing between land surface and embarked water crosses a cliff.
/// Naval attacks/raids and the bridge's true land deck do not disembark.
pub fn blocked(rules: &Ruleset, game: &Game, id: UnitId, to: PlotId) -> bool {
    let Some(u) = game.units.get(id) else {
        return true;
    };
    blocked_for(rules, game, u, to)
}

pub(crate) fn blocked_for(rules: &Ruleset, game: &Game, u: &Unit, to: PlotId) -> bool {
    if !rules
        .units
        .get(u.kind.as_str())
        .is_some_and(|d| d.domain == Domain::Land)
        || can_scale(rules, u)
        || !game.board.has_cliff(u.plot, to)
    {
        return false;
    }
    let from_water = game.board.get(u.plot).is_some_and(crate::query::is_water)
        && (u.embarked || !crate::bridges::deck(rules, game, u.plot));
    let to_water = crate::bridges::embarked_after(rules, game, u, to);
    surface_blocked(game, u.owner, u.plot, to, from_water, to_water)
}

/// Navigation uses remembered edges, never the undisclosed Board edge set.
pub fn observed_blocked(
    rules: &Ruleset,
    o: &Observation,
    _id: UnitId,
    u: &Unit,
    to: PlotId,
) -> bool {
    if o.known_cliff_edges.get(&edge(u.plot, to)) != Some(&true) {
        return false;
    }
    disclosed_assault_surfaces(
        rules,
        u,
        o.known_tiles.get(&u.plot),
        o.known_tiles.get(&to),
        || crate::bridges::observed_deck(rules, o, u.plot),
        || crate::bridges::observed_land_edge(rules, o, u.plot, to),
    )
    .is_some_and(|(from_sea, to_sea)| observed_surface_blocked(o, u.plot, to, from_sea, to_sea))
}

pub(crate) fn disclosed_assault_surfaces(
    rules: &Ruleset,
    unit: &Unit,
    from: Option<&Plot>,
    to: Option<&Plot>,
    source_deck: impl FnOnce() -> bool,
    land_edge: impl FnOnce() -> bool,
) -> Option<(bool, bool)> {
    if !rules
        .units
        .get(unit.kind.as_str())
        .is_some_and(|d| d.domain == Domain::Land)
        || can_scale(rules, unit)
    {
        return None;
    }
    Some((
        from.is_some_and(crate::query::is_water) && (unit.embarked || !source_deck()),
        to.is_some_and(crate::query::is_water) && (unit.embarked || !land_edge()),
    ))
}

/// Fog submission uses local remembered facts without building a full observation.
pub(crate) fn known_blocked(rules: &Ruleset, game: &Game, id: UnitId, to: PlotId) -> bool {
    let Some(u) = game.units.get(id) else {
        return true;
    };
    let Some(player) = game.players.get(u.owner) else {
        return true;
    };
    if player.known_cliff_edges.get(&edge(u.plot, to)) != Some(&true)
        || !rules
            .units
            .get(u.kind.as_str())
            .is_some_and(|d| d.domain == Domain::Land)
        || can_scale(rules, u)
    {
        return false;
    }
    let land_edge =
        !u.embarked && crate::bridges::known_land_edge(rules, game, u.owner, u.plot, to);
    let from_water = player
        .known_plots
        .get(&u.plot)
        .is_some_and(crate::query::is_water)
        && !land_edge;
    let to_water = player
        .known_plots
        .get(&to)
        .is_some_and(crate::query::is_water)
        && !land_edge;
    known_surface_blocked(game, u.owner, u.plot, to, from_water, to_water)
}

pub(crate) fn own_harbors(game: &Game, owner: PlayerId) -> std::collections::BTreeSet<PlotId> {
    game.districts
        .iter()
        .map(|(_, district)| district.plot)
        .filter(|&p| harbor(game, owner, p))
        .collect()
}

/// Remove impossible physical edges after terrain edits. Ownership, razing and
/// pillaging leave the landform intact; facility bypass is evaluated live.
pub fn reconcile(board: &mut Board) {
    let valid = board
        .cliff_edges
        .iter()
        .copied()
        .filter(|&(a, b)| eligible(board, a, b))
        .collect();
    board.cliff_edges = valid;
}

/// Map-only seeded profile: one 35% draw per eligible canonical edge. Keep
/// one open shoreline per connected passable-land component, including islands.
pub(crate) fn generate(board: &mut Board, rng: &mut crate::rng::Rng) {
    let candidates: Vec<_> = board
        .ids()
        .flat_map(|a| {
            board
                .neighbors(a)
                .into_iter()
                .filter_map(move |b| (a < b).then_some((a, b)))
        })
        .filter(|&(a, b)| eligible(board, a, b))
        .collect();
    for (a, b) in candidates {
        if rng.below(100).unwrap() < 35 {
            board.set_cliff(a, b, true);
        }
    }
    let mut unseen: std::collections::BTreeSet<_> = board
        .ids()
        .filter(|&p| board.get(p).is_some_and(crate::query::is_passable_land))
        .collect();
    while let Some(start) = unseen.pop_first() {
        let mut queue = std::collections::VecDeque::from([start]);
        let mut shore = Vec::new();
        while let Some(at) = queue.pop_front() {
            for next in board.neighbors(at) {
                if board.get(next).is_some_and(|p| p.terrain == Terrain::Coast) {
                    shore.push(edge(at, next));
                }
                if unseen.remove(&next) {
                    queue.push_back(next);
                }
            }
        }
        shore.sort();
        if !shore.iter().any(|&(a, b)| !board.has_cliff(a, b))
            && let Some(&(a, b)) = shore.first()
        {
            board.set_cliff(a, b, false);
        }
    }
}

/// JSON map keys cannot encode tuple IDs; preserve canonical edge order as triples.
pub mod knowledge_serde {
    use super::*;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;
    pub fn serialize<S: Serializer>(map: &KnownCliffEdges, s: S) -> Result<S::Ok, S::Error> {
        map.iter()
            .map(|(&(a, b), &present)| (a, b, present))
            .collect::<Vec<_>>()
            .serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<KnownCliffEdges, D::Error> {
        let entries = Vec::<(PlotId, PlotId, bool)>::deserialize(d)?;
        let mut map = BTreeMap::new();
        for (a, b, present) in entries {
            if a >= b || map.insert((a, b), present).is_some() {
                return Err(serde::de::Error::custom(
                    "noncanonical or duplicate cliff knowledge",
                ));
            }
        }
        Ok(map.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disclosed_cliff_facts_agree_and_unknown_knowledge_stays_independent() {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(&rules, Default::default()).unwrap();
        let actor = game.active_player;
        let from = PlotId(0);
        let to = PlotId(1);
        // Directly establish the fact being evaluated; geometry generation is
        // covered separately and is not part of the surface evaluator.
        game.board.cliff_edges.insert(edge(from, to));
        game.players
            .get_mut(actor)
            .unwrap()
            .known_cliff_edges
            .insert(edge(from, to), true);
        let mut o = crate::visibility::observe(&rules, &game, actor).unwrap();
        for a in [false, true] {
            for b in [false, true] {
                assert_eq!(surface_blocked(&game, actor, from, to, a, b), a != b);
                assert_eq!(known_surface_blocked(&game, actor, from, to, a, b), a != b);
                assert_eq!(observed_surface_blocked(&o, from, to, a, b), a != b);
            }
        }
        game.players
            .get_mut(actor)
            .unwrap()
            .known_cliff_edges
            .clear();
        o.known_cliff_edges.clear();
        for present in [true, false] {
            if present {
                game.board.cliff_edges.insert(edge(from, to));
            } else {
                game.board.cliff_edges.remove(&edge(from, to));
            }
            assert_eq!(
                surface_blocked(&game, actor, from, to, false, true),
                present
            );
            assert!(!known_surface_blocked(&game, actor, from, to, false, true));
            assert!(!observed_surface_blocked(&o, from, to, false, true));
        }
    }

    #[test]
    fn generation_draws_only_the_map_stream_once_per_candidate_edge() {
        let mut board = Board::new(
            5,
            5,
            true,
            Plot {
                hills: true,
                ..Default::default()
            },
        );
        for id in [PlotId(1), PlotId(8), PlotId(15)] {
            board.get_mut(id).unwrap().terrain = Terrain::Coast;
        }
        let candidates = board
            .ids()
            .flat_map(|a| {
                board
                    .neighbors(a)
                    .into_iter()
                    .filter_map(move |b| (a < b).then_some((a, b)))
            })
            .filter(|&(a, b)| eligible(&board, a, b))
            .count();
        let mut streams = crate::rng::RngStreams::new(71);
        let before = streams.clone();
        let mut expected = before.map.clone();
        for _ in 0..candidates {
            let _ = expected.below(100);
        }
        generate(&mut board, &mut streams.map);
        assert_eq!(streams.map, expected);
        assert_eq!(streams.gameplay, before.gameplay);
        assert_eq!(streams.policy, before.policy);
    }
}
