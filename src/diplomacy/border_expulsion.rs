use crate::{
    air::{Aircraft, Base},
    hex::Hex,
    ids::{CityId, PlayerId, PlotId, UnitId},
    model::{Game, Unit},
    query::{
        self,
        movement::{territorial_entry_allowed, unit_ignores_closed_borders},
    },
    rules::{Domain, Ruleset, UnitClass},
    tactics,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(crate) enum StockBorderCause {
    WarDeclaration,
    OpenBordersExpired,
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
    CityStateLiberation { city: CityId, liberator: PlayerId },
    CityFounding { plot: PlotId, center: bool },
}

impl AccessLoss<'_> {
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
            Self::CityFounding { plot: site, .. } => plot == *site,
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
        if matches!(
            self,
            Self::DeclaredWars(_) | Self::StockDirectionalBorder { .. }
        ) {
            let class = rules.units[unit.kind.as_str()].class;
            return !unit_ignores_closed_borders(rules, game, unit, class);
        }
        if matches!(self, Self::CityFounding { .. }) {
            return founding_aircraft(rules, unit)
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
                territory_owner, ..
            } => owner == *territory_owner,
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
        AccessLoss::CityFounding { .. } => (
            "A unit was displaced by city founding",
            "City founding left no legal tile for a displaced unit",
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
    let mut displaced: BTreeSet<_> = game
        .units
        .iter()
        .filter_map(|(id, unit)| {
            let owner = game.board.get(unit.plot)?.owner?;
            (loss.affects(game, unit.plot, owner, unit.owner)
                && unit.hp > 0
                && (founding.is_some() || crate::unit_orders::has_route_domain(rules, unit))
                && loss.requires_displacement(rules, game, id, unit, owner))
            .then_some(id)
        })
        .collect();

    let mut moved_carrier = false;
    let mut individual = BTreeSet::new();
    while let Some(id) = if let Some(residents) = &founding {
        residents.iter().copied().find(|id| displaced.remove(id))
    } else {
        displaced.pop_first()
    } {
        let Some(unit) = game.units.get(id) else {
            continue;
        };
        let origin = unit.plot;
        let owner = unit.owner;
        if founding.is_some() {
            if founding_aircraft(rules, unit) {
                relocate_founding_air(rules, game, id, owner, origin, events);
                continue;
            }
            if legal_landing(rules, game, &loss, id, origin).is_some() {
                continue;
            }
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
    let unit_ids: Vec<_> = game.units.ids_for_owner_in_slot_order(visitor).collect();
    let mut moved_carrier = false;
    for id in unit_ids {
        let Some(unit) = game.units.get(id) else {
            continue;
        };
        let origin = unit.plot;
        if unit.hp <= 0
            || !crate::unit_orders::has_route_domain(rules, unit)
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
        let area_origin = stock_directional_area_origin(rules, game, member, origin);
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
            let Some(embarked) = legal_landing(rules, game, loss, member, plot) else {
                break;
            };
            let changed_plot = game.units.get(member).unwrap().plot != plot;
            let carrier = relocate_stock_unit(rules, game, member, plot, embarked);
            if changed_plot {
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

fn stock_directional_area_origin(
    rules: &Ruleset,
    game: &Game,
    member: UnitId,
    origin: PlotId,
) -> PlotId {
    let definition = game
        .units
        .get(member)
        .and_then(|unit| rules.units.get_kind(&unit.kind));
    if !definition.is_some_and(|definition| definition.domain == Domain::Sea)
        || game.board.get(origin).is_some_and(query::is_water)
    {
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
        residents.sort_by_key(|&id| founding_aircraft(rules, game.units.get(id).unwrap()));
    }
    layers
}

fn founding_aircraft(rules: &Ruleset, unit: &Unit) -> bool {
    rules
        .units
        .get_kind(&unit.kind)
        .is_some_and(|def| def.domain == Domain::Air)
}

fn relocate_founding_air(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    owner: PlayerId,
    origin: PlotId,
    events: &mut Vec<String>,
) {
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
        events.push("An aircraft was displaced by city founding".into());
    } else {
        crate::lifecycle::remove_unit_with_delayed_owner_slot(rules, game, id);
        events.push("An aircraft was lost during city founding".into());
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
    let definition = rules.units.get(unit.kind.as_str())?;
    let tile = game.board.get(to)?;
    let capabilities = query::movement_capabilities(rules, game, id)?;
    let water = query::is_water(tile);
    let passage = crate::canals::naval_passage(rules, game, to);
    let founding = matches!(loss, AccessLoss::CityFounding { .. });
    let layer = founding_layer(&unit.kind);
    let covert_or_trader = founding && matches!(layer, FoundingLayer::Spy | FoundingLayer::Trader);
    let religious = founding && layer == FoundingLayer::Religious;
    if !query::terrain_entry_allowed_with_passage(&capabilities, tile, passage)
        || !crate::geography::passable(game, to)
        || (!covert_or_trader && !territorial_entry_allowed(rules, game, id, tile.owner))
        || tile
            .owner
            .is_some_and(|owner| loss.forbids_landing(rules, game, unit, to, owner))
        || (!covert_or_trader && !religious && foreign_site_blocks_placement(game, unit.owner, to))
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
