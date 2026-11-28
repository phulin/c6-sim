use super::*;
use crate::model::DistrictKind;
use std::collections::{BTreeMap, VecDeque};

#[path = "stock_path.rs"]
mod stock_path;
pub(crate) use stock_path::city_state_has_path;

fn water(game: &Game, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .is_some_and(|p| matches!(p.terrain, Terrain::Coast | Terrain::Ocean))
}

pub(super) fn stock_dual_surface(rules: &Ruleset, game: &Game, plot: PlotId) -> bool {
    crate::bridges::stock_deck(rules, game, plot) || crate::canals::naval_passage(rules, game, plot)
}

fn stock_trade_embark_city(game: &Game, plot: PlotId, observer: Option<&Player>) -> Option<CityId> {
    let district_id = game.board.get(plot)?.district?;
    let district = game.districts.get(district_id)?;
    if !matches!(
        district.kind,
        DistrictKind::CityCenter
            | DistrictKind::Harbor
            | DistrictKind::RoyalNavyDockyard
            | DistrictKind::Cothon
    ) {
        return None;
    }
    game.cities.get(district.city)?;
    if observer.is_some_and(|player| {
        !player.cities.contains(&district.city)
            && !player.visible.contains(&plot)
            && player.known_plots.get(&plot).and_then(|p| p.district) != Some(district_id)
    }) {
        return None;
    }
    Some(district.city)
}

fn modes(rules: &Ruleset, game: &Game, plot: PlotId) -> &'static [bool] {
    if game
        .board
        .get(plot)
        .is_some_and(|p| p.feature == Some(Feature::Ice))
    {
        &[]
    } else if crate::bridges::deck(rules, game, plot) {
        &[false, true]
    } else if water(game, plot) {
        &[true]
    } else if crate::canals::naval_passage(rules, game, plot) {
        &[false, true]
    } else {
        &[false]
    }
}

enum StepAccess {
    Open,
    Destination(CityId),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathUse {
    ActiveRoute,
    TraderSearch,
    CityStateSearch,
}
impl StepAccess {}

fn step_access(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    _from: CityId,
    (current, current_sea): (PlotId, bool),
    (next, sea): (PlotId, bool),
    path_use: PathUse,
) -> Option<StepAccess> {
    if !modes(rules, game, current).contains(&current_sea)
        || !modes(rules, game, next).contains(&sea)
    {
        return None;
    }
    let current_stock = crate::bridges::stock_deck(rules, game, current);
    let next_stock = crate::bridges::stock_deck(rules, game, next);
    let switching = current_sea != sea;
    let hard_switch = switching && !(current_stock || next_stock);
    if !current_sea
        && !sea
        && (water(game, current) || water(game, next))
        && !crate::bridges::land_edge(rules, game, current, next)
    {
        return None;
    }
    // Custom bridge decks keep their existing directional connections and port requirements.
    if hard_switch
        && (crate::bridges::deck(rules, game, current) || crate::bridges::deck(rules, game, next))
        && game.board.get(current).is_none_or(|p| p.city.is_none())
        && game.board.get(next).is_none_or(|p| p.city.is_none())
    {
        return None;
    }
    let tile = game.board.get(next)?;
    let player = game.players.get(actor)?;
    if tile.terrain == Terrain::Mountain
        && (!crate::movement::portals::legacy_tunnel_plot(tile)
            || path_use != PathUse::ActiveRoute && !crate::movement::portals::is_qhapaq_nan(tile))
    {
        return None;
    }
    if sea
        && !next_stock
        && player.civilization != "portugal"
        && !player.technologies.contains("celestial_navigation")
        && !player.technologies.contains("shipbuilding")
    {
        return None;
    }
    if (current_sea || current_stock)
        && (sea || next_stock)
        && !crate::canals::naval_edge(rules, game, current, next)
    {
        return None;
    }
    if hard_switch {
        if (crate::canals::naval_passage(rules, game, current)
            || crate::canals::naval_passage(rules, game, next))
            && game.board.get(current).is_none_or(|p| p.city.is_none())
            && tile.city.is_none()
        {
            return None;
        }
        // Crossing an interior Canal/Panama tile is not a new embarkation port
        // or a fresh range leg. Land traders may still cross its surface.
        let current_tile = game.board.get(current).unwrap();
        if !water(game, current)
            && !water(game, next)
            && current_tile.city.is_none()
            && tile.city.is_none()
        {
            return None;
        }
        if (current_sea && crate::canals::naval_passage(rules, game, current)
            || sea && crate::canals::naval_passage(rules, game, next))
            && !crate::canals::naval_edge(rules, game, current, next)
        {
            return None;
        }

        {
            let observer = (path_use == PathUse::TraderSearch).then_some(player);
            stock_trade_embark_city(game, current, observer)
                .or_else(|| stock_trade_embark_city(game, next, observer))?;
        }
    }
    Some(StepAccess::Open)
}
fn range_capacity(rules: &Ruleset, game: &Game, actor: PlayerId, player: &Player) -> [u8; 2] {
    let portuguese = player.civilization == "portugal";
    let extra: u8 = crate::ordinary_content::wonder_effects(rules, game, actor)
        .filter_map(|(_, _, e)| {
            if let crate::ordinary_content::WonderEffect::TradeRange(n) = e {
                Some(n)
            } else {
                None
            }
        })
        .sum::<i32>()
        .clamp(0, 100) as u8;
    [15 + extra, if portuguese { 45 + extra } else { 30 + extra }]
}
struct AuthoredRange<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    origin: CityId,
    capacities: [u8; 2],
}

impl AuthoredRange<'_> {}

pub(super) fn cliff_blocked(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    (current, current_sea): (PlotId, bool),
    (next, sea): (PlotId, bool),
    known: bool,
) -> bool {
    if crate::bridges::stock_deck(rules, game, current)
        || crate::bridges::stock_deck(rules, game, next)
    {
        return false;
    }
    let check = if known {
        crate::cliffs::known_surface_blocked
    } else {
        crate::cliffs::surface_blocked
    };
    check(game, actor, current, next, current_sea, sea)
}
/// Find the lowest-cost itinerary while tracking remaining range at each plot.
/// A longer leg can reach the same plot with more range after a Trading Post.
pub fn find_itinerary(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    to: CityId,
) -> Option<Itinerary> {
    {
        return stock_path::find_itinerary(rules, game, actor, from, to);
    }
}

/// Route menus only need existence. Explore common edges from the origin
/// once, retaining the largest remaining range per plot and domain. Every
/// legal continuation from a smaller range is also legal from a larger one.
pub(super) fn reachable_destinations(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    destinations: &[CityId],
) -> BTreeSet<CityId> {
    if destinations.is_empty() {
        return BTreeSet::new();
    }
    {
        return stock_path::reachable_destinations(rules, game, actor, from, destinations);
    }
}

/// Compatibility projection of the same domain-aware itinerary search.
pub fn find_path(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    from: CityId,
    to: CityId,
) -> Option<Vec<PlotId>> {
    find_itinerary(rules, game, actor, from, to).map(|i| i.path)
}
