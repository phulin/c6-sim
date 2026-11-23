//! Directional deck over unchanged water. Definition placement declares capability.
use crate::{
    hex::HexGeometry,
    ids::*,
    model::*,
    rules::{Domain, Ruleset},
};

pub fn is_bridge(rules: &Ruleset, kind: &str) -> bool {
    rules
        .wonders
        .get(kind)
        .is_some_and(crate::rules::WonderDef::has_bridge_layout)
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
        crate::traversal::LandConnection {
            center: game.board.get(center),
            end: game.board.get(end),
            endpoints: game
                .world
                .wonder_sites
                .get(&center)
                .filter(|_| deck(rules, game, center))
                .and_then(|s| site_endpoints(rules, game.board.geometry(), center, s)),
        }
        .connects(end)
    })
}

pub(crate) fn disclosed_land_edge<'a>(
    rules: &Ruleset,
    geometry: HexGeometry,
    from: PlotId,
    to: PlotId,
    tile: impl Fn(PlotId) -> Option<&'a Plot>,
    site: impl Fn(PlotId) -> Option<&'a WonderSite>,
) -> bool {
    [(from, to), (to, from)].into_iter().any(|(center, end)| {
        crate::traversal::LandConnection {
            center: tile(center).filter(|p| p.wonder.as_ref().is_some_and(|k| is_bridge(rules, k))),
            end: tile(end),
            endpoints: site(center).and_then(|s| site_endpoints(rules, geometry, center, s)),
        }
        .connects(end)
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
        let site = game.world.wonder_sites.get(&center).filter(|site| {
            player.visible.contains(&center)
                || game.cities.get(site.city).is_some_and(|c| c.owner == actor)
        });
        crate::traversal::LandConnection {
            center: player
                .known_plots
                .get(&center)
                .filter(|p| site.is_some_and(|s| p.wonder.as_ref() == Some(&s.kind))),
            end: player.known_plots.get(&end),
            endpoints: site.and_then(|s| site_endpoints(rules, game.board.geometry(), center, s)),
        }
        .connects(end)
    })
}
pub fn embarked_after(rules: &Ruleset, game: &Game, unit: &Unit, to: PlotId) -> bool {
    let Some(definition) = rules.units.get(unit.kind.as_str()) else {
        return false;
    };
    embarked_on(
        definition.domain,
        game.board.get(to).is_some_and(crate::query::is_water),
        || !unit.embarked && land_edge(rules, game, unit.plot, to),
    )
}

/// Whether the destination surface requires a Land unit to embark.
pub(crate) fn embarked_on(domain: Domain, water: bool, on_deck: impl FnOnce() -> bool) -> bool {
    domain == Domain::Land && water && !on_deck()
}

/// Older saves left the Giant Death Robot unembarked on ordinary water.
pub(crate) fn normalize_legacy_robot_embarkation(rules: &Ruleset, game: &mut Game) {
    let Some(definition) = rules.units.get("giant_death_robot") else {
        return;
    };
    let repaired: Vec<_> = game
        .units
        .iter()
        .filter(|(_, unit)| {
            unit.kind == "giant_death_robot"
                && !unit.embarked
                && embarked_on(
                    definition.domain,
                    game.board
                        .get(unit.plot)
                        .is_some_and(crate::query::is_water),
                    || deck(rules, game, unit.plot),
                )
        })
        .map(|(id, unit)| (id, unit.plot))
        .collect();
    for &(id, _) in &repaired {
        game.units.get_mut(id).unwrap().embarked = true;
    }
    if !repaired.is_empty() {
        game.systems
            .entity_knowledge
            .correct_current_embarkation(&repaired);
    }
}

pub(crate) fn complete(game: &mut Game, plot: PlotId, axis: u8, kind: &str) {
    if kind == "golden_gate_bridge" {
        complete_golden_gate(game, plot);
        return;
    }
    for end in endpoints(game.board.geometry(), plot, axis).expect("admitted bridge axis") {
        let p = game.board.get_mut(end).unwrap();
        if crate::query::is_passable_land(p) {
            p.upgrade_route(crate::RouteTier::Modern);
        }
    }
}

fn complete_golden_gate(game: &mut Game, plot: PlotId) {
    use crate::{RouteTier, geography, query};

    // The completed bridge is Land for this grant, although its terrain is Coast.
    for at in std::iter::once(plot).chain(game.board.neighbors(plot)) {
        let tile = game.board.get(at).unwrap();
        if tile.road < RouteTier::Modern
            && (query::is_passable_land(tile) || at == plot && tile.terrain == Terrain::Coast)
            && geography::passable(game, at)
        {
            let tile = game.board.get_mut(at).unwrap();
            tile.road = RouteTier::Modern;
            tile.route_pillaged = false;
        }
    }

    // Clear the inward-facing cliffs of each opposite pair of raw land banks.
    for axis in 0..3 {
        if let Some(banks) = endpoints(game.board.geometry(), plot, axis)
            && banks.iter().all(|&bank| {
                game.board
                    .get(bank)
                    .is_some_and(|tile| !query::is_water(tile))
            })
        {
            for bank in banks {
                game.board.set_cliff(bank, plot, false);
            }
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

pub(crate) fn disclosed_deck(
    rules: &Ruleset,
    tile: Option<&Plot>,
    site: Option<&WonderSite>,
) -> bool {
    site.zip(tile).is_some_and(|(site, tile)| {
        site.status == crate::production::ConstructionStatus::Complete
            && is_bridge(rules, &site.kind)
            && matches!(site.layout, WonderLayout::Bridge { .. })
            && tile.wonder.as_ref() == Some(&site.kind)
            && tile.terrain == Terrain::Coast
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
                .get(unit.kind.as_str())
                .is_some_and(|d| d.domain == Domain::Land)
        {
            unit.embarked = true;
        }
    }
}

#[cfg(test)]
mod traversal_tests {
    use super::*;

    #[test]
    fn identical_disclosed_facts_agree_without_exposing_hidden_layouts() {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(&rules, Default::default()).unwrap();
        let actor = game.active_player;
        let center = PlotId(game.board.width + 2);
        let ends = endpoints(game.board.geometry(), center, 0).unwrap();
        let site = WonderSite {
            city: CityId(999),
            kind: "golden_gate_bridge".into(),
            layout: WonderLayout::Bridge { axis: 0 },
            status: crate::production::ConstructionStatus::Complete,
            admitted_feature: None,
        };
        *game.board.get_mut(center).unwrap() = Plot {
            terrain: Terrain::Coast,
            wonder: Some(site.kind.clone()),
            ..Default::default()
        };
        for end in ends {
            *game.board.get_mut(end).unwrap() = Plot::default();
        }
        game.world.wonders.insert(site.kind.clone(), site.city);
        game.world.wonder_sites.insert(center, site);
        let player = game.players.get_mut(actor).unwrap();
        for at in [center, ends[0], ends[1]] {
            player
                .known_plots
                .insert(at, game.board.get(at).unwrap().clone());
            player.visible.insert(at);
        }
        let deck_disclosed = |game: &Game| {
            crate::player_view::PlayerView::new(&rules, game)
                .unwrap()
                .movement_facts()
                .deck(&rules, center)
        };
        for end in ends {
            assert!(land_edge(&rules, &game, center, end));
            assert!(known_land_edge(&rules, &game, actor, center, end));
        }
        assert!(deck_disclosed(&game));
        // Admission does not require the authoritative completion registry.
        game.world.wonders.clear();
        assert!(!land_edge(&rules, &game, center, ends[0]));
        assert!(known_land_edge(&rules, &game, actor, center, ends[0]));
        assert!(deck_disclosed(&game));
        game.players.get_mut(actor).unwrap().visible.remove(&center);
        for axis in [0, 1, 2] {
            game.world.wonder_sites.get_mut(&center).unwrap().layout =
                WonderLayout::Bridge { axis };
            assert!(!known_land_edge(&rules, &game, actor, center, ends[0]));
            assert!(!deck_disclosed(&game));
        }
    }
}
