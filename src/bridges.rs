//! Directional deck over unchanged water. Definition placement declares capability.
use crate::{
    hex::HexGeometry,
    ids::*,
    model::*,
    rules::{Domain, Ruleset, UnitClass},
    visibility::Observation,
};

pub fn is_bridge(rules: &Ruleset, kind: &str) -> bool {
    rules.wonders.get(kind).is_some_and(|d| {
        d.placement
            .contains(&crate::ordinary_content::WonderPlacement::Bridge)
    })
}
pub fn endpoints(geometry: HexGeometry, plot: PlotId, axis: u8) -> Option<[PlotId; 2]> {
    if axis >= 3 {
        return None;
    }
    let h = geometry.hex(plot)?;
    Some([
        geometry.id_at(h.neighbor(axis as usize))?,
        geometry.id_at(h.neighbor(axis as usize + 3))?,
    ])
}
/// None means neighboring terrain is undisclosed. Both arcs need a water bank.
pub fn axes(
    geometry: HexGeometry,
    plot: PlotId,
    tile: impl Fn(PlotId) -> Option<Plot>,
) -> Option<Vec<u8>> {
    if tile(plot)?.terrain != Terrain::Coast {
        return Some(vec![]);
    }
    let h = geometry.hex(plot)?;
    let mut neighbors = Vec::new();
    for d in 0..6 {
        let Some(id) = geometry.id_at(h.neighbor(d)) else {
            return Some(vec![]);
        };
        neighbors.push(tile(id)?);
    }
    Some(
        (0..3)
            .filter(|&a| {
                crate::query::is_passable_land(&neighbors[a])
                    && crate::query::is_passable_land(&neighbors[a + 3])
                    && (1..3).any(|d| crate::query::is_water(&neighbors[(a + d) % 6]))
                    && (4..6).any(|d| crate::query::is_water(&neighbors[(a + d) % 6]))
            })
            .map(|a| a as u8)
            .collect(),
    )
}
fn site_endpoints(
    rules: &Ruleset,
    geometry: HexGeometry,
    plot: PlotId,
    site: &WonderSite,
) -> Option<[PlotId; 2]> {
    if site.status != crate::production::ConstructionStatus::Complete
        || !is_bridge(rules, &site.kind)
    {
        return None;
    }
    let WonderLayout::Bridge { axis } = site.layout else {
        return None;
    };
    endpoints(geometry, plot, axis)
}
pub fn deck(rules: &Ruleset, game: &Game, plot: PlotId) -> bool {
    game.world.wonder_sites.get(&plot).is_some_and(|site| {
        site_endpoints(rules, game.board.geometry(), plot, site).is_some()
            && game.board.get(plot).is_some_and(|p| {
                p.terrain == Terrain::Coast && p.wonder.as_ref() == Some(&site.kind)
            })
            && game.world.wonders.get(&site.kind) == Some(&site.city)
    })
}
pub fn land_edge(rules: &Ruleset, game: &Game, from: PlotId, to: PlotId) -> bool {
    [(from, to), (to, from)].into_iter().any(|(center, end)| {
        deck(rules, game, center)
            && game
                .world
                .wonder_sites
                .get(&center)
                .and_then(|s| site_endpoints(rules, game.board.geometry(), center, s))
                .is_some_and(|ends| ends.contains(&end))
            && game
                .board
                .get(end)
                .is_some_and(crate::query::is_passable_land)
    })
}
pub fn observed_land_edge(rules: &Ruleset, o: &Observation, from: PlotId, to: PlotId) -> bool {
    let Some(geometry) = HexGeometry::new(o.width, o.height, o.wrap_x) else {
        return false;
    };
    [(from, to), (to, from)].into_iter().any(|(center, end)| {
        o.construction
            .as_ref()
            .and_then(|f| f.wonder_sites.get(&center))
            .and_then(|s| site_endpoints(rules, geometry, center, s))
            .is_some_and(|ends| ends.contains(&end))
            && o.known_tiles.get(&center).is_some_and(|p| {
                p.terrain == Terrain::Coast
                    && p.wonder.as_ref().is_some_and(|k| is_bridge(rules, k))
            })
            && o.known_tiles
                .get(&end)
                .is_some_and(crate::query::is_passable_land)
    })
}
/// Fog admission consumes remembered tiles and only owned/currently visible
/// physical layouts. Resolution rechecks the actual connection afterward.
pub(crate) fn known_land_edge(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: PlotId,
    to: PlotId,
) -> bool {
    let Some(player) = game.players.get(actor) else {
        return false;
    };
    [(from, to), (to, from)].into_iter().any(|(center, end)| {
        game.world.wonder_sites.get(&center).is_some_and(|site| {
            (player.visible.contains(&center)
                || game.cities.get(site.city).is_some_and(|c| c.owner == actor))
                && site_endpoints(rules, game.board.geometry(), center, site)
                    .is_some_and(|ends| ends.contains(&end))
                && player.known_plots.get(&center).is_some_and(|p| {
                    p.wonder.as_ref() == Some(&site.kind) && p.terrain == Terrain::Coast
                })
                && player
                    .known_plots
                    .get(&end)
                    .is_some_and(crate::query::is_passable_land)
        })
    })
}
pub fn embarked_after(rules: &Ruleset, game: &Game, unit: &Unit, to: PlotId) -> bool {
    rules
        .units
        .get(&unit.kind)
        .is_some_and(|d| d.domain == Domain::Land && d.class != UnitClass::GiantDeathRobot)
        && game.board.get(to).is_some_and(crate::query::is_water)
        && (unit.embarked || !land_edge(rules, game, unit.plot, to))
}
pub(crate) fn complete(game: &mut Game, plot: PlotId, axis: u8) {
    for end in endpoints(game.board.geometry(), plot, axis).expect("admitted bridge axis") {
        let p = game.board.get_mut(end).unwrap();
        if crate::query::is_passable_land(p) {
            p.road = p.road.max(crate::RouteTier::Modern);
        }
    }
}
pub(crate) fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (&plot, site) in &game.world.wonder_sites {
        match site.layout {
            WonderLayout::Bridge { axis }
                if !is_bridge(rules, &site.kind)
                    || endpoints(game.board.geometry(), plot, axis).is_none() =>
            {
                return Err("invalid bridge layout".into());
            }
            WonderLayout::Bridge { .. } => {}
            _ if is_bridge(rules, &site.kind) => return Err("bridge lacks physical axis".into()),
            _ => {}
        }
    }
    for (i, p) in game.board.plots.iter().enumerate() {
        if p.wonder.as_ref().is_some_and(|k| is_bridge(rules, k))
            && !deck(rules, game, PlotId(i as u32))
        {
            return Err("completed bridge lacks physical site".into());
        }
    }
    Ok(())
}

pub fn observed_deck(rules: &Ruleset, o: &Observation, plot: PlotId) -> bool {
    o.construction
        .as_ref()
        .and_then(|f| f.wonder_sites.get(&plot))
        .is_some_and(|s| {
            s.status == crate::production::ConstructionStatus::Complete
                && is_bridge(rules, &s.kind)
                && matches!(s.layout, WonderLayout::Bridge { .. })
                && o.known_tiles.get(&plot).is_some_and(|p| {
                    p.wonder.as_ref() == Some(&s.kind) && p.terrain == Terrain::Coast
                })
        })
}
pub fn deck_unit(rules: &Ruleset, kind: &str, embarked: bool) -> bool {
    !embarked
        && rules
            .units
            .get(kind)
            .is_some_and(|d| d.domain == Domain::Land)
}

/// Profile policy for lost decking: preserve units as embarked passengers on
/// the water beneath it. This forced evacuation does not grant embark technology.
pub(crate) fn before_removal(rules: &Ruleset, game: &mut Game, plot: PlotId) {
    if !game.world.wonder_sites.get(&plot).is_some_and(|s| {
        s.status == crate::production::ConstructionStatus::Complete
            && matches!(s.layout, WonderLayout::Bridge { .. })
    }) {
        return;
    }
    crate::culture::embark_people_at(game, plot);
    for (_, unit) in game.units.iter_mut() {
        if unit.plot == plot
            && rules
                .units
                .get(&unit.kind)
                .is_some_and(|d| d.domain == Domain::Land && d.class != UnitClass::GiantDeathRobot)
        {
            unit.embarked = true;
        }
    }
}
