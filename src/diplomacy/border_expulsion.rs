use crate::{
    air::{Aircraft, Base},
    hex::Hex,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, Unit},
    query::{
        self,
        movement::{territorial_entry_allowed, unit_ignores_closed_borders},
    },
    rules::{Domain, Ruleset, StockUnitLocationLayer, UnitClass, UnitDef},
    tactics,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(crate) enum StockBorderCause {
    WarDeclaration,
    OpenBordersExpired,
    PeaceTreaty,
}

pub(crate) enum AccessLoss<'a> {
    ExpiredAgreements(&'a BTreeSet<(PlayerId, PlayerId)>),
    LostSuzerainty(&'a BTreeSet<(PlayerId, PlayerId)>),
    EarlyEmpire(PlayerId),
    MusicCensorship(PlayerId),
    CityTransfer(&'a BTreeSet<PlotId>),
    DeclaredWars(&'a BTreeSet<(PlayerId, PlayerId)>),
    StockDirectionalBorder {
        territory_owner: PlayerId,
        visitor: PlayerId,
        cause: StockBorderCause,
    },
    EndedWars(&'a BTreeSet<(PlayerId, PlayerId)>),
    LoyaltyFlip(&'a BTreeSet<PlotId>),
    CityStateLiberation {
        city: CityId,
        liberator: PlayerId,
    },
    CityFounding {
        plot: PlotId,
        center: bool,
    },
    PlotAnnexation(PlotId),
}

impl AccessLoss<'_> {
    fn is_stock_peace(&self) -> bool {
        matches!(
            self,
            Self::StockDirectionalBorder {
                cause: StockBorderCause::PeaceTreaty,
                ..
            }
        )
    }

    fn affects(&self, game: &Game, plot: PlotId, owner: PlayerId, visitor: PlayerId) -> bool {
        match self {
            Self::ExpiredAgreements(pairs)
            | Self::LostSuzerainty(pairs)
            | Self::DeclaredWars(pairs)
            | Self::EndedWars(pairs) => pairs.contains(&(owner, visitor)),
            Self::StockDirectionalBorder {
                territory_owner,
                visitor: expelled,
                ..
            } => owner == *territory_owner && visitor == *expelled,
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
            Self::CityFounding { plot: site, .. } | Self::PlotAnnexation(site) => plot == *site,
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
        if self.is_stock_peace() {
            return true;
        }
        if matches!(
            self,
            Self::DeclaredWars(_) | Self::StockDirectionalBorder { .. }
        ) {
            let class = rules.units[unit.kind.as_str()].class;
            return !unit_ignores_closed_borders(rules, game, unit, class);
        }
        if matches!(self, Self::CityFounding { .. } | Self::PlotAnnexation(_)) {
            return is_aircraft(rules, unit)
                || legal_landing(rules, game, self, id, unit.plot).is_none();
        }
        self.forbids_landing(rules, game, unit, unit.plot, owner)
            || !territorial_entry_allowed(rules, game, id, Some(owner))
            || matches!(self, Self::LoyaltyFlip(_))
                && (foreign_site_blocks_placement(game, unit.owner, unit.plot)
                    || crate::rock_bands::may_enter(rules, game, id, unit.plot) == Some(false))
    }

    // A forced landing cannot return a unit to the territory it must leave.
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
            Self::StockDirectionalBorder {
                territory_owner,
                cause,
                ..
            } => {
                owner == *territory_owner
                    && (!matches!(cause, StockBorderCause::PeaceTreaty)
                        || !rules.units.get_kind(&unit.kind).is_some_and(|definition| {
                            unit.kind == "spy"
                                || definition.can_trade
                                || unit_ignores_closed_borders(rules, game, unit, definition.class)
                        }))
            }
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
        AccessLoss::ExpiredAgreements(_)
        | AccessLoss::StockDirectionalBorder {
            cause: StockBorderCause::OpenBordersExpired,
            ..
        } => (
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
        AccessLoss::DeclaredWars(_)
        | AccessLoss::StockDirectionalBorder {
            cause: StockBorderCause::WarDeclaration,
            ..
        } => (
            "A unit was expelled after a war declaration",
            "War declaration left no legal tile for a displaced unit",
        ),
        AccessLoss::EndedWars(pairs) if pairs.is_empty() => return,
        AccessLoss::EndedWars(_)
        | AccessLoss::StockDirectionalBorder {
            cause: StockBorderCause::PeaceTreaty,
            ..
        } => (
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
        AccessLoss::CityFounding { .. } => (
            "A unit was displaced by city founding",
            "City founding left no legal tile for a displaced unit",
        ),
        AccessLoss::PlotAnnexation(_) => (
            "A unit was expelled after a tile was annexed",
            "Tile annexation left no legal tile for a displaced unit",
        ),
    };
    if let AccessLoss::StockDirectionalBorder { visitor, .. } = loss {
        relocate_stock_directional(rules, game, &loss, visitor, (expelled, blocked), events);
        return;
    }
    let founding = match loss {
        AccessLoss::CityFounding { plot, center } => {
            let layers = founding_layers(rules, game, plot);
            if !center && layers[0].1.is_empty() {
                return;
            }
            Some(
                layers
                    .into_iter()
                    .flat_map(|(_, residents)| residents)
                    .collect::<Vec<_>>(),
            )
        }
        _ => None,
    };
    let annexed = if let AccessLoss::PlotAnnexation(plot) = loss {
        let layers = founding_layers(rules, game, plot);
        Some((plot, layers.into_iter().next().unwrap().1))
    } else {
        None
    };
    let displace = |id, unit: &Unit| {
        let owner = game.board.get(unit.plot)?.owner?;
        (loss.affects(game, unit.plot, owner, unit.owner)
            && unit.hp > 0
            && (founding.is_some()
                || annexed.is_some() && is_aircraft(rules, unit)
                || crate::unit_orders::has_route_domain(rules, unit))
            && loss.requires_displacement(rules, game, id, unit, owner))
        .then_some(id)
    };
    let mut displaced: BTreeSet<_> = if let Some((_, residents)) = &annexed {
        residents
            .iter()
            .filter_map(|&id| displace(id, game.units.get(id)?))
            .collect()
    } else {
        game.units
            .iter()
            .filter_map(|(id, unit)| displace(id, unit))
            .collect()
    };

    let mut moved_carrier = false;
    let mut individual = BTreeSet::new();
    while let Some(id) = if let Some(residents) = founding
        .as_ref()
        .or_else(|| annexed.as_ref().map(|(_, residents)| residents))
    {
        residents.iter().copied().find(|id| displaced.remove(id))
    } else {
        displaced.pop_first()
    } {
        let Some(unit) = game.units.get(id) else {
            continue;
        };
        let origin = unit.plot;
        let owner = unit.owner;
        if is_aircraft(rules, unit) {
            if let Some((plot, _)) = annexed {
                if occupied_plot(game, id, unit) == plot
                    && !stock_aircraft_placement_valid(rules, game, id, plot)
                {
                    crate::air::relocate_annexed_aircraft(rules, game, id, events);
                }
                continue;
            }
            if founding.is_some() {
                relocate_aircraft(
                    rules,
                    game,
                    id,
                    (
                        "An aircraft was displaced by city founding",
                        "An aircraft was lost during city founding",
                    ),
                    events,
                );
                continue;
            }
        }
        if founding.is_some() && legal_landing(rules, game, &loss, id, origin).is_some() {
            continue;
        }
        if !individual.contains(&id)
            && let Some(group) = tactics::active_escort(rules, game, id)
        {
            let members: Vec<_> = group.members().collect();
            if members
                .iter()
                .all(|member| *member == id || displaced.contains(member))
            {
                let landing = nearest(&loss, game, origin, owner, |plot| {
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
        if let Some((plot, embarked)) = nearest(&loss, game, origin, owner, |plot| {
            legal_landing(rules, game, &loss, id, plot)
        }) {
            tactics::detach_unit(rules, game, id);
            moved_carrier |= relocate_unit(rules, game, id, plot, embarked);
            events.push(expelled.into());
        } else if matches!(loss, AccessLoss::CityFounding { center: true, .. }) {
            crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, id);
            events.push("A unit was lost during city founding".into());
        } else {
            events.push(blocked.into());
        }
    }
    if moved_carrier {
        // Disasters and NPCs read unit positions before normal entity reconciliation.
        events.extend(crate::air::reconcile(rules, game));
    }
}

fn relocate_stock_directional(
    rules: &Ruleset,
    game: &mut Game,
    loss: &AccessLoss<'_>,
    visitor: PlayerId,
    (expelled, blocked): (&str, &str),
    events: &mut Vec<String>,
) {
    let peace = loss.is_stock_peace();
    let unit_ids: Vec<_> = game.units.ids_for_owner_in_slot_order(visitor).collect();
    let mut moved_carrier = false;
    for id in unit_ids {
        let Some(unit) = game.units.get(id) else {
            continue;
        };
        let origin = if peace {
            occupied_plot(game, id, unit)
        } else {
            unit.plot
        };
        if unit.hp <= 0
            || (!peace && !crate::unit_orders::has_route_domain(rules, unit))
            || !game
                .board
                .get(origin)
                .and_then(|tile| tile.owner)
                .is_some_and(|owner| {
                    loss.affects(game, origin, owner, visitor)
                        && loss.requires_displacement(rules, game, id, unit, owner)
                })
        {
            continue;
        }
        let escort = tactics::escort_members(game, id);
        let members = if escort.is_empty() {
            std::slice::from_ref(&id)
        } else {
            &escort
        };
        let Some(member) = members
            .iter()
            .copied()
            .find(|&member| legal_landing(rules, game, loss, member, origin).is_none())
        else {
            continue;
        };
        let domain = game
            .units
            .get(member)
            .and_then(|unit| rules.units.get_kind(&unit.kind))
            .map(|definition| definition.domain);
        let area_origin = stock_landing_area_origin(game, origin, domain);
        let Some((plot, _)) =
            nearest_revealed_landing(game, origin, visitor, area_origin, |plot| {
                legal_landing(rules, game, loss, member, plot)
            })
        else {
            events.push(blocked.into());
            continue;
        };

        // A blocked member stops the attempt. The successful prefix keeps its new
        // positions, and later owner slots can retry with the same escort link.
        for &member in members {
            let landing = if peace {
                landing_placement(rules, game, loss, member, plot)
            } else {
                legal_landing(rules, game, loss, member, plot)
            };
            let Some(embarked) = landing else {
                break;
            };
            let changed_plot = game.units.get(member).unwrap().plot != plot;
            let carrier = relocate_stock_unit(rules, game, member, plot, embarked);
            if changed_plot {
                if peace && let Some(aircraft) = game.systems.air.aircraft.get_mut(&member) {
                    aircraft.patrol = None;
                }
                crate::visibility::remember_forced_landing(rules, game, member);
                moved_carrier |= carrier;
                events.push(expelled.into());
            }
        }
        game.units.get_mut(id).unwrap().resume_attention();
    }
    if moved_carrier {
        events.extend(crate::air::reconcile(rules, game));
    }
}

fn stock_landing_area_origin(game: &Game, origin: PlotId, domain: Option<Domain>) -> PlotId {
    if domain != Some(Domain::Sea) || game.board.get(origin).is_some_and(query::is_water) {
        return origin;
    }

    // Scan each ring in native order, visiting each corner before its side.
    const RING_SIDES: [((i32, i32), (i32, i32)); 6] = [
        ((0, 1), (-1, 0)),
        ((-1, 0), (1, -1)),
        ((1, -1), (0, 1)),
        ((0, -1), (1, 0)),
        ((1, 0), (-1, 1)),
        ((-1, 1), (0, -1)),
    ];
    let geometry = game.board.geometry();
    let Some(center) = geometry.hex(origin) else {
        return origin;
    };
    let limit = game.board.width.max(game.board.height).div_ceil(2) as i32;
    let mut lake = None;
    for radius in 1..=limit {
        for ((corner_q, corner_r), (step_q, step_r)) in RING_SIDES {
            for offset in 0..radius {
                let Some(plot) = geometry.id_at(Hex {
                    q: center.q + corner_q * radius + step_q * offset,
                    r: center.r + corner_r * radius + step_r * offset,
                }) else {
                    continue;
                };
                if game.board.get(plot).is_some_and(query::is_water) {
                    if !crate::geography::is_lake(game, plot) {
                        return plot;
                    }
                    lake.get_or_insert(plot);
                }
            }
        }
    }
    lake.unwrap_or(origin)
}

fn nearest<T>(
    loss: &AccessLoss<'_>,
    game: &Game,
    origin: PlotId,
    owner: PlayerId,
    legal: impl Fn(PlotId) -> Option<T>,
) -> Option<(PlotId, T)> {
    if matches!(loss, AccessLoss::CityFounding { .. }) {
        return nearest_founding_landing(game, origin, owner, legal);
    }
    // Plot IDs increase in board order, so the first legal plot at a distance wins.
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

fn nearest_founding_landing<T>(
    game: &Game,
    origin: PlotId,
    owner: PlayerId,
    legal: impl Fn(PlotId) -> Option<T>,
) -> Option<(PlotId, T)> {
    nearest_revealed_landing(game, origin, owner, origin, legal)
}

fn nearest_revealed_landing<T>(
    game: &Game,
    origin: PlotId,
    owner: PlayerId,
    area_origin: PlotId,
    legal: impl Fn(PlotId) -> Option<T>,
) -> Option<(PlotId, T)> {
    const RADIUS: i32 = 10;
    let revealed = &game.players.get(owner)?.discovered;
    let geometry = game.board.geometry();
    let hex = geometry.hex(origin)?;
    let area = founding_area(game, area_origin);
    let mut best = None;
    for dq in -RADIUS..=RADIUS {
        for dr in (-RADIUS).max(-dq - RADIUS)..=RADIUS.min(-dq + RADIUS) {
            let Some(plot) = geometry.id_at(Hex {
                q: hex.q + dq,
                r: hex.r + dr,
            }) else {
                continue;
            };
            if plot == origin || !revealed.contains(&plot) {
                continue;
            }
            let score =
                geometry.distance(origin, plot).unwrap() * if area.contains(&plot) { 1 } else { 3 };
            if best.as_ref().is_none_or(|(cost, _, _)| score < *cost)
                && let Some(landing) = legal(plot)
            {
                if score == 1 {
                    return Some((plot, landing));
                }
                best = Some((score, plot, landing));
            }
        }
    }
    best.map(|(_, plot, landing)| (plot, landing))
}

pub(crate) fn stock_upgrade_landing(
    rules: &Ruleset,
    game: &Game,
    unit: &Unit,
    definition: &UnitDef,
) -> Option<(PlotId, bool)> {
    let capabilities =
        query::movement_capabilities_for_unit(rules, game, None, unit, definition, false)?;
    let legal = |plot| {
        let tile = game.board.get(plot)?;
        let passage = crate::canals::naval_passage(rules, game, plot);
        let territory_allows = tile.owner.is_none_or(|owner| {
            crate::systems::is_at_war(game, unit.owner, owner)
                || super::has_open_borders_for_unit_placement(rules, game, owner, unit.owner)
                || unit_ignores_closed_borders(rules, game, unit, definition.class)
        });
        if !query::terrain_entry_allowed_with_passage(&capabilities, tile, passage)
            || !crate::geography::passable(game, plot)
            || definition.domain == Domain::Sea
                && !query::is_water(tile)
                && !passage
                && !stock_upgrade_navigable_city(rules, game, plot)
            || !territory_allows
            || stock_peace_site_blocks(rules, game, unit.owner, plot)
        {
            return None;
        }
        Some(crate::bridges::embarked_on(
            definition.domain,
            query::is_water(tile),
            || crate::bridges::stock_deck(rules, game, plot) && !unit.embarked,
        ))
    };
    // The requested placement happens before the successor has a current plot layer.
    if let Some(embarked) = legal(unit.plot) {
        return Some((unit.plot, embarked));
    }
    let layer = rules.stock_unit_location_layer(&unit.kind)?;
    let alternate = |plot| {
        let embarked = legal(plot)?;
        let blocked = game.units.iter().any(|(id, occupant)| {
            occupant.hp > 0
                && occupied_plot(game, id, occupant) == plot
                && rules.stock_unit_location_layer(&occupant.kind) == Some(layer)
                && (occupant.owner != unit.owner
                    || rules.units.get_kind(&occupant.kind).is_some_and(|other| {
                        !other.can_trade
                            && other.domain == definition.domain
                            && other.formation_class() == definition.formation_class()
                    }))
        }) || layer == StockUnitLocationLayer::Main
            && game.systems.culture.people.iter().any(|person| {
                person.owner != unit.owner
                    && person.charges > 0
                    && person.on_map().is_some_and(|(site, _)| site == plot)
            });
        (!blocked).then_some(embarked)
    };
    let area_origin = stock_landing_area_origin(game, unit.plot, Some(definition.domain));
    nearest_revealed_landing(game, unit.plot, unit.owner, area_origin, alternate)
}

fn stock_upgrade_navigable_city(rules: &Ruleset, game: &Game, city_plot: PlotId) -> bool {
    game.board.neighbors(city_plot).into_iter().any(|plot| {
        game.board.get(plot).is_some_and(|tile| {
            // A completed Canal grants adjacent City Centers naval access even if pillaged.
            query::is_navigable_water(tile) && crate::geography::passable(game, plot)
                || tile
                    .district
                    .and_then(|id| game.districts.get(id))
                    .is_some_and(|district| {
                        district.plot == plot
                            && crate::canals::is_canal(rules, &district.kind)
                            && crate::production::district_completed(district)
                    })
        })
    })
}

pub(super) fn recheck_levied_unit_placement(rules: &Ruleset, game: &mut Game, id: UnitId) -> bool {
    let unit = game.units.get(id).unwrap();
    let owner = unit.owner;
    let origin = unit.plot;
    let domain = rules.units.get_kind(&unit.kind).unwrap().domain;
    if let Some(embarked) = levy_landing(rules, game, id, origin) {
        game.units.get_mut(id).unwrap().embarked = embarked;
        return true;
    }
    let Some(tile) = game.board.get(origin) else {
        return false;
    };
    let area_origin = if domain == Domain::Sea && !query::is_water(tile) {
        game.board
            .ids()
            .filter(|&plot| game.board.get(plot).is_some_and(query::is_water))
            .min_by_key(|&plot| game.board.distance(origin, plot))
            .unwrap_or(origin)
    } else {
        origin
    };
    let landing = nearest_revealed_landing(game, origin, owner, area_origin, |plot| {
        levy_landing(rules, game, id, plot)
    });
    if let Some((plot, embarked)) = landing {
        relocate_unit(rules, game, id, plot, embarked);
        true
    } else {
        false
    }
}

fn levy_landing(rules: &Ruleset, game: &Game, id: UnitId, to: PlotId) -> Option<bool> {
    let unit = game.units.get(id)?;
    let definition = rules.units.get_kind(&unit.kind)?;
    let tile = game.board.get(to)?;
    let capabilities = query::movement_capabilities(rules, game, id)?;
    let passage = crate::canals::naval_passage(rules, game, to);
    let defended_city = tile
        .city
        .and_then(|city| game.cities.get(city))
        .is_some_and(|city| {
            city.owner != unit.owner && tactics::historical_district_base_strength(game, city) > 0
        });
    let defended_district = query::movement::defensible_district_on_tile(rules, game, tile)
        .and_then(|district| game.cities.get(district.city))
        .is_some_and(|city| {
            city.owner != unit.owner && tactics::historical_district_base_strength(game, city) > 0
        });
    if !query::terrain_entry_allowed_with_passage(&capabilities, tile, passage)
        || !crate::geography::passable(game, to)
        || !territorial_entry_allowed(rules, game, id, tile.owner)
        || defended_city
        || defended_district
    {
        return None;
    }
    let layer = founding_layer(&unit.kind);
    let blocked_by_unit = game.units.iter().any(|(other, occupant)| {
        other != id
            && occupant.hp > 0
            && occupied_plot(game, other, occupant) == to
            && founding_layer(&occupant.kind) == layer
            && (occupant.owner != unit.owner
                || rules.units.get_kind(&occupant.kind).is_some_and(|other| {
                    other.domain == definition.domain
                        && other.formation_class() == definition.formation_class()
                }))
    });
    let blocked_by_person = layer == FoundingLayer::Main
        && game.systems.culture.people.iter().any(|person| {
            person.owner != unit.owner
                && person.charges > 0
                && person.on_map().is_some_and(|(plot, _)| plot == to)
        });
    if blocked_by_unit || blocked_by_person {
        return None;
    }
    Some(crate::bridges::embarked_on(
        definition.domain,
        query::is_water(tile),
        || crate::bridges::stock_deck(rules, game, to) && !unit.embarked,
    ))
}

fn founding_area(game: &Game, origin: PlotId) -> BTreeSet<PlotId> {
    let area_type = |plot| {
        let tile = game.board.get(plot).unwrap();
        let impassable = tile.terrain == crate::model::Terrain::Mountain
            || tile.feature == Some(crate::model::Feature::Ice)
            || !crate::geography::passable(game, plot);
        (query::is_water(tile), impassable)
    };
    let kind = area_type(origin);
    let mut area = BTreeSet::from([origin]);
    let mut pending = VecDeque::from([origin]);
    let mut neighbors = [PlotId(0); 6];
    while let Some(plot) = pending.pop_front() {
        for &adjacent in game.board.neighbors_into(plot, &mut neighbors) {
            if area_type(adjacent) == kind && area.insert(adjacent) {
                pending.push_back(adjacent);
            }
        }
    }
    area
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FoundingLayer {
    Main,
    Trader,
    Spy,
    Religious,
}

fn founding_layer(kind: &str) -> FoundingLayer {
    if crate::trade::is_trader(kind) {
        FoundingLayer::Trader
    } else if kind == "spy" {
        FoundingLayer::Spy
    } else if crate::religion::religious_kind(kind) {
        FoundingLayer::Religious
    } else {
        FoundingLayer::Main
    }
}

fn founding_layers(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
) -> Vec<(FoundingLayer, Vec<UnitId>)> {
    let mut layers = vec![(FoundingLayer::Main, Vec::new())];
    // The simulator tracks resident entry order. A previously emptied specialized
    // layer's original creation position is unavailable.
    for id in game.units.ids_at_plot_in_entry_order(plot) {
        let unit = game.units.get(id).unwrap();
        if unit.hp <= 0 {
            continue;
        }
        let layer = founding_layer(&unit.kind);
        if let Some((_, residents)) = layers.iter_mut().find(|(kind, _)| *kind == layer) {
            residents.push(id);
        } else {
            layers.push((layer, vec![id]));
        }
    }
    for (_, residents) in &mut layers {
        residents.sort_by_key(|&id| is_aircraft(rules, game.units.get(id).unwrap()));
    }
    layers
}

fn is_aircraft(rules: &Ruleset, unit: &Unit) -> bool {
    rules
        .units
        .get_kind(&unit.kind)
        .is_some_and(|def| def.domain == Domain::Air)
}

pub(crate) fn stock_aircraft_placement_valid(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    plot: PlotId,
) -> bool {
    let (Some(unit), Some(tile), Some(capabilities)) = (
        game.units.get(id),
        game.board.get(plot),
        query::movement_capabilities(rules, game, id),
    ) else {
        return false;
    };
    if !query::terrain_entry_allowed(&capabilities, tile) || !crate::geography::passable(game, plot)
    {
        return false;
    }
    let foreign =
        |owner| owner != unit.owner && game.players.get(owner).is_some_and(|player| player.alive);
    if game.units.iter().any(|(other, occupant)| {
        occupied_plot(game, other, occupant) == plot
            && occupant.hp > 0
            && foreign(occupant.owner)
            && founding_layer(&occupant.kind) == FoundingLayer::Main
    }) || game.systems.culture.people.iter().any(|person| {
        foreign(person.owner)
            && person.charges > 0
            && person
                .on_map()
                .is_some_and(|(resident, _)| resident == plot)
    }) {
        return false;
    }
    let Some(owner) = tile.owner.filter(|&owner| owner != unit.owner) else {
        return true;
    };
    let district = query::movement::defensible_district_on_tile(rules, game, tile);
    if crate::systems::is_at_war(game, unit.owner, owner) {
        return tile.city.is_none()
            && !district.is_some_and(crate::production::district_operational);
    }
    if tile
        .city
        .or_else(|| district.map(|district| district.city))
        .and_then(|city| game.cities.get(city))
        .is_some_and(|city| tactics::historical_district_base_strength(game, city) > 0)
    {
        return false;
    }
    territorial_entry_allowed(rules, game, id, tile.owner)
        || crate::diplomacy::alliance(game, owner, unit.owner).is_some()
}

fn relocate_aircraft(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    (displaced, lost): (&str, &str),
    events: &mut Vec<String>,
) {
    let unit = game.units.get(id).unwrap();
    let (owner, origin) = (unit.owner, unit.plot);
    if let Some(aircraft) = game.systems.air.aircraft.get(&id)
        && crate::air::base_access(rules, game, owner, aircraft.base)
        && (aircraft.patrol.is_none()
            || game.board.get(origin).unwrap().owner.is_none_or(|other| {
                other == owner || crate::diplomacy::alliance(game, owner, other).is_some()
            }))
    {
        return;
    }
    let mut destinations = BTreeMap::new();
    for base in crate::air::bases(rules, game, owner) {
        if let Some((_, plot, capacity)) = crate::air::base_info(rules, game, base)
            && (crate::air::occupancy(game, base) < capacity
                || game
                    .systems
                    .air
                    .aircraft
                    .get(&id)
                    .is_some_and(|aircraft| aircraft.base == base))
        {
            destinations.entry(plot).or_insert(base);
        }
    }
    let alternate = destinations
        .get(&origin)
        .copied()
        .map(|base| (origin, base))
        .or_else(|| {
            nearest_founding_landing(game, origin, owner, |plot| destinations.get(&plot).copied())
        });
    if let Some((plot, base)) = alternate {
        game.units.relocate(id, plot).unwrap().mark_activity();
        game.systems
            .air
            .aircraft
            .insert(id, Aircraft { base, patrol: None });
        events.push(displaced.into());
    } else {
        crate::lifecycle::remove_unit_with_delayed_owner_slot(rules, game, id);
        events.push(lost.into());
    }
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
    if game
        .board
        .get(to)?
        .owner
        .is_some_and(|owner| loss.forbids_landing(rules, game, unit, to, owner))
    {
        return None;
    }
    landing_placement(rules, game, loss, id, to)
}

fn landing_placement(
    rules: &Ruleset,
    game: &Game,
    loss: &AccessLoss<'_>,
    id: UnitId,
    to: PlotId,
) -> Option<bool> {
    let unit = game.units.get(id)?;
    let definition = rules.units.get(unit.kind.as_str())?;
    let tile = game.board.get(to)?;
    let peace = loss.is_stock_peace();
    if peace && definition.domain == Domain::Air {
        let base = game.systems.air.aircraft.get(&id)?.base;
        return (crate::air::base_info(rules, game, base)?.1 == to
            && crate::air::base_access(rules, game, unit.owner, base))
        .then_some(false);
    }
    let mut capabilities = query::movement_capabilities(rules, game, id)?;
    let water = query::is_water(tile);
    let passage = crate::canals::naval_passage(rules, game, to);
    let founding = matches!(loss, AccessLoss::CityFounding { .. });
    let layer = founding_layer(&unit.kind);
    let covert_or_trader = founding && matches!(layer, FoundingLayer::Spy | FoundingLayer::Trader)
        || peace && (layer == FoundingLayer::Spy || definition.can_trade);
    let religious = founding && layer == FoundingLayer::Religious;
    let active_route = (peace && definition.can_trade)
        .then(|| crate::trade::unit_route(game, id))
        .flatten()
        .and_then(|id| game.trade_routes.get(id));
    if let Some(route) = active_route {
        if route.path.get(route.path_index).copied() != Some(to) {
            return None;
        }
        // An active sea leg supplies the Trader's water movement capabilities.
        if route.domain_at(game, route.path_index) == crate::trade::RouteDomain::Sea {
            capabilities.can_embark = true;
            capabilities.can_enter_ocean = true;
        }
    }
    if !query::terrain_entry_allowed_with_passage(&capabilities, tile, passage)
        || !crate::geography::passable(game, to)
        || (!covert_or_trader && !territorial_entry_allowed(rules, game, id, tile.owner))
        || (peace && layer == FoundingLayer::Spy && tile.city.is_none() && tile.district.is_none())
        || (!covert_or_trader
            && !religious
            && if peace {
                stock_peace_site_blocks(rules, game, unit.owner, to)
            } else {
                foreign_site_blocks_placement(game, unit.owner, to)
            })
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
    let embarked = crate::bridges::embarked_on(capabilities.domain, water, || false);
    if peace {
        return (!stock_peace_placement_occupied(rules, game, id, definition, to)).then_some(
            if active_route.is_some() {
                unit.embarked
            } else {
                embarked
            },
        );
    }
    let deck = crate::bridges::deck(rules, game, to);
    let landing_on_deck = capabilities.domain == Domain::Land && !embarked;
    (covert_or_trader
        || !game.units.iter().any(|(other, occupant)| {
            // Parked aircraft follow the carrier's authoritative position before
            // the air checkpoint updates the cached unit position.
            other != id
                && occupied_plot(game, other, occupant) == to
                && (!founding || layer == founding_layer(&occupant.kind))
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

fn stock_peace_site_blocks(rules: &Ruleset, game: &Game, visitor: PlayerId, plot: PlotId) -> bool {
    let tile = game.board.get(plot).unwrap();
    let district = query::movement::defensible_district_on_tile(rules, game, tile);
    tile.city
        .or_else(|| district.map(|district| district.city))
        .and_then(|city| game.cities.get(city))
        .is_some_and(|city| {
            city.owner != visitor
                && if crate::systems::is_at_war(game, visitor, city.owner) {
                    tile.city.is_some()
                        || district.is_some_and(|district| {
                            crate::production::district_operational(district)
                                && district.fortification.is_some()
                        })
                } else {
                    tactics::historical_district_base_strength(game, city) > 0
                }
        })
}

fn stock_peace_placement_occupied(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    definition: &UnitDef,
    plot: PlotId,
) -> bool {
    let unit = game.units.get(id).unwrap();
    let layer = founding_layer(&unit.kind);
    let current = occupied_plot(game, id, unit) == plot;
    let armed = |def: &UnitDef| def.melee > 0 || def.range > 0;
    game.units.iter().any(|(other, occupant)| {
        other != id
            && occupant.hp > 0
            && occupied_plot(game, other, occupant) == plot
            && founding_layer(&occupant.kind) == layer
            && if occupant.owner != unit.owner {
                !current || !crate::espionage::is_covert_unit(game, other)
            } else {
                !current
                    && !definition.can_trade
                    && rules.units.get_kind(&occupant.kind).is_some_and(|other| {
                        other.domain == definition.domain
                            && !other.can_trade
                            && other.formation_class() == definition.formation_class()
                            && armed(other) == armed(definition)
                    })
            }
    })
}

fn occupied_plot(game: &Game, id: UnitId, unit: &Unit) -> PlotId {
    match game.systems.air.aircraft.get(&id) {
        Some(Aircraft {
            base: Base::Carrier(carrier),
            patrol: None,
        }) => game.units.get(*carrier).map_or(unit.plot, |home| home.plot),
        _ => unit.plot,
    }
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
    let unit = game.units.relocate(id, plot).unwrap();
    unit.embarked = embarked;
    unit.mark_activity();
    rules.units[unit.kind.as_str()].class == UnitClass::NavalCarrier
}

fn relocate_stock_unit(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    plot: PlotId,
    embarked: bool,
) -> bool {
    let fortified_turns = tactics::stock_entry_fortification_turns(rules, game, plot);
    let unit = game.units.relocate(id, plot).unwrap();
    let cap_movement = unit.embarked != embarked;
    unit.embarked = embarked;
    unit.fortified = false;
    unit.fortified_turns = fortified_turns;
    let carrier = rules.units[unit.kind.as_str()].class == UnitClass::NavalCarrier;
    if cap_movement && let Some(stats) = query::unescorted_unit_stats(rules, game, id) {
        let unit = game.units.get_mut(id).unwrap();
        unit.movement = unit.movement.min(stats.movement);
    }
    carrier
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MovementPoints,
        content::stock_ruleset,
        diplomacy::{Terms, Treaty, has_open_borders},
        hex::Board,
        model::{City, District, DistrictLayout, Improvement, Plot, StandingOrder, Terrain, World},
        production::ConstructionStatus,
        setup::{GameConfig, new_game},
    };

    const FORMER_OPPONENT: PlayerId = PlayerId(0);
    const VISITOR: PlayerId = PlayerId(1);

    fn fixture() -> (Ruleset, Game) {
        let rules = stock_ruleset();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.board = Board::new(
            16,
            1,
            false,
            Plot {
                terrain: Terrain::Grassland,
                ..Default::default()
            },
        );
        game.units = Default::default();
        game.systems = Default::default();
        game.world = World::default();
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.discovered.clear();
            player.visible.clear();
            player.known_plots.clear();
        }
        game.players
            .get_mut(FORMER_OPPONENT)
            .unwrap()
            .civics
            .insert("early_empire".into());
        for plot in [PlotId(1), PlotId(2)] {
            game.board.get_mut(plot).unwrap().owner = Some(FORMER_OPPONENT);
        }
        (rules, game)
    }

    fn unit(game: &mut Game, kind: &str, plot: PlotId) -> UnitId {
        let id = game.units.insert(Unit {
            owner: VISITOR,
            kind: kind.into(),
            plot,
            hp: 100,
            movement: MovementPoints::ONE,
            standing_order: StandingOrder::Sleep,
            ..Default::default()
        });
        game.players.get_mut(VISITOR).unwrap().units.push(id);
        id
    }

    fn peace() -> AccessLoss<'static> {
        AccessLoss::StockDirectionalBorder {
            territory_owner: FORMER_OPPONENT,
            visitor: VISITOR,
            cause: StockBorderCause::PeaceTreaty,
        }
    }

    #[test]
    fn stock_naval_upgrade_scores_landing_from_a_land_city_using_the_saltwater_area() {
        let (rules, mut game) = fixture();
        let origin = PlotId(2);
        let lake = PlotId(0);
        let saltwater = PlotId(5);
        let city = game.cities.insert(City {
            owner: FORMER_OPPONENT,
            plot: origin,
            ..Default::default()
        });
        game.board.get_mut(origin).unwrap().city = Some(city);
        for plot in [0, 1].into_iter().chain(4..16) {
            game.board.get_mut(PlotId(plot)).unwrap().terrain = Terrain::Coast;
        }
        game.players.get_mut(VISITOR).unwrap().discovered = [origin, lake, saltwater].into();
        let successor = Unit {
            owner: VISITOR,
            kind: "caravel".into(),
            plot: origin,
            ..Default::default()
        };

        assert_eq!(
            stock_upgrade_landing(&rules, &game, &successor, &rules.units["caravel"]),
            Some((saltwater, false))
        );
    }

    #[test]
    fn stock_naval_upgrade_requires_water_or_a_completed_canal_beside_a_city_center() {
        let (rules, mut game) = fixture();
        game.board = Board::new(
            16,
            3,
            false,
            Plot {
                terrain: Terrain::Grassland,
                ..Default::default()
            },
        );
        let origin = PlotId(3);
        let canal_plot = PlotId(19);
        let water = PlotId(20);
        let other_water = PlotId(35);
        let city = game.cities.insert(City {
            owner: VISITOR,
            plot: origin,
            ..Default::default()
        });
        let tile = game.board.get_mut(origin).unwrap();
        tile.owner = Some(VISITOR);
        tile.city = Some(city);
        for plot in [water, other_water] {
            game.board.get_mut(plot).unwrap().terrain = Terrain::Coast;
        }
        game.players.get_mut(VISITOR).unwrap().discovered = [origin, water].into();
        let successor = Unit {
            owner: VISITOR,
            kind: "caravel".into(),
            plot: origin,
            ..Default::default()
        };
        let landing =
            |game: &Game| stock_upgrade_landing(&rules, game, &successor, &rules.units["caravel"]);
        assert_eq!(landing(&game), Some((water, false)));

        let canal = game.insert_district(District {
            city,
            plot: canal_plot,
            kind: "canal".into(),
            layout: DistrictLayout::NavalPassage {
                ports: [water, other_water],
            },
            construction: ConstructionStatus::Placed,
            ..Default::default()
        });
        game.board.get_mut(canal_plot).unwrap().district = Some(canal);
        assert_eq!(landing(&game), Some((water, false)));
        game.districts.get_mut(canal).unwrap().construction = ConstructionStatus::Complete;
        assert_eq!(landing(&game), Some((origin, false)));
        game.districts.get_mut(canal).unwrap().pillaged = true;
        assert_eq!(landing(&game), Some((origin, false)));

        let tile = game.board.get_mut(canal_plot).unwrap();
        tile.district = None;
        tile.terrain = Terrain::Ocean;
        assert!(
            !query::movement_capabilities_for_unit(
                &rules,
                &game,
                None,
                &successor,
                &rules.units["caravel"],
                false,
            )
            .unwrap()
            .can_enter_ocean
        );
        assert_eq!(landing(&game), Some((origin, false)));
    }

    #[test]
    fn stock_annex_checks_deployed_aircraft_at_their_physical_plot() {
        let (rules, mut game) = fixture();
        let origin = PlotId(2);
        let elsewhere = PlotId(3);
        let carrier_plot = PlotId(15);
        let carrier = unit(&mut game, "aircraft_carrier", carrier_plot);
        let returning = unit(&mut game, "fighter", origin);
        let away = unit(&mut game, "fighter", elsewhere);
        for (id, base, plot) in [
            (returning, Base::Carrier(carrier), origin),
            (away, Base::Airstrip(origin), elsewhere),
        ] {
            game.systems.air.aircraft.insert(
                id,
                Aircraft {
                    base,
                    patrol: Some(plot),
                },
            );
        }

        relocate(
            &rules,
            &mut game,
            AccessLoss::PlotAnnexation(origin),
            &mut Vec::new(),
        );

        let landed = game.units.get(returning).unwrap();
        assert_eq!(landed.plot, carrier_plot);
        assert_eq!(landed.movement, MovementPoints::ONE);
        assert_eq!(landed.standing_order, StandingOrder::None);
        assert_eq!(game.systems.air.aircraft[&returning].patrol, None);
        assert_eq!(game.units.get(away).unwrap().plot, elsewhere);
        assert_eq!(game.systems.air.aircraft[&away].patrol, Some(elsewhere));
    }

    #[test]
    fn stock_annex_loses_aircraft_when_first_rebase_candidate_cannot_bind() {
        let (rules, mut game) = fixture();
        let origin = PlotId(2);
        game.board.get_mut(origin).unwrap().terrain = Terrain::Mountain;
        game.diplomacy.relation_mut(VISITOR, FORMER_OPPONENT).at_war = true;
        let blocked = PlotId(6);
        let refuge = PlotId(4);
        let add_city_center = |game: &mut Game, plot| {
            let city = game.cities.insert(City {
                owner: VISITOR,
                plot,
                ..Default::default()
            });
            game.players.get_mut(VISITOR).unwrap().cities.push(city);
            let district = game.insert_district(District {
                city,
                plot,
                kind: "city_center".into(),
                ..Default::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(district);
            let tile = game.board.get_mut(plot).unwrap();
            tile.owner = Some(VISITOR);
            tile.city = Some(city);
            tile.district = Some(district);
            (city, district)
        };
        let (blocked_city, released) = add_city_center(&mut game, blocked);
        let (_, usable) = add_city_center(&mut game, refuge);
        let old = game.districts.get(released).unwrap().clone();
        game.remove_district(released);
        let recycled = game.insert_district(old);
        assert!(usable < recycled);
        game.cities.get_mut(blocked_city).unwrap().districts = vec![recycled];
        game.board.get_mut(blocked).unwrap().district = Some(recycled);
        game.units.insert(Unit {
            owner: FORMER_OPPONENT,
            kind: "warrior".into(),
            plot: blocked,
            hp: 100,
            ..Default::default()
        });
        let fighter = unit(&mut game, "fighter", origin);
        let mut events = Vec::new();
        relocate(
            &rules,
            &mut game,
            AccessLoss::PlotAnnexation(origin),
            &mut events,
        );

        assert_eq!(events, ["Air base overrun"]);
        assert!(!game.units.contains(fighter));
        assert!(
            game.units
                .owner_roster(VISITOR)
                .any(|(id, slot)| id == fighter && slot.held().is_some())
        );
    }

    #[test]
    fn stock_annex_checks_aircraft_after_the_foreign_ground_unit_leaves() {
        let (rules, mut game) = fixture();
        let origin = PlotId(2);
        game.board.get_mut(origin).unwrap().owner = Some(VISITOR);
        game.players
            .get_mut(VISITOR)
            .unwrap()
            .civics
            .insert("early_empire".into());
        let fighter = unit(&mut game, "fighter", origin);
        let foreign = game.units.insert(Unit {
            owner: FORMER_OPPONENT,
            kind: "warrior".into(),
            plot: origin,
            hp: 100,
            ..Default::default()
        });
        game.players
            .get_mut(FORMER_OPPONENT)
            .unwrap()
            .units
            .push(foreign);
        assert!(!stock_aircraft_placement_valid(
            &rules, &game, fighter, origin
        ));
        relocate(
            &rules,
            &mut game,
            AccessLoss::PlotAnnexation(origin),
            &mut Vec::new(),
        );

        assert_eq!(game.units.get(fighter).unwrap().plot, origin);
        assert_eq!(
            game.units.get(fighter).unwrap().standing_order,
            StandingOrder::Sleep
        );
        assert_eq!(game.units.get(foreign).unwrap().plot, PlotId(1));
    }

    #[test]
    fn stock_annex_rebases_to_visible_airstrip_in_native_ring_order() {
        let (rules, mut game) = fixture();
        game.board = Board::new(
            12,
            5,
            true,
            Plot {
                terrain: Terrain::Grassland,
                ..Default::default()
            },
        );
        let origin = PlotId(27);
        let geometry = game.board.geometry();
        let center = geometry.hex(origin).unwrap();
        let north = geometry
            .id_at(Hex {
                q: center.q + 1,
                r: center.r - 1,
            })
            .unwrap();
        let south = geometry
            .id_at(Hex {
                q: center.q,
                r: center.r + 1,
            })
            .unwrap();
        assert!(north < south);
        game.board.get_mut(origin).unwrap().owner = Some(FORMER_OPPONENT);
        for plot in [north, south] {
            let tile = game.board.get_mut(plot).unwrap();
            tile.owner = Some(VISITOR);
            tile.improvement = Some(Improvement {
                kind: "airstrip".into(),
                pillaged: false,
            });
            game.players.get_mut(VISITOR).unwrap().visible.insert(plot);
        }
        let fighter = unit(&mut game, "fighter", origin);
        relocate(
            &rules,
            &mut game,
            AccessLoss::PlotAnnexation(origin),
            &mut Vec::new(),
        );

        let landed = game.units.get(fighter).unwrap();
        assert_eq!(landed.plot, south);
        assert_eq!(landed.movement, MovementPoints::ZERO);
        assert_eq!(
            landed.standing_order,
            StandingOrder::Waiting {
                activity: crate::model::WaitingActivity::Heal,
                operation: None,
            }
        );
        assert_eq!(
            game.systems.air.aircraft[&fighter].base,
            Base::Airstrip(south)
        );
    }

    #[test]
    fn stock_peace_displaces_in_recycled_owner_slot_order_despite_open_borders() {
        let (rules, mut game) = fixture();
        let origin = PlotId(1);
        let destination = PlotId(3);
        for (index, plot) in game.board.plots.iter_mut().enumerate() {
            if !(1..=3).contains(&index) {
                plot.terrain = Terrain::Mountain;
            }
        }
        game.systems.diplomacy.treaties.push(Treaty {
            agreement: 0,
            from: FORMER_OPPONENT,
            to: VISITOR,
            until: game.turn + 15,
            terms: Terms {
                open_borders: true,
                ..Default::default()
            },
        });
        assert!(has_open_borders(&rules, &game, FORMER_OPPONENT, VISITOR));
        game.players.get_mut(VISITOR).unwrap().discovered = [PlotId(2), destination].into();
        game.board.get_mut(destination).unwrap().improvement = Some(Improvement {
            kind: "fort".into(),
            pillaged: false,
        });

        let released = unit(&mut game, "warrior", origin);
        let earlier_id = unit(&mut game, "warrior", origin);
        game.units.remove(released).unwrap();
        let recycled_slot = unit(&mut game, "warrior", origin);
        assert!(earlier_id < recycled_slot);

        relocate(&rules, &mut game, peace(), &mut Vec::new());

        let landed = game.units.get(recycled_slot).unwrap();
        assert_eq!(landed.plot, destination);
        assert_eq!(landed.standing_order, StandingOrder::None);
        assert_eq!(landed.movement, MovementPoints::ONE);
        assert_eq!(landed.fortified_turns, 2);
        let blocked = game.units.get(earlier_id).unwrap();
        assert_eq!(blocked.plot, origin);
        assert_eq!(blocked.standing_order, StandingOrder::Sleep);
    }

    #[test]
    fn stock_peace_checks_current_placement_for_border_exempt_units() {
        let (rules, mut game) = fixture();
        let origin = PlotId(1);
        let district = PlotId(2);
        let ordinary_origin = PlotId(3);
        game.board.get_mut(ordinary_origin).unwrap().owner = Some(FORMER_OPPONENT);
        let second_district = PlotId(4);
        for plot in [district, second_district] {
            let other_city = game.cities.insert(City {
                owner: FORMER_OPPONENT,
                plot,
                ..Default::default()
            });
            let tile = game.board.get_mut(plot).unwrap();
            tile.city = Some(other_city);
            tile.owner = Some(FORMER_OPPONENT);
        }
        game.players.get_mut(VISITOR).unwrap().discovered = [PlotId(0), district].into();

        let missionary = unit(&mut game, "missionary", origin);
        let inquisitor = unit(&mut game, "inquisitor", ordinary_origin);
        let archaeologist = unit(&mut game, "archaeologist", ordinary_origin);
        let rock_band = unit(&mut game, "rock_band", origin);
        let trader = unit(&mut game, "trader", origin);
        let spy = unit(&mut game, "spy", origin);
        let stationed_spy = unit(&mut game, "spy", second_district);

        relocate(&rules, &mut game, peace(), &mut Vec::new());

        for id in [missionary, rock_band, trader] {
            let unit = game.units.get(id).unwrap();
            assert_eq!(unit.plot, origin);
            assert_eq!(unit.standing_order, StandingOrder::Sleep);
        }
        assert_eq!(game.units.get(inquisitor).unwrap().plot, PlotId(0));
        assert_eq!(game.units.get(archaeologist).unwrap().plot, PlotId(0));
        assert_eq!(game.units.get(spy).unwrap().plot, district);
        assert_eq!(
            game.units.get(spy).unwrap().standing_order,
            StandingOrder::None
        );
        assert_eq!(game.units.get(stationed_spy).unwrap().plot, second_district);
        assert_eq!(
            game.units.get(stationed_spy).unwrap().standing_order,
            StandingOrder::Sleep
        );
    }

    #[test]
    fn stock_peace_honors_an_archaeologists_earned_border_ability() {
        let (rules, mut game) = fixture();
        let origin = PlotId(1);
        let archaeologist = unit(&mut game, "archaeologist", origin);
        let city = game.cities.insert(City {
            owner: VISITOR,
            ..Default::default()
        });
        game.world.wonders.insert("terracotta_army".into(), city);
        assert!(crate::ordinary_content::archaeologist_open_borders(
            &rules, &game, VISITOR
        ));
        game.players.get_mut(VISITOR).unwrap().discovered = [PlotId(0)].into();

        relocate(&rules, &mut game, peace(), &mut Vec::new());

        let unit = game.units.get(archaeologist).unwrap();
        assert_eq!(unit.plot, origin);
        assert_eq!(unit.standing_order, StandingOrder::Sleep);
    }

    #[test]
    fn stock_peace_preserves_unit_when_no_revealed_alternate_is_in_range() {
        let (rules, mut game) = fixture();
        let origin = PlotId(1);
        let id = unit(&mut game, "warrior", origin);
        let before = serde_json::to_value(game.units.get(id).unwrap()).unwrap();
        game.players.get_mut(VISITOR).unwrap().discovered = [origin, PlotId(12)].into();

        relocate(&rules, &mut game, peace(), &mut Vec::new());

        assert_eq!(
            serde_json::to_value(game.units.get(id).unwrap()).unwrap(),
            before
        );
    }
}
