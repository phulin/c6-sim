use crate::{
    air::{Aircraft, Base},
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, Unit},
    query::{
        self,
        movement::{territorial_entry_allowed, unit_ignores_closed_borders},
    },
    rules::{Domain, Ruleset, UnitClass},
    tactics,
};
use std::collections::BTreeSet;

pub(crate) enum AccessLoss<'a> {
    ExpiredAgreements(&'a BTreeSet<(PlayerId, PlayerId)>),
    LostSuzerainty(&'a BTreeSet<(PlayerId, PlayerId)>),
    EarlyEmpire(PlayerId),
    MusicCensorship(PlayerId),
    CityTransfer(&'a BTreeSet<PlotId>),
    DeclaredWars(&'a BTreeSet<(PlayerId, PlayerId)>),
    EndedWars(&'a BTreeSet<(PlayerId, PlayerId)>),
    LoyaltyFlip(&'a BTreeSet<PlotId>),
    CityStateLiberation { city: CityId, liberator: PlayerId },
}

impl AccessLoss<'_> {
    fn affects(&self, game: &Game, plot: PlotId, owner: PlayerId, visitor: PlayerId) -> bool {
        match self {
            Self::ExpiredAgreements(pairs)
            | Self::LostSuzerainty(pairs)
            | Self::DeclaredWars(pairs)
            | Self::EndedWars(pairs) => pairs.contains(&(owner, visitor)),
            Self::EarlyEmpire(border_owner) | Self::MusicCensorship(border_owner) => {
                owner == *border_owner && visitor != owner
            }
            Self::CityTransfer(plots) | Self::LoyaltyFlip(plots) => {
                plots.contains(&plot) && visitor != owner
            }
            Self::CityStateLiberation { city, .. } => {
                visitor != owner
                    && game
                        .cities
                        .get(*city)
                        .is_some_and(|city| city.owner == owner && city.territory.contains(&plot))
            }
        }
    }

    fn requires_displacement(
        &self,
        rules: &Ruleset,
        game: &Game,
        id: UnitId,
        unit: &Unit,
        owner: PlayerId,
    ) -> bool {
        if matches!(self, Self::MusicCensorship(_)) {
            return crate::rock_bands::may_enter(rules, game, id, unit.plot) == Some(false);
        }
        if matches!(self, Self::DeclaredWars(_)) {
            let class = rules.units[unit.kind.as_str()].class;
            return !unit_ignores_closed_borders(rules, game, unit, class);
        }
        self.forbids_landing(rules, game, unit, unit.plot, owner)
            || !territorial_entry_allowed(rules, game, id, Some(owner))
            || matches!(self, Self::LoyaltyFlip(_))
                && (foreign_site_blocks_placement(game, unit.owner, unit.plot)
                    || crate::rock_bands::may_enter(rules, game, id, unit.plot) == Some(false))
    }

    // These restrictions apply only to the forced landing. Ordinary entry
    // into enemy territory is legal once the war has begun.
    fn forbids_landing(
        &self,
        rules: &Ruleset,
        game: &Game,
        unit: &Unit,
        plot: PlotId,
        owner: PlayerId,
    ) -> bool {
        match self {
            Self::DeclaredWars(pairs) => pairs.contains(&(owner, unit.owner)),
            Self::CityTransfer(plots) => {
                plots.contains(&plot) && crate::systems::is_at_war(game, owner, unit.owner)
            }
            Self::CityStateLiberation { city, liberator } => {
                unit.owner == *liberator
                    && game.cities.get(*city).is_some_and(|city| {
                        city.owner == owner
                            && city.territory.contains(&plot)
                            && game
                                .board
                                .geometry()
                                .distance(city.plot, plot)
                                .is_some_and(|d| d <= 1)
                    })
                    && query::OccupancyLayer::for_unit(rules, &unit.kind, unit.embarked)
                        .is_some_and(query::OccupancyLayer::is_surface_combat)
            }
            _ => false,
        }
    }
}

/// Resolve displacement after the change to border access takes effect.
pub(crate) fn relocate(
    rules: &Ruleset,
    game: &mut Game,
    loss: AccessLoss<'_>,
    events: &mut Vec<String>,
) {
    let (expelled, blocked) = match loss {
        AccessLoss::ExpiredAgreements(grants) if grants.is_empty() => return,
        AccessLoss::ExpiredAgreements(_) => (
            "A unit was expelled after Open Borders expired",
            "Open Borders expired with no legal tile for a displaced unit",
        ),
        AccessLoss::LostSuzerainty(pairs) if pairs.is_empty() => return,
        AccessLoss::LostSuzerainty(_) => (
            "A unit was expelled after losing suzerainty",
            "Suzerainty was lost with no legal tile for a displaced unit",
        ),
        AccessLoss::EarlyEmpire(_) => (
            "A unit was expelled after Early Empire closed the borders",
            "Early Empire closed the borders with no legal tile for a displaced unit",
        ),
        AccessLoss::MusicCensorship(_) => (
            "A Rock Band was expelled after Music Censorship took effect",
            "Music Censorship left no legal tile for a displaced Rock Band",
        ),
        AccessLoss::CityTransfer(plots) if plots.is_empty() => return,
        AccessLoss::CityTransfer(_) => (
            "A unit was expelled after a city transfer",
            "City transfer left no legal tile for a displaced unit",
        ),
        AccessLoss::DeclaredWars(pairs) if pairs.is_empty() => return,
        AccessLoss::DeclaredWars(_) => (
            "A unit was expelled after a war declaration",
            "War declaration left no legal tile for a displaced unit",
        ),
        AccessLoss::EndedWars(pairs) if pairs.is_empty() => return,
        AccessLoss::EndedWars(_) => (
            "A unit was expelled after peace was made",
            "Peace left no legal tile for a displaced unit",
        ),
        AccessLoss::LoyaltyFlip(plots) if plots.is_empty() => return,
        AccessLoss::LoyaltyFlip(_) => (
            "A unit was expelled after a Loyalty flip",
            "Loyalty flip left no legal tile for a displaced unit",
        ),
        AccessLoss::CityStateLiberation { .. } => (
            "A unit was expelled after City-State liberation",
            "City-State liberation left no legal tile for a displaced unit",
        ),
    };
    let mut displaced: BTreeSet<_> = game
        .units
        .iter()
        .filter_map(|(id, unit)| {
            let owner = game.board.get(unit.plot)?.owner?;
            (loss.affects(game, unit.plot, owner, unit.owner)
                && unit.hp > 0
                && crate::unit_orders::has_route_domain(rules, unit)
                && loss.requires_displacement(rules, game, id, unit, owner))
            .then_some(id)
        })
        .collect();

    let mut moved_carrier = false;
    let mut individual = BTreeSet::new();
    while let Some(id) = displaced.pop_first() {
        let origin = game.units.get(id).unwrap().plot;
        if !individual.contains(&id)
            && let Some(group) = tactics::active_escort(rules, game, id)
        {
            let members: Vec<_> = group.members().collect();
            if members
                .iter()
                .all(|member| *member == id || displaced.contains(member))
            {
                let landing = nearest(game, origin, |plot| {
                    let landed: Vec<_> = members
                        .iter()
                        .map(|&member| legal_landing(rules, game, &loss, member, plot))
                        .collect::<Option<_>>()?;
                    let anchor = game.units.get(group.anchor)?;
                    let companions = group
                        .companions
                        .iter()
                        .zip(&landed[1..])
                        .map(|(&peer, &embarked)| (game.units.get(peer).unwrap(), embarked));
                    tactics::compatible_escort_members(rules, anchor, landed[0], companions)
                        .then_some(landed)
                });
                if let Some((plot, landed)) = landing {
                    for (member, embarked) in members.into_iter().zip(landed) {
                        moved_carrier |= relocate_unit(rules, game, member, plot, embarked);
                        displaced.remove(&member);
                        events.push(expelled.into());
                    }
                    continue;
                }
            }
            individual.extend(members);
        }
        if let Some((plot, embarked)) = nearest(game, origin, |plot| {
            legal_landing(rules, game, &loss, id, plot)
        }) {
            tactics::detach_unit(rules, game, id);
            moved_carrier |= relocate_unit(rules, game, id, plot, embarked);
            events.push(expelled.into());
        } else {
            events.push(blocked.into());
        }
    }
    if moved_carrier {
        // Disasters and NPCs read unit positions before normal entity reconciliation.
        events.extend(crate::air::reconcile(rules, game));
    }
}

/// Plot IDs increase in board order, so the first legal plot at a distance wins.
fn nearest<T>(
    game: &Game,
    origin: PlotId,
    legal: impl Fn(PlotId) -> Option<T>,
) -> Option<(PlotId, T)> {
    let geometry = game.board.geometry();
    let mut best = None;
    for plot in game.board.ids() {
        let Some(distance) = geometry.distance(origin, plot) else {
            continue;
        };
        if distance > 0
            && best
                .as_ref()
                .is_none_or(|(closest, _, _)| distance < *closest)
            && let Some(state) = legal(plot)
        {
            if distance == 1 {
                return Some((plot, state));
            }
            best = Some((distance, plot, state));
        }
    }
    best.map(|(_, plot, state)| (plot, state))
}

/// A relocation has no approach edge and cannot initiate combat or capture.
fn legal_landing(
    rules: &Ruleset,
    game: &Game,
    loss: &AccessLoss<'_>,
    id: UnitId,
    to: PlotId,
) -> Option<bool> {
    let unit = game.units.get(id)?;
    let definition = rules.units.get(unit.kind.as_str())?;
    let tile = game.board.get(to)?;
    let capabilities = query::movement_capabilities(rules, game, id)?;
    let water = query::is_water(tile);
    let passage = crate::canals::naval_passage(rules, game, to);
    if !query::terrain_entry_allowed_with_passage(&capabilities, tile, passage)
        || !crate::geography::passable(game, to)
        || !territorial_entry_allowed(rules, game, id, tile.owner)
        || tile
            .owner
            .is_some_and(|owner| loss.forbids_landing(rules, game, unit, to, owner))
        || foreign_site_blocks_placement(game, unit.owner, to)
        || matches!(
            loss,
            AccessLoss::LoyaltyFlip(_) | AccessLoss::MusicCensorship(_)
        ) && crate::rock_bands::may_enter(rules, game, id, to) == Some(false)
        || capabilities.domain == Domain::Sea
            && !water
            && !passage
            && !game.board.neighbors(to).into_iter().any(|neighbor| {
                let Some(next) = game.board.get(neighbor) else {
                    return false;
                };
                let canal = crate::canals::naval_passage(rules, game, neighbor);
                (query::is_water(next) || canal)
                    && query::terrain_entry_allowed_with_passage(&capabilities, next, canal)
                    && crate::canals::naval_edge(rules, game, to, neighbor)
            })
    {
        return None;
    }
    let embarked = capabilities.domain == Domain::Land
        && water
        && definition.class != UnitClass::GiantDeathRobot;
    let deck = crate::bridges::deck(rules, game, to);
    let landing_on_deck = capabilities.domain == Domain::Land && !embarked;
    (!game.units.iter().any(|(other, occupant)| {
        // Parked aircraft follow the carrier's authoritative position before
        // the air checkpoint updates the cached unit position.
        let occupied_plot = match game.systems.air.aircraft.get(&other) {
            Some(Aircraft {
                base: Base::Carrier(carrier),
                patrol: None,
            }) => game
                .units
                .get(*carrier)
                .map_or(occupant.plot, |home| home.plot),
            _ => occupant.plot,
        };
        other != id
            && occupied_plot == to
            && (!deck
                || landing_on_deck
                    == crate::bridges::deck_unit(rules, &occupant.kind, occupant.embarked))
            && query::occupancy_blocks(
                query::OccupancyLayer::new(definition.domain, definition.class, embarked),
                query::OccupancyLayer::for_unit(rules, &occupant.kind, occupant.embarked),
                occupant.owner == unit.owner,
                crate::espionage::is_covert_unit(game, other),
            )
    }))
    .then_some(embarked)
}

fn foreign_site_blocks_placement(game: &Game, visitor: PlayerId, plot: PlotId) -> bool {
    crate::fortifications::blocks_entry(game, visitor, plot)
        || game
            .board
            .get(plot)
            .and_then(|tile| tile.city)
            .and_then(|city| game.cities.get(city))
            .is_some_and(|city| city.owner != visitor)
}

fn relocate_unit(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    plot: PlotId,
    embarked: bool,
) -> bool {
    let unit = game.units.get_mut(id).unwrap();
    unit.plot = plot;
    unit.embarked = embarked;
    unit.mark_activity();
    rules.units[unit.kind.as_str()].class == UnitClass::NavalCarrier
}
