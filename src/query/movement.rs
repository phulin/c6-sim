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
    transition_cost: Option<MovementPoints>,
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
    Some(MovementCostProfile {
        transition_cost: crate::civilization::complete::embark_movement_cost(rules, game, id)
            .map(MovementPoints::from_whole)
            .or_else(|| {
                unit.promotions
                    .contains("amphibious")
                    .then_some(MovementPoints::ONE)
            }),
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

pub(super) fn projects_zone_of_control(definition: &UnitDef) -> bool {
    definition.melee > 0
        && definition.domain != Domain::Air
        && !matches!(
            definition.class,
            UnitClass::Ranged | UnitClass::Siege | UnitClass::NavalRanged
        )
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
}

impl StepCost {
    fn with_peer(self, peer: Self) -> Self {
        Self {
            price: self.price.max(peer.price),
            spend_up_to_price: self.spend_up_to_price && peer.spend_up_to_price,
            stop: self.stop || peer.stop,
        }
    }

    fn remaining(self, unit: &Unit) -> MovementPoints {
        if self.stop {
            MovementPoints::ZERO
        } else {
            unit.movement.spend(self.price)
        }
    }
}

fn step_cost(
    unit: &Unit,
    profile: MovementCostProfile,
    step: &StepTerrain<'_>,
    zone_of_control: bool,
) -> StepCost {
    let from_water = super::is_water(step.from);
    let to_water = super::is_water(step.to);
    let transition = profile.land_transition && from_water != to_water;
    let price = if transition {
        profile
            .transition_cost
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
        escort: Option<(UnitId, MovementPoints)>,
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
    if !visible {
        for member in std::iter::once(id).chain(escort) {
            let member_unit = game.units.get(member).ok_or("missing escort")?;
            member_ready(member_unit, game.board.distance(member_unit.plot, to))?;
            if let Some(tile) = player.known_plots.get(&to) {
                let capabilities = super::movement_capabilities(rules, game, member)
                    .ok_or("unknown movement capabilities")?;
                if !super::terrain_entry_allowed(&capabilities, tile) {
                    return Err("known terrain is impassable".into());
                }
            }
        }
    }
    match resolve_step(rules, game, id, to, visible, escort) {
        Ok(plan) => Ok(plan),
        Err(_) if !visible => Ok(StepPlan::Stop { escort }),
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
        let full = unit
            .movement_start
            .or_else(|| super::unit_stats(rules, game, id).map(|s| s.movement));
        if member_affordability(Some(cost), unit.movement, full) != Affordability::Affordable {
            return Err("insufficient movement for terrain");
        }
        Ok(cost.remaining(unit))
    };
    let own_remaining = remaining(id)?;
    let escort_remaining = escort
        .map(|peer| remaining(peer).map(|budget| (peer, budget)))
        .transpose()?;
    if hidden_block {
        return Ok(StepPlan::Stop { escort });
    }
    let definition = &rules.units[&game.units.get(id).unwrap().kind];
    Ok(StepPlan::Move {
        remaining: own_remaining,
        escort: escort_remaining,
        embarked: definition.domain == Domain::Land
            && definition.class != UnitClass::GiantDeathRobot
            && game.board.get(to).is_some_and(super::is_water),
    })
}

fn member_ready(unit: &Unit, distance: Option<u32>) -> Result<(), &'static str> {
    if unit.movement.is_empty() {
        return Err("movement participant is exhausted");
    }
    if distance != Some(1) {
        return Err("move must be adjacent");
    }
    Ok(())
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
    if game.board.distance(unit.plot, to) != Some(1) {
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
    };
    // Zone of control affects the actual remainder, never affordability.
    let zone_of_control =
        profile.affected_by_zone_of_control && super::zone_of_control(rules, game, unit.owner, to);
    Ok((
        step_cost(unit, profile, &step, zone_of_control),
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
    let zone_of_control = observation.units.iter().any(|(_, view)| {
        view.owner != observation.player_id
            && observation
                .known_players
                .get(&view.owner)
                .is_some_and(|player| player.at_war)
            && observation.visible.contains(&view.plot)
            && geometry.distance(view.plot, to) == Some(1)
            && !observation
                .known_river_edges
                .contains(&(view.plot.min(to), view.plot.max(to)))
            && rules
                .units
                .get(&view.kind)
                .is_some_and(projects_zone_of_control)
    });
    let wonder = observation
        .geography
        .wonders
        .values()
        .find(|wonder| wonder.tiles.contains(&to))
        .map(|wonder| wonder.kind);
    let current_tile = |plot| {
        observation
            .visible
            .contains(&plot)
            .then(|| observation.known_tiles.get(&plot))
            .flatten()
    };
    let cost = |id, unit: &Unit| {
        let profile = *observation.movement_cost_profiles.get(&id)?;
        let edge = (unit.plot.min(to), unit.plot.max(to));
        let step = StepTerrain {
            from: current_tile(unit.plot)?,
            to: current_tile(to)?,
            river_crossing: observation.known_river_edges.contains(&edge),
            natural_wonder: wonder,
            embark_facility: observation.embark_facilities.contains(&unit.plot)
                || observation.embark_facilities.contains(&to),
        };
        Some(step_cost(unit, profile, &step, zone_of_control))
    };
    let full = |id, unit: &Unit| {
        unit.movement_start.or_else(|| {
            observation
                .owned_unit_stats
                .get(&id)
                .map(|stats| stats.movement)
        })
    };
    let own = cost(id, unit);
    let own_affordability = member_affordability(own, unit.movement, full(id, unit));
    let Some(tactics) = &observation.domains.tactics else {
        return own_affordability.and(Affordability::Unresolved);
    };
    let Some(escort) = tactics.units.get(&id).and_then(|facts| facts.escort) else {
        return own_affordability;
    };
    let Some(peer) = own_unit(escort) else {
        return own_affordability.and(Affordability::Unresolved);
    };
    if member_ready(peer, geometry.distance(peer.plot, to)).is_err() {
        return Affordability::Unaffordable;
    }
    let combined = own
        .zip(cost(escort, peer))
        .map(|(own, peer)| own.with_peer(peer));
    own_affordability.and(
        member_affordability(combined, unit.movement, full(id, unit)).and(member_affordability(
            combined,
            peer.movement,
            full(escort, peer),
        )),
    )
}
