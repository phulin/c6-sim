//! Movement costs from owned unit abilities and the facts of a single step.
use crate::{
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
    transition_cost: Option<i32>,
    affected_by_zone_of_control: bool,
    ignores_terrain: bool,
    ignores_hills: bool,
}

pub fn cost_profile(rules: &Ruleset, game: &Game, id: UnitId) -> Option<MovementCostProfile> {
    let unit = game.units.get(id)?;
    let class = rules.units.get(&unit.kind)?.class;
    Some(MovementCostProfile {
        transition_cost: crate::civilization::complete::embark_movement_cost(rules, game, id),
        affected_by_zone_of_control: !crate::tactics::ignores_zoc(game, id)
            && !matches!(
                class,
                UnitClass::LightCavalry
                    | UnitClass::HeavyCavalry
                    | UnitClass::Civilian
                    | UnitClass::Support
                    | UnitClass::Religious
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
    definition.melee > 0 && definition.domain != Domain::Air
}

fn step_cost(
    unit: &Unit,
    profile: MovementCostProfile,
    step: &StepTerrain<'_>,
    zone_of_control: bool,
) -> i32 {
    if super::is_water(step.from) != super::is_water(step.to)
        && let Some(cost) = profile.transition_cost
    {
        return cost;
    }
    if step.from.road > 0 && step.to.road > 0 && !step.from.pillaged && !step.to.pillaged {
        return 1;
    }
    if profile.affected_by_zone_of_control && zone_of_control {
        return unit.movement.max(1);
    }
    if profile.ignores_terrain
        || unique_terrain_discount(unit, step.to)
        || promotion_terrain_discount(unit, step.to)
    {
        return 1;
    }
    let base = if step.river_crossing { 3 } else { 1 };
    base + i32::from(step.to.hills && !profile.ignores_hills)
        + wonder_surcharge(step.natural_wonder)
        + i32::from(wooded(step.to) || step.to.feature == Some(Feature::Marsh))
}

/// A unit at full movement can take an expensive step and finish with zero movement.
pub fn can_afford(cost: i32, remaining: i32, full: i32) -> bool {
    remaining > 0 && (cost <= remaining || remaining == full)
}

pub(super) fn truth_cost(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    to: PlotId,
) -> Result<i32, String> {
    let own = truth_member_cost(rules, game, id, to)?;
    if let Some(peer) = crate::tactics::escort(game, id) {
        return Ok(own.max(truth_member_cost(rules, game, peer, to)?));
    }
    Ok(own)
}

fn truth_member_cost(rules: &Ruleset, game: &Game, id: UnitId, to: PlotId) -> Result<i32, String> {
    let unit = game.units.get(id).ok_or("unknown unit")?;
    if !game.board.neighbors(unit.plot).contains(&to) {
        return Err("destination is not adjacent".into());
    }
    if !super::can_enter(rules, game, id, to) {
        return Err("destination is impassable, closed, or occupied".into());
    }
    let profile = cost_profile(rules, game, id).ok_or("unknown movement capabilities")?;
    let step = StepTerrain {
        from: game.board.get(unit.plot).ok_or("unknown origin")?,
        to: game.board.get(to).ok_or("unknown destination")?,
        river_crossing: game.board.is_river_crossing(unit.plot, to),
        natural_wonder: crate::geography::natural_wonder_at(game, to).map(|(_, kind)| kind),
    };
    Ok(step_cost(
        unit,
        profile,
        &step,
        profile.affected_by_zone_of_control && super::zone_of_control(rules, game, unit.owner, to),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Affordability {
    Affordable,
    Unaffordable,
    Unresolved,
}

fn member_affordability(cost: Option<i32>, remaining: i32, full: Option<i32>) -> Affordability {
    if remaining <= 0 {
        return Affordability::Unaffordable;
    }
    let Some(cost) = cost else {
        return Affordability::Unresolved;
    };
    if cost <= remaining || full.is_some_and(|full| can_afford(cost, remaining, full)) {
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
        };
        Some(step_cost(unit, profile, &step, zone_of_control))
    };
    let full = observation
        .owned_unit_stats
        .get(&id)
        .map(|stats| stats.movement);
    let own = member_affordability(cost(id, unit), unit.movement, full);
    let Some(tactics) = &observation.domains.tactics else {
        return own.and(Affordability::Unresolved);
    };
    let Some(escort) = tactics.units.get(&id).and_then(|facts| facts.escort) else {
        return own;
    };
    let Some(peer) = own_unit(escort) else {
        return own.and(Affordability::Unresolved);
    };
    if peer.movement <= 0 || geometry.distance(peer.plot, to) != Some(1) {
        return Affordability::Unaffordable;
    }
    // Both members pay the larger cost. As in execution, the initiating unit's
    // remaining movement and full-movement exception govern the order.
    own.and(member_affordability(
        cost(escort, peer),
        unit.movement,
        full,
    ))
}
