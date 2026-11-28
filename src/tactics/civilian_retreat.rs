use crate::model::DistrictKind;
use crate::model::UnitKind;
use crate::{
    MovementPoints,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{DistrictSlotSite, Game},
    query,
    rules::{Domain, Ruleset, StockUnitLocationLayer},
};
use std::collections::BTreeSet;

pub(crate) fn eligible_kind(rules: &Ruleset, kind: UnitKind) -> bool {
    rules.stock_unit_can_retreat_when_captured(kind)
}

/// Successful capture retreat moves the existing unit and finishes its movement.
/// The caller handles a failed placement according to the initiating action.
pub(crate) fn try_retreat_unit(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    excluded_city: Option<CityId>,
) -> bool {
    let Some(unit) = game
        .units
        .get(id)
        .filter(|unit| unit.hp > 0 && eligible_kind(rules, unit.kind))
    else {
        return false;
    };
    let domain = rules.units[unit.kind].domain;
    let Some(to) = destination(rules, game, unit.owner, unit.plot, domain, excluded_city) else {
        return false;
    };
    super::detach_unit(rules, game, id);
    super::update_recovery_after_action(game, id);
    super::place_moving_unit(game, id, to, MovementPoints::ZERO, false);
    true
}

pub(crate) fn destination(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
    from: PlotId,
    domain: Domain,
    excluded_city: Option<CityId>,
) -> Option<PlotId> {
    game.players.get(owner).filter(|player| player.alive)?;
    let candidates =
        game.stock_districts_in_order(owner)
            .into_iter()
            .filter_map(|site| match site {
                DistrictSlotSite::District(id) => {
                    let district = game.districts.get(id)?;
                    Some((
                        district.city,
                        district.plot,
                        district.kind == DistrictKind::CityCenter,
                    ))
                }
                DistrictSlotSite::Wonder(plot) if domain == Domain::Sea => {
                    let site = game.world.wonder_sites.get(&plot)?;
                    Some((site.city, plot, false))
                }
                DistrictSlotSite::Wonder(_) => None,
            });
    // Capture retreat applies to main-layer occupants. Every active foreign main-layer
    // resident can block placement, including at peace and outside current sight.
    let blocked: BTreeSet<_> = game
        .units
        .iter()
        .filter_map(|(_, unit)| {
            (unit.hp > 0
                && unit.owner != owner
                && rules.stock_unit_location_layer(unit.kind) == Some(StockUnitLocationLayer::Main))
            .then_some(unit.plot)
        })
        .chain(
            query::great_person_occupants(game, |_| true)
                .filter_map(|person| (person.owner != owner).then_some(person.plot)),
        )
        .collect();
    let mut best = None;
    for (city, plot, center) in candidates {
        let Some(tile) = game
            .board
            .get(plot)
            .filter(|tile| tile.owner == Some(owner))
        else {
            continue;
        };
        if Some(city) == excluded_city
            || !game
                .cities
                .get(city)
                .is_some_and(|city| city.owner == owner)
        {
            continue;
        }
        let Some(distance) = game.board.distance(from, plot) else {
            continue;
        };
        if distance == 0 || best.is_some_and(|(closest, _)| closest <= distance) {
            continue;
        }
        let suitable = match domain {
            Domain::Land => center && query::is_passable_land(tile),
            Domain::Sea => {
                query::is_navigable_water(tile)
                    || crate::canals::naval_passage(rules, game, plot)
                    || center
                        && query::is_passable_land(tile)
                        && game.board.neighbors(plot).into_iter().any(|neighbor| {
                            game.board
                                .get(neighbor)
                                .is_some_and(query::is_navigable_water)
                                && crate::geography::passable(game, neighbor)
                                || crate::canals::naval_passage(rules, game, neighbor)
                                    && crate::canals::naval_edge(rules, game, plot, neighbor)
                        })
            }
            Domain::Air => false,
        };
        if suitable && !blocked.contains(&plot) && crate::geography::passable(game, plot) {
            best = Some((distance, plot));
        }
    }
    best.map(|(_, plot)| plot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_retreat_permission_uses_installed_stock_definitions() {
        let mut rules = Ruleset::stock();
        let eligible: Vec<_> = rules
            .units
            .keys()
            .filter(|kind| eligible_kind(&rules, *kind))
            .collect();
        assert_eq!(
            eligible,
            [
                UnitKind::Archaeologist,
                UnitKind::GreatProphet,
                UnitKind::Naturalist,
                UnitKind::RockBand
            ]
        );
        rules.units.remove(UnitKind::Naturalist);
        assert!(!eligible_kind(&rules, UnitKind::Naturalist));
        assert!(eligible_kind(&rules, UnitKind::Archaeologist));
    }
}
