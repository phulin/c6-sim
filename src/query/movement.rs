//! Movement costs from owned unit abilities and the facts of a single step.
use crate::{
    MovementPoints,
    geography::NaturalWonder,
    ids::{PlotId, UnitId},
    model::{Feature, Game, Plot, Unit},
    rules::{Domain, Ruleset, UnitClass, UnitDef},
    visibility::Observation,
};
use serde::{Deserialize, Serialize};

/// Cost rules known to the unit's owner, independent of destination state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MovementCostProfile {
    #[serde(default)]
    naval: bool,
    embark_cost: Option<MovementPoints>,
    disembark_cost: Option<MovementPoints>,
    #[serde(default)]
    land_transition: bool,
    affected_by_zone_of_control: bool,
    ignores_terrain: bool,
    ignores_hills: bool,
}

pub fn cost_profile(rules: &Ruleset, game: &Game, id: UnitId) -> Option<MovementCostProfile> {
    let unit = game.units.get(id)?;
    let definition = rules.units.get(&unit.kind)?;
    let class = definition.class;
    let transition_cost = crate::civilization::complete::embark_movement_cost(rules, game, id)
        .map(MovementPoints::from_whole)
        .or_else(|| {
            unit.promotions
                .contains("amphibious")
                .then_some(MovementPoints::ONE)
        });
    Some(MovementCostProfile {
        naval: definition.domain == Domain::Sea,
        embark_cost: transition_cost,
        disembark_cost: if definition.free_disembark {
            Some(MovementPoints::ZERO)
        } else {
            transition_cost
        },
        land_transition: definition.domain == Domain::Land && class != UnitClass::GiantDeathRobot,
        affected_by_zone_of_control: !crate::tactics::ignores_zoc(game, id)
            && !matches!(
                class,
                UnitClass::LightCavalry
                    | UnitClass::HeavyCavalry
                    | UnitClass::Civilian
                    | UnitClass::Support
                    | UnitClass::Religious
                    | UnitClass::NavalRaider
            ),
        ignores_terrain: crate::religion::movement_ignores_terrain(game, unit),
        ignores_hills: crate::geography::ignores_hills(game, id),
    })
}

struct StepTerrain<'a> {
    from: &'a Plot,
    to: &'a Plot,
    river_crossing: bool,
    natural_wonder: Option<NaturalWonder>,
    embark_facility: bool,
    deck_edge: bool,
    from_deck: bool,
}

pub(crate) fn unique_terrain_discount(unit: &Unit, plot: &Plot) -> bool {
    matches!(unit.kind.as_str(), "oromo_cavalry" | "khevsur") && plot.hills
        || unit.kind == "ngao_mbeba" && wooded(plot)
}

pub(crate) fn promotion_terrain_discount(unit: &Unit, plot: &Plot) -> bool {
    unit.promotions.contains("ranger") && wooded(plot)
        || unit.promotions.contains("alpine") && plot.hills
}

fn wooded(plot: &Plot) -> bool {
    matches!(plot.feature, Some(Feature::Woods | Feature::Rainforest))
}

pub(crate) fn wonder_surcharge(wonder: Option<NaturalWonder>) -> i32 {
    i32::from(matches!(
        wonder,
        Some(
            NaturalWonder::Gobustan
                | NaturalWonder::ChocolateHills
                | NaturalWonder::Pantanal
                | NaturalWonder::UbsunurHollow
        )
    ))
}

pub(super) fn projects_zone_of_control(definition: &UnitDef, water: bool) -> bool {
    definition.melee > 0
        && definition.domain == if water { Domain::Sea } else { Domain::Land }
        && (definition.exerts_zone_of_control
            || !matches!(
                definition.class,
                UnitClass::Ranged | UnitClass::Siege | UnitClass::NavalRanged
            ))
}

pub(crate) fn route_edge_cost(from: &Plot, to: &Plot, river: bool) -> Option<MovementPoints> {
    if from.pillaged || to.pillaged || super::is_water(from) || super::is_water(to) {
        return None;
    }
    from.road.edge_cost(to.road, river)
}

#[derive(Clone, Copy)]
struct StepCost {
    price: MovementPoints,
    spend_up_to_price: bool,
    stop: bool,
    strict: bool,
}

impl StepCost {
    fn with_peer(self, peer: Self) -> Self {
        Self {
            price: self.price.max(peer.price),
            spend_up_to_price: self.spend_up_to_price && peer.spend_up_to_price,
            stop: self.stop || peer.stop,
            strict: self.strict || peer.strict,
        }
    }

    fn remaining(self, budget: MovementPoints) -> MovementPoints {
        if self.stop {
            MovementPoints::ZERO
        } else {
            budget.spend(self.price)
        }
    }
}

fn step_cost(
    unit: &Unit,
    profile: MovementCostProfile,
    step: &StepTerrain<'_>,
    zone_of_control: bool,
) -> StepCost {
    let from_water = super::is_water(step.from) && !step.from_deck;
    let to_water = super::is_water(step.to) && !step.deck_edge;
    let transition = profile.land_transition && from_water != to_water;
    let price = if profile.naval {
        MovementPoints::ONE
    } else if step.deck_edge {
        let route = |p: &Plot| {
            if super::is_water(p) {
                crate::RouteTier::Modern
            } else if p.pillaged {
                crate::RouteTier::None
            } else {
                p.road
            }
        };
        route(step.from)
            .edge_cost(route(step.to), step.river_crossing)
            .unwrap_or(MovementPoints::ONE)
    } else if transition {
        let directional_cost = if to_water {
            profile.embark_cost
        } else {
            profile.disembark_cost
        };
        directional_cost
            .unwrap_or_else(|| MovementPoints::from_whole(if step.embark_facility { 1 } else { 3 }))
    } else if from_water || to_water {
        MovementPoints::ONE
    } else if let Some(cost) = route_edge_cost(step.from, step.to, step.river_crossing) {
        cost
    } else if profile.ignores_terrain
        || unique_terrain_discount(unit, step.to)
        || promotion_terrain_discount(unit, step.to)
    {
        MovementPoints::ONE
    } else {
        let base = if step.river_crossing { 3 } else { 1 };
        MovementPoints::from_whole(
            base + i32::from(step.to.hills && !profile.ignores_hills)
                + wonder_surcharge(step.natural_wonder)
                + i32::from(wooded(step.to) || step.to.feature == Some(Feature::Marsh)),
        )
    };
    StepCost {
        price,
        spend_up_to_price: transition,
        stop: profile.affected_by_zone_of_control && zone_of_control,
        strict: false,
    }
}

pub(crate) fn embark_facility(game: &Game, plot: &Plot) -> bool {
    plot.city.is_some()
        || plot
            .district
            .and_then(|id| game.districts.get(id))
            .is_some_and(|district| {
                matches!(
                    district.kind.as_str(),
                    "harbor" | "cothon" | "royal_navy_dockyard"
                ) && crate::production::district_operational(district)
            })
}

pub(super) fn truth_cost(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
) -> Result<MovementPoints, String> {
    let own = member_cost(rules, game, id, to, false)?.0;
    Ok(if let Some(peer) = crate::tactics::escort(game, id) {
        own.with_peer(member_cost(rules, game, peer, to, false)?.0)
            .price
    } else {
        own.price
    })
}

pub(crate) enum StepPlan {
    Move {
        remaining: MovementPoints,
        allowance: Option<MovementPoints>,
        escort: Option<(UnitId, MovementPoints, Option<MovementPoints>)>,
        embarked: bool,
    },
    Stop {
        escort: Option<UnitId>,
    },
}

pub(crate) fn prepare_step(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
) -> Result<StepPlan, String> {
    let unit = game.units.get(id).ok_or("unknown unit")?;
    let player = game.players.get(unit.owner).ok_or("unknown unit owner")?;
    let visible = player.visible.contains(&to);
    let escort = crate::tactics::escort(game, id);
    let observed_tunnel = known_tunnel(game, unit.owner, unit.plot, to);
    if game.board.distance(unit.plot, to) != Some(1) && !observed_tunnel {
        return Err("destination is neither adjacent nor a known tunnel exit".into());
    }
    if game.board.distance(unit.plot, to) != Some(1) {
        for member in std::iter::once(id).chain(escort) {
            let participant = game.units.get(member).ok_or("missing escort")?;
            if !rules
                .units
                .get(&participant.kind)
                .is_some_and(|def| def.domain == Domain::Land)
                || !known_tunnel(game, unit.owner, participant.plot, to)
            {
                return Err("tunnel traversal requires a land unit and a known exit".into());
            }
        }
    }
    if !visible {
        for member in std::iter::once(id).chain(escort) {
            let member_unit = game.units.get(member).ok_or("missing escort")?;
            if member_unit.movement.is_empty()
                || game.board.distance(member_unit.plot, to) != Some(1)
                    && !known_tunnel(game, unit.owner, member_unit.plot, to)
            {
                return Err("movement participant cannot reach destination".into());
            }
            if crate::cliffs::known_blocked(rules, game, member, to) {
                return Err("known cliff blocks movement".into());
            }
            if let Some(tile) = player.known_plots.get(&to) {
                let capabilities = super::movement_capabilities(rules, game, member)
                    .ok_or("unknown movement capabilities")?;
                if !(capabilities.domain == Domain::Land
                    && !member_unit.embarked
                    && crate::bridges::known_land_edge(
                        rules,
                        game,
                        unit.owner,
                        member_unit.plot,
                        to,
                    ))
                    && !super::terrain_entry_allowed_with_passage(
                        &capabilities,
                        tile,
                        tile.district.is_some()
                            || tile
                                .wonder
                                .as_ref()
                                .is_some_and(|k| crate::canals::is_panama(rules, k)),
                    )
                {
                    return Err("known terrain is impassable".into());
                }
            }
        }
    }
    match resolve_step(rules, game, id, to, visible, escort) {
        Ok(plan) => Ok(plan),
        Err(_) if !visible || observed_tunnel && !truth_tunnel(game, unit.plot, to) => {
            Ok(StepPlan::Stop { escort })
        }
        Err(error) => Err(error),
    }
}

fn resolve_step(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
    visible: bool,
    escort: Option<UnitId>,
) -> Result<StepPlan, String> {
    let (own, hidden_block) = member_cost(rules, game, id, to, visible)?;
    let (cost, hidden_block) = match escort {
        Some(peer) => {
            let (peer_cost, peer_block) = member_cost(rules, game, peer, to, visible)?;
            (own.with_peer(peer_cost), hidden_block || peer_block)
        }
        None => (own, hidden_block),
    };
    let remaining = |id| {
        let unit = game.units.get(id).ok_or("missing movement participant")?;
        if unit.movement.is_empty() {
            return Err("movement participant has no movement");
        }
        let delta = crate::congress::emergency_movement_bonus(game, unit.owner, to)
            - crate::congress::emergency_movement_bonus(game, unit.owner, unit.plot);
        let budget = unit.movement.with_whole_bonus(delta);
        let full = unit
            .movement_start
            .or_else(|| super::unit_stats(rules, game, id).map(|s| s.movement))
            .map(|allowance| allowance.with_whole_bonus(delta));
        if member_affordability(Some(cost), budget, full) != Affordability::Affordable {
            return Err("insufficient movement for terrain");
        }
        Ok((cost.remaining(budget), full))
    };
    let (own_remaining, allowance) = remaining(id)?;
    let escort_remaining = escort
        .map(|peer| remaining(peer).map(|(budget, allowance)| (peer, budget, allowance)))
        .transpose()?;
    if hidden_block {
        return Ok(StepPlan::Stop { escort });
    }
    Ok(StepPlan::Move {
        remaining: own_remaining,
        allowance,
        escort: escort_remaining,
        embarked: crate::bridges::embarked_after(rules, game, game.units.get(id).unwrap(), to),
    })
}

/// Pure directional border rule shared by actual and observed entry/dig checks.
pub fn border_permission(own_or_unowned: bool, war: bool, open: bool, exempt: bool) -> bool {
    own_or_unowned || war || open || exempt
}

pub(crate) fn territorial_entry_allowed(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    owner: Option<crate::ids::PlayerId>,
) -> bool {
    let Some(unit) = game.units.get(id) else {
        return false;
    };
    let Some(def) = rules.units.get(&unit.kind) else {
        return false;
    };
    let exempt = ignores_closed_borders(&unit.kind, def.class)
        || unit.kind == "archaeologist"
            && crate::ordinary_content::archaeologist_open_borders(rules, game, unit.owner);
    border_permission(
        owner.is_none_or(|owner| owner == unit.owner),
        owner.is_some_and(|owner| crate::systems::is_at_war(game, unit.owner, owner)),
        owner.is_some_and(|owner| {
            crate::diplomacy::has_open_borders(rules, game, owner, unit.owner)
        }),
        exempt,
    )
}

pub(crate) fn observed_territorial_entry_allowed(
    rules: &Ruleset,
    o: &Observation,
    id: UnitId,
    unit: &Unit,
    owner: Option<crate::ids::PlayerId>,
) -> bool {
    let exempt = rules
        .units
        .get(&unit.kind)
        .is_some_and(|d| ignores_closed_borders(&unit.kind, d.class))
        || unit.kind == "archaeologist"
            && o.unit_movement
                .get(&id)
                .is_some_and(|c| c.archaeologist_borders);
    border_permission(
        owner.is_none_or(|owner| owner == o.player_id),
        owner
            .and_then(|owner| o.known_players.get(&owner))
            .is_none_or(|p| p.at_war),
        owner
            .and_then(|owner| o.known_players.get(&owner))
            .is_some_and(|p| p.open_borders),
        exempt,
    )
}

pub(crate) fn ignores_closed_borders(kind: &str, class: UnitClass) -> bool {
    kind == "rock_band" || class == UnitClass::Religious && kind != "inquisitor"
}

fn member_cost(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
    classify_hidden: bool,
) -> Result<(StepCost, bool), String> {
    let unit = game.units.get(id).ok_or("unknown unit")?;
    let definition = rules.units.get(&unit.kind).ok_or("unknown unit kind")?;
    let adjacent = game.board.distance(unit.plot, to) == Some(1);
    if !adjacent
        && (definition.domain != Domain::Land || !known_tunnel(game, unit.owner, unit.plot, to))
    {
        return Err("destination is not adjacent".into());
    }
    let entry = super::assess_entry(rules, game, id, to, classify_hidden);
    if entry == super::Entry::KnownBlock {
        return Err("destination is impassable, closed, or occupied".into());
    }
    let profile = cost_profile(rules, game, id).ok_or("unknown movement capabilities")?;
    let from = game.board.get(unit.plot).ok_or("unknown origin")?;
    let destination = game.board.get(to).ok_or("unknown destination")?;
    let step = StepTerrain {
        from,
        to: destination,
        river_crossing: game.board.is_river_crossing(unit.plot, to),
        natural_wonder: crate::geography::natural_wonder_at(game, to).map(|(_, kind)| kind),
        embark_facility: embark_facility(game, from) || embark_facility(game, destination),
        deck_edge: definition.domain == Domain::Land
            && !unit.embarked
            && crate::bridges::land_edge(rules, game, unit.plot, to),
        from_deck: definition.domain == Domain::Land
            && !unit.embarked
            && crate::bridges::deck(rules, game, unit.plot),
    };
    // Zone of control affects the actual remainder, never affordability.
    let zone_of_control = profile.affected_by_zone_of_control
        && super::zone_of_control_for_domain(
            rules,
            game,
            unit.owner,
            to,
            if game.board.get(to).is_some_and(super::is_water) && !step.deck_edge {
                Domain::Sea
            } else {
                definition.domain
            },
        );
    Ok((
        {
            let ordinary = step_cost(unit, profile, &step, zone_of_control);
            if (!adjacent || ordinary.price > MovementPoints::from_whole(2))
                && definition.domain == Domain::Land
                && known_tunnel(game, unit.owner, unit.plot, to)
            {
                if !truth_tunnel(game, unit.plot, to) {
                    return Err("known tunnel route is obstructed".into());
                }
                StepCost {
                    price: MovementPoints::from_whole(2),
                    strict: true,
                    spend_up_to_price: false,
                    stop: ordinary.stop,
                }
            } else {
                ordinary
            }
        },
        entry == super::Entry::HiddenBlock,
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Affordability {
    Affordable,
    Unaffordable,
    Unresolved,
}

fn member_affordability(
    cost: Option<StepCost>,
    remaining: MovementPoints,
    full: Option<MovementPoints>,
) -> Affordability {
    if remaining.is_empty() {
        return Affordability::Unaffordable;
    }
    let Some(cost) = cost else {
        return Affordability::Unresolved;
    };
    if cost.strict {
        return if cost.price <= remaining {
            Affordability::Affordable
        } else {
            Affordability::Unaffordable
        };
    }
    if cost.spend_up_to_price
        || cost.price <= remaining
        || full.is_some_and(|full| remaining.can_step(cost.price, full))
    {
        Affordability::Affordable
    } else if full.is_some() {
        Affordability::Unaffordable
    } else {
        Affordability::Unresolved
    }
}

impl Affordability {
    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unaffordable, _) | (_, Self::Unaffordable) => Self::Unaffordable,
            (Self::Affordable, Self::Affordable) => Self::Affordable,
            _ => Self::Unresolved,
        }
    }
}

pub(crate) fn observed_zone_of_control(
    rules: &Ruleset,
    observation: &Observation,
    geometry: crate::hex::HexGeometry,
    to: PlotId,
    naval_target: bool,
) -> bool {
    observation.units.iter().any(|(_, view)| {
        view.owner != observation.player_id
            && observation
                .known_players
                .get(&view.owner)
                .is_some_and(|player| player.at_war)
            && observation.visible.contains(&view.plot)
            && geometry.distance(view.plot, to) == Some(1)
            && (naval_target
                || !observation
                    .known_river_edges
                    .contains(&(view.plot.min(to), view.plot.max(to))))
            && (naval_target
                || !(crate::bridges::observed_deck(rules, observation, view.plot)
                    || crate::bridges::observed_deck(rules, observation, to))
                || crate::bridges::observed_land_edge(rules, observation, view.plot, to))
            && rules.units.get(&view.kind).is_some_and(|definition| {
                observation.known_tiles.get(&to).is_some_and(|_tile| {
                    projects_zone_of_control(definition, naval_target)
                        && (!naval_target
                            || crate::canals::observed_naval_edge(observation, view.plot, to))
                })
            })
    })
}

/// Missing destination facts keep the order conditional. Each member of an
/// escort pair must pass the same observed terrain and stacking checks.
pub(crate) fn observed_member_can_enter<'a>(
    rules: &Ruleset,
    o: &Observation,
    id: UnitId,
    unit: &Unit,
    plot: PlotId,
    active_traders: &std::collections::BTreeSet<UnitId>,
    mut occupants: impl Iterator<Item = (UnitId, &'a crate::visibility::UnitView)>,
) -> bool {
    if crate::cliffs::observed_blocked(rules, o, id, unit, plot) {
        return false;
    }
    let Some(tile) = o.known_tiles.get(&plot) else {
        return true;
    };
    if crate::fortifications::observed_protects(o, tile.owner.unwrap_or(unit.owner), plot)
        && tile.owner.is_some_and(|owner| owner != unit.owner)
    {
        return false;
    }
    if crate::bridges::deck_unit(rules, &unit.kind, unit.embarked)
        && !crate::query::is_water(tile)
        && crate::bridges::observed_deck(rules, o, unit.plot)
        && !crate::bridges::observed_land_edge(rules, o, unit.plot, plot)
    {
        return false;
    }
    if o.unit_movement.get(&id).is_some_and(|caps| {
        caps.domain == crate::rules::Domain::Sea
            && !crate::canals::observed_naval_edge(o, unit.plot, plot)
    }) {
        return false;
    }
    if o.unit_movement.get(&id).is_some_and(|caps| {
        !(caps.domain == crate::rules::Domain::Land
            && !unit.embarked
            && crate::bridges::observed_land_edge(rules, o, unit.plot, plot))
            && !crate::query::terrain_entry_allowed_with_passage(
                caps,
                tile,
                crate::canals::observed_naval_passage(rules, o, plot),
            )
    }) {
        return false;
    }
    if !o.visible.contains(&plot) {
        return true;
    }
    let Some(def) = rules.units.get(&unit.kind) else {
        return true;
    };
    !occupants.any(|(other, v)| {
        let arriving_deck = crate::bridges::deck_unit(rules, &unit.kind, unit.embarked)
            && crate::bridges::observed_land_edge(rules, o, unit.plot, plot);
        if other == id
            || v.plot != plot
            || crate::bridges::observed_deck(rules, o, plot)
                && arriving_deck != crate::bridges::deck_unit(rules, &v.kind, v.embarked)
        {
            return false;
        }
        if crate::query::stacking_layer(def.class) == 0
            && v.kind == "trader"
            && o.domains.trade.is_none()
        {
            return false;
        }
        !crate::tactics::observed_hostile_entry_for(rules, o, id, unit, v)
            && crate::query::entry_blocks(
                def.class,
                rules.units.get(&v.kind).map(|d| d.class),
                v.owner == o.player_id,
                active_traders.contains(&other),
                v.kind == "spy",
            )
    }) && !o
        .geography
        .wonders
        .values()
        .any(|w| w.tiles.contains(&plot) && !crate::geography::definition(w.kind).passable)
        && !o
            .cities
            .iter()
            .any(|(_, city)| city.plot == plot && city.owner != o.player_id)
        && crate::query::movement::observed_territorial_entry_allowed(
            rules, o, id, unit, tile.owner,
        )
}

#[derive(Clone, Copy)]
struct ObservedCost {
    to: PlotId,
    adjacent: bool,
    zone_of_control: bool,
}

fn observed_step_cost(
    rules: &Ruleset,
    observation: &Observation,
    id: UnitId,
    unit: &Unit,
    facts: ObservedCost,
    tunnel: impl Fn() -> bool,
) -> Option<StepCost> {
    let ObservedCost {
        to,
        adjacent,
        zone_of_control,
    } = facts;
    let profile = *observation.movement_cost_profiles.get(&id)?;
    let tunnel_cost = |stop| StepCost {
        price: MovementPoints::from_whole(2),
        strict: true,
        spend_up_to_price: false,
        stop,
    };
    if !adjacent && tunnel() {
        return Some(tunnel_cost(
            profile.affected_by_zone_of_control && zone_of_control,
        ));
    }
    let step = StepTerrain {
        from: observation.known_tiles.get(&unit.plot)?,
        to: observation.known_tiles.get(&to)?,
        river_crossing: observation
            .known_river_edges
            .contains(&(unit.plot.min(to), unit.plot.max(to))),
        natural_wonder: observation
            .geography
            .wonders
            .values()
            .find(|wonder| wonder.tiles.contains(&to))
            .map(|wonder| wonder.kind),
        embark_facility: observation.embark_facilities.contains(&unit.plot)
            || observation.embark_facilities.contains(&to),
        deck_edge: !profile.naval
            && !unit.embarked
            && crate::bridges::observed_land_edge(rules, observation, unit.plot, to),
        from_deck: !profile.naval
            && !unit.embarked
            && crate::bridges::observed_deck(rules, observation, unit.plot),
    };
    let ordinary = step_cost(unit, profile, &step, zone_of_control);
    if ordinary.price > MovementPoints::from_whole(2) && tunnel() {
        Some(tunnel_cost(ordinary.stop))
    } else {
        Some(ordinary)
    }
}

/// Estimate a future move using remembered facts. Actual movement admission and
/// zone-of-control settlement still come from the normal step resolver.
pub(crate) fn observed_route_step(
    rules: &Ruleset,
    observation: &Observation,
    id: UnitId,
    unit: &Unit,
    to: PlotId,
    (adjacent, tunnel): (bool, bool),
) -> Option<(MovementPoints, bool)> {
    let cost = observed_step_cost(
        rules,
        observation,
        id,
        unit,
        ObservedCost {
            to,
            adjacent,
            zone_of_control: false,
        },
        || tunnel,
    )?;
    let current_full = unit.movement_start.unwrap_or(MovementPoints::ZERO);
    let future_full = observation
        .owned_unit_stats
        .get(&id)
        .map_or(current_full, |stats| stats.movement.max(current_full));
    if cost.strict && future_full < cost.price {
        return None;
    }
    let embarked = observation.movement_cost_profiles.get(&id)?.land_transition
        && observation
            .known_tiles
            .get(&to)
            .is_some_and(super::is_water)
        && (unit.embarked
            || !crate::bridges::observed_land_edge(rules, observation, unit.plot, to));
    Some((cost.price, embarked))
}

/// Cost admission uses current, observed terrain and known zones of control.
/// Concealed units can affect the actual step when the engine resolves it.
pub fn observed_affordability(
    rules: &Ruleset,
    observation: &Observation,
    id: UnitId,
    to: PlotId,
) -> Affordability {
    let own_unit = |id| {
        observation
            .units
            .iter()
            .find(|(candidate, _)| *candidate == id)
            .and_then(|(_, view)| view.owned.as_ref())
            .filter(|unit| unit.owner == observation.player_id)
    };
    let Some(unit) = own_unit(id) else {
        return Affordability::Unaffordable;
    };
    let Some(geometry) =
        crate::hex::HexGeometry::new(observation.width, observation.height, observation.wrap_x)
    else {
        return Affordability::Unresolved;
    };
    let naval_target = observation
        .unit_movement
        .get(&id)
        .is_some_and(|caps| caps.domain == Domain::Sea)
        || observation
            .known_tiles
            .get(&to)
            .is_some_and(super::is_water)
            && !crate::bridges::observed_land_edge(rules, observation, unit.plot, to);
    let zone_of_control = observed_zone_of_control(rules, observation, geometry, to, naval_target);
    let current_tile = |plot| {
        observation
            .visible
            .contains(&plot)
            .then(|| observation.known_tiles.get(&plot))
            .flatten()
    };
    let cost = |id, unit: &Unit| {
        let tunnel = || {
            observation
                .unit_movement
                .get(&id)
                .is_some_and(|caps| caps.domain == Domain::Land)
                && observed_tunnel(observation, unit.plot, to)
        };
        let adjacent = geometry.distance(unit.plot, to) == Some(1);
        let known_jump = !adjacent && tunnel();
        let facts = ObservedCost {
            to,
            adjacent,
            zone_of_control,
        };
        if !known_jump {
            current_tile(unit.plot)?;
            current_tile(to)?;
        }
        observed_step_cost(rules, observation, id, unit, facts, || {
            known_jump || adjacent && tunnel()
        })
    };
    let full = |id, unit: &Unit| {
        unit.movement_start.or_else(|| {
            observation
                .owned_unit_stats
                .get(&id)
                .map(|stats| stats.movement)
        })
    };
    let movement_delta = |unit: &Unit| {
        let congress = observation.domains.congress.as_ref()?;
        let bonus = |plot| {
            let owner = current_tile(plot)?.owner;
            Some(
                congress
                    .emergencies
                    .iter()
                    .filter(|c| {
                        c.started
                            && !c.resolved
                            && c.deadline > observation.turn
                            && c.members.contains(&unit.owner)
                            && c.kind.aggressor() == owner
                    })
                    .map(|c| {
                        c.kind
                            .armed()
                            .map_or(0, crate::congress::ArmedKind::active_movement)
                    })
                    .sum::<i32>(),
            )
        };
        Some(bonus(to)? - bonus(unit.plot)?)
    };
    let affordability = |cost, id, unit: &Unit| {
        if unit.movement.is_empty() {
            return Affordability::Unaffordable;
        }
        let Some(delta) = movement_delta(unit) else {
            return Affordability::Unresolved;
        };
        member_affordability(
            cost,
            unit.movement.with_whole_bonus(delta),
            full(id, unit).map(|allowance| allowance.with_whole_bonus(delta)),
        )
    };
    if crate::cliffs::observed_blocked(rules, observation, id, unit, to) {
        return Affordability::Unaffordable;
    }
    let own = cost(id, unit);
    let own_affordability = affordability(own, id, unit);
    let Some(tactics) = &observation.domains.tactics else {
        return own_affordability.and(Affordability::Unresolved);
    };
    let Some(escort) = tactics.units.get(&id).and_then(|facts| facts.escort) else {
        return own_affordability;
    };
    let Some(peer) = own_unit(escort) else {
        return own_affordability.and(Affordability::Unresolved);
    };
    if crate::cliffs::observed_blocked(rules, observation, escort, peer, to)
        || peer.movement.is_empty()
        || geometry.distance(peer.plot, to) != Some(1)
            && !observed_tunnel(observation, peer.plot, to)
    {
        return Affordability::Unaffordable;
    }
    let combined = own
        .zip(cost(escort, peer))
        .map(|(own, peer)| own.with_peer(peer));
    own_affordability
        .and(affordability(combined, id, unit).and(affordability(combined, escort, peer)))
}

fn truth_tunnel(game: &Game, from: PlotId, to: PlotId) -> bool {
    game.board
        .get(from)
        .is_some_and(|p| !super::is_water(p) && p.terrain != crate::model::Terrain::Mountain)
        && crate::movement::tunnel_exits(game.board.geometry(), from, |id| game.board.get(id))
            .contains(&to)
}
fn known_tunnel(game: &Game, owner: crate::ids::PlayerId, from: PlotId, to: PlotId) -> bool {
    game.players.get(owner).is_some_and(|player| {
        let from_tile = if player.visible.contains(&from) {
            game.board.get(from)
        } else {
            player.known_plots.get(&from)
        };
        from_tile
            .is_some_and(|p| !super::is_water(p) && p.terrain != crate::model::Terrain::Mountain)
            && crate::movement::tunnel_exits(game.board.geometry(), from, |id| {
                if player.visible.contains(&id) {
                    game.board.get(id)
                } else {
                    player.known_plots.get(&id)
                }
            })
            .contains(&to)
    })
}
fn observed_tunnel(observation: &Observation, from: PlotId, to: PlotId) -> bool {
    crate::hex::HexGeometry::new(observation.width, observation.height, observation.wrap_x)
        .is_some_and(|geometry| {
            crate::movement::tunnel_exits(geometry, from, |id| observation.known_tiles.get(&id))
                .contains(&to)
        })
}
/// Adjacent orders plus tunnel exits derived only from actor knowledge. Unknown
/// components never disclose hidden portals or unexplored destinations.
pub fn observed_destinations(observation: &Observation, id: UnitId) -> Vec<PlotId> {
    let Some(unit) = observation
        .units
        .iter()
        .find(|(candidate, _)| *candidate == id)
        .and_then(|(_, view)| view.owned.as_ref())
    else {
        return vec![];
    };
    let Some(geometry) =
        crate::hex::HexGeometry::new(observation.width, observation.height, observation.wrap_x)
    else {
        return vec![];
    };
    let mut destinations = geometry.neighbors(unit.plot);
    if observation
        .unit_movement
        .get(&id)
        .is_some_and(|caps| caps.domain == Domain::Land)
        && observation
            .known_tiles
            .get(&unit.plot)
            .is_some_and(|p| !super::is_water(p) && p.terrain != crate::model::Terrain::Mountain)
    {
        for exit in crate::movement::tunnel_exits(geometry, unit.plot, |id| {
            observation.known_tiles.get(&id)
        }) {
            if !destinations.contains(&exit) {
                destinations.push(exit);
            }
        }
    }
    destinations
}
